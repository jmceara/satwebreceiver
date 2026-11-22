// SPDX-License-Identifier: GPL-3.0-or-later

//! The configuration resources (task 034): read the effective document, read the schema metadata,
//! validate a candidate section, save a section, and the restart capability.
//!
//! The server validates everything (`ConfigManager`); the interface only mirrors the rules.
//! Secrets are write-only: a field the schema marks `secret` is replaced by `{"set": <bool>}`
//! in every response. No value is ever logged here.

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use swr_config::{
    Applied, ConfigError, ConfigManager, FieldDescriptor, METADATA_VERSION, Revision,
    SCHEMA_VERSION, Section, Settings, ValidationIssue, fields,
};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the effective configuration.
pub const CONFIG_PATH: &str = "/api/v1/config";
/// Path of the schema metadata.
pub const CONFIG_SCHEMA_PATH: &str = "/api/v1/config/schema";
/// Path of the dry run of a candidate section.
pub const CONFIG_VALIDATE_PATH: &str = "/api/v1/config/validate";
/// Path of one section, with the key in the last segment.
pub const CONFIG_SECTION_PATH: &str = "/api/v1/config/sections/{section}";
/// Path of the restart capability and action.
pub const SYSTEM_RESTART_PATH: &str = "/api/v1/system/restart";

/// Asks the process to restart. The composition root provides one only when something outside the
/// process (a service manager) brings it back; without one the restart is `unsupported`.
pub trait RestartControl: Send + Sync {
    /// Starts the restart. Returns after the request is made, not after the restart.
    fn request(&self);
}

/// A check the composition root adds to every save of a section through the API: a module that
/// owns something the document describes refuses a change it cannot apply now (task 280: a
/// change of `sdr.remoteSources` that reaches a remote source the device manager owns is refused
/// with `device.remote_source_in_use`).
pub trait SaveCheck: Send + Sync {
    /// Called before the save with the current document and the candidate, when the candidate
    /// passes validation (an invalid one is refused by the validation). An error refuses the
    /// save; nothing is applied.
    ///
    /// # Errors
    ///
    /// The refusal, with its code and class.
    #[allow(
        clippy::result_large_err,
        reason = "the one error type of the workspace; a refusal is rare and carries its code and class"
    )]
    fn check(&self, current: &Settings, candidate: &Settings) -> Result<(), swr_core::Error>;

    /// Called after a save that changed the document (for example to list added sources at
    /// once).
    fn saved(&self) {}
}

/// The configuration manager and the restart control the handlers use.
#[derive(Clone, Default)]
pub struct ConfigServices {
    pub(crate) manager: Option<Arc<ConfigManager>>,
    pub(crate) restart: Option<Arc<dyn RestartControl>>,
    pub(crate) save_check: Option<Arc<dyn SaveCheck>>,
}

impl ConfigServices {
    /// Services with a manager and, when the platform can restart the process, a restart control.
    #[must_use]
    pub fn new(manager: Arc<ConfigManager>, restart: Option<Arc<dyn RestartControl>>) -> Self {
        Self {
            manager: Some(manager),
            restart,
            save_check: None,
        }
    }

    /// The same with a check run before each save of a section (task 280).
    #[must_use]
    pub fn with_save_check(mut self, check: Arc<dyn SaveCheck>) -> Self {
        self.save_check = Some(check);
        self
    }
}

