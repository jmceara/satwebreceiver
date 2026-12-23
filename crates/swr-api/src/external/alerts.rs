// SPDX-License-Identifier: GPL-3.0-or-later

//! The alerts of the external API: the active ones, and any one by identifier.
//!
//! Left out on purpose (ADR-041 decision 2): the subjects, which can be a device identifier with
//! its serial number or a client address; who acknowledged an alert; and every alert of a
//! `security.*` source, which neither list nor identifier gives (`404`).

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_storage::alerts::{self, Alert, AlertQuery, AlertState};

use super::common::{Collection, Paging, UNKNOWN, invalid, no_parameters, not_found, pairs};
use crate::alerts::{is_valid_id, services};
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// The prefix of the sources the external API never serves.
const SECURITY_SOURCE: &str = "security.";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AlertBody {
    id: String,
    rule: String,
    source: String,
    condition: String,
    threshold: Option<f64>,
    severity: String,
    value: Option<f64>,
    subject_count: u32,
    /// `active`, `resolved` or `withdrawn` (no longer followed, without knowing that it cleared).
    state: &'static str,
    /// UTC; when the condition began.
    since: String,
    raised_at: String,
    ended_at: Option<String>,
    acknowledged: bool,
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
            value: a.value,
            subject_count: a.subject_count,
            state: a.state.name(),
            since: format_time(a.since),
            raised_at: format_time(a.raised),
            ended_at: a.ended.map(format_time),
            acknowledged: a.acknowledged.is_some(),
        }
    }
}

/// `GET /alerts`: the active alerts, last raised first.
pub(super) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let mut paging = Paging::default();
    let mut problems = Vec::new();
    for (name, value) in pairs(raw.as_deref(), &[])? {
        if !paging.read(&name, &value, &mut problems) {
            problems.push(UNKNOWN);
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let query = AlertQuery {
        state: Some(AlertState::Active),
        hide_security: true,
        limit: paging.limit,
        offset: paging.offset,
        ..AlertQuery::default()
    };
    let page = alerts::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    let next_cursor = paging.next(page.items.len(), page.total);
    Ok(json_response(
        StatusCode::OK,
        &Collection {
            items: page.items.iter().map(AlertBody::from).collect(),
            next_cursor,
        },
    ))
}

/// `GET /alerts/{id}`: one alert, an ended one included (an event names it).
pub(super) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let services = services(&context)?;
    if !is_valid_id(&id) {
        return Err(not_found());
    }
    let alert = alerts::get(&services.database, &id)
        .await
        .map_err(database_failure)?
        .filter(|alert| !alert.source.starts_with(SECURITY_SOURCE))
        .ok_or_else(not_found)?;
    Ok(json_response(StatusCode::OK, &AlertBody::from(&alert)))
}
