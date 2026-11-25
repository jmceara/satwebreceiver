// SPDX-License-Identifier: GPL-3.0-or-later

//! The validation report of one reception (task 310): `GET /api/v1/receptions/{id}/validation-report`.
//!
//! One self-contained JSON file the owner can attach to a conversation to have a pass judged
//! afterwards, without access to the station: what was received (satellite profile and versions,
//! receiver model, frequency, rate, gain changes), when (the predicted pass against the real start
//! and stop), how well (the statistics and the link quality summary the plugin kept), what it
//! produced (the products with their checksums), which IQ recordings cover it, and the warnings
//! and errors the log holds for the pass window.
//!
//! It is built from stored data only, so it can be made after the fact and for any reception; a
//! part that is not available (a record that predates the summary, no recorder, no log) is `null`
//! and says why in `unavailable`, never an empty value.
//!
//! **No personal data.** The report names no station location, no serial number or hardware
//! address, no network address, no user and no credential. The receiver is its driver and model;
//! the log lines are scrubbed (serials, addresses and secrets replaced) before they enter.

use std::time::{Duration, SystemTime};

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde_json::{Value, json};
use swr_storage::index::{self, IndexQuery, IndexedProduct};
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::receptions::{Reception, SourceKind};
use swr_storage::setting_changes::{self, ChangeQuery};

use crate::products::database_failure;
use crate::response::ApiFailure;
use crate::system::{ApiContext, format_time};

/// Path of the validation report of one reception.
pub const RECEPTION_VALIDATION_REPORT_PATH: &str = "/api/v1/receptions/{id}/validation-report";

/// The version of the report's shape.
pub const REPORT_VERSION: u32 = 1;

/// How long before the start and after the end of the reception the log is read.
const LOG_MARGIN: Duration = Duration::from_secs(60);
/// The most log lines the report carries.
const MAX_LOG_LINES: usize = 100;
/// The most products and setting changes the report carries.
const MAX_ITEMS: u32 = 200;

