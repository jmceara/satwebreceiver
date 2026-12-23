// SPDX-License-Identifier: GPL-3.0-or-later

//! The antenna alignment resources (task 114): the signal an operator watches while moving an
//! antenna, and the log of the positions and readings recorded while doing it.
//!
//! **Signal.** `GET /api/v1/antenna/alignment/signal?device=<id>` combines, in one answer, the two
//! sources of the signal and labels each: the **spectrum estimate** (SNR and channel power of the
//! band selected for the device, calculated from its averaged spectrum, task 055) and the
//! **decoder metrics** a running pipeline publishes to the monitor (estimates of the demodulator
//! and counters of the frame synchronizer). A source that has nothing says why; no value is
//! ever filled in. The answer carries `minIntervalMs`, the shortest interval the page should poll
//! at: the interface update interval of the performance profile, halved (never below 250 ms), then
//! stretched by the degradation level (operational information: twice when reduced, four times
//! when minimal), so the higher rate bounds itself to the platform and gives way under load.
//!
//! **Log.** `GET`, `POST` on `/api/v1/antenna/alignment/log` and `DELETE` on
//! `/api/v1/antenna/alignment/log/{id}`. The operator enters the positions and notes; the readings
//! stored with an entry are the ones the server reads at that moment, never values sent by the
//! client, so the log cannot hold a reading nobody measured. The log is bounded; a full log
//! refuses a new entry (`409 alignment.log_full`). The station location is never part of an entry.
//! Since task 260 an entry also keeps `gain`: the receiver gain the named device reports as
//! applied at that moment (the form of `settings.gain` of the SDR status), read by the server like
//! the readings; `null` without a device, or while it is not open or not configured.
//!
//! **Assistant.** `GET`, `PUT` and `DELETE` on `/api/v1/antenna/alignment/assistant` (task 115):
//! the step of the eight-step assistant the operator is on and the satellite chosen, kept by the
//! server so the session resumes from another browser. One session at a time; no location, no
//! reading and no secret is part of it.

use std::time::{Duration, SystemTime};

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_core::{ErrorClass, Priority, Treatment};
use swr_monitor::Value;
use swr_storage::alignment::{
    self, DecoderReading, Entry, MAX_ENTRIES, MAX_NAME_BYTES, MAX_NOTES_BYTES, NewEntry,
    RecordError, SpectrumReading,
};
use swr_storage::assistant::{self, Session, Update};
use swr_storage::db::Database;

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the alignment signal.
pub const ALIGNMENT_SIGNAL_PATH: &str = "/api/v1/antenna/alignment/signal";
/// Path of the alignment log.
pub const ALIGNMENT_LOG_PATH: &str = "/api/v1/antenna/alignment/log";
/// Path of the state of the alignment assistant.
pub const ALIGNMENT_ASSISTANT_PATH: &str = "/api/v1/antenna/alignment/assistant";
/// Path of one entry of the alignment log.
pub const ALIGNMENT_LOG_ENTRY_PATH: &str = "/api/v1/antenna/alignment/log/{id}";

/// The shortest interval the alignment signal is offered at, whatever the profile.
const FLOOR_INTERVAL: Duration = Duration::from_millis(250);

/// The monitor measurements of the decoder, as the GOES HRIT plugin publishes them.
const CHANNEL_ERROR_RATE: &str = "pipeline.channel_error_rate_percent";
const SIGNAL_LEVEL: &str = "pipeline.signal_level_dbfs";
const FRAMES_SYNCHRONIZED: &str = "pipeline.frames_synchronized";
const SYNC_LOSSES: &str = "pipeline.sync_losses";

/// The log, for the resources.
#[derive(Clone)]
pub(crate) struct AlignmentServices {
    pub(crate) database: Database,
}

