// SPDX-License-Identifier: GPL-3.0-or-later

//! The control of an SDR device over REST (task 159): the detail and the status of a device, and
//! the commands connect, disconnect and change of settings.
//!
//! Every command goes through the connection management of `swr-device`, never to a driver, and
//! waits for the device's worker in the blocking pool (the worker bounds the wait by the command
//! timeout; a device that does not answer is `503 device.not_responding`, never an open-ended
//! request). Two checks come before a command reaches the device:
//!
//! - **Ownership.** A device that a running pipeline instance reads keeps the frequency, the
//!   sample rate and the bandwidth the pipeline was built for, and is not disconnected: the
//!   refusal names the pipeline (`409 api.device_owned_by_pipeline`). The gain, the AGC and the
//!   Bias-T may change under the rule of [`super::live`] (ADR-029, task 262); a request with
//!   any other field is refused whole, naming the pipeline and each refused field.
//! - **Capabilities.** The values are validated against the capabilities the open device
//!   reports and the state of its stream, with the rules of the HAL, before anything is applied:
//!   the refusal names each field with what the device accepts, and nothing is changed.

use std::fmt::{Display, Write as _};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Deserializer, Serialize};
use swr_core::FieldError;
use swr_device::{ConnectionError, ConnectionManager, DeviceId, Lifecycle};
use swr_sdr_hal::AcceptedValues;
use swr_sdr_hal::SdrHalError;
use swr_sdr_hal::contract::{
    AgcSetting, Capabilities, Command, Decibels, DeviceSettings, GainLevel, GainMode, GainScale,
    Hertz, RangeValue, SamplesPerSecond, SettingKind, StageGain, StreamState, ValueSet, validate,
};

use super::body::{DeviceBody, ListSources, device_body, owner_of};
use super::live;
use super::status::{StatusBody, status_body};
use super::{SdrServices, device_id, failure, internal, known, services};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of one device, with its identifier in the last segment.
pub const SDR_DEVICE_PATH: &str = "/api/v1/sdr/devices/{id}";
/// Path of the status of one device.
pub const SDR_STATUS_PATH: &str = "/api/v1/sdr/devices/{id}/status";
/// Path of the connect command of one device.
pub const SDR_CONNECT_PATH: &str = "/api/v1/sdr/devices/{id}/connect";
/// Path of the disconnect command of one device.
pub const SDR_DISCONNECT_PATH: &str = "/api/v1/sdr/devices/{id}/disconnect";
/// Path of the settings of one device.
pub const SDR_SETTINGS_PATH: &str = "/api/v1/sdr/devices/{id}/settings";

/// Most stages a gain command may name.
const MAX_STAGES: usize = 16;
/// Longest stage, preset and mode name a command may carry, in characters.
const MAX_NAME: usize = 64;
/// Most values or ranges the text of an accepted set lists.
const MAX_LISTED: usize = 8;

/// The answer of the detail and of every command: the device as the list shows it and its
/// status.
#[derive(Debug, Serialize)]
pub(crate) struct DetailBody {
    device: DeviceBody,
    status: StatusBody,
}

fn detail_body(context: &ApiContext, services: &SdrServices, id: &DeviceId) -> Option<DetailBody> {
    let connections = services.connections();
    let list = connections.devices().list();
    let configured = context.configured_devices();
    let pipelines = context
        .pipelines()
        .map(swr_pipeline::InstanceManager::views)
        .unwrap_or_default();
    let device = device_body(
        &list,
        &ListSources {
            connections,
            configured: &configured,
            pipelines: &pipelines,
        },
        id,
    )?;
    Some(DetailBody {
        device,
        status: status_body(connections, id),
    })
}

fn detail_failure() -> ApiFailure {
    failure(ConnectionError::NotListed)
}

/// `GET /api/v1/sdr/devices/{id}`: the device as the list shows it, and its status. `404
/// device.not_listed` for a device that is neither detected nor configured. Never waits for a
/// device.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let body = tokio::task::spawn_blocking(move || detail_body(&context, &services, &id))
        .await
        .map_err(internal)?
        .ok_or_else(detail_failure)?;
    Ok(json_response(StatusCode::OK, &body))
}