/// `text` without what identifies the owner's station: device serials (`sn:...`), IPv4 addresses
/// and secrets. Control characters become spaces.
#[must_use]
pub(crate) fn anonymize(text: &str) -> String {
    let scrubbed = crate::logs::scrub(text);
    scrubbed
        .split(' ')
        .map(|word| {
            let core =
                word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != ':' && c != '.');
            if is_ipv4(core.split(':').next().unwrap_or(core)) {
                word.replace(core, "<address>")
            } else if let Some(at) = word.find("sn:") {
                let end = word[at + 3..]
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                    .map_or(word.len(), |i| at + 3 + i);
                format!("{}sn:<serial>{}", &word[..at], &word[end..])
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn is_ipv4(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
}

/// The driver of a source identifier (`airspy:sn:...` is `airspy`); the rest identifies a unit.
fn driver_of(source_id: &str) -> &str {
    source_id.split(':').next().unwrap_or("unknown")
}

fn seconds_between(from: SystemTime, to: SystemTime) -> f64 {
    match to.duration_since(from) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    }
}

fn reception_part(r: &Reception) -> Value {
    let end = r.ended;
    json!({
        "id": r.open.id,
        "instance": r.open.instance,
        "startedAt": format_time(r.open.started),
        "endedAt": end.map(format_time),
        "endedAtIsCheckpoint": r.end_is_checkpoint,
        "inProgress": r.in_progress(),
        "endReason": r.end_reason.map(swr_storage::receptions::EndReason::name),
        "endDetail": r.end_detail,
        "durationSeconds": end.map(|e| seconds_between(r.open.started, e)),
        "satellite": r.open.satellite,
        "satelliteProfileVersion": r.open.satellite_version,
        "plugin": r.open.plugin,
        "pluginVersion": r.open.plugin_version,
        "pipeline": r.open.pipeline,
        "pipelineVersion": r.open.pipeline_version,
        "frequencyHz": r.open.frequency_hz,
        "sampleRateHz": r.open.sample_rate_hz,
        "source": {
            "kind": r.open.source_kind.name(),
            "playback": r.open.source_kind == SourceKind::Playback,
            "driver": driver_of(&r.open.source_id),
            "model": r.open.source_model,
        },
    })
}

/// The predicted pass against the real start and stop, in seconds: positive when the reception
/// began after the predicted rise or ended after the predicted set. The elevation is the
/// predicted maximum, an estimate from the orbital elements; no coordinate of the station is in
/// the report.
fn pass_part(r: &Reception) -> Value {
    let Some(pass) = r.open.pass else {
        return Value::Null;
    };
    json!({
        "estimate": true,
        "predictedRise": format_time(pass.aos),
        "predictedSet": format_time(pass.los),
        "predictedMaxElevationDeg": pass.max_elevation_deg,
        "startedAfterRiseSeconds": seconds_between(pass.aos, r.open.started),
        "endedAfterSetSeconds": r.ended.map(|e| seconds_between(pass.los, e)),
    })
}

fn statistics_part(r: &Reception) -> Value {
    let s = &r.statistics;
    let link: Value = s
        .link_summary
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null);
    json!({
        "packetsReceived": s.packets_received,
        "packetsLost": s.packets_lost,
        "decodingErrors": s.decoding_errors,
        "filesReconstructed": s.files_reconstructed,
        "imagesReceived": s.images_received,
        "sampleLoss": s.sample_loss,
        "bufferOverruns": s.buffer_overruns,
        "quality": s.quality.as_ref().map(|q| json!({
            "indicator": q.indicator, "samples": q.samples, "min": q.min, "avg": q.avg, "max": q.max,
        })),
        "link": link,
    })
}

fn products_part(products: &[IndexedProduct]) -> Value {
    Value::Array(
        products
            .iter()
            .map(|p| {
                json!({
                    "type": p.entry.product_type,
                    "channel": p.entry.channel,
                    "status": p.entry.status.name(),
                    "width": p.entry.width,
                    "height": p.entry.height,
                    "bytes": p.size,
                    "sha256": p.checksum,
                })
            })
            .collect(),
    )
}

/// Whether a recording that began at `start` and lasted `length` (`None`: still being written, or
/// of unknown length, taken as lasting to the end of the window) overlaps `[from, to)`.
fn overlaps(start: SystemTime, length: Option<Duration>, from: SystemTime, to: SystemTime) -> bool {
    let end = length.map_or_else(|| to.max(start), |l| start + l);
    start < to && end > from
}

/// The IQ recordings of the same receiver that overlap the reception, with their files.
fn recordings_part(
    context: &ApiContext,
    r: &Reception,
    window_end: SystemTime,
    unavailable: &mut Vec<&'static str>,
) -> Value {
    if r.open.source_kind != SourceKind::Device {
        return json!([]);
    }
    let Some(recordings) = context.recordings() else {
        unavailable.push("recordings");
        return Value::Null;
    };
    let Ok(all) = recordings.list() else {
        unavailable.push("recordings");
        return Value::Null;
    };
    let mut found = Vec::new();
    for rec in all.iter().filter(|rec| rec.device == r.open.source_id) {
        let Some(start) = parse_utc_timestamp(&rec.started) else {
            continue;
        };
        let length = match (rec.sample_rate, rec.state.name()) {
            (Some(rate), state) if rate > 0.0 && state != "recording" => {
                #[allow(clippy::cast_precision_loss)]
                let seconds = rec.samples as f64 / rate;
                Some(Duration::from_secs_f64(seconds))
            }
            _ => None,
        };
        if overlaps(start, length, r.open.started, window_end) {
            found.push(json!({
                "id": rec.id,
                "state": rec.state.name(),
                "startedAt": rec.started,
                "datatype": rec.datatype,
                "sampleRateHz": rec.sample_rate,
                "samples": rec.samples,
                "bytes": rec.bytes,
                "lossAnnotations": rec.losses,
                "stopReason": rec.stop_reason,
                "files": [format!("{}.sigmf-data", rec.id), format!("{}.sigmf-meta", rec.id)],
                "coversFromStartSeconds": seconds_between(r.open.started, start),
            }));
        }
    }
    Value::Array(found)
}

fn settings_part(changes: &[setting_changes::Change]) -> Value {
    Value::Array(
        changes
            .iter()
            .map(|row| {
                let c = &row.change;
                let json_of = |text: &str| {
                    serde_json::from_str(text).unwrap_or_else(|_| Value::String(text.to_owned()))
                };
                json!({
                    "at": format_time(c.at),
                    "setting": c.setting.name(),
                    "previous": c.previous.as_deref().map(json_of),
                    "value": json_of(&c.value),
                })
            })
            .collect(),
    )
}

fn file_name(r: &Reception) -> String {
    let stamp: String = format_time(r.open.started)
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .take(15)
        .collect();
    format!("swr-validation-{stamp}.json")
}

/// `GET /api/v1/receptions/{id}/validation-report`: the report as a download. No parameter.
pub(crate) async fn report(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let record = crate::receptions::find(&context, &id).await?;
    let now = SystemTime::now();
    let end = record.ended.or(record.last_checkpoint).unwrap_or(now);
    let mut unavailable: Vec<&'static str> = Vec::new();

    let services = crate::receptions::services(&context)?;
    let changes = setting_changes::list(
        &services.database,
        &ChangeQuery {
            from: record
                .open
                .started
                .checked_sub(Duration::from_secs(1))
                .unwrap_or(record.open.started),
            to: end + Duration::from_secs(1),
            reception: Some(record.open.id.clone()),
            limit: MAX_ITEMS,
            offset: 0,
        },
    )
    .await
    .map_err(database_failure)?;

    let products = if let Ok(images) = crate::products::services(&context) {
        let query = IndexQuery {
            reception: Some(record.open.id.clone()),
            limit: MAX_ITEMS,
            ..IndexQuery::default()
        };
        let page = index::list(&images.database, &query)
            .await
            .map_err(database_failure)?;
        products_part(&page.items)
    } else {
        unavailable.push("products");
        Value::Null
    };
    let recordings = recordings_part(&context, &record, end, &mut unavailable);
    let lines = crate::logs::problems_between(
        &context,
        record
            .open
            .started
            .checked_sub(LOG_MARGIN)
            .unwrap_or(record.open.started),
        end + LOG_MARGIN,
        MAX_LOG_LINES,
    )
    .await;
    let log = if let Some(lines) = lines {
        Value::Array(lines)
    } else {
        unavailable.push("log");
        Value::Null
    };
    if record.statistics.link_summary.is_none() {
        unavailable.push("statistics.link");
    }
    if record.open.pass.is_none() {
        unavailable.push("pass");
    }

    let body = json!({
        "reportVersion": REPORT_VERSION,
        "generatedAt": format_time(now),
        "application": {
            "name": swr_core::APP_NAME,
            "version": swr_core::APP_VERSION,
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
        },
        "reception": reception_part(&record),
        "pass": pass_part(&record),
        "statistics": statistics_part(&record),
        "receiverSettings": settings_part(&changes.items),
        "products": products,
        "iqRecordings": recordings,
        "log": log,
        "unavailable": unavailable,
        "privacy": "No station location, serial number, network address, user name or credential is included; log lines are scrubbed.",
    });
    let bytes = serde_json::to_vec_pretty(&body)
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    let mut response = Response::new(axum::body::Body::from(bytes));
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if let Ok(value) =
        HeaderValue::from_str(&format!("attachment; filename=\"{}\"", file_name(&record)))
    {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serials_addresses_and_secrets_are_replaced_in_a_log_line() {
        let line = "device airspy:sn:A74068C82F6B6D5F lost samples; peer 192.168.1.20:8790 token=abc123 ok";
        let clean = anonymize(line);
        assert!(!clean.contains("A74068C82F6B6D5F"), "{clean}");
        assert!(!clean.contains("192.168.1.20"), "{clean}");
        assert!(!clean.contains("abc123"), "{clean}");
        assert!(clean.contains("airspy:sn:<serial>"), "{clean}");
        assert!(clean.contains("lost samples"), "{clean}");
        assert_eq!(
            anonymize("plain text 10.0.0.1x stays"),
            "plain text 10.0.0.1x stays"
        );
    }

    #[test]
    fn the_driver_is_kept_and_the_unit_is_not() {
        assert_eq!(driver_of("airspy:sn:A74068C82F6B6D5F"), "airspy");
        assert_eq!(driver_of("file:sn:pass"), "file");
        assert_eq!(driver_of(""), "");
    }

    #[test]
    fn a_recording_is_listed_when_it_overlaps_the_reception() {
        let t = |s: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(s);
        let (from, to) = (t(1_000), t(1_600));
        // Started before and ended inside; entirely inside; started inside and still going.
        assert!(overlaps(t(900), Some(Duration::from_secs(200)), from, to));
        assert!(overlaps(t(1_100), Some(Duration::from_secs(300)), from, to));
        assert!(overlaps(t(1_500), None, from, to));
        // Ended before the start; began after the end.
        assert!(!overlaps(t(100), Some(Duration::from_secs(300)), from, to));
        assert!(!overlaps(
            t(1_700),
            Some(Duration::from_secs(300)),
            from,
            to
        ));
        assert!(!overlaps(t(1_700), None, from, to));
    }

    #[test]
    fn a_difference_of_times_is_signed() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        assert_eq!(seconds_between(t, t + Duration::from_secs(30)), 30.0);
        assert_eq!(seconds_between(t + Duration::from_secs(30), t), -30.0);
    }
}
