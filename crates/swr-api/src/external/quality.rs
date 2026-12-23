// SPDX-License-Identifier: GPL-3.0-or-later

//! The quality history of the external API: the names the history holds and the series of some of
//! them, downsampled on the station. Values that were unavailable are `null`, never zero.

use std::time::SystemTime;

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_storage::quality::{self, SeriesPoint};

use super::common::{invalid, no_parameters};
use crate::products::database_failure;
use crate::quality::{minute_time, parse_series, services, settings};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementBody {
    name: String,
    /// The unit of the measurement now; `null` when it is no longer published.
    unit: Option<&'static str>,
    /// `measured`, `calculated`, `estimate` or `unavailable` now; `null` when it is no longer
    /// published.
    provenance: Option<&'static str>,
    /// Whether the station publishes the measurement now.
    current: bool,
    /// The newest minute stored, UTC.
    last_stored_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementsBody {
    items: Vec<MeasurementBody>,
    /// The days the history is kept: the longest range of a series.
    keep_days: u32,
}

/// `GET /quality/measurements`.
pub(super) async fn measurements(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let services = services(&context)?;
    let stored = quality::names(&services.database)
        .await
        .map_err(database_failure)?;
    let snapshot = context.monitor().snapshot();
    let items = stored
        .into_iter()
        .map(|stored| {
            let published = snapshot.measurements.iter().find(|m| m.name == stored.name);
            MeasurementBody {
                unit: published.map(|m| m.unit),
                provenance: published.map(|m| m.provenance.name()),
                current: published.is_some(),
                last_stored_at: format_time(minute_time(stored.last_minute)),
                name: stored.name,
            }
        })
        .collect();
    Ok(json_response(
        StatusCode::OK,
        &MeasurementsBody {
            items,
            keep_days: settings(&context).keep_days,
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PointBody {
    /// The start of the minute or of the bucket, UTC.
    time: String,
    min: Option<f64>,
    mean: Option<f64>,
    max: Option<f64>,
    last: Option<f64>,
    /// The samples folded into the point.
    samples: u64,
    /// How many of them were unavailable.
    unavailable: u64,
}

impl From<&SeriesPoint> for PointBody {
    fn from(point: &SeriesPoint) -> Self {
        Self {
            time: format_time(minute_time(point.minute)),
            min: point.min,
            mean: point.mean,
            max: point.max,
            last: point.last,
            samples: point.samples,
            unavailable: point.unavailable,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesBody {
    name: String,
    unit: Option<&'static str>,
    points: Vec<PointBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesAnswer {
    /// Minutes of each point: 1 when the range has at most `maxPoints` minutes.
    bucket_minutes: u32,
    series: Vec<SeriesBody>,
}

/// `GET /quality/series?names=a,b&from=&to=&maxPoints=`: 1 to 12 names, at most 2 000 points of
/// each, a range of at most the days the history is kept (the last hour without `from` and `to`).
pub(super) async fn series(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let keep_days = settings(&context).keep_days;
    let request =
        parse_series(raw.as_deref(), SystemTime::now(), keep_days).map_err(|problems| {
            invalid(
                problems
                    .into_iter()
                    .map(|(field, _, message)| (field, "external.invalid_parameter", message))
                    .collect(),
            )
        })?;
    let found = quality::query_series(
        &services.database,
        &request.names,
        request.from_minute,
        request.to_minute,
        request.max_points,
    )
    .await
    .map_err(database_failure)?;
    let snapshot = context.monitor().snapshot();
    Ok(json_response(
        StatusCode::OK,
        &SeriesAnswer {
            bucket_minutes: found.bucket_minutes,
            series: found
                .series
                .into_iter()
                .map(|series| SeriesBody {
                    unit: snapshot
                        .measurements
                        .iter()
                        .find(|m| m.name == series.name)
                        .map(|m| m.unit),
                    points: series.points.iter().map(PointBody::from).collect(),
                    name: series.name,
                })
                .collect(),
        },
    ))
}
