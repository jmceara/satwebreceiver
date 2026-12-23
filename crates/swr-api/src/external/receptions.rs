// SPDX-License-Identifier: GPL-3.0-or-later

//! The receptions of the external API: the history of the station, newest first.
//!
//! What is left out on purpose (ADR-041 decision 2): the source device and its serial number, the
//! predicted pass, the instance, plugin and pipeline names, and the sample rate.

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_storage::receptions::{self, Quality, Reception, ReceptionQuery, SourceKind};

use super::common::{
    Collection, Paging, Problems, UNKNOWN, add_filter, check_filter_counts, check_range, invalid,
    no_parameters, not_found, pairs, time,
};
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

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

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReceptionBody {
    id: String,
    satellite: Option<String>,
    /// UTC.
    started_at: String,
    /// UTC; `null` while it runs, and for an interrupted one that never wrote a checkpoint.
    ended_at: Option<String>,
    /// `endedAt` is the last checkpoint of an interrupted reception, not a measured end.
    ended_at_is_checkpoint: bool,
    in_progress: bool,
    /// `stopped`, `error` or `interrupted`; `null` while it runs.
    end_reason: Option<&'static str>,
    /// The reception played a recorded file back; it did not listen to the sky.
    playback: bool,
    frequency_hz: Option<u64>,
    /// The counts are `null` when unavailable, never zero.
    packets_received: Option<u64>,
    packets_lost: Option<u64>,
    decoding_errors: Option<u64>,
    files_reconstructed: Option<u64>,
    images_received: Option<u64>,
    quality: Option<QualityBody>,
    product_count: u64,
}

impl From<&Reception> for ReceptionBody {
    fn from(r: &Reception) -> Self {
        let s = &r.statistics;
        Self {
            id: r.open.id.clone(),
            satellite: r.open.satellite.clone(),
            started_at: format_time(r.open.started),
            ended_at: r.ended.map(format_time),
            ended_at_is_checkpoint: r.end_is_checkpoint,
            in_progress: r.in_progress(),
            end_reason: r.end_reason.map(receptions::EndReason::name),
            playback: r.open.source_kind == SourceKind::Playback,
            frequency_hz: r.open.frequency_hz,
            packets_received: s.packets_received,
            packets_lost: s.packets_lost,
            decoding_errors: s.decoding_errors,
            files_reconstructed: s.files_reconstructed,
            images_received: s.images_received,
            quality: s.quality.as_ref().map(QualityBody::from),
            product_count: r.products,
        }
    }
}

/// The query a request describes: `satellite`, `from`, `to`, `limit`, `cursor`.
fn parse_query(raw: Option<&str>) -> Result<(ReceptionQuery, Paging), ApiFailure> {
    let mut query = ReceptionQuery::default();
    let mut paging = Paging::default();
    let mut problems: Problems = Vec::new();
    for (name, value) in pairs(raw, &["satellite"])? {
        match name.as_str() {
            "satellite" => add_filter(&mut query.satellite, "satellite", &value, &mut problems),
            "from" => query.from = time("from", &value, &mut problems),
            "to" => query.to = time("to", &value, &mut problems),
            _ if paging.read(&name, &value, &mut problems) => {}
            _ => problems.push(UNKNOWN),
        }
    }
    check_range(query.from, query.to, &mut problems);
    check_filter_counts(&[("satellite", query.satellite.len())], &mut problems);
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    query.limit = paging.limit;
    query.offset = paging.offset;
    Ok((query, paging))
}

/// `GET /receptions`.
pub(super) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = crate::receptions::services(&context)?;
    let (query, paging) = parse_query(raw.as_deref())?;
    let page = receptions::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    let next_cursor = paging.next(page.items.len(), page.total);
    Ok(json_response(
        StatusCode::OK,
        &Collection {
            items: page.items.iter().map(ReceptionBody::from).collect(),
            next_cursor,
        },
    ))
}

/// `GET /receptions/{id}`.
pub(super) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let services = crate::receptions::services(&context)?;
    let valid = !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if !valid {
        return Err(not_found());
    }
    let record = receptions::get(&services.database, &id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)?;
    Ok(json_response(StatusCode::OK, &ReceptionBody::from(&record)))
}