pub(crate) fn manager(context: &ApiContext) -> Result<&Arc<ConfigManager>, ApiFailure> {
    context
        .config()
        .manager
        .as_ref()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

/// The entity tag of a revision: the revision in quotes.
fn etag(revision: Revision) -> String {
    format!("\"{revision}\"")
}

pub(crate) fn with_etag(mut response: Response, revision: Revision) -> Response {
    if let Ok(value) = HeaderValue::from_str(&etag(revision)) {
        response.headers_mut().insert(header::ETAG, value);
    }
    response
}

/// Replaces the value of every secret field by whether it is set.
pub fn mask_secrets(document: &mut Value, descriptors: &[FieldDescriptor]) {
    for field in descriptors.iter().filter(|f| f.secret) {
        let Some((section, option)) = field.key.split_once('.') else {
            continue;
        };
        let Some(slot) = document.get_mut(section).and_then(|s| s.get_mut(option)) else {
            continue;
        };
        let set = !(slot.is_null() || slot.as_str() == Some(""));
        *slot = serde_json::json!({ "set": set });
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ConfigBody {
    revision: String,
    restart_pending: Vec<&'static str>,
    settings: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SchemaBody {
    schema_version: u64,
    /// Version of the field metadata (2 since task 203: `items` of list and map options).
    metadata_version: u32,
    sections: Vec<&'static str>,
    fields: Vec<FieldDescriptor>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IssuesBody {
    valid: bool,
    issues: Vec<ValidationIssue>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBody {
    revision: String,
    changed_sections: Vec<&'static str>,
    restart_pending: Vec<&'static str>,
    warnings: Vec<ValidationIssue>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ValidateRequest {
    section: String,
    values: Value,
}

pub(crate) fn current_document(manager: &ConfigManager) -> Result<Value, ApiFailure> {
    manager
        .snapshot()
        .settings()
        .to_value()
        .map_err(|e| ApiFailure::from(swr_core::Error::from(e)))
}

/// The current document with `section` replaced by `values`.
pub(crate) fn candidate(
    manager: &ConfigManager,
    section: &str,
    values: Value,
) -> Result<Value, ApiFailure> {
    if Section::from_key(section).is_none() {
        return Err(ApiFailure::api(ApiError::NotFound));
    }
    if !values.is_object() {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    let mut document = current_document(manager)?;
    if let Some(root) = document.as_object_mut() {
        root.insert(section.to_owned(), values);
    }
    Ok(document)
}

/// `GET /api/v1/config`.
pub(crate) async fn get_config(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let snapshot = manager.snapshot();
    let mut settings = current_document(manager)?;
    mask_secrets(&mut settings, &fields());
    let body = ConfigBody {
        revision: snapshot.revision().to_string(),
        restart_pending: manager.restart_pending(),
        settings,
    };
    Ok(with_etag(
        json_response(StatusCode::OK, &body),
        snapshot.revision(),
    ))
}

/// `GET /api/v1/config/schema`.
pub(crate) async fn get_schema(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    manager(&context)?;
    let body = SchemaBody {
        schema_version: SCHEMA_VERSION,
        metadata_version: METADATA_VERSION,
        sections: Section::ALL.map(Section::key).to_vec(),
        fields: fields(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// `POST /api/v1/config/validate`: a dry run, nothing is applied.
pub(crate) async fn validate(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<ValidateRequest>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let document = candidate(manager, &request.section, request.values)?;
    let report = manager.dry_run(&document);
    let body = IssuesBody {
        valid: !report.has_errors(),
        issues: report.issues().to_vec(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// The revision of an `If-Match` header: the token, with or without quotes.
pub(crate) fn if_match(headers: &HeaderMap) -> Result<Revision, ApiFailure> {
    let text = headers
        .get(header::IF_MATCH)
        .ok_or_else(|| ApiFailure::api(ApiError::PreconditionRequired))?
        .to_str()
        .map_err(|_| ApiFailure::api(ApiError::MalformedBody))?;
    text.trim()
        .trim_matches('"')
        .parse()
        .map_err(|_| ApiFailure::api(ApiError::MalformedBody))
}

/// `PUT /api/v1/config/sections/{section}`: validates the whole candidate document and saves it
/// atomically; a stale `If-Match` is a conflict.
pub(crate) async fn put_section(
    State(context): State<ApiContext>,
    Path(section): Path<String>,
    headers: HeaderMap,
    JsonBody(values): JsonBody<Value>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let expected = if_match(&headers)?;
    // A retention policy is created disabled and enabled only by its command (task 171).
    crate::retention::check_section_save(manager, &section, &values)?;
    let document = candidate(manager, &section, values)?;
    let check = context.config().save_check.clone();
    if let Some(check) = &check
        && let Some(settings) = manager.candidate_settings(&document)
    {
        check
            .check(manager.snapshot().settings(), &settings)
            .map_err(ApiFailure::from)?;
    }
    let applied = manager
        .apply_document(expected, &document)
        .map_err(|error: ConfigError| ApiFailure::from(swr_core::Error::from(error)))?;
    if let (Some(check), Applied::Changed { .. }) = (&check, &applied) {
        check.saved();
    }
    let (revision, changed, warnings) = match applied {
        Applied::Unchanged(revision) => (revision, Vec::new(), Vec::new()),
        Applied::Changed {
            revision,
            sections,
            warnings,
        } => (
            revision,
            sections.into_iter().map(Section::key).collect(),
            warnings,
        ),
    };
    let body = SavedBody {
        revision: revision.to_string(),
        changed_sections: changed,
        restart_pending: manager.restart_pending(),
        warnings,
    };
    Ok(with_etag(json_response(StatusCode::OK, &body), revision))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RestartBody {
    available: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RestartRequest {
    confirm: bool,
}

/// `GET /api/v1/system/restart`: whether the platform can restart the application.
pub(crate) async fn restart_capability(State(context): State<ApiContext>) -> Response {
    json_response(
        StatusCode::OK,
        &RestartBody {
            available: context.config().restart.is_some(),
        },
    )
}

/// `POST /api/v1/system/restart` with `{"confirm": true}`. Without a restart control the answer
/// is `unsupported`; without the confirmation it is `invalid_input`.
pub(crate) async fn restart(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<RestartRequest>,
) -> Result<Response, ApiFailure> {
    let Some(control) = context.config().restart.as_ref() else {
        return Err(ApiFailure::api(ApiError::RestartUnsupported));
    };
    if !request.confirm {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    control.request();
    let mut body = Map::new();
    body.insert("restarting".to_owned(), Value::Bool(true));
    Ok(json_response(StatusCode::ACCEPTED, &Value::Object(body)))
}