/// `GET /api/v1/sdr/devices/{id}/status`: the status alone: state, settings applied, stream
/// counters, sample loss, temperature and Bias-T. Read from the last snapshot of the open device
/// (refreshed at the status interval), so it never waits for the device.
pub(crate) async fn status(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let body = tokio::task::spawn_blocking(move || {
        known(&context, &services, &id).then(|| status_body(services.connections(), &id))
    })
    .await
    .map_err(internal)?
    .ok_or_else(detail_failure)?;
    Ok(json_response(StatusCode::OK, &body))
}

/// The refusal of a command on a device a running pipeline reads; it names the pipeline.
fn owned_failure(pipeline: &str) -> ApiFailure {
    let error = ApiError::DeviceOwnedByPipeline;
    ApiFailure::from(swr_core::Error::new(
        "api",
        error.code(),
        error.class(),
        format!(
            "The SDR device is read by the pipeline `{pipeline}`; stop the pipeline before \
             changing the device."
        ),
    ))
}

/// The refusal of a settings change on a device a running pipeline reads: names the pipeline and,
/// in `fields`, each refused field with the reason (ADR-029).
fn owned_change_failure(pipeline: &str, refused: &[(&'static str, &'static str)]) -> ApiFailure {
    let error = ApiError::DeviceOwnedByPipeline;
    let listed = refused
        .iter()
        .map(|(field, reason)| format!("{field}: {reason}"))
        .collect::<Vec<_>>()
        .join("; ");
    let mut core = swr_core::Error::new(
        "api",
        error.code(),
        error.class(),
        format!(
            "The SDR device is read by the pipeline `{pipeline}`: while it runs only the gain, the \
             AGC and the Bias-T can change, when the receiver accepts them while streaming. \
             Refused: {listed}."
        ),
    );
    for (field, reason) in refused {
        core = core.with_field(FieldError {
            field: (*field).to_owned(),
            code: error.code(),
            message: format!("Read by the pipeline `{pipeline}`: {reason}."),
        });
    }
    ApiFailure::from(core)
}

/// The pipeline instance, starting or running, that reads the device.
fn owner(context: &ApiContext, id: &DeviceId) -> Option<String> {
    let pipelines = context
        .pipelines()
        .map(swr_pipeline::InstanceManager::views)
        .unwrap_or_default();
    owner_of(id.as_str(), &pipelines).map(|owner| owner.pipeline)
}

/// Refuses a command on a device that a pipeline instance that is starting or running reads.
fn refuse_when_owned(context: &ApiContext, id: &DeviceId) -> Result<(), ApiFailure> {
    match owner(context, id) {
        Some(pipeline) => Err(owned_failure(&pipeline)),
        None => Ok(()),
    }
}

/// The fields of a change of a device a pipeline reads that the rule of ADR-029 refuses, with
/// the reason: frequency, sample rate and bandwidth always; the gain, the AGC and the Bias-T when
/// the receiver does not have them or does not accept them while streaming, and the gain while
/// the AGC applied after the request is on.
fn live_refusals(
    change: &Change,
    caps: &Capabilities,
    applied: &DeviceSettings,
) -> Vec<(&'static str, &'static str)> {
    const FIXED: &str = "it stays as the pipeline was built for";
    let mut refused = Vec::new();
    if change.frequency.is_some() {
        refused.push(("frequencyHz", FIXED));
    }
    if change.sample_rate.is_some() {
        refused.push(("sampleRateSps", FIXED));
    }
    if change.bandwidth.is_some() {
        refused.push(("bandwidthHz", FIXED));
    }
    let agc_after = change.agc.as_ref().unwrap_or(&applied.agc);
    for (present, field) in [
        (change.gain.is_some(), live::GAIN),
        (change.agc.is_some(), live::AGC),
        (change.bias_tee.is_some(), live::BIAS_TEE),
    ] {
        if let Some(reason) = present
            .then(|| live::refusal(field, caps, agc_after))
            .flatten()
        {
            refused.push((field, reason));
        }
    }
    refused
}

