// SPDX-License-Identifier: GPL-3.0-or-later

//! The retention resources (task 171): the state and the policies, saving and removing a policy,
//! the preview of what a policy selects (for a lossless compaction, with an estimate of the saving
//! made by really encoding a few of the files in memory), enabling and disabling it, running it now,
//! and the run history. A policy is saved disabled when it is new or when what it selects changed; enabling it
//! and running it need the digest of its preview, so the operator always confirms the preview of
//! the policy in force. The preview and the history only read; the files are removed by the
//! retention thread, never here.

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use swr_config::{
    ConfigError, ConfigManager, RetentionPolicy, ValidationReport, normalize_policy_entry,
    retention_enabling_issues,
};
use swr_storage::retention::{
    Candidate, MAX_PREVIEW_PAGE, MAX_RUNS_PAGE, Retention, RetentionError, RunRecord, policy_digest,
};

use crate::config::{current_document, manager};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the state and the policies.
pub const RETENTION_PATH: &str = "/api/v1/storage/retention";
/// Path of one policy (`PUT` saves, `DELETE` removes).
pub const RETENTION_POLICY_PATH: &str = "/api/v1/storage/retention/policies/{id}";
/// Path of the preview of a policy.
pub const RETENTION_PREVIEW_PATH: &str = "/api/v1/storage/retention/policies/{id}/preview";
/// Path of the enable command.
pub const RETENTION_ENABLE_PATH: &str = "/api/v1/storage/retention/policies/{id}/enable";
/// Path of the disable command.
pub const RETENTION_DISABLE_PATH: &str = "/api/v1/storage/retention/policies/{id}/disable";
/// Path of the run command.
pub const RETENTION_RUN_PATH: &str = "/api/v1/storage/retention/policies/{id}/run";
/// Path of the run history.
pub const RETENTION_RUNS_PATH: &str = "/api/v1/storage/retention/runs";
/// Path of the product types the retention form offers (task 257).
pub const RETENTION_PRODUCT_TYPES_PATH: &str = "/api/v1/storage/retention/product-types";

const DEFAULT_LIMIT: u32 = 50;

