// SPDX-License-Identifier: GPL-3.0-or-later

//! The alert resources (task 315, ADR-039): the rules as configured, the history with filters and
//! paging, one alert, its acknowledgment and the count of the active ones; and the `alerts.events`
//! channel, which carries each record of the evaluation as it is made.
//!
//! Alerts only inform: nothing here acts on the station. The rules change through the
//! configuration (`PUT /api/v1/config/alerts`, with its version check), so there is no write
//! endpoint for them. Times are UTC with an explicit zone (`Z`). A value the alert does not have is
//! `null`. Every query parameter has an explicit type and limit; an unknown or malformed one is
//! refused. Nothing in an answer or a notice is a secret: the subjects are device, pipeline,
//! volume and section names and client addresses, the same as in the logs.

use std::time::SystemTime;

use axum::Extension;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_alert::{AlertEvent, AlertRecord, AlertSeverity, AlertSource, RecordKind};
use swr_auth::Principal;
use swr_config::AlertRule;
use swr_core::{ChannelEvent, ErrorClass, EventBus, ShutdownSignal};
use swr_storage::alerts::{self, Acknowledgment, Alert, AlertQuery, AlertState, MAX_PAGE};
use swr_storage::db::Database;
use swr_storage::layout::parse_utc_timestamp;

use crate::error::ApiError;
use crate::products::{database_failure, parameters as raw_parameters};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use crate::ws::ALERTS_CHANNEL;

/// Path of the history of the alerts.
pub const ALERTS_PATH: &str = "/api/v1/alerts";
/// Path of the rules as configured.
pub const ALERT_RULES_PATH: &str = "/api/v1/alerts/rules";
/// Path of the count of the active alerts.
pub const ALERT_COUNT_PATH: &str = "/api/v1/alerts/count";
/// Path of one alert.
pub const ALERT_PATH: &str = "/api/v1/alerts/{id}";
/// Path of the acknowledgment of one alert.
pub const ALERT_ACKNOWLEDGE_PATH: &str = "/api/v1/alerts/{id}/acknowledge";

/// Page size when the request names none.
const DEFAULT_LIMIT: u32 = 50;
/// Largest offset a request can ask for.
const MAX_OFFSET: u64 = 10_000_000;
/// Longest identifier of an alert, in bytes.
const MAX_ID_BYTES: usize = 64;
/// Longest text filter, in bytes.
const MAX_TEXT_BYTES: usize = 256;
/// The name recorded for an acknowledgment while the station has no sign-in (local use).
const LOCAL_USER: &str = "local";
/// Notices waiting for the publisher of the channel; an overflow drops the oldest, counted.
const NOTICE_QUEUE: usize = 256;

/// The history and the records of the evaluation, for the resources.
#[derive(Clone)]
pub(crate) struct AlertServices {
    pub(crate) database: Database,
    pub(crate) events: EventBus<AlertEvent>,
}