fn services(context: &ApiContext) -> Result<&AlignmentServices, ApiFailure> {
    context
        .alignment()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn invalid(code: &'static str, problems: &[(&str, &'static str, &str)]) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "alignment",
        code,
        ErrorClass::InvalidInput,
        "The request is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(swr_core::FieldError {
            field: (*field).to_owned(),
            code,
            message: (*message).to_owned(),
        });
    }
    ApiFailure::from(error)
}

// ---- the signal ------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpectrumBody {
    /// `measuring`, `waiting` (a band is selected but no frame was measured: nobody watches the
    /// device), `noBand`, `noDevice` or `notImplemented`.
    state: &'static str,
    /// Always `calculated`: the values come from the spectrum, not from the hardware.
    provenance: &'static str,
    device: Option<String>,
    measured_at: Option<String>,
    snr_db: Option<f64>,
    channel_power_dbfs: Option<f64>,
    level: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metric {
    value: Option<f64>,
    /// How the monitor says the value was obtained (`measured`, `calculated`, `estimate`).
    provenance: Option<&'static str>,
    sampled_at: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DecoderBody {
    /// `available` when at least one metric has a value, else `unavailable` (no pipeline runs a
    /// decoder that publishes them).
    state: &'static str,
    channel_error_rate_percent: Metric,
    signal_level_dbfs: Metric,
    /// Cumulative counters of the frame synchronizer since the pipeline started: a count that
    /// grows between two readings means the decoder is synchronized.
    frames_synchronized: Metric,
    sync_losses: Metric,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SignalBody {
    time: String,
    /// The shortest interval, milliseconds, the page should poll at.
    min_interval_ms: u64,
    degradation: &'static str,
    spectrum: SpectrumBody,
    decoder: DecoderBody,
}

fn number(value: Option<&Value>) -> Option<f64> {
    #[allow(clippy::cast_precision_loss)] // counters far below 2^52
    match value? {
        Value::Integer(v) => Some(*v as f64),
        Value::Number(v) => v.is_finite().then_some(*v),
        Value::Text(_) => None,
    }
}

/// The shortest interval of the alignment signal for the platform and the load now.
fn interval(context: &ApiContext, degradation: swr_core::DegradationLevel) -> Duration {
    let base = (context.interface_update_interval() / 2).max(FLOOR_INTERVAL);
    match degradation.treatment(Priority::OperationalInformation) {
        Treatment::Full => base,
        Treatment::Reduced => base * 2,
        Treatment::Minimal => base * 4,
    }
}

fn spectrum_of(context: &ApiContext, device: Option<&str>) -> SpectrumBody {
    let empty = |state: &'static str| SpectrumBody {
        state,
        provenance: "calculated",
        device: device.map(str::to_owned),
        measured_at: None,
        snr_db: None,
        channel_power_dbfs: None,
        level: None,
    };
    let Some(spectrum) = context.spectrum() else {
        return empty("notImplemented");
    };
    let Some(device) = device else {
        return empty("noDevice");
    };
    if spectrum.quality_band(device).is_none() {
        return empty("noBand");
    }
    match spectrum.quality(device) {
        None => empty("waiting"),
        Some(reading) => SpectrumBody {
            state: "measuring",
            provenance: "calculated",
            device: Some(device.to_owned()),
            measured_at: Some(format_time(reading.time)),
            snr_db: Some(f64::from(reading.quality.snr_db)),
            channel_power_dbfs: Some(f64::from(reading.quality.channel_power_dbfs)),
            level: Some(reading.quality.level.name()),
        },
    }
}

fn decoder_of(snapshot: &swr_monitor::Snapshot) -> DecoderBody {
    let metric = |name: &str| {
        let found = snapshot.measurements.iter().find(|m| m.name == name);
        Metric {
            value: found.and_then(|m| number(m.value.as_ref())),
            provenance: found
                .filter(|m| m.value.is_some())
                .map(|m| m.provenance.name()),
            sampled_at: found.and_then(|m| m.sampled_at).map(format_time),
        }
    };
    let body = DecoderBody {
        state: "unavailable",
        channel_error_rate_percent: metric(CHANNEL_ERROR_RATE),
        signal_level_dbfs: metric(SIGNAL_LEVEL),
        frames_synchronized: metric(FRAMES_SYNCHRONIZED),
        sync_losses: metric(SYNC_LOSSES),
    };
    let any = [
        &body.channel_error_rate_percent,
        &body.signal_level_dbfs,
        &body.frames_synchronized,
        &body.sync_losses,
    ]
    .iter()
    .any(|m| m.value.is_some());
    DecoderBody {
        state: if any { "available" } else { "unavailable" },
        ..body
    }
}

fn signal_of(context: &ApiContext, device: Option<&str>) -> SignalBody {
    let snapshot = context.monitor().snapshot();
    SignalBody {
        time: format_time(SystemTime::now()),
        min_interval_ms: u64::try_from(interval(context, snapshot.degradation).as_millis())
            .unwrap_or(u64::MAX),
        degradation: snapshot.degradation.name(),
        spectrum: spectrum_of(context, device),
        decoder: decoder_of(&snapshot),
    }
}

/// The device of the query: only `device`, at most [`MAX_NAME_BYTES`] bytes.
fn device_parameter(raw: Option<&str>) -> Result<Option<String>, ApiFailure> {
    let parameters = crate::products::parameters(raw)?;
    let mut device = None;
    for (name, value) in parameters {
        if name != "device" || value.is_empty() || value.len() > MAX_NAME_BYTES {
            return Err(invalid(
                "alignment.invalid_query",
                &[(
                    "query",
                    "alignment.invalid_query",
                    "Only `device` is accepted, with an identifier of at most 256 bytes.",
                )],
            ));
        }
        device = Some(value);
    }
    Ok(device)
}

/// `GET /api/v1/antenna/alignment/signal`: the spectrum estimate and the decoder metrics, each
/// labelled, with the interval the page should poll at.
pub(crate) async fn signal(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let device = device_parameter(raw.as_deref())?;
    Ok(json_response(
        StatusCode::OK,
        &signal_of(&context, device.as_deref()),
    ))
}

// ---- the log ---------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpectrumEntryBody {
    provenance: &'static str,
    snr_db: f64,
    channel_power_dbfs: f64,
    level: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DecoderEntryBody {
    provenance: &'static str,
    channel_error_rate_percent: Option<f64>,
    signal_level_dbfs: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EntryBody {
    id: i64,
    recorded_at: String,
    device: Option<String>,
    satellite: Option<String>,
    azimuth_deg: Option<f64>,
    elevation_deg: Option<f64>,
    skew_deg: Option<f64>,
    notes: String,
    spectrum: Option<SpectrumEntryBody>,
    decoder: Option<DecoderEntryBody>,
    /// The gain the device reported as applied (`{"overallDb"}`, `{"stages"}` or
    /// `{"preset", "index"}`); `null` when none was known.
    gain: Option<serde_json::Value>,
}

impl From<Entry> for EntryBody {
    fn from(stored: Entry) -> Self {
        let entry = stored.entry;
        Self {
            id: stored.id,
            recorded_at: format_time(entry.recorded_at),
            device: entry.device,
            satellite: entry.satellite,
            azimuth_deg: entry.azimuth_deg,
            elevation_deg: entry.elevation_deg,
            skew_deg: entry.skew_deg,
            notes: entry.notes,
            spectrum: entry.spectrum.map(|s| SpectrumEntryBody {
                provenance: "calculated",
                snr_db: s.snr_db,
                channel_power_dbfs: s.channel_power_dbfs,
                level: s.level,
            }),
            decoder: entry.decoder.map(|d| DecoderEntryBody {
                provenance: "estimate",
                channel_error_rate_percent: d.channel_error_rate_percent,
                signal_level_dbfs: d.signal_level_dbfs,
            }),
            gain: entry
                .gain
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogBody {
    /// Most entries the log holds.
    limit: u32,
    /// Newest first.
    entries: Vec<EntryBody>,
}

/// `GET /api/v1/antenna/alignment/log`: the entries, newest first.
pub(crate) async fn log(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let entries = alignment::list(&services.database)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &LogBody {
            limit: MAX_ENTRIES,
            entries: entries.into_iter().map(EntryBody::from).collect(),
        },
    ))
}

/// Body of a new entry: what the operator enters.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct EntryRequest {
    device: Option<String>,
    satellite: Option<String>,
    azimuth_deg: Option<f64>,
    elevation_deg: Option<f64>,
    skew_deg: Option<f64>,
    #[serde(default)]
    notes: String,
}

fn validate(request: &EntryRequest) -> Result<(), ApiFailure> {
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    let range = |value: Option<f64>, low: f64, high: f64| {
        value.is_none_or(|v| v.is_finite() && v >= low && v <= high)
    };
    if !range(request.azimuth_deg, 0.0, 360.0) {
        problems.push((
            "azimuthDeg",
            "alignment.out_of_range",
            "The azimuth is from 0 to 360 degrees.",
        ));
    }
    if !range(request.elevation_deg, -90.0, 90.0) {
        problems.push((
            "elevationDeg",
            "alignment.out_of_range",
            "The elevation is from -90 to 90 degrees.",
        ));
    }
    if !range(request.skew_deg, -180.0, 180.0) {
        problems.push((
            "skewDeg",
            "alignment.out_of_range",
            "The skew is from -180 to 180 degrees.",
        ));
    }
    if request.notes.len() > MAX_NOTES_BYTES {
        problems.push((
            "notes",
            "alignment.too_long",
            "The notes are at most 2000 bytes.",
        ));
    }
    for (field, name) in [
        ("device", &request.device),
        ("satellite", &request.satellite),
    ] {
        if name
            .as_ref()
            .is_some_and(|n| n.is_empty() || n.len() > MAX_NAME_BYTES)
        {
            problems.push((
                field,
                "alignment.invalid_name",
                "The identifier is 1 to 256 bytes.",
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(invalid("alignment.invalid_entry", &problems))
    }
}

/// The readings an entry keeps: the spectrum estimate when it is measuring and the decoder metrics
/// when a pipeline publishes them; a source with nothing leaves its part out.
fn readings(signal: &SignalBody) -> (Option<SpectrumReading>, Option<DecoderReading>) {
    let spectrum = if signal.spectrum.state == "measuring" {
        signal
            .spectrum
            .snr_db
            .zip(signal.spectrum.channel_power_dbfs)
            .zip(signal.spectrum.level)
            .map(|((snr_db, channel_power_dbfs), level)| SpectrumReading {
                snr_db,
                channel_power_dbfs,
                level: level.to_owned(),
            })
    } else {
        None
    };
    let decoder = (signal.decoder.state == "available").then_some(DecoderReading {
        channel_error_rate_percent: signal.decoder.channel_error_rate_percent.value,
        signal_level_dbfs: signal.decoder.signal_level_dbfs.value,
    });
    (spectrum, decoder)
}

/// `POST /api/v1/antenna/alignment/log`: records an entry with the positions the operator entered
/// and the readings the server reads now. `201` with the entry.
pub(crate) async fn record(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<EntryRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    validate(&request)?;
    let (spectrum, decoder) = readings(&signal_of(&context, request.device.as_deref()));
    let gain = request
        .device
        .as_deref()
        .and_then(|device| crate::sdr::applied_gain(&context, device));
    let entry = NewEntry {
        recorded_at: SystemTime::now(),
        device: request.device,
        satellite: request.satellite,
        azimuth_deg: request.azimuth_deg,
        elevation_deg: request.elevation_deg,
        skew_deg: request.skew_deg,
        notes: request.notes,
        spectrum,
        decoder,
        gain,
    };
    let id = alignment::record(&services.database, entry.clone())
        .await
        .map_err(|error| match error {
            RecordError::Full => ApiFailure::from(swr_core::Error::new(
                "alignment",
                "alignment.log_full",
                ErrorClass::Conflict,
                "The alignment log is full: delete an entry first.",
            )),
            RecordError::Database(error) => database_failure(error),
        })?;
    Ok(json_response(
        StatusCode::CREATED,
        &EntryBody::from(Entry { id, entry }),
    ))
}

/// `DELETE /api/v1/antenna/alignment/log/{id}`: removes an entry; `404 alignment.entry_not_found`.
pub(crate) async fn remove(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let not_found = || {
        ApiFailure::from(swr_core::Error::new(
            "alignment",
            "alignment.entry_not_found",
            ErrorClass::NotFound,
            "There is no such entry in the alignment log.",
        ))
    };
    let id: i64 = id.parse().map_err(|_| not_found())?;
    if alignment::delete(&services.database, id)
        .await
        .map_err(database_failure)?
    {
        Ok(json_response(
            StatusCode::OK,
            &serde_json::json!({ "deleted": id }),
        ))
    } else {
        Err(not_found())
    }
}

// ---- the assistant ---------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBody {
    started_at: String,
    updated_at: String,
    /// The step the operator is on, 1 to 8.
    step: u8,
    satellite: Option<String>,
    /// When the session was completed; `null` while it is open.
    completed_at: Option<String>,
}

impl From<Session> for SessionBody {
    fn from(session: Session) -> Self {
        Self {
            started_at: format_time(session.started_at),
            updated_at: format_time(session.updated_at),
            step: session.step,
            satellite: session.satellite,
            completed_at: session.completed_at.map(format_time),
        }
    }
}

#[derive(Debug, Serialize)]
struct AssistantBody {
    /// The session, or `null` when there is none.
    session: Option<SessionBody>,
}

/// `GET /api/v1/antenna/alignment/assistant`: the session, or `{"session": null}`.
pub(crate) async fn assistant_get(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let session = assistant::get(&services.database)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &AssistantBody {
            session: session.map(SessionBody::from),
        },
    ))
}

/// Body of the update: where the operator is.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AssistantRequest {
    step: i64,
    satellite: Option<String>,
    #[serde(default)]
    completed: bool,
}

/// `PUT /api/v1/antenna/alignment/assistant`: stores the step and the satellite; starts the session
/// when there is none. `400 alignment.invalid_assistant` for a step outside 1 to 8 or a bad name.
pub(crate) async fn assistant_put(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<AssistantRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    let step = u8::try_from(request.step)
        .ok()
        .filter(|step| (1..=assistant::STEPS).contains(step));
    if step.is_none() {
        problems.push(("step", "alignment.out_of_range", "The step is from 1 to 8."));
    }
    if request
        .satellite
        .as_ref()
        .is_some_and(|name| name.is_empty() || name.len() > MAX_NAME_BYTES)
    {
        problems.push((
            "satellite",
            "alignment.invalid_name",
            "The identifier is 1 to 256 bytes.",
        ));
    }
    let Some(step) = step.filter(|_| problems.is_empty()) else {
        return Err(invalid("alignment.invalid_assistant", &problems));
    };
    let session = assistant::put(
        &services.database,
        Update {
            step,
            satellite: request.satellite,
            completed: request.completed,
        },
        SystemTime::now(),
    )
    .await
    .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &AssistantBody {
            session: Some(SessionBody::from(session)),
        },
    ))
}

/// `DELETE /api/v1/antenna/alignment/assistant`: forgets the session; `{"cleared": false}` when there was none.
pub(crate) async fn assistant_clear(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let cleared = assistant::clear(&services.database)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &serde_json::json!({ "cleared": cleared }),
    ))
}