fn retention(context: &ApiContext) -> Result<&Retention, ApiFailure> {
    context
        .retention()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(error: RetentionError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    code: String,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PolicyBody {
    id: String,
    #[serde(flatten)]
    policy: Value,
    /// The digest a preview of this policy returns.
    digest: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    state: &'static str,
    reason: Option<ReasonBody>,
    running_policy: Option<String>,
    next_run: Option<String>,
    interval_minutes: u64,
    /// New files that did not decode to the pixels of their original since the start
    /// (`compaction.verify_failed`).
    compaction_verify_failed: u64,
    policies: Vec<PolicyBody>,
}

fn policy_body(id: &str, policy: &RetentionPolicy) -> PolicyBody {
    PolicyBody {
        id: id.to_owned(),
        policy: policy.to_value(),
        digest: policy_digest(id, policy),
    }
}

/// `GET /api/v1/storage/retention`.
pub(crate) async fn status(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?;
    let status = retention.status();
    let set = retention.policies();
    let body = StatusBody {
        state: status.state.name(),
        reason: status.state.reason().map(|reason| ReasonBody {
            code: reason.code().to_owned(),
            message: reason.message().to_owned(),
        }),
        running_policy: status.running,
        next_run: status.next_run.map(format_time),
        interval_minutes: set.interval.as_secs() / 60,
        compaction_verify_failed: status.compaction_verify_failed,
        policies: set
            .policies
            .iter()
            .map(|(id, policy)| policy_body(id, policy))
            .collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// Applies a change of `storage.retentionPolicies` through the validation gate of the
/// configuration. Returns the policies in force afterwards.
fn change_policies(
    manager: &ConfigManager,
    change: impl FnOnce(&mut Map<String, Value>) -> Result<(), ApiFailure>,
) -> Result<(), ApiFailure> {
    let snapshot = manager.snapshot();
    let mut document = current_document(manager)?;
    let policies = document
        .get_mut("storage")
        .and_then(Value::as_object_mut)
        .and_then(|storage| {
            storage
                .entry("retentionPolicies")
                .or_insert_with(|| Value::Object(Map::new()))
                .as_object_mut()
        })
        .ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))?;
    change(policies)?;
    manager
        .apply_document(snapshot.revision(), &document)
        .map(|_| ())
        .map_err(|error: ConfigError| ApiFailure::from(swr_core::Error::from(error)))
}

/// The options of a policy that decide what it selects: everything but the name, the flag and the
/// schedule (how often a policy runs is not what it selects), with the defaults of the absent
/// ones. The entry is read in the new shape or in the one before task 257.
fn definition(entry: &Map<String, Value>) -> Map<String, Value> {
    let mut map: Map<String, Value> = normalize_policy_entry(entry)
        .into_iter()
        .filter(|(key, _)| !matches!(key.as_str(), "name" | "enabled" | "schedule"))
        .collect();
    map.entry("action").or_insert_with(|| Value::from("delete"));
    for key in ["satellites", "productTypes", "statuses"] {
        map.entry(key).or_insert_with(|| Value::Array(Vec::new()));
    }
    map.entry("rule").or_insert(Value::Null);
    map
}

/// `PUT /api/v1/storage/retention/policies/{id}`: saves a policy (`name`, `action`, `area`,
/// `satellites`, `productTypes`, `statuses`, one criterion and optionally `schedule`; the shape
/// before task 257, with `satellite`, `productType` and `maxAgeDays`, is accepted and written back
/// in the new one). A new policy is saved disabled; a policy whose selection changed is disabled
/// again; the name or the schedule alone keeps the flag.
pub(crate) async fn save(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<Value>,
) -> Result<Response, ApiFailure> {
    retention(&context)?;
    let manager = manager(&context)?;
    let Value::Object(mut entry) = body else {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    };
    // The flag is not part of a save: enabling is its own command.
    if entry.remove("enabled").is_some() {
        return Err(failure(RetentionError::InvalidRequest));
    }
    let mut entry = normalize_policy_entry(&entry);
    let current = manager
        .snapshot()
        .settings()
        .storage
        .retention_policies
        .get(&id)
        .cloned();
    let keep = current.as_ref().is_some_and(|policy| {
        policy.enabled
            && policy
                .to_value()
                .as_object()
                .is_some_and(|old| definition(old) == definition(&entry))
    });
    entry.insert("enabled".to_owned(), Value::Bool(keep));
    change_policies(manager, |policies| {
        policies.insert(id.clone(), Value::Object(entry));
        Ok(())
    })?;
    let saved = manager
        .snapshot()
        .settings()
        .storage
        .retention_policies
        .get(&id)
        .cloned();
    let saved = saved.ok_or_else(|| failure(RetentionError::UnknownPolicy))?;
    Ok(json_response(StatusCode::OK, &policy_body(&id, &saved)))
}

/// `DELETE /api/v1/storage/retention/policies/{id}`: removes the policy (never a file).
pub(crate) async fn remove(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    retention(&context)?;
    let manager = manager(&context)?;
    change_policies(manager, |policies| {
        policies
            .remove(&id)
            .map(|_| ())
            .ok_or_else(|| failure(RetentionError::UnknownPolicy))
    })?;
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

/// `{"digest": "<digest of the preview>"}`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct DigestRequest {
    digest: String,
}

/// `POST /api/v1/storage/retention/policies/{id}/enable`: enables the policy whose preview had
/// `digest`.
pub(crate) async fn enable(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<DigestRequest>,
) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?;
    let manager = manager(&context)?;
    retention
        .check_digest(&id, &request.digest)
        .map_err(failure)?;
    set_enabled(manager, &id, true)?;
    let policy = manager
        .snapshot()
        .settings()
        .storage
        .retention_policies
        .get(&id)
        .cloned();
    let policy = policy.ok_or_else(|| failure(RetentionError::UnknownPolicy))?;
    Ok(json_response(StatusCode::OK, &policy_body(&id, &policy)))
}

/// `POST /api/v1/storage/retention/policies/{id}/disable`: disables the policy; a run of it stops
/// at its next batch.
pub(crate) async fn disable(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    retention(&context)?;
    let manager = manager(&context)?;
    set_enabled(manager, &id, false)?;
    let policy = manager
        .snapshot()
        .settings()
        .storage
        .retention_policies
        .get(&id)
        .cloned();
    let policy = policy.ok_or_else(|| failure(RetentionError::UnknownPolicy))?;
    Ok(json_response(StatusCode::OK, &policy_body(&id, &policy)))
}

fn set_enabled(manager: &ConfigManager, id: &str, enabled: bool) -> Result<(), ApiFailure> {
    change_policies(manager, |policies| {
        let entry = policies
            .get_mut(id)
            .and_then(Value::as_object_mut)
            .ok_or_else(|| failure(RetentionError::UnknownPolicy))?;
        entry.insert("enabled".to_owned(), Value::Bool(enabled));
        Ok(())
    })
}

/// `POST /api/v1/storage/retention/policies/{id}/run`: asks for a run of the enabled policy whose
/// preview had `digest`; `202` once the retention thread has it.
pub(crate) async fn run(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<DigestRequest>,
) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?;
    retention
        .request_run(&id, &request.digest)
        .map_err(failure)?;
    let mut body = Map::new();
    body.insert("requested".to_owned(), Value::Bool(true));
    Ok(json_response(StatusCode::ACCEPTED, &Value::Object(body)))
}

