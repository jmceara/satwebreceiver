// SPDX-License-Identifier: GPL-3.0-or-later

//! The status of an SDR device (task 159): its state, the settings applied, the counters of its
//! stream, the sample loss and the temperature the unit reports, and the Bias-T. Read from what
//! the device manager keeps (the last snapshot of the open device, refreshed at the status
//! interval): it never waits for a device. A value that is not known is `null`, never a guess; a
//! feature the unit does not have says so.
//!
//! The `sdr.status` channel publishes the status of every device the manager owns.

use std::time::{Instant, SystemTime};

use serde::Serialize;
use swr_core::{ChannelEvent, ShutdownSignal};
use swr_device::{
    BiasTeeCapability, BiasTeeReading, BiasTeeStatus, ConnectionManager, DeviceId, StatusSnapshot,
    StreamStats,
};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSettings, GainLevel, GainMode, LossCounter, LossOrigin, SettingValue,
};

use super::SdrServices;
use super::body::{ReasonBody, reason_body};
use crate::system::ApiContext;
use crate::ws::SDR_STATUS_CHANNEL;

/// Name of the event in the data of the channel.
const EVENT: &str = "statusChanged";

/// The state of a device in the device manager.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody {
    /// `null` for a configured device that is not detected.
    lifecycle: Option<&'static str>,
    standard_state: Option<&'static str>,
    reason: Option<ReasonBody>,
}

/// One gain stage: its level in decibels or, for a stage without a decibel scale, its position.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StageLevelBody {
    stage: String,
    db: Option<f32>,
    index: Option<u32>,
}

/// The gain in the shape of the request: exactly one of the three forms.
#[derive(Debug, Serialize)]
#[serde(untagged)]
enum GainSettingBody {
    Overall {
        #[serde(rename = "overallDb")]
        overall_db: f32,
    },
    Stages {
        stages: Vec<StageLevelBody>,
    },
    Preset {
        preset: String,
        index: u32,
    },
}

#[derive(Debug, Serialize)]
struct AgcBody {
    /// `null`: the AGC is off.
    mode: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum ValueBody {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
}

#[derive(Debug, Serialize)]
struct DeviceSettingValueBody {
    key: String,
    value: ValueBody,
}

/// The settings the driver reports as applied, with their units in the names.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SettingsBody {
    frequency_hz: u64,
    sample_rate_sps: u64,
    /// `null`: the driver chooses, or the unit has no bandwidth setting.
    bandwidth_hz: Option<u64>,
    gain: GainSettingBody,
    agc: AgcBody,
    bias_tee: bool,
    format: &'static str,
    device_settings: Vec<DeviceSettingValueBody>,
}

impl From<&DeviceSettings> for SettingsBody {
    fn from(settings: &DeviceSettings) -> Self {
        let gain = match &settings.gain {
            GainMode::Overall(db) => GainSettingBody::Overall { overall_db: db.0 },
            GainMode::Stages(stages) => GainSettingBody::Stages {
                stages: stages
                    .iter()
                    .map(|stage| match stage.level {
                        GainLevel::Decibels(db) => StageLevelBody {
                            stage: stage.stage.clone(),
                            db: Some(db.0),
                            index: None,
                        },
                        GainLevel::Index(index) => StageLevelBody {
                            stage: stage.stage.clone(),
                            db: None,
                            index: Some(index),
                        },
                    })
                    .collect(),
            },
            GainMode::Preset { name, index } => GainSettingBody::Preset {
                preset: name.clone(),
                index: *index,
            },
        };
        Self {
            frequency_hz: settings.frequency.0,
            sample_rate_sps: settings.sample_rate.0,
            bandwidth_hz: settings.bandwidth.map(|b| b.0),
            gain,
            agc: AgcBody {
                mode: match &settings.agc {
                    AgcSetting::Off => None,
                    AgcSetting::Mode(mode) => Some(mode.clone()),
                },
            },
            bias_tee: settings.bias_tee,
            format: settings.format.name(),
            device_settings: settings
                .device_settings
                .iter()
                .map(|setting| DeviceSettingValueBody {
                    key: setting.key.clone(),
                    value: match &setting.value {
                        SettingValue::Bool(v) => ValueBody::Bool(*v),
                        SettingValue::Integer(v) => ValueBody::Integer(*v),
                        SettingValue::Float(v) => ValueBody::Float(*v),
                        SettingValue::Choice(v) => ValueBody::Text(v.clone()),
                    },
                })
                .collect(),
        }
    }
}

