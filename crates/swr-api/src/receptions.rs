// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history resources (task 170): the paged list of the receptions with filters and
//! sort, the values the filters offer, one reception with its statistics, and its products; and
//! the `receptions.history` channel, which says that a reception opened, was checkpointed or
//! closed. Since task 262 (ADR-029), the receiver setting changes of the receptions: the gain, the
//! AGC and the Bias-T at the start of each reception and each change during it.
//!
//! Times are UTC with an explicit zone (`Z`). A statistic the pipeline did not provide is `null`,
//! never `0`. A reception left open by a crash is `interrupted`, its end is the last checkpoint
//! (`endedAtIsCheckpoint`) and `null` when there was none. Every query parameter has an explicit
//! type and limit; an unknown or malformed one is refused.

use std::time::{Duration, SystemTime};

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::{ChannelEvent, ErrorClass, EventBus, ShutdownSignal};
use swr_storage::db::Database;
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::receptions::{
    self, EndFilter, MAX_FILTER_VALUES, MAX_PAGE, MAX_TEXT_BYTES, Quality, Reception,
    ReceptionEvent, ReceptionQuery, SourceKind, Statistics,
};
use swr_storage::setting_changes::{self, Change, ChangeQuery};

use crate::error::ApiError;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use crate::ws::RECEPTIONS_CHANNEL;

/// Path of the reception list.
pub const RECEPTIONS_PATH: &str = "/api/v1/receptions";
/// Path of the values the filters of the list offer.
pub const RECEPTIONS_FACETS_PATH: &str = "/api/v1/receptions/facets";
/// Path of the download of the history as CSV or JSON (task 351).
pub const RECEPTIONS_EXPORT_PATH: &str = "/api/v1/receptions/export";
/// Path of one reception.
pub const RECEPTION_PATH: &str = "/api/v1/receptions/{id}";
/// Path of the products of one reception.
pub const RECEPTION_PRODUCTS_PATH: &str = "/api/v1/receptions/{id}/products";
/// Path of the receiver setting changes of the receptions (task 262).
pub const RECEPTION_SETTING_CHANGES_PATH: &str = "/api/v1/receptions/setting-changes";

/// Rows of a page of setting changes when the request names none, and the most it may ask for.
const DEFAULT_CHANGES_LIMIT: u32 = 500;
/// The default range of the setting changes, ending at `to`.
const DEFAULT_CHANGES_RANGE: Duration = Duration::from_secs(3_600);
/// The longest range of the setting changes (the longest range of the Reception Quality charts).
const MAX_CHANGES_RANGE: Duration = Duration::from_hours(744);

/// Page size when the request names none.
const DEFAULT_LIMIT: u32 = 50;
/// Largest offset a request can ask for.
const MAX_OFFSET: u64 = 10_000_000;
/// Longest identifier of a reception, in bytes.
const MAX_ID_BYTES: usize = 64;

/// The history and the notices of its recorder, for the resources.
#[derive(Clone)]
pub(crate) struct ReceptionServices {
    pub(crate) database: Database,
    pub(crate) events: EventBus<ReceptionEvent>,
    /// The exports that may run at once (task 351).
    pub(crate) exports: std::sync::Arc<tokio::sync::Semaphore>,
}

impl ReceptionServices {
    pub(crate) fn new(database: Database, events: EventBus<ReceptionEvent>) -> Self {
        Self {
            database,
            events,
            exports: std::sync::Arc::new(tokio::sync::Semaphore::new(
                crate::reception_export::MAX_EXPORTS,
            )),
        }
    }
}

