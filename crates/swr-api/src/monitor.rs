// SPDX-License-Identifier: GPL-3.0-or-later

//! The monitoring resources: `GET /api/v1/monitor/snapshot` and
//! `GET /api/v1/monitor/history/{name}` (task 031). The handlers read the memory of the monitor;
//! they never touch the operating system.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_monitor::{HistorySeries, MeasurementSnapshot, Snapshot, Value};

use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the monitoring snapshot.
pub const MONITOR_SNAPSHOT_PATH: &str = "/api/v1/monitor/snapshot";
/// Path of the history of a measurement, with the name in the last segment.
pub const MONITOR_HISTORY_PATH: &str = "/api/v1/monitor/history/{name}";

/// A value in JSON: a number or a text.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum ValueBody {
    Integer(u64),
    Number(f64),
    Text(String),
}

impl From<Value> for ValueBody {
    fn from(value: Value) -> Self {
        match value {
            Value::Integer(value) => Self::Integer(value),
            Value::Number(value) => Self::Number(value),
            Value::Text(value) => Self::Text(value),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementBody {
    name: &'static str,
    unit: &'static str,
    value: Option<ValueBody>,
    provenance: &'static str,
    sampled_at: Option<String>,
    thresholds: Option<ThresholdsBody>,
}

#[derive(Debug, Serialize)]
struct ThresholdsBody {
    warning: f64,
    error: f64,
}

impl From<MeasurementSnapshot> for MeasurementBody {
    fn from(measurement: MeasurementSnapshot) -> Self {
        Self {
            name: measurement.name,
            unit: measurement.unit,
            value: measurement.value.map(ValueBody::from),
            provenance: measurement.provenance.name(),
            sampled_at: measurement.sampled_at.map(format_time),
            thresholds: measurement.thresholds.map(|t| ThresholdsBody {
                warning: t.warning,
                error: t.error,
            }),
        }
    }
}

/// Body of the snapshot, also the data of the `monitor.snapshot` channel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SnapshotBody {
    sequence: u64,
    time: String,
    degradation_level: &'static str,
    measurements: Vec<MeasurementBody>,
}

impl From<Snapshot> for SnapshotBody {
    fn from(snapshot: Snapshot) -> Self {
        Self {
            sequence: snapshot.sequence,
            time: format_time(snapshot.time),
            degradation_level: snapshot.degradation.name(),
            measurements: snapshot.measurements.into_iter().map(Into::into).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
struct PointBody {
    time: String,
    value: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryBody {
    name: &'static str,
    unit: &'static str,
    capacity: usize,
    points: Vec<PointBody>,
}

impl From<HistorySeries> for HistoryBody {
    fn from(series: HistorySeries) -> Self {
        Self {
            name: series.name,
            unit: series.unit,
            capacity: series.capacity,
            points: series
                .points
                .into_iter()
                .map(|point| PointBody {
                    time: format_time(point.time),
                    value: point.value,
                })
                .collect(),
        }
    }
}

/// `GET /api/v1/monitor/snapshot`: public while authentication does not exist.
pub(crate) async fn snapshot(State(context): State<ApiContext>) -> Response {
    json_response(
        StatusCode::OK,
        &SnapshotBody::from(context.monitor().snapshot()),
    )
}

/// `GET /api/v1/monitor/history/{name}`: `404 monitor.unknown_measurement` for an unknown name.
pub(crate) async fn history(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    let series = context
        .monitor()
        .history(&name)
        .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
    Ok(json_response(StatusCode::OK, &HistoryBody::from(series)))
}