/// The counters of the acquisition stage since the device was connected.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StreamBody {
    blocks: u64,
    samples: u64,
    /// Samples lost as the driver counts them, when it counts them.
    samples_lost: u64,
    discontinuities: u64,
    interruptions: u64,
    retunes: u64,
    exhausted_blocks: u64,
    exhausted_samples: u64,
    timing_gaps: u64,
    /// An estimate from the timestamps of the driver.
    timing_lost_samples: u64,
    read_timeouts: u64,
    /// `null` before the second snapshot.
    throughput_sps: Option<f64>,
}

impl From<&StreamStats> for StreamBody {
    fn from(stats: &StreamStats) -> Self {
        Self {
            blocks: stats.blocks,
            samples: stats.samples,
            samples_lost: stats.samples_lost,
            discontinuities: stats.discontinuities,
            interruptions: stats.interruptions,
            retunes: stats.retunes,
            exhausted_blocks: stats.exhausted_blocks,
            exhausted_samples: stats.exhausted_samples,
            timing_gaps: stats.timing_gaps,
            timing_lost_samples: stats.timing_lost_samples,
            read_timeouts: stats.read_timeouts,
            throughput_sps: stats.throughput,
        }
    }
}

/// One loss counter of the driver.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LossBody {
    /// `reportedByLibrary`, `detectedByDriver` or `notObservable`.
    origin: &'static str,
    events: Option<u64>,
    samples: Option<u64>,
}