fn services(context: &ApiContext) -> Result<&AlertServices, ApiFailure> {
    context
        .alerts()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn invalid(problems: Vec<(&str, &'static str, &str)>) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "alert",
        "alert.invalid_query",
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

fn parameters(raw: Option<&str>) -> Result<Vec<(String, String)>, ApiFailure> {
    raw_parameters(raw).map_err(|_| {
        invalid(vec![(
            "query",
            "alert.malformed_query",
            "The query string is not valid, or a parameter is repeated.",
        )])
    })
}

fn no_parameters(raw: Option<&str>) -> Result<(), ApiFailure> {
    if parameters(raw)?.is_empty() {
        Ok(())
    } else {
        Err(invalid(vec![(
            "query",
            "alert.unknown_parameter",
            "A parameter of the query is not known.",
        )]))
    }
}

fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ID_BYTES
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The query a request describes: `from`, `to` (RFC 3339 in UTC, on the time raised), `state`,
/// `severity`, `source`, `rule`, `acknowledged` (`true` or `false`), `limit` (1 to 500, default 50)
/// and `offset`.
fn parse_query(raw: Option<&str>) -> Result<AlertQuery, ApiFailure> {
    let mut query = AlertQuery {
        limit: DEFAULT_LIMIT,
        ..AlertQuery::default()
    };
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters(raw)? {
        let value = value.as_str();
        match name.as_str() {
            "from" | "to" => match parse_utc_timestamp(value) {
                Some(time) if name == "from" => query.from = Some(time),
                Some(time) => query.to = Some(time),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "alert.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "state" => match AlertState::from_name(value) {
                Some(state) => query.state = Some(state),
                None => problems.push(("state", "alert.invalid_filter", "Use active, resolved or withdrawn.")),
            },
            "severity" => match AlertSeverity::from_name(value) {
                Some(severity) => query.severity = Some(severity.name().to_owned()),
                None => problems.push((
                    "severity",
                    "alert.invalid_filter",
                    "Use information, warning or critical.",
                )),
            },
            "source" => match AlertSource::from_name(value) {
                Some(source) => query.source = Some(source.name().to_owned()),
                None => problems.push(("source", "alert.invalid_filter", "The source is not known.")),
            },
            "rule" => {
                if value.is_empty() || value.len() > MAX_TEXT_BYTES || value.chars().any(char::is_control) {
                    problems.push(("rule", "alert.invalid_filter", "A rule is plain text of 1 to 256 bytes."));
                } else {
                    query.rule = Some(value.to_owned());
                }
            }
            "acknowledged" => match value {
                "true" => query.acknowledged = Some(true),
                "false" => query.acknowledged = Some(false),
                _ => problems.push(("acknowledged", "alert.invalid_filter", "Use true or false.")),
            },
            "limit" => match value.parse::<u32>() {
                Ok(limit) if (1..=MAX_PAGE).contains(&limit) => query.limit = limit,
                _ => problems.push(("limit", "alert.invalid_page", "Use a number from 1 to 500.")),
            },
            "offset" => match value.parse::<u64>() {
                Ok(n) if n <= MAX_OFFSET => query.offset = n,
                _ => problems.push(("offset", "alert.invalid_page", "Use a whole number.")),
            },
            _ => problems.push((
                "query",
                "alert.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if let (Some(from), Some(to)) = (query.from, query.to)
        && from >= to
    {
        problems.push(("to", "alert.invalid_time", "to must be after from."));
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    Ok(query)
}

// ---- the bodies --------------------------------------------------------------------------------

/// Who acknowledged an alert, and when.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AcknowledgmentBody {
    at: String,
    by: String,
}

/// One alert of the history. `state` is `active`, `resolved` or `withdrawn` (no longer followed
/// without knowing whether it cleared).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AlertBody {
    id: String,
    rule: String,
    source: String,
    condition: String,
    threshold: Option<f64>,
    severity: String,
    subjects: Vec<String>,
    subject_count: u32,
    value: Option<f64>,
    occurrences: u32,
    state: &'static str,
    since: String,
    raised: String,
    repeated: Option<String>,
    repeats: u32,
    ended: Option<String>,
    acknowledged: Option<AcknowledgmentBody>,
}

impl From<&Alert> for AlertBody {
    fn from(a: &Alert) -> Self {
        Self {
            id: a.id.clone(),
            rule: a.rule.clone(),
            source: a.source.clone(),
            condition: a.condition.clone(),
            threshold: a.threshold,
            severity: a.severity.clone(),
            subjects: a.subjects.clone(),
            subject_count: a.subject_count,
            value: a.value,
            occurrences: a.occurrences,
            state: a.state.name(),
            since: format_time(a.since),
            raised: format_time(a.raised),
            repeated: a.repeated.map(format_time),
            repeats: a.repeats,
            ended: a.ended.map(format_time),
            acknowledged: a.acknowledged.map(|at| AcknowledgmentBody {
                at: format_time(at),
                by: a.acknowledged_by.clone().unwrap_or_default(),
            }),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    items: Vec<AlertBody>,
    total: u64,
    offset: u64,
    limit: u32,
    now: String,
}

/// `GET /api/v1/alerts`: one page of the history, last raised first.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let query = parse_query(raw.as_deref())?;
    let page = alerts::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            items: page.items.iter().map(AlertBody::from).collect(),
            total: page.total,
            offset: query.offset,
            limit: query.limit,
            now: format_time(SystemTime::now()),
        },
    ))
}

#[derive(Debug, Serialize)]
struct CountBody {
    active: u64,
}

/// `GET /api/v1/alerts/count`: how many alerts are active. No parameter.
pub(crate) async fn count(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    no_parameters(raw.as_deref())?;
    let active = alerts::active_count(&services.database)
        .await
        .map_err(database_failure)?;
    Ok(json_response(StatusCode::OK, &CountBody { active }))
}

fn not_found() -> ApiFailure {
    ApiFailure::from(swr_core::Error::new(
        "alert",
        "alert.not_found",
        ErrorClass::NotFound,
        "There is no alert with this identifier.",
    ))
}

fn checked_id(id: &str) -> Result<(), ApiFailure> {
    if is_valid_id(id) {
        Ok(())
    } else {
        Err(ApiFailure::from(swr_core::Error::new(
            "alert",
            "alert.invalid_identifier",
            ErrorClass::InvalidInput,
            "The alert identifier is not valid.",
        )))
    }
}

#[derive(Debug, Serialize)]
struct DetailBody {
    alert: AlertBody,
}

/// `GET /api/v1/alerts/{id}`. No parameter.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    no_parameters(raw.as_deref())?;
    checked_id(&id)?;
    let alert = alerts::get(&services.database, &id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)?;
    Ok(json_response(
        StatusCode::OK,
        &DetailBody {
            alert: AlertBody::from(&alert),
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AcknowledgeBody {
    alert: AlertBody,
    /// `false` when the alert had been acknowledged before: the first acknowledgment stays.
    changed: bool,
}

/// `POST /api/v1/alerts/{id}/acknowledge`: records who acknowledged the alert and when. Idempotent:
/// a second call answers the same alert with `changed` `false`. The alert may be active or ended.
pub(crate) async fn acknowledge(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    checked_id(&id)?;
    let user = principal.map_or_else(|| LOCAL_USER.to_owned(), |Extension(p)| p.name);
    let outcome = alerts::acknowledge(&services.database, &id, &user, SystemTime::now())
        .await
        .map_err(database_failure)?;
    let (alert, changed) = match outcome {
        Acknowledgment::Done(alert) => (alert, true),
        Acknowledgment::Already(alert) => (alert, false),
        Acknowledgment::NotFound => return Err(not_found()),
    };
    if changed {
        swr_logging::system!(info, alert = id.as_str(), "alert acknowledged");
    }
    Ok(json_response(
        StatusCode::OK,
        &AcknowledgeBody {
            alert: AlertBody::from(&alert),
            changed,
        },
    ))
}

// ---- the rules ---------------------------------------------------------------------------------

/// One rule as configured, with whether this version reads its source.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleBody<'a> {
    id: &'a str,
    #[serde(flatten)]
    rule: &'a AlertRule,
    /// `available`, or `notImplemented` for a source this version does not read yet: the rule is
    /// kept and never fires.
    status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RulesBody<'a> {
    items: Vec<RuleBody<'a>>,
    noise: &'a swr_config::AlertNoise,
    /// Sequence of the configuration the rules were read from.
    revision: u64,
}

/// `GET /api/v1/alerts/rules`: the rules and the noise settings in effect, read from the
/// configuration. They change with `PUT /api/v1/config/alerts`. No parameter.
pub(crate) async fn rules(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let manager = crate::config::manager(&context)?;
    let snapshot = manager.snapshot();
    let settings = &snapshot.settings().alerts;
    Ok(json_response(
        StatusCode::OK,
        &RulesBody {
            items: settings
                .rules
                .iter()
                .map(|(id, rule)| RuleBody {
                    id,
                    rule,
                    status: if rule.source.is_connected() {
                        "available"
                    } else {
                        "notImplemented"
                    },
                })
                .collect(),
            noise: &settings.noise,
            revision: snapshot.revision().sequence(),
        },
    ))
}

// ---- the channel -------------------------------------------------------------------------------

/// The alert of a notice: what the record knows, without the history-only fields.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NoticeAlert<'a> {
    id: &'a str,
    rule: &'a str,
    source: &'static str,
    severity: &'static str,
    subjects: Vec<&'a str>,
    subject_count: usize,
    value: Option<f64>,
    occurrences: u32,
    raised: String,
    ended: Option<String>,
}

#[derive(Debug, Serialize)]
struct NoticeBody<'a> {
    event: &'static str,
    alert: NoticeAlert<'a>,
}

fn event_name(kind: RecordKind) -> &'static str {
    match kind {
        RecordKind::Raised => "raised",
        RecordKind::Repeated => "repeated",
        RecordKind::Resolved => "resolved",
        RecordKind::Withdrawn => "withdrawn",
    }
}

fn notice_of(event: &AlertEvent) -> Option<String> {
    let AlertEvent { id, record } = event;
    let AlertRecord { kind, .. } = record;
    let ended = match kind {
        RecordKind::Resolved => Some(record.resolved.unwrap_or(record.at)),
        RecordKind::Withdrawn => Some(record.at),
        RecordKind::Raised | RecordKind::Repeated => None,
    };
    serde_json::to_string(&NoticeBody {
        event: event_name(*kind),
        alert: NoticeAlert {
            id,
            rule: &record.rule,
            source: record.source.name(),
            severity: record.severity.name(),
            subjects: record.subjects.iter().map(|s| &**s).collect(),
            subject_count: record.subject_count,
            value: record.value,
            occurrences: record.occurrences,
            raised: format_time(record.raised),
            ended: ended.map(format_time),
        },
    })
    .ok()
}

/// Publishes `alerts.events` until `shutdown` triggers: one notice for each record of the
/// evaluation. The channel is lossy and bounded per client (`DropOldest`); a client that missed
/// notices reads the history, which is the record of truth.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.alerts().cloned() else {
        return;
    };
    let events = services.events.subscribe(NOTICE_QUEUE);
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = events.recv() => {
                let Some(delivery) = delivery else { return };
                if let Some(data) = notice_of(&delivery.event) {
                    context.event_bus().publish(ChannelEvent::new(
                        ALERTS_CHANNEL,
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
            "from=2026-11-01T00:00:00Z&to=2026-11-02T00:00:00Z&state=active&severity=critical\
             &source=device.disconnected&rule=lost&acknowledged=false&limit=10&offset=20",
        ))
        .unwrap();
        assert_eq!(query.state, Some(AlertState::Active));
        assert_eq!(query.severity.as_deref(), Some("critical"));
        assert_eq!(query.source.as_deref(), Some("device.disconnected"));
        assert_eq!(query.rule.as_deref(), Some("lost"));
        assert_eq!(query.acknowledged, Some(false));
        assert_eq!((query.limit, query.offset), (10, 20));
        assert!(query.from.is_some() && query.to.is_some());
        let none = parse_query(None).unwrap();
        assert_eq!((none.limit, none.offset), (DEFAULT_LIMIT, 0));
    }

    #[test]
    fn a_bad_query_is_refused() {
        for bad in [
            "state=gone",
            "severity=loud",
            "source=nothing",
            "acknowledged=maybe",
            "limit=0",
            "limit=501",
            "offset=x",
            "rule=",
            "from=yesterday",
            "from=2026-11-02T00:00:00Z&to=2026-11-01T00:00:00Z",
            "unknown=1",
            "limit=1&limit=2",
        ] {
            assert!(parse_query(Some(bad)).is_err(), "{bad}");
        }
    }

    #[test]
    fn identifiers_are_plain() {
        assert!(is_valid_id("18f3a-7"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("a/b"));
        assert!(!is_valid_id(&"a".repeat(MAX_ID_BYTES + 1)));
    }
}