/// `limit` and `offset` of a query; anything else is refused.
fn page(raw: Option<&str>, maximum: u32) -> Result<(u32, u64), ApiFailure> {
    let mut limit = DEFAULT_LIMIT.min(maximum);
    let mut offset = 0;
    for pair in raw.unwrap_or("").split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        match name {
            "limit" => match value.parse::<u32>() {
                Ok(n) if (1..=maximum).contains(&n) => limit = n,
                _ => return Err(failure(RetentionError::InvalidRequest)),
            },
            "offset" | "cursor" => match value.parse::<u64>() {
                Ok(n) if n <= 1_000_000_000 => offset = n,
                _ => return Err(failure(RetentionError::InvalidRequest)),
            },
            _ => return Err(failure(RetentionError::InvalidRequest)),
        }
    }
    Ok((limit, offset))
}

fn next_cursor(offset: u64, shown: usize, total: u64) -> Option<String> {
    let next = offset + shown as u64;
    (shown > 0 && next < total).then(|| next.to_string())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CandidateBody {
    id: String,
    area: &'static str,
    path: String,
    size_bytes: u64,
    /// `null` when the file is missing on disk: never estimated.
    size_on_disk_bytes: Option<u64>,
    product_time: String,
    satellite: Option<String>,
    product_type: String,
    dependants: u64,
}

impl From<Candidate> for CandidateBody {
    fn from(c: Candidate) -> Self {
        Self {
            id: c.id,
            area: c.area.name(),
            path: c.path,
            size_bytes: c.size,
            size_on_disk_bytes: c.on_disk,
            product_time: format_time(c.product_time),
            satellite: c.satellite,
            product_type: c.product_type,
            dependants: c.dependants,
        }
    }
}

/// The estimate of a compaction, from encoding `samples` files in memory.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EstimateBody {
    samples: u32,
    sample_bytes_before: u64,
    sample_bytes_after: u64,
    saving_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewBody {
    policy_id: String,
    digest: String,
    count: u64,
    total_bytes: u64,
    /// `null` for a policy that is not a compaction, after the first page, and when no file could
    /// be encoded.
    estimate: Option<EstimateBody>,
    items: Vec<CandidateBody>,
    next_cursor: Option<String>,
}

/// `GET /api/v1/storage/retention/policies/{id}/preview?limit=&cursor=`: what the policy selects
/// now, oldest first; changes nothing.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?.clone();
    let (limit, offset) = page(raw.as_deref(), MAX_PREVIEW_PAGE)?;
    let policy_id = id.clone();
    let (digest, evaluation) =
        tokio::task::spawn_blocking(move || retention.preview_blocking(&id, offset, limit))
            .await
            .map_err(|_| {
                ApiFailure::from(swr_core::Error::from(RetentionError::Database(
                    swr_storage::db::DbError::Failed,
                )))
            })?
            .map_err(failure)?;
    let shown = evaluation.items.len();
    let body = PreviewBody {
        policy_id,
        digest,
        count: evaluation.count,
        total_bytes: evaluation.total_bytes,
        estimate: evaluation.estimate.map(|e| EstimateBody {
            samples: e.samples,
            sample_bytes_before: e.sample_bytes_before,
            sample_bytes_after: e.sample_bytes_after,
            saving_bytes: e.saving_bytes,
        }),
        next_cursor: next_cursor(offset, shown, evaluation.count),
        items: evaluation
            .items
            .into_iter()
            .map(CandidateBody::from)
            .collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunBody {
    id: String,
    policy_id: String,
    policy_name: String,
    action: String,
    criterion: String,
    trigger: String,
    started_at: String,
    ended_at: Option<String>,
    /// `null` while it runs.
    outcome: Option<&'static str>,
    outcome_detail: Option<String>,
    /// Files removed, or compacted by a compaction.
    files_removed: u64,
    /// Octets released: removed, or saved by a compaction.
    bytes_released: u64,
    errors: u64,
    /// Files a compaction left as received.
    files_skipped: u64,
}

impl From<RunRecord> for RunBody {
    fn from(r: RunRecord) -> Self {
        Self {
            id: r.id,
            policy_id: r.policy_id,
            policy_name: r.policy_name,
            action: r.action,
            criterion: r.criterion,
            trigger: r.trigger,
            started_at: format_time(r.started_at),
            ended_at: r.ended_at.map(format_time),
            outcome: r.outcome.map(swr_storage::retention::Outcome::name),
            outcome_detail: r.outcome_detail,
            files_removed: r.files_removed,
            bytes_released: r.bytes_released,
            errors: r.errors,
            files_skipped: r.files_skipped,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RunsBody {
    items: Vec<RunBody>,
    total: u64,
    next_cursor: Option<String>,
}

/// `GET /api/v1/storage/retention/runs?limit=&cursor=`: the runs, newest first.
pub(crate) async fn runs(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?;
    let (limit, offset) = page(raw.as_deref(), MAX_RUNS_PAGE)?;
    let page = swr_storage::retention::runs(retention.database(), limit, offset)
        .await
        .map_err(|error| failure(RetentionError::Database(error)))?;
    let shown = page.items.len();
    let body = RunsBody {
        next_cursor: next_cursor(offset, shown, page.total),
        total: page.total,
        items: page.items.into_iter().map(RunBody::from).collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProductTypeBody {
    product_type: String,
    /// `images` or `other`.
    group: &'static str,
    /// Files of this type in the store (`0` for a type that can be delivered but is not stored).
    count: u64,
    /// Their size from the references, in octets.
    bytes: u64,
    /// Whether the receiving plugin can deliver it.
    deliverable: bool,
}

#[derive(Debug, Serialize)]
struct ProductTypesBody {
    items: Vec<ProductTypeBody>,
}

/// `GET /api/v1/storage/retention/product-types`: the product types a policy can name: those in
/// the store, with their counts, and those the receiving plugin can deliver, grouped as images and
/// other; never a type that cannot exist. Only reads.
pub(crate) async fn product_types(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let retention = retention(&context)?;
    let stored = swr_storage::retention::stored_types(retention.database())
        .await
        .map_err(|error| failure(RetentionError::Database(error)))?;
    let mut by_name: std::collections::BTreeMap<String, ProductTypeBody> = context
        .product_types()
        .iter()
        .map(|info| {
            (
                info.product_type.clone(),
                ProductTypeBody {
                    product_type: info.product_type.clone(),
                    group: if info.image { "images" } else { "other" },
                    count: 0,
                    bytes: 0,
                    deliverable: true,
                },
            )
        })
        .collect();
    for found in stored {
        let entry = by_name
            .entry(found.product_type.clone())
            .or_insert_with(|| ProductTypeBody {
                product_type: found.product_type.clone(),
                // A type only the store knows is an image when the index says so; unknown is
                // never guessed to be an image.
                group: if found.image { "images" } else { "other" },
                count: 0,
                bytes: 0,
                deliverable: false,
            });
        entry.count = found.count;
        entry.bytes = found.bytes;
    }
    let body = ProductTypesBody {
        items: by_name.into_values().collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// The issues of a save of the `storage` section through the configuration resources: a new
/// policy saved enabled, or a disabled one enabled, is refused (`config.retention_enable_requires_preview`).
pub(crate) fn check_section_save(
    manager: &ConfigManager,
    section: &str,
    values: &Value,
) -> Result<(), ApiFailure> {
    if section != "storage" {
        return Ok(());
    }
    let issues = retention_enabling_issues(
        &manager.snapshot().settings().storage,
        values.get("retentionPolicies"),
    );
    if issues.is_empty() {
        return Ok(());
    }
    let mut report = ValidationReport::default();
    for issue in issues {
        report.push(issue);
    }
    Err(ApiFailure::from(swr_core::Error::from(
        ConfigError::Validation(report),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_are_bounded_and_unknown_parameters_refused() {
        assert_eq!(page(None, 200).unwrap(), (50, 0));
        assert_eq!(page(Some("limit=10&cursor=20"), 200).unwrap(), (10, 20));
        for bad in ["limit=0", "limit=201", "offset=-1", "sort=x", "limit=a"] {
            assert!(page(Some(bad), 200).is_err(), "{bad}");
        }
        assert_eq!(next_cursor(0, 10, 25), Some("10".to_owned()));
        assert_eq!(next_cursor(20, 5, 25), None);
    }

    #[test]
    fn the_definition_ignores_the_name_and_the_flag_and_fills_the_defaults() {
        let a = serde_json::json!({ "name": "A", "enabled": true, "area": "all", "maxFiles": 3 });
        let b = serde_json::json!({ "name": "B", "area": "all", "maxFiles": 3,
                                    "action": "delete", "satellite": null });
        assert_eq!(
            definition(a.as_object().unwrap()),
            definition(b.as_object().unwrap())
        );
        // The shape before task 257 and the new one say the same thing; the schedule is not part
        // of what a policy selects.
        let old = serde_json::json!({ "name": "O", "area": "all", "satellite": "goes-19",
                                      "maxAgeDays": 2 });
        let new = serde_json::json!({ "name": "N", "area": "all", "satellites": ["goes-19"],
                                      "maxAge": { "value": 2, "unit": "days" },
                                      "schedule": { "every": 10, "unit": "minutes" } });
        assert_eq!(
            definition(old.as_object().unwrap()),
            definition(new.as_object().unwrap())
        );
        let c = serde_json::json!({ "name": "A", "area": "all", "maxFiles": 4 });
        assert_ne!(
            definition(a.as_object().unwrap()),
            definition(c.as_object().unwrap())
        );
    }
}