/// `POST /api/v1/sdr/devices/{id}/connect`: opens a detected device and owns it (the settings
/// stored for it are applied, with the Bias-T off). The detail after the command. Errors: `404
/// device.not_listed`, `409 device.already_connected`, `409 device.limit_reached`, the driver's
/// own (`sdr.device_busy`, `sdr.permission_denied`, …), `503 device.not_responding` when the
/// open does not finish within the open timeout (the device then becomes connected when it does;
/// read the detail).
pub(crate) async fn connect(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let body = tokio::task::spawn_blocking(move || {
        let device: &DeviceId = &id;
        services.connections().connect(device).map_err(failure)?;
        detail_body(&context, &services, &id).ok_or_else(detail_failure)
    })
    .await
    .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &body))
}

/// `POST /api/v1/sdr/devices/{id}/disconnect`: stops the stream, releases the device and cancels
/// a reconnection. Disconnecting a device nobody owns succeeds. Refused while a running pipeline
/// reads the device (`409 api.device_owned_by_pipeline`). The detail after the command.
pub(crate) async fn disconnect(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let body = tokio::task::spawn_blocking(move || {
        if !known(&context, &services, &id) {
            return Err(detail_failure());
        }
        refuse_when_owned(&context, &id)?;
        services.connections().disconnect(&id).map_err(failure)?;
        detail_body(&context, &services, &id).ok_or_else(detail_failure)
    })
    .await
    .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &body))
}

// ---- the request ------------------------------------------------------------------------------

/// A field that may be `null` (a value) or absent (no change).
#[allow(clippy::option_option)] // the serde idiom to tell `null` from absent
fn present<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

/// Body of the change: the fields to change; the others keep their value.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SettingsRequest {
    frequency_hz: Option<u64>,
    sample_rate_sps: Option<u64>,
    /// `null` lets the driver choose the bandwidth.
    #[serde(default, deserialize_with = "present")]
    #[allow(clippy::option_option)] // `null` (the driver chooses) is not the same as absent
    bandwidth_hz: Option<Option<u64>>,
    gain: Option<GainRequest>,
    agc: Option<AgcRequest>,
    bias_tee: Option<bool>,
}

/// The gain: exactly one of `overallDb`, `stages` or `preset` with `index`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct GainRequest {
    overall_db: Option<f32>,
    stages: Option<Vec<StageRequest>>,
    preset: Option<String>,
    index: Option<u32>,
}

/// One stage: its level in decibels (`db`) or its position (`index`).
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct StageRequest {
    stage: String,
    db: Option<f32>,
    index: Option<u32>,
}

/// The AGC: a mode of the capabilities, or `null` for off.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct AgcRequest {
    mode: Option<String>,
}

/// A change of the bandwidth.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BandwidthChange {
    /// Set this bandwidth.
    Set(Hertz),
    /// Let the driver choose.
    Auto,
}

impl BandwidthChange {
    fn value(self) -> Option<Hertz> {
        match self {
            Self::Set(hertz) => Some(hertz),
            Self::Auto => None,
        }
    }
}

/// The request as typed values.
#[derive(Debug)]
struct Change {
    frequency: Option<Hertz>,
    sample_rate: Option<SamplesPerSecond>,
    bandwidth: Option<BandwidthChange>,
    gain: Option<GainMode>,
    agc: Option<AgcSetting>,
    bias_tee: Option<bool>,
}

fn malformed() -> ApiFailure {
    ApiFailure::api(ApiError::MalformedBody)
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.chars().count() <= MAX_NAME
}