pub(crate) fn services(context: &ApiContext) -> Result<&ReceptionServices, ApiFailure> {
    context
        .receptions()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

pub(crate) fn invalid(problems: Vec<(&str, &'static str, &str)>) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "reception",
        "reception.invalid_query",
        ErrorClass::InvalidInput,
        "The query is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(swr_core::FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        });
    }
    ApiFailure::from(error)
}

/// The parameters of a query string, each name once (a name that takes several values may repeat).
pub(crate) fn parameters(raw: Option<&str>) -> Result<Vec<(String, String)>, ApiFailure> {
    crate::products::parameters(raw).map_err(|_| {
        invalid(vec![(
            "query",
            "reception.malformed_query",
            "The query string is not valid, or a parameter is repeated.",
        )])
    })
}

fn text(value: &str) -> Option<String> {
    (!value.is_empty() && value.len() <= MAX_TEXT_BYTES && !value.chars().any(char::is_control))
        .then(|| value.to_owned())
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The query a request describes.
fn parse_query(raw: Option<&str>) -> Result<ReceptionQuery, ApiFailure> {
    parse_filters(parameters(raw)?, true)
}

/// The query of the parameters: the filters and the sort, and, when `paged`, `limit` and `offset`
/// (the export takes every matching row, so for it they are unknown parameters).
#[allow(clippy::too_many_lines)] // One linear sequence; splitting it would scatter the steps.
pub(crate) fn parse_filters(
    parameters: Vec<(String, String)>,
    paged: bool,
) -> Result<ReceptionQuery, ApiFailure> {
    let mut query = ReceptionQuery {
        limit: DEFAULT_LIMIT,
        ..ReceptionQuery::default()
    };
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters {
        let value = value.as_str();
        match name.as_str() {
            "satellite" | "pipeline" => {
                let Some(filter) = text(value) else {
                    problems.push((
                        if name == "satellite" {
                            "satellite"
                        } else {
                            "pipeline"
                        },
                        "reception.invalid_filter",
                        "A filter is plain text of 1 to 256 bytes.",
                    ));
                    continue;
                };
                let values = if name == "satellite" {
                    &mut query.satellite
                } else {
                    &mut query.pipeline
                };
                if !values.contains(&filter) {
                    values.push(filter);
                }
            }
            "end" => match EndFilter::from_name(value) {
                Some(end) => {
                    if !query.end.contains(&end) {
                        query.end.push(end);
                    }
                }
                None => problems.push((
                    "end",
                    "reception.invalid_filter",
                    "Use in_progress, stopped, error or interrupted.",
                )),
            },
            "from" | "to" => match parse_utc_timestamp(value) {
                Some(time) if name == "from" => query.from = Some(time),
                Some(time) => query.to = Some(time),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "reception.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "sort" => {
                if value != "start" {
                    problems.push(("sort", "reception.invalid_sort", "Use start."));
                }
            }
            "order" => match value {
                "asc" => query.descending = false,
                "desc" => query.descending = true,
                _ => problems.push(("order", "reception.invalid_sort", "Use asc or desc.")),
            },
            "limit" if paged => match value.parse::<u32>() {
                Ok(limit) if (1..=MAX_PAGE).contains(&limit) => query.limit = limit,
                _ => problems.push((
                    "limit",
                    "reception.invalid_page",
                    "Use a number from 1 to 200.",
                )),
            },
            "offset" if paged => match value.parse::<u64>() {
                Ok(n) if n <= MAX_OFFSET => query.offset = n,
                _ => problems.push(("offset", "reception.invalid_page", "Use a whole number.")),
            },
            _ => problems.push((
                "query",
                "reception.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if let (Some(from), Some(to)) = (query.from, query.to)
        && from >= to
    {
        problems.push(("to", "reception.invalid_time", "to must be after from."));
    }
    for (field, count) in [
        ("satellite", query.satellite.len()),
        ("pipeline", query.pipeline.len()),
        ("end", query.end.len()),
    ] {
        if count > MAX_FILTER_VALUES {
            problems.push((
                field,
                "reception.invalid_filter",
                "A filter takes at most 20 values.",
            ));
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    Ok(query)
}

/// The query of the setting changes: `from` and `to` (RFC 3339 in UTC; `to` defaults to now and
/// `from` to one hour before it, at most 31 days apart), `reception`, `limit` (1 to 1 000, default
/// 500) and `offset`.
fn parse_changes_query(raw: Option<&str>, now: SystemTime) -> Result<ChangeQuery, ApiFailure> {
    let mut from = None;
    let mut to = None;
    let mut query = ChangeQuery {
        from: now,
        to: now,
        reception: None,
        limit: DEFAULT_CHANGES_LIMIT,
        offset: 0,
    };
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters(raw)? {
        let value = value.as_str();
        match name.as_str() {
            "from" | "to" => match parse_utc_timestamp(value) {
                Some(time) if name == "from" => from = Some(time),
                Some(time) => to = Some(time),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "reception.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "reception" => {
                if is_valid_id(value) {
                    query.reception = Some(value.to_owned());
                } else {
                    problems.push((
                        "reception",
                        "reception.invalid_identifier",
                        "A reception identifier is plain text of at most 64 characters.",
                    ));
                }
            }
            "limit" => match value.parse::<u32>() {
                Ok(limit) if (1..=setting_changes::MAX_PAGE).contains(&limit) => {
                    query.limit = limit;
                }
                _ => problems.push((
                    "limit",
                    "reception.invalid_page",
                    "Use a number from 1 to 1000.",
                )),
            },
            "offset" => match value.parse::<u64>() {
                Ok(n) if n <= MAX_OFFSET => query.offset = n,
                _ => problems.push(("offset", "reception.invalid_page", "Use a whole number.")),
            },
            _ => problems.push((
                "query",
                "reception.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    query.to = to.unwrap_or(now);
    query.from = from.unwrap_or_else(|| {
        query
            .to
            .checked_sub(DEFAULT_CHANGES_RANGE)
            .unwrap_or(SystemTime::UNIX_EPOCH)
    });
    match query.to.duration_since(query.from) {
        Ok(range) if range > MAX_CHANGES_RANGE => problems.push((
            "from",
            "reception.range_too_long",
            "The range is at most 31 days.",
        )),
        Ok(range) if range.is_zero() => {
            problems.push(("to", "reception.invalid_time", "to must be after from."));
        }
        Err(_) => problems.push(("to", "reception.invalid_time", "to must be after from.")),
        Ok(_) => {}
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    Ok(query)
}

// ---- the bodies --------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct QualityBody {
    indicator: String,
    samples: u64,
    min: f64,
    avg: f64,
    max: f64,
}

impl From<&Quality> for QualityBody {
    fn from(quality: &Quality) -> Self {
        Self {
            indicator: quality.indicator.clone(),
            samples: quality.samples,
            min: quality.min,
            avg: quality.avg,
            max: quality.max,
        }
    }
}

/// The statistics of a reception: `null` is unavailable, never zero.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatisticsBody {
    packets_received: Option<u64>,
    packets_lost: Option<u64>,
    decoding_errors: Option<u64>,
    files_reconstructed: Option<u64>,
    images_received: Option<u64>,
    sample_loss: Option<u64>,
    buffer_overruns: Option<u64>,
    quality: Option<QualityBody>,
    /// The link quality summary the plugin kept (task 310): its own versioned shape; `null` when the
    /// pipeline measures no link and for a record that predates it.
    link_summary: Option<serde_json::Value>,
}

impl From<&Statistics> for StatisticsBody {
    fn from(stats: &Statistics) -> Self {
        Self {
            packets_received: stats.packets_received,
            packets_lost: stats.packets_lost,
            decoding_errors: stats.decoding_errors,
            files_reconstructed: stats.files_reconstructed,
            images_received: stats.images_received,
            sample_loss: stats.sample_loss,
            buffer_overruns: stats.buffer_overruns,
            quality: stats.quality.as_ref().map(QualityBody::from),
            link_summary: stats
                .link_summary
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceBody {
    /// `device` or `playback` (an IQ file, not a live reception).
    kind: &'static str,
    playback: bool,
    id: String,
    model: Option<String>,
    serial: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceptionBody {
    id: String,
    instance: String,
    /// UTC.
    started_at: String,
    /// UTC; `null` while it runs, and for an interrupted reception that never wrote a checkpoint.
    ended_at: Option<String>,
    /// `ended_at` is the last checkpoint of an interrupted reception, not a measured end.
    ended_at_is_checkpoint: bool,
    in_progress: bool,
    /// `stopped`, `error` or `interrupted`; `null` while it runs.
    end_reason: Option<&'static str>,
    /// The code of the failure of an `error` end.
    end_detail: Option<String>,
    /// UTC; when the statistics were last written.
    last_checkpoint_at: Option<String>,
    satellite: Option<String>,
    satellite_version: Option<u32>,
    plugin: String,
    plugin_version: Option<String>,
    pipeline: String,
    pipeline_version: Option<String>,
    source: SourceBody,
    frequency_hz: Option<u64>,
    sample_rate_hz: Option<u64>,
    /// The predicted pass the pass gate started it for (task 303); `null` otherwise.
    pass: Option<PassBody>,
    statistics: StatisticsBody,
    /// How many products it produced.
    product_count: u64,
}

/// The predicted pass of a gated reception: estimates from the orbital elements.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PassBody {
    /// Always `true`: predicted, not measured.
    estimate: bool,
    /// UTC; the predicted rise (acquisition of signal).
    aos: String,
    /// UTC; the predicted set (loss of signal).
    los: String,
    max_elevation_deg: f64,
}

impl From<&Reception> for ReceptionBody {
    fn from(r: &Reception) -> Self {
        Self {
            id: r.open.id.clone(),
            instance: r.open.instance.clone(),
            started_at: format_time(r.open.started),
            ended_at: r.ended.map(format_time),
            ended_at_is_checkpoint: r.end_is_checkpoint,
            in_progress: r.in_progress(),
            end_reason: r.end_reason.map(receptions::EndReason::name),
            end_detail: r.end_detail.clone(),
            last_checkpoint_at: r.last_checkpoint.map(format_time),
            satellite: r.open.satellite.clone(),
            satellite_version: r.open.satellite_version,
            plugin: r.open.plugin.clone(),
            plugin_version: r.open.plugin_version.clone(),
            pipeline: r.open.pipeline.clone(),
            pipeline_version: r.open.pipeline_version.clone(),
            source: SourceBody {
                kind: r.open.source_kind.name(),
                playback: r.open.source_kind == SourceKind::Playback,
                id: r.open.source_id.clone(),
                model: r.open.source_model.clone(),
                serial: r.open.source_serial.clone(),
            },
            frequency_hz: r.open.frequency_hz,
            sample_rate_hz: r.open.sample_rate_hz,
            pass: r.open.pass.map(|p| PassBody {
                estimate: true,
                aos: format_time(p.aos),
                los: format_time(p.los),
                max_elevation_deg: p.max_elevation_deg,
            }),
            statistics: StatisticsBody::from(&r.statistics),
            product_count: r.products,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    items: Vec<ReceptionBody>,
    total: u64,
    offset: u64,
    limit: u32,
    /// The time the answer was made, UTC: the reference of the duration of a reception in progress.
    now: String,
}

/// `GET /api/v1/receptions`: one page of the history, newest first unless `order=asc`.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let query = parse_query(raw.as_deref())?;
    let page = receptions::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            items: page.items.iter().map(ReceptionBody::from).collect(),
            total: page.total,
            offset: query.offset,
            limit: query.limit,
            now: format_time(SystemTime::now()),
        },
    ))
}

/// One setting change. `previous` and `value` are in the form of the SDR status (`gain` as
/// `settings.gain`, `agc` as `{"mode"}`, `biasTee` as a boolean); `previous` is `null` for the value
/// in effect when the reception opened. `actor` is `null` while the station has no sign-in.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingChangeBody {
    reception: String,
    seq: i64,
    changed_at: String,
    setting: &'static str,
    previous: Option<serde_json::Value>,
    value: serde_json::Value,
    actor: Option<String>,
}

impl From<&Change> for SettingChangeBody {
    fn from(row: &Change) -> Self {
        // The values were written as JSON by the recorder; text that is not is served as text.
        let json = |text: &str| {
            serde_json::from_str(text)
                .unwrap_or_else(|_| serde_json::Value::String(text.to_owned()))
        };
        let c = &row.change;
        Self {
            reception: c.reception.clone(),
            seq: row.seq,
            changed_at: format_time(c.at),
            setting: c.setting.name(),
            previous: c.previous.as_deref().map(json),
            value: json(&c.value),
            actor: c.actor.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingChangesBody {
    items: Vec<SettingChangeBody>,
    total: u64,
    offset: u64,
    limit: u32,
    from: String,
    to: String,
}

/// `GET /api/v1/receptions/setting-changes`: the gain, AGC and Bias-T recorded with the receptions
/// in `[from, to)`, oldest first, optionally of one reception; one page.
pub(crate) async fn setting_changes(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let query = parse_changes_query(raw.as_deref(), SystemTime::now())?;
    let page = setting_changes::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &SettingChangesBody {
            items: page.items.iter().map(SettingChangeBody::from).collect(),
            total: page.total,
            offset: query.offset,
            limit: query.limit,
            from: format_time(query.from),
            to: format_time(query.to),
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FacetsBody {
    satellites: Vec<String>,
    pipelines: Vec<String>,
}

/// `GET /api/v1/receptions/facets`: the satellites and the pipelines of the history. No parameter.
pub(crate) async fn facets(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "reception.unknown_parameter",
            "A parameter of the query is not known.",
        )]));
    }
    let found = receptions::facets(&services.database)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &FacetsBody {
            satellites: found.satellites,
            pipelines: found.pipelines,
        },
    ))
}

pub(crate) async fn find(context: &ApiContext, id: &str) -> Result<Reception, ApiFailure> {
    let services = services(context)?;
    if !is_valid_id(id) {
        return Err(ApiFailure::from(swr_core::Error::new(
            "reception",
            "reception.invalid_identifier",
            ErrorClass::InvalidInput,
            "The reception identifier is not valid.",
        )));
    }
    receptions::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(|| {
            ApiFailure::from(swr_core::Error::new(
                "reception",
                "reception.not_found",
                ErrorClass::NotFound,
                "There is no reception with this identifier.",
            ))
        })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailBody {
    reception: ReceptionBody,
    now: String,
}

/// `GET /api/v1/receptions/{id}`. No parameter.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "reception.unknown_parameter",
            "A parameter of the query is not known.",
        )]));
    }
    let record = find(&context, &id).await?;
    Ok(json_response(
        StatusCode::OK,
        &DetailBody {
            reception: ReceptionBody::from(&record),
            now: format_time(SystemTime::now()),
        },
    ))
}

/// `GET /api/v1/receptions/{id}/products`: the products of a reception, in the shape and with the
/// filters, sort and paging of `GET /api/v1/products`.
pub(crate) async fn products(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let record = find(&context, &id).await?;
    let mut query = crate::products::parse_query(raw.as_deref())?;
    query.reception = Some(record.open.id);
    crate::products::list_response(&context, &query).await
}

// ---- the channel -------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct EventBody<'a> {
    event: &'static str,
    id: &'a str,
}

/// Publishes `receptions.history` until `shutdown` triggers: `opened`, `checkpointed` and `closed`
/// with the identifier of the reception. The channel is lossy and bounded per client
/// (`DropOldest`): a screen only needs to know that something changed, and asks for the data.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.receptions().cloned() else {
        return;
    };
    let events = services.events.subscribe(64);
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = events.recv() => {
                let Some(delivery) = delivery else { return };
                let body = match &delivery.event {
                    ReceptionEvent::Opened { id } => EventBody { event: "opened", id: id.as_str() },
                    ReceptionEvent::Checkpointed { id } => EventBody { event: "checkpointed", id: id.as_str() },
                    ReceptionEvent::Closed { id } => EventBody { event: "closed", id: id.as_str() },
                };
                if let Ok(data) = serde_json::to_string(&body) {
                    context.event_bus().publish(ChannelEvent::new(
                        RECEPTIONS_CHANNEL,
                        SystemTime::now(),
                        data,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_with_every_parameter_is_read() {
        let query = parse_query(Some(
            "satellite=goes-19&satellite=goes-18&pipeline=p&end=error&end=in_progress\
             &from=2026-11-01T00:00:00Z&to=2026-11-02T00:00:00Z&order=asc&sort=start&limit=10&offset=20",
        ))
        .unwrap();
        assert_eq!(query.satellite, ["goes-19", "goes-18"]);
        assert_eq!(query.pipeline, ["p"]);
        assert_eq!(query.end.len(), 2);
        assert!(!query.descending);
        assert_eq!((query.limit, query.offset), (10, 20));
        assert!(query.from.is_some() && query.to.is_some());
    }

    #[test]
    fn a_bad_query_is_refused_with_one_problem_per_field() {
        for raw in [
            "limit=0",
            "limit=201",
            "offset=x",
            "end=done",
            "from=yesterday",
            "from=2026-11-02T00:00:00Z&to=2026-11-01T00:00:00Z",
            "sort=end",
            "order=up",
            "other=1",
            "limit=1&limit=2",
        ] {
            assert!(parse_query(Some(raw)).is_err(), "{raw}");
        }
        assert!(parse_query(None).is_ok());
    }

    #[tokio::test]
    async fn the_channel_carries_what_the_recorder_publishes() {
        use std::sync::Arc;
        use std::time::Duration;
        use swr_core::{
            BuildInfo, BuildKind, OsFamily, Platform, PlatformDescription, PlatformInfo,
            ProfileOverrides, StandardState, ThreadManager,
        };
        use swr_storage::db::DatabaseOptions;

        use crate::access::AccessPolicy;
        use crate::assets::{Asset, AssetSource};
        use crate::system::SystemStatus;

        struct NoAssets;
        impl AssetSource for NoAssets {
            fn get(&self, _name: &str) -> Option<Asset> {
                None
            }
        }
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = swr_storage::db::Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let platform = Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        );
        let bus = EventBus::new();
        let events = EventBus::new();
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform,
            SystemStatus::new(StandardState::Running, std::time::UNIX_EPOCH),
            std::time::UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            bus.clone(),
        )
        .with_receptions(database, events.clone());
        let notices = bus.subscribe(16);
        let shutdown = ShutdownSignal::new();
        let task = tokio::spawn(publish(context, shutdown.clone()));
        // The task subscribes when it first runs.
        tokio::time::sleep(Duration::from_millis(50)).await;
        for event in [
            ReceptionEvent::Opened { id: "a".to_owned() },
            ReceptionEvent::Checkpointed { id: "a".to_owned() },
            ReceptionEvent::Closed { id: "a".to_owned() },
        ] {
            events.publish(event);
        }
        let mut seen = Vec::new();
        for _ in 0..3 {
            let delivery = tokio::time::timeout(Duration::from_secs(5), notices.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(delivery.event.channel(), RECEPTIONS_CHANNEL);
            seen.push(delivery.event.data().to_owned());
        }
        assert_eq!(
            seen,
            [
                r#"{"event":"opened","id":"a"}"#,
                r#"{"event":"checkpointed","id":"a"}"#,
                r#"{"event":"closed","id":"a"}"#,
            ]
        );
        shutdown.trigger();
        task.await.unwrap();
        drop(threads);
    }

    #[test]
    fn a_setting_changes_query_has_defaults_and_bounds() {
        let now = SystemTime::UNIX_EPOCH + Duration::from_hours(500_000);
        let q = parse_changes_query(None, now).unwrap();
        assert_eq!(q.to, now);
        assert_eq!(q.from, now - Duration::from_secs(3_600));
        assert_eq!(q.limit, 500);
        let q = parse_changes_query(
            Some(
                "from=2026-11-01T00:00:00Z&to=2026-11-02T00:00:00Z&reception=r-1&limit=10&offset=5",
            ),
            now,
        )
        .unwrap();
        assert_eq!(q.reception.as_deref(), Some("r-1"));
        assert_eq!((q.limit, q.offset), (10, 5));
        for bad in [
            "from=2026-10-01T00:00:00Z&to=2026-11-02T00:00:00Z",
            "from=2026-11-02T00:00:00Z&to=2026-11-01T00:00:00Z",
            "reception=a%20b",
            "limit=0",
            "limit=1001",
            "setting=gain",
            "from=yesterday",
        ] {
            let failure = parse_changes_query(Some(bad), now).unwrap_err();
            assert_eq!(failure.error().code(), "reception.invalid_query", "{bad}");
        }
    }

    #[test]
    fn identifiers_are_plain() {
        assert!(is_valid_id("r18e-1"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("../x"));
        assert!(!is_valid_id(&"a".repeat(65)));
    }
}