impl From<&LossCounter> for LossBody {
    fn from(counter: &LossCounter) -> Self {
        Self {
            origin: match counter.origin {
                LossOrigin::ReportedByLibrary => "reportedByLibrary",
                LossOrigin::DetectedByDriver => "detectedByDriver",
                LossOrigin::NotObservable => "notObservable",
            },
            events: counter.events,
            samples: counter.samples,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TemperatureBody {
    /// Whether the unit has a temperature sensor; `null` while its capabilities were never read.
    supported: Option<bool>,
    /// The last reading, in degrees Celsius; `null` without a sensor or a reading.
    value_c: Option<f32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BiasTeeStateBody {
    /// `supported`, `unsupported` (the unit has no controllable Bias-T) or `unknown` (the device
    /// is not open).
    support: &'static str,
    /// `null` unless the state is known.
    enabled: Option<bool>,
    /// `read_back` or `commanded` (the unit cannot report it, so the last command is shown).
    provenance: Option<&'static str>,
    /// The operator's choice kept in the configuration.
    stored_choice: bool,
}

impl From<&BiasTeeStatus> for BiasTeeStateBody {
    fn from(status: &BiasTeeStatus) -> Self {
        let (enabled, provenance) = match status.reading {
            BiasTeeReading::Known {
                enabled,
                provenance,
            } => (Some(enabled), Some(provenance.as_str())),
            BiasTeeReading::Absent | BiasTeeReading::Unknown => (None, None),
        };
        Self {
            support: match &status.capability {
                BiasTeeCapability::Supported(_) => "supported",
                BiasTeeCapability::Unsupported => "unsupported",
                BiasTeeCapability::Unknown => "unknown",
            },
            enabled,
            provenance,
            stored_choice: status.choice,
        }
    }
}

/// `GET /api/v1/sdr/devices/{id}/status`, `status` of the detail and an element of the
/// `sdr.status` channel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct StatusBody {
    device: String,
    state: StateBody,
    /// The settings applied; `null` while the device is not open or was never configured.
    settings: Option<SettingsBody>,
    /// `null` while the device is not owned.
    stream: Option<StreamBody>,
    /// The counters of the driver (one per origin); `null` before the driver's status was read.
    sample_loss: Option<Vec<LossBody>>,
    temperature: TemperatureBody,
    bias_tee: BiasTeeStateBody,
    reconnect_attempts: u32,
    /// The last error of a device operation since it was opened.
    last_error: Option<ReasonBody>,
    /// `true` while another client controls the receiver (a SpyServer): the settings shown are
    /// the server's and every setting command is refused with `sdr.read_only`. Always `false`
    /// for a unit on USB.
    read_only: bool,
    /// The remote part (task 283); `null` for a device that is not a remote source.
    remote: Option<super::remote::RemoteStatusBody>,
}

/// The gain the open device reports as applied, as compact JSON in the form of `settings.gain`
/// (task 260, kept with an alignment log entry); `None` while the device is not open or was never
/// configured.
pub(crate) fn applied_gain(connections: &ConnectionManager, id: &DeviceId) -> Option<String> {
    let snapshot = connections.status(id)?;
    let settings = snapshot.settings.as_ref()?;
    serde_json::to_string(&SettingsBody::from(settings).gain).ok()
}

/// The live settings of ADR-029 in `settings` (task 262), each as compact JSON in the form of the
/// status: `gain` as `settings.gain`, `agc` as `settings.agc` (`{"mode": …}`), `biasTee` as
/// `true` or `false`, in that order. What the reception history keeps for each change.
#[must_use]
pub fn live_setting_values(settings: &DeviceSettings) -> [(&'static str, String); 3] {
    let body = SettingsBody::from(settings);
    let json = |value: serde_json::Result<String>| value.unwrap_or_else(|_| "null".to_owned());
    [
        (super::live::GAIN, json(serde_json::to_string(&body.gain))),
        (super::live::AGC, json(serde_json::to_string(&body.agc))),
        (super::live::BIAS_TEE, body.bias_tee.to_string()),
    ]
}

/// The status of a device the device manager knows, detected or owned. `lifecycle` and the
/// state come from the manager; a device that is neither detected nor owned has no state.
pub(crate) fn status_body(connections: &ConnectionManager, id: &DeviceId) -> StatusBody {
    let state = connections.state(id);
    let snapshot: Option<StatusSnapshot> = connections.status(id);
    let bias_tee = connections
        .bias_tee(id)
        .unwrap_or_else(|| BiasTeeStatus::unknown(false));
    let sensor = connections
        .cached_capabilities(id)
        .map(|cached| cached.capabilities.temperature_sensor);
    let driver = snapshot.as_ref().and_then(|s| s.device.as_ref());
    StatusBody {
        device: id.as_str().to_owned(),
        state: StateBody {
            lifecycle: state.as_ref().map(|s| s.lifecycle.as_str()),
            standard_state: state.as_ref().map(|s| s.standard().name()),
            reason: state.as_ref().and_then(reason_body),
        },
        settings: snapshot
            .as_ref()
            .and_then(|s| s.settings.as_ref())
            .map(SettingsBody::from),
        stream: snapshot.as_ref().map(|s| StreamBody::from(&s.stream)),
        sample_loss: driver.map(|d| d.sample_loss.iter().map(LossBody::from).collect()),
        temperature: TemperatureBody {
            supported: sensor,
            value_c: driver
                .and_then(|d| d.temperature)
                .map(|reading| reading.value.0),
        },
        bias_tee: BiasTeeStateBody::from(&bias_tee),
        reconnect_attempts: snapshot.as_ref().map_or(0, |s| s.reconnect_attempts),
        last_error: driver
            .and_then(|d| d.last_error.as_ref())
            .map(|error| ReasonBody::new(error.code(), &error.to_string())),
        read_only: driver.is_some_and(|d| d.read_only),
        remote: super::remote::remote_status(connections, id, received_bytes(snapshot.as_ref())),
    }
}

/// Bytes per second a stream delivers: its samples per second times the bytes of a sample of the
/// format the device applies; `None` while either is not known.
fn received_bytes(snapshot: Option<&StatusSnapshot>) -> Option<f64> {
    let snapshot = snapshot?;
    let samples = snapshot.stream.throughput?;
    let format = snapshot.settings.as_ref()?.format;
    // `usize` to `f64` of a number of at most 8.
    #[allow(clippy::cast_precision_loss)]
    Some(samples * format.bytes_per_sample() as f64)
}

/// The data of `sdr.status`: the status of every device the manager owns.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangedBody {
    event: &'static str,
    devices: Vec<StatusBody>,
}

fn publish_once(context: &ApiContext, services: &SdrServices) {
    let connections = services.connections();
    let body = ChangedBody {
        event: EVENT,
        devices: connections
            .connected()
            .iter()
            .map(|id| status_body(connections, id))
            .collect(),
    };
    if let Ok(data) = serde_json::to_string(&body) {
        context.event_bus().publish(ChannelEvent::new(
            SDR_STATUS_CHANNEL,
            SystemTime::now(),
            data,
        ));
    }
}

/// Publishes `sdr.status` until `shutdown` triggers: first the status as it is, then after each
/// periodic snapshot of an owned device and each change of a device (state, settings,
/// capabilities). Everything that arrives within the interface update interval becomes one
/// message, so the rate is bounded however many devices report.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.sdr().cloned() else {
        return;
    };
    let connections = services.connections().clone();
    let snapshots = connections.snapshots().subscribe(64);
    let events = connections.events().subscribe(64);
    let min_gap = context.interface_update_interval();
    loop {
        publish_once(&context, &services);
        let published = Instant::now();
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = snapshots.recv() => if delivery.is_none() { return },
            delivery = events.recv() => if delivery.is_none() { return },
        }
        let wait = min_gap.saturating_sub(published.elapsed());
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(wait) => {}
        }
        while snapshots.try_recv().is_some() {}
        while events.try_recv().is_some() {}
    }
}