fn gain_mode(request: GainRequest) -> Result<GainMode, ApiFailure> {
    match request {
        GainRequest {
            overall_db: Some(db),
            stages: None,
            preset: None,
            index: None,
        } => Ok(GainMode::Overall(Decibels(db))),
        GainRequest {
            overall_db: None,
            stages: Some(stages),
            preset: None,
            index: None,
        } if !stages.is_empty() && stages.len() <= MAX_STAGES => stages
            .into_iter()
            .map(|stage| {
                let level = match (stage.db, stage.index) {
                    (Some(db), None) => GainLevel::Decibels(Decibels(db)),
                    (None, Some(index)) => GainLevel::Index(index),
                    _ => return Err(malformed()),
                };
                name_ok(&stage.stage)
                    .then_some(StageGain {
                        stage: stage.stage,
                        level,
                    })
                    .ok_or_else(malformed)
            })
            .collect::<Result<Vec<_>, _>>()
            .map(GainMode::Stages),
        GainRequest {
            overall_db: None,
            stages: None,
            preset: Some(name),
            index: Some(index),
        } if name_ok(&name) => Ok(GainMode::Preset { name, index }),
        _ => Err(malformed()),
    }
}

impl SettingsRequest {
    fn change(self) -> Result<Change, ApiFailure> {
        let change = Change {
            frequency: self.frequency_hz.map(Hertz),
            sample_rate: self.sample_rate_sps.map(SamplesPerSecond),
            bandwidth: self
                .bandwidth_hz
                .map(|b| b.map_or(BandwidthChange::Auto, |hz| BandwidthChange::Set(Hertz(hz)))),
            gain: self.gain.map(gain_mode).transpose()?,
            agc: self
                .agc
                .map(|agc| match agc.mode {
                    None => Ok(AgcSetting::Off),
                    Some(mode) if name_ok(&mode) => Ok(AgcSetting::Mode(mode)),
                    Some(_) => Err(malformed()),
                })
                .transpose()?,
            bias_tee: self.bias_tee,
        };
        // A request that changes nothing is not a request.
        if change.frequency.is_none()
            && change.sample_rate.is_none()
            && change.bandwidth.is_none()
            && change.gain.is_none()
            && change.agc.is_none()
            && change.bias_tee.is_none()
        {
            return Err(malformed());
        }
        Ok(change)
    }
}

// ---- the refusals -----------------------------------------------------------------------------

fn set_text<T: RangeValue + Display>(set: &ValueSet<T>) -> String {
    match set {
        ValueSet::List(values) => list_text(values.iter().map(ToString::to_string), values.len()),
        ValueSet::Ranges(ranges) => list_text(
            ranges.iter().map(|range| match range.step {
                Some(step) => format!("{} to {} in steps of {step}", range.min, range.max),
                None => format!("{} to {}", range.min, range.max),
            }),
            ranges.len(),
        ),
    }
}

fn list_text(items: impl Iterator<Item = String>, total: usize) -> String {
    let mut text = items.take(MAX_LISTED).collect::<Vec<_>>().join(", ");
    if total > MAX_LISTED {
        let _ = write!(text, ", and {} more", total - MAX_LISTED);
    }
    text
}

fn scale_text(scale: &GainScale) -> String {
    match scale {
        GainScale::Decibels(set) => set_text(set),
        GainScale::Index { max } => format!("positions 0 to {max}"),
    }
}

fn setting_kind_text(kind: &SettingKind) -> String {
    match kind {
        SettingKind::Bool => "on or off".to_owned(),
        SettingKind::Integer { min, max, step } => {
            format!("whole numbers {min} to {max} in steps of {step}")
        }
        SettingKind::Float { min, max } => format!("{min} to {max}"),
        SettingKind::Choice(choices) => choices.join(", "),
    }
}

fn accepted_text(accepted: &AcceptedValues) -> String {
    match accepted {
        AcceptedValues::Hertz(set) => set_text(set),
        AcceptedValues::SamplesPerSecond(set) => set_text(set),
        AcceptedValues::Decibels(set) => set_text(set),
        AcceptedValues::GainStage(scale) => scale_text(scale),
        AcceptedValues::Index { max } => format!("positions 0 to {max}"),
        AcceptedValues::Names(names) => names.join(", "),
        AcceptedValues::Formats(formats) => formats
            .iter()
            .map(|f| f.name())
            .collect::<Vec<_>>()
            .join(", "),
        AcceptedValues::Setting(kind) => setting_kind_text(kind),
    }
}

/// What the device refused and, when it says, what it accepts. Safe text: values of the
/// capabilities only.
fn refusal_text(error: &SdrHalError) -> String {
    let mut text = error.to_string();
    match error {
        SdrHalError::OutOfRange { accepted, .. } => {
            let _ = write!(text, " It accepts: {}.", accepted_text(accepted));
        }
        SdrHalError::Unsupported { feature, .. } => {
            let _ = write!(text, " The device has no {feature}.");
        }
        SdrHalError::InvalidState { reason, .. } => {
            let _ = write!(text, " Reason: {reason}.");
        }
        _ => {}
    }
    text
}

/// The API field a HAL setting name belongs to.
fn field_of(setting: &str, default: &'static str) -> &'static str {
    match setting {
        "frequency" => "frequencyHz",
        "sample_rate" => "sampleRateSps",
        "bandwidth" => "bandwidthHz",
        "agc" => "agc",
        "bias_tee" => "biasTee",
        _ => default,
    }
}

fn hal_field(error: &SdrHalError, default: &'static str) -> FieldError {
    let setting = match error {
        SdrHalError::OutOfRange { setting, .. } => field_of(setting, default),
        SdrHalError::Unsupported { feature, .. } => field_of(feature, default),
        _ => default,
    };
    FieldError {
        field: setting.to_owned(),
        code: error.code(),
        message: refusal_text(error),
    }
}

/// The failure of one or more fields the device refused: the first one is the error, every one
/// is listed in `fields`.
fn refusals(errors: Vec<(&'static str, SdrHalError)>) -> ApiFailure {
    let mut errors = errors.into_iter();
    let Some((field, first)) = errors.next() else {
        return ApiFailure::api(ApiError::Internal);
    };
    let mut core: swr_core::Error = first.clone().into();
    core = core.with_field(hal_field(&first, field));
    for (field, error) in errors {
        core = core.with_field(hal_field(&error, field));
    }
    ApiFailure::from(core)
}

/// The failure of a command the device manager refused or could not finish, with the field it
/// was about.
fn step_failure(field: &'static str, error: ConnectionError) -> ApiFailure {
    match error {
        ConnectionError::Driver(hal) => refusals(vec![(field, hal)]),
        other => {
            let message = other.to_string();
            let error_code = other.code();
            let core = swr_core::Error::from(other).with_field(FieldError {
                field: field.to_owned(),
                code: error_code,
                message,
            });
            ApiFailure::from(core)
        }
    }
}

fn required(fields: &[&'static str]) -> ApiFailure {
    let error = ApiError::FieldRequired;
    let mut core = swr_core::Error::new(
        "api",
        error.code(),
        error.class(),
        "The device was never configured: this request must give every field that configures it.",
    );
    for field in fields {
        core = core.with_field(FieldError {
            field: (*field).to_owned(),
            code: error.code(),
            message: "Needed to configure a device that was never configured.".to_owned(),
        });
    }
    ApiFailure::from(core)
}

// ---- the change -------------------------------------------------------------------------------

/// The first configuration of a device: every setting the operator did not give has its neutral
/// value (no bandwidth, AGC off, Bias-T off, the first sample format of the capabilities).
fn first_configuration(
    connections: &ConnectionManager,
    id: &DeviceId,
    caps: &Capabilities,
    change: &Change,
) -> Result<(), ApiFailure> {
    let mut missing = Vec::new();
    if change.frequency.is_none() {
        missing.push("frequencyHz");
    }
    if change.sample_rate.is_none() {
        missing.push("sampleRateSps");
    }
    if change.gain.is_none() {
        missing.push("gain");
    }
    let (Some(frequency), Some(sample_rate), Some(gain)) =
        (change.frequency, change.sample_rate, change.gain.clone())
    else {
        return Err(required(&missing));
    };
    let format = caps
        .formats
        .first()
        .map(|f| f.format)
        .ok_or_else(|| ApiFailure::api(ApiError::Internal))?;
    let settings = DeviceSettings {
        frequency,
        sample_rate,
        bandwidth: change.bandwidth.and_then(BandwidthChange::value),
        gain,
        agc: change.agc.clone().unwrap_or_default(),
        bias_tee: change.bias_tee.unwrap_or(false),
        format,
        device_settings: Vec::new(),
    };
    connections
        .configure(id, &settings)
        .map(|_| ())
        .map_err(|error| step_failure("settings", error))
}

/// The settings of the request that the device refuses with its capabilities and the state of its
/// stream, before anything is applied.
fn refused_fields(
    change: &Change,
    caps: &Capabilities,
    stream: StreamState,
) -> Vec<(&'static str, SdrHalError)> {
    let mut refused = Vec::new();
    let mut check = |field: &'static str, command: Command<'_>| {
        if let Err(error) = validate(command, caps, stream) {
            refused.push((field, error));
        }
    };
    if let Some(rate) = change.sample_rate {
        check("sampleRateSps", Command::SampleRate(rate));
    }
    if let Some(frequency) = change.frequency {
        check("frequencyHz", Command::Frequency(frequency));
    }
    // The bandwidths the device accepts depend on the sample rate: when the rate changes too,
    // the bandwidth is checked after it, against the capabilities then.
    if let (Some(bandwidth), None) = (change.bandwidth, change.sample_rate) {
        check("bandwidthHz", Command::Bandwidth(bandwidth.value()));
    }
    if let Some(gain) = &change.gain {
        check("gain", Command::Gain(gain));
    }
    if let Some(agc) = &change.agc {
        check("agc", Command::Agc(agc));
    }
    if let Some(enabled) = change.bias_tee {
        check("biasTee", Command::BiasTee(enabled));
    }
    refused
}

/// A change of some settings of a configured device: validated as a whole, then applied one by
/// one in the order sample rate, frequency, bandwidth, gain, AGC, Bias-T. A step the device then
/// fails stops the change: the steps before it stay applied, and the failure names the field.
fn partial_change(
    connections: &ConnectionManager,
    id: &DeviceId,
    caps: &Capabilities,
    stream: StreamState,
    change: &Change,
) -> Result<(), ApiFailure> {
    let refused = refused_fields(change, caps, stream);
    if !refused.is_empty() {
        return Err(refusals(refused));
    }
    if let Some(rate) = change.sample_rate {
        connections
            .set_sample_rate(id, rate)
            .map_err(|e| step_failure("sampleRateSps", e))?;
    }
    if let Some(frequency) = change.frequency {
        connections
            .set_frequency(id, frequency)
            .map_err(|e| step_failure("frequencyHz", e))?;
    }
    if let Some(bandwidth) = change.bandwidth {
        connections
            .set_bandwidth(id, bandwidth.value())
            .map_err(|e| step_failure("bandwidthHz", e))?;
    }
    if let Some(gain) = &change.gain {
        connections
            .set_gain(id, gain)
            .map_err(|e| step_failure("gain", e))?;
    }
    if let Some(agc) = &change.agc {
        connections
            .set_agc(id, agc)
            .map_err(|e| step_failure("agc", e))?;
    }
    if let Some(enabled) = change.bias_tee {
        connections
            .set_bias_tee(id, enabled)
            .map_err(|e| step_failure("biasTee", e))?;
    }
    Ok(())
}

/// Runs the change on an open device.
fn change_settings(
    context: &ApiContext,
    services: &SdrServices,
    id: &DeviceId,
    change: &Change,
) -> Result<DetailBody, ApiFailure> {
    if !known(context, services, id) {
        return Err(detail_failure());
    }
    let pipeline = owner(context, id);
    let connections = services.connections();
    let caps = match connections.capabilities(id) {
        Ok(caps) => caps,
        // A device a pipeline reads is open; any failure here is the ownership refusal.
        Err(_) if pipeline.is_some() => {
            return Err(owned_failure(pipeline.as_deref().unwrap_or_default()));
        }
        Err(error) => return Err(failure(error)),
    };
    let snapshot = connections.status(id).ok_or_else(|| {
        // The device was released between the two reads.
        failure(ConnectionError::NotConnected)
    })?;
    if let Some(pipeline) = &pipeline {
        // A device a pipeline reads was configured for it; one that was not is not configured
        // under the pipeline.
        let Some(applied) = snapshot.settings.as_ref() else {
            return Err(owned_failure(pipeline));
        };
        let refused = live_refusals(change, &caps, applied);
        if !refused.is_empty() {
            return Err(owned_change_failure(pipeline, &refused));
        }
    }
    if snapshot.settings.is_none() {
        first_configuration(connections, id, &caps, change)?;
    } else {
        let stream = if snapshot.state.lifecycle == Lifecycle::Streaming {
            StreamState::Streaming
        } else {
            StreamState::Stopped
        };
        partial_change(connections, id, &caps, stream, change)?;
    }
    detail_body(context, services, id).ok_or_else(detail_failure)
}

/// `PUT /api/v1/sdr/devices/{id}/settings` with `{"frequencyHz"?, "sampleRateSps"?,
/// "bandwidthHz"? (a number, or `null` for the driver's choice), "gain"? (`{"overallDb"}`,
/// `{"stages": [{"stage", "db" | "index"}]}` or `{"preset", "index"}`), "agc"? (`{"mode"}`, `null`
/// for off), "biasTee"?}`: changes the given settings of the open device and answers with the
/// detail after the change. A device that was never configured needs `frequencyHz`,
/// `sampleRateSps` and `gain` (the others take their neutral value). While a pipeline reads the
/// device, only `gain`, `agc` and `biasTee` are accepted, under the rule of [`super::live`]
/// (ADR-029). Errors: `404 device.not_listed`, `409 api.device_owned_by_pipeline` (names the
/// pipeline and, in `fields`, each refused field with the reason), `409
/// device.not_connected`, `503 device.reconnecting`, the refusals of the device with one entry
/// of `fields` per setting (`422 sdr.unsupported`, `400 sdr.out_of_range` with what it accepts,
/// `409 sdr.invalid_state` for a setting that cannot change while streaming), `400
/// api.field_required`, `503 device.not_responding` when the device does not answer in time.
pub(crate) async fn settings(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<SettingsRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let change = request.change()?;
    let body =
        tokio::task::spawn_blocking(move || change_settings(&context, &services, &id, &change))
            .await
            .map_err(internal)??;
    Ok(json_response(StatusCode::OK, &body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn parse(body: Value) -> Result<Change, ApiFailure> {
        serde_json::from_value::<SettingsRequest>(body)
            .map_err(|_| malformed())?
            .change()
    }

    #[test]
    fn a_request_names_what_changes_and_nothing_else() {
        let change = parse(json!({"frequencyHz": 137_100_000, "biasTee": true})).unwrap();
        assert_eq!(change.frequency, Some(Hertz(137_100_000)));
        assert_eq!(change.bias_tee, Some(true));
        assert!(change.sample_rate.is_none());
        assert!(change.bandwidth.is_none());
        assert!(change.gain.is_none());
        assert!(change.agc.is_none());
    }

    #[test]
    fn a_null_bandwidth_is_the_drivers_choice_and_an_absent_one_is_no_change() {
        let chosen = parse(json!({"bandwidthHz": null})).unwrap();
        assert_eq!(chosen.bandwidth, Some(BandwidthChange::Auto));
        let set = parse(json!({"bandwidthHz": 200_000})).unwrap();
        assert_eq!(set.bandwidth, Some(BandwidthChange::Set(Hertz(200_000))));
        assert!(parse(json!({})).is_err());
    }

    #[test]
    fn the_gain_has_exactly_one_form() {
        let overall = parse(json!({"gain": {"overallDb": 30.0}})).unwrap();
        assert_eq!(overall.gain, Some(GainMode::Overall(Decibels(30.0))));
        let stages = parse(json!({"gain": {"stages": [
            {"stage": "lna", "db": 10.0}, {"stage": "mixer", "index": 3}
        ]}}))
        .unwrap();
        assert_eq!(
            stages.gain,
            Some(GainMode::Stages(vec![
                StageGain {
                    stage: "lna".to_owned(),
                    level: GainLevel::Decibels(Decibels(10.0)),
                },
                StageGain {
                    stage: "mixer".to_owned(),
                    level: GainLevel::Index(3),
                },
            ]))
        );
        let preset = parse(json!({"gain": {"preset": "linearity", "index": 7}})).unwrap();
        assert_eq!(
            preset.gain,
            Some(GainMode::Preset {
                name: "linearity".to_owned(),
                index: 7
            })
        );
        for bad in [
            json!({"gain": {}}),
            json!({"gain": {"overallDb": 1.0, "preset": "p", "index": 1}}),
            json!({"gain": {"preset": "p"}}),
            json!({"gain": {"index": 1}}),
            json!({"gain": {"stages": []}}),
            json!({"gain": {"stages": [{"stage": "lna"}]}}),
            json!({"gain": {"stages": [{"stage": "lna", "db": 1.0, "index": 1}]}}),
            json!({"gain": {"stages": [{"stage": "", "db": 1.0}]}}),
            json!({"gain": {"overallDb": "loud"}}),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_agc_is_a_mode_or_off() {
        assert_eq!(
            parse(json!({"agc": {"mode": null}})).unwrap().agc,
            Some(AgcSetting::Off)
        );
        assert_eq!(
            parse(json!({"agc": {"mode": "hardware"}})).unwrap().agc,
            Some(AgcSetting::Mode("hardware".to_owned()))
        );
        assert!(parse(json!({"agc": {"mode": ""}})).is_err());
    }

    #[test]
    fn values_of_the_wrong_type_and_unknown_fields_are_malformed() {
        for bad in [
            json!({"frequencyHz": -1}),
            json!({"frequencyHz": "137"}),
            json!({"frequencyHz": 1.5}),
            json!({"sampleRateSps": null}),
            json!({"biasTee": "yes"}),
            json!({"unknown": 1}),
        ] {
            assert!(parse(bad.clone()).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_refusal_says_what_the_device_accepts() {
        let error = SdrHalError::OutOfRange {
            operation: swr_sdr_hal::contract::Operation::SetFrequency,
            setting: "frequency".to_owned(),
            accepted: AcceptedValues::Hertz(ValueSet::Ranges(vec![
                swr_sdr_hal::contract::ValueRange::continuous(
                    Hertz(24_000_000),
                    Hertz(1_766_000_000),
                ),
            ])),
        };
        let failure = refusals(vec![("frequencyHz", error)]);
        assert_eq!(failure.status(), StatusCode::BAD_REQUEST);
        assert_eq!(failure.error().code(), "sdr.out_of_range");
        let fields = failure.error().fields();
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].field, "frequencyHz");
        assert!(fields[0].message.contains("24000000 Hz to 1766000000 Hz"));
    }

    #[test]
    fn a_long_list_of_accepted_values_is_cut() {
        let set = ValueSet::List((0..20).map(|n| SamplesPerSecond(n * 1000)).collect());
        let text = set_text(&set);
        assert!(text.ends_with("and 12 more"), "{text}");
    }

    #[test]
    fn a_change_under_a_pipeline_names_the_pipeline_and_each_refused_field() {
        let failure = owned_change_failure(
            "main",
            &[
                ("frequencyHz", "it stays as the pipeline was built for"),
                ("gain", "the AGC is on and sets the gain itself"),
            ],
        );
        assert_eq!(failure.status(), StatusCode::CONFLICT);
        assert_eq!(failure.error().code(), "api.device_owned_by_pipeline");
        assert!(failure.error().message().contains("`main`"));
        let fields = failure.error().fields();
        assert_eq!(fields.len(), 2);
        assert_eq!(fields[0].field, "frequencyHz");
        assert_eq!(fields[1].field, "gain");
        assert!(fields[1].message.contains("AGC"));
    }

    #[test]
    fn the_refusal_of_an_owned_device_names_the_pipeline() {
        let failure = owned_failure("main");
        assert_eq!(failure.status(), StatusCode::CONFLICT);
        assert_eq!(failure.error().code(), "api.device_owned_by_pipeline");
        assert!(failure.error().message().contains("`main`"));
    }
}
