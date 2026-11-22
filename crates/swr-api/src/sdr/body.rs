// SPDX-License-Identifier: GPL-3.0-or-later

//! The JSON of the SDR resources: the device list and the capabilities, built from the types of
//! `swr-device` and `swr-sdr-hal`, which know no JSON. An unknown value is `null`, never a guess.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::Serialize;
use swr_config::SdrDevice;
use swr_device::{ConnectionManager, DeviceEntry, DeviceId, DeviceList, DeviceState, Lifecycle};
use swr_pipeline::{InstanceView, State as PipelineState};
use swr_sdr_hal::DriverId;
use swr_sdr_hal::contract::{
    BiasTeeSupport, Capabilities, GainScale, RangeValue, SettingKind, SettingValue, ValueSet,
};

use crate::system::format_time;

/// How many characters of a serial number the API shows, at most (the last ones).
const VISIBLE_SERIAL_CHARS: usize = 4;

/// The serial number with all but its last characters replaced by `*`. At most the last four
/// characters are shown, and never more than half of the serial, so a short serial hides most of
/// itself. The identifier of a device still carries the whole serial (it is the key of the
/// device's entry in the configuration): the masking covers the serial as displayed.
#[must_use]
pub(crate) fn mask_serial(serial: &str) -> String {
    let chars: Vec<char> = serial.chars().collect();
    let visible = VISIBLE_SERIAL_CHARS.min(chars.len() / 2);
    let hidden = chars.len() - visible;
    let mut masked = "*".repeat(hidden);
    masked.extend(&chars[hidden..]);
    masked
}

// ---- the device list --------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReasonBody {
    code: String,
    message: String,
}

impl ReasonBody {
    pub(crate) fn new(code: &str, message: &str) -> Self {
        Self {
            code: code.to_owned(),
            message: message.to_owned(),
        }
    }
}

/// Who may use a device now.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AvailabilityBody {
    /// `free` (listed, nobody owns it), `owned` (connecting, connected, streaming or being
    /// reconnected), `error` (the last open failed or the unit was lost) or `disconnected`
    /// (configured, not detected).
    state: &'static str,
    /// The life cycle of the device manager; `null` for a device that is not detected.
    lifecycle: Option<&'static str>,
    /// The standard state name (`Available`, `Initializing`, `Stopped`, `Running`, `Warning`,
    /// `Error`); `null` for a device that is not detected.
    standard_state: Option<&'static str>,
    reason: Option<ReasonBody>,
    /// The pipeline instance that reads the device, when one that is starting or running does.
    owner: Option<OwnerBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OwnerBody {
    pub(crate) pipeline: String,
    /// The settings that may change now while the pipeline reads the device (ADR-029): a subset
    /// of `gain`, `agc`, `biasTee`; empty when none may.
    pub(crate) live_settings: Vec<&'static str>,
}

/// One device of the list.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DeviceBody {
    id: String,
    driver: &'static str,
    /// `null` for a configured device that is not detected: the station keeps no description of
    /// a unit it does not see.
    manufacturer: Option<String>,
    model: Option<String>,
    /// Masked: see [`mask_serial`].
    serial: Option<String>,
    /// No driver reports a firmware version yet: always `null` (unknown).
    firmware: Option<String>,
    simulated: bool,
    /// Whether the identifier survives moving the unit to another port.
    stable_identifier: Option<bool>,
    detected: bool,
    configured: bool,
    availability: AvailabilityBody,
    /// Where the capabilities of the device come from: `live` (the device is open), `lastKnown`
    /// (read earlier, since the application started) or `unknown` (never read).
    capabilities: &'static str,
    /// Where a remote source is, its state and why it is not reachable (task 283); `null` for
    /// every device that is not a remote source.
    remote: Option<super::remote::RemoteBody>,
}

/// The state of one driver.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DriverBody {
    id: &'static str,
    state: &'static str,
    reason: Option<ReasonBody>,
    devices: usize,
    scan_postponed: bool,
}

/// `GET /api/v1/sdr/devices`, and the data of the `sdr.devices` channel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ListBody {
    revision: u64,
    last_scan: Option<String>,
    scan_interval_seconds: u64,
    devices: Vec<DeviceBody>,
    drivers: Vec<DriverBody>,
}

/// Everything the list is built from, taken once so that one answer is consistent.
pub(crate) struct ListSources<'a> {
    pub(crate) connections: &'a ConnectionManager,
    pub(crate) configured: &'a BTreeMap<String, SdrDevice>,
    pub(crate) pipelines: &'a [InstanceView],
}

pub(crate) fn reason_body(state: &DeviceState) -> Option<ReasonBody> {
    state.reason.as_ref().map(|reason| ReasonBody {
        code: reason.code().to_owned(),
        message: reason.message().to_owned(),
    })
}

/// The pipeline instance that is starting or running on this device.
pub(crate) fn owner_of(id: &str, pipelines: &[InstanceView]) -> Option<OwnerBody> {
    pipelines
        .iter()
        .find(|view| {
            view.spec.source == id
                && matches!(
                    view.state,
                    PipelineState::Initializing
                        | PipelineState::Running
                        | PipelineState::Warning(_)
                )
        })
        .map(|view| OwnerBody {
            pipeline: view.spec.name.clone(),
            live_settings: Vec::new(),
        })
}

fn capabilities_source(sources: &ListSources<'_>, id: &DeviceId, open: bool) -> &'static str {
    if open {
        "live"
    } else if sources.connections.cached_capabilities(id).is_some() {
        "lastKnown"
    } else {
        "unknown"
    }
}

fn detected(sources: &ListSources<'_>, entry: &DeviceEntry) -> DeviceBody {
    let id = &entry.id;
    let state = sources.connections.state(id);
    let lifecycle = state.as_ref().map_or(Lifecycle::Detected, |s| s.lifecycle);
    let standard = state.as_ref().map_or_else(
        || DeviceState::new(Lifecycle::Detected).standard(),
        DeviceState::standard,
    );
    let label = match lifecycle {
        Lifecycle::Detected => "free",
        Lifecycle::Failed | Lifecycle::Lost => "error",
        _ => "owned",
    };
    let open = matches!(lifecycle, Lifecycle::Connected | Lifecycle::Streaming);
    DeviceBody {
        id: id.as_str().to_owned(),
        driver: entry.descriptor.driver.as_str(),
        manufacturer: Some(entry.descriptor.manufacturer.clone()),
        model: Some(entry.descriptor.model.clone()),
        serial: entry.descriptor.serial.as_deref().map(mask_serial),
        firmware: None,
        simulated: entry.descriptor.simulated,
        stable_identifier: Some(entry.stable_identifier),
        detected: true,
        configured: sources.configured.contains_key(id.as_str()),
        availability: AvailabilityBody {
            state: label,
            lifecycle: Some(lifecycle.as_str()),
            standard_state: Some(standard.name()),
            reason: state.as_ref().and_then(reason_body),
            owner: owner_of(id.as_str(), sources.pipelines).map(|owner| OwnerBody {
                live_settings: super::live::of_device(sources.connections, id),
                ..owner
            }),
        },
        capabilities: capabilities_source(sources, id, open),
        remote: super::remote::remote_body(sources, entry),
    }
}

/// A configured device the scan does not list.
fn disconnected(sources: &ListSources<'_>, key: &str, id: &DeviceId) -> Option<DeviceBody> {
    let driver = DriverId::parse(key.split(':').next()?)?;
    Some(DeviceBody {
        id: key.to_owned(),
        driver: driver.as_str(),
        manufacturer: None,
        model: None,
        serial: key
            .split_once(":sn:")
            .map(|(_, serial)| mask_serial(&decode(serial))),
        firmware: None,
        simulated: driver == DriverId::Simulated,
        stable_identifier: None,
        detected: false,
        configured: true,
        availability: AvailabilityBody {
            state: "disconnected",
            lifecycle: None,
            standard_state: None,
            reason: None,
            owner: None,
        },
        capabilities: capabilities_source(sources, id, false),
        remote: None,
    })
}

/// The text of a percent-encoded serial (the inverse of the device identifier's encoding).
fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while let Some(&byte) = bytes.get(index) {
        let hex = |at: usize| {
            bytes
                .get(at)
                .and_then(|b| char::from(*b).to_digit(16))
                .and_then(|d| u8::try_from(d).ok())
        };
        if let (b'%', Some(high), Some(low)) = (byte, hex(index + 1), hex(index + 2)) {
            out.push(high << 4 | low);
            index += 3;
        } else {
            out.push(byte);
            index += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn status_of(state: &swr_core::StandardState) -> (&'static str, Option<ReasonBody>) {
    (
        state.name(),
        state.reason().map(|reason| ReasonBody {
            code: reason.code().to_owned(),
            message: reason.message().to_owned(),
        }),
    )
}

/// One device as the list shows it: detected, or configured and not detected; `None` for a device
/// that is neither.
pub(crate) fn device_body(
    list: &DeviceList,
    sources: &ListSources<'_>,
    id: &DeviceId,
) -> Option<DeviceBody> {
    if let Some(entry) = list.device(id) {
        return Some(detected(sources, entry));
    }
    sources
        .configured
        .contains_key(id.as_str())
        .then(|| disconnected(sources, id.as_str(), id))
        .flatten()
}

/// The list: the detected devices in the order of the device manager, then the configured devices
/// that are not detected, in the order of their identifiers.
pub(crate) fn list_body(
    list: &DeviceList,
    scan_interval_seconds: u64,
    sources: &ListSources<'_>,
) -> ListBody {
    let mut devices: Vec<DeviceBody> = list
        .devices
        .iter()
        .map(|entry| detected(sources, entry))
        .collect();
    for key in sources.configured.keys() {
        let Some(id) = DeviceId::parse(key) else {
            continue;
        };
        if list.device(&id).is_none() {
            devices.extend(disconnected(sources, key, &id));
        }
    }
    ListBody {
        revision: list.revision,
        last_scan: list.last_scan.map(format_time),
        scan_interval_seconds,
        devices,
        drivers: list
            .drivers
            .iter()
            .map(|driver| {
                let (state, reason) = status_of(&driver.state);
                DriverBody {
                    id: driver.id.as_str(),
                    state,
                    reason,
                    devices: driver.devices,
                    scan_postponed: driver.scan_postponed,
                }
            })
            .collect(),
    }
}

// ---- capabilities -----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RangeBody<T> {
    min: T,
    max: T,
    step: Option<T>,
}

/// Accepted values: a discrete list or ranges.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum ValueSetBody<T> {
    List { values: Vec<T> },
    Ranges { ranges: Vec<RangeBody<T>> },
}

fn value_set<T: RangeValue, N>(set: &ValueSet<T>, number: impl Fn(T) -> N) -> ValueSetBody<N> {
    match set {
        ValueSet::List(values) => ValueSetBody::List {
            values: values.iter().map(|v| number(*v)).collect(),
        },
        ValueSet::Ranges(ranges) => ValueSetBody::Ranges {
            ranges: ranges
                .iter()
                .map(|r| RangeBody {
                    min: number(r.min),
                    max: number(r.max),
                    step: r.step.map(&number),
                })
                .collect(),
        },
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum GainScaleBody {
    Decibels { values: ValueSetBody<f32> },
    Index { max: u32 },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GainStageBody {
    name: String,
    scale: GainScaleBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GainPresetBody {
    name: String,
    max_index: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GainBody {
    stages: Vec<GainStageBody>,
    overall: Option<ValueSetBody<f32>>,
    presets: Vec<GainPresetBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BiasTeeBody {
    supported: bool,
    /// Whether the driver reads the real state back; otherwise the state is the last commanded.
    readback: Option<bool>,
    voltage_mv: Option<u32>,
    max_current_ma: Option<u32>,
    limitations: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FormatBody {
    format: &'static str,
    resolution_bits: Option<u8>,
}

#[derive(Debug, Serialize)]
#[allow(clippy::struct_excessive_bools)] // one flag per setting, as the contract declares them
#[serde(rename_all = "camelCase")]
struct StreamingChangesBody {
    frequency: bool,
    sample_rate: bool,
    bandwidth: bool,
    gain: bool,
    agc: bool,
    bias_tee: bool,
}

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum SettingValueBody {
    Bool(bool),
    Integer(i64),
    Float(f64),
    Text(String),
}

impl From<&SettingValue> for SettingValueBody {
    fn from(value: &SettingValue) -> Self {
        match value {
            SettingValue::Bool(v) => Self::Bool(*v),
            SettingValue::Integer(v) => Self::Integer(*v),
            SettingValue::Float(v) => Self::Float(*v),
            SettingValue::Choice(v) => Self::Text(v.clone()),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeviceSettingBody {
    key: String,
    label: String,
    /// `bool`, `integer`, `float` or `choice`.
    kind: &'static str,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<i64>,
    choices: Vec<String>,
    default: SettingValueBody,
}

// The range of an integer setting is exact up to 2^53, far beyond any setting of a driver.
#[allow(clippy::cast_precision_loss)]
fn device_setting(descriptor: &swr_sdr_hal::contract::SettingDescriptor) -> DeviceSettingBody {
    let (kind, min, max, step, choices) = match &descriptor.kind {
        SettingKind::Bool => ("bool", None, None, None, Vec::new()),
        SettingKind::Integer { min, max, step } => (
            "integer",
            Some(*min as f64),
            Some(*max as f64),
            Some(*step),
            Vec::new(),
        ),
        SettingKind::Float { min, max } => ("float", Some(*min), Some(*max), None, Vec::new()),
        SettingKind::Choice(choices) => ("choice", None, None, None, choices.clone()),
    };
    DeviceSettingBody {
        key: descriptor.key.clone(),
        label: descriptor.label.clone(),
        kind,
        min,
        max,
        step,
        choices,
        default: SettingValueBody::from(&descriptor.default),
    }
}

/// The capabilities of a unit as the driver reported them.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CapabilitiesBody {
    revision: u32,
    frequencies: ValueSetBody<u64>,
    sample_rates: ValueSetBody<u64>,
    /// `null`: the bandwidth cannot be set.
    bandwidths: Option<ValueSetBody<u64>>,
    gain: GainBody,
    /// Empty: no AGC.
    agc_modes: Vec<String>,
    bias_tee: BiasTeeBody,
    temperature_sensor: bool,
    formats: Vec<FormatBody>,
    streaming_changes: StreamingChangesBody,
    device_settings: Vec<DeviceSettingBody>,
}

impl From<&Capabilities> for CapabilitiesBody {
    fn from(caps: &Capabilities) -> Self {
        let bias_tee = match &caps.bias_tee {
            BiasTeeSupport::Unsupported => BiasTeeBody {
                supported: false,
                readback: None,
                voltage_mv: None,
                max_current_ma: None,
                limitations: Vec::new(),
            },
            BiasTeeSupport::Supported {
                readback,
                voltage_mv,
                max_current_ma,
                limitations,
            } => BiasTeeBody {
                supported: true,
                readback: Some(*readback),
                voltage_mv: *voltage_mv,
                max_current_ma: *max_current_ma,
                limitations: limitations.clone(),
            },
        };
        Self {
            revision: caps.revision,
            frequencies: value_set(&caps.frequencies, |v| v.0),
            sample_rates: value_set(&caps.sample_rates, |v| v.0),
            bandwidths: caps.bandwidths.as_ref().map(|b| value_set(b, |v| v.0)),
            gain: GainBody {
                stages: caps
                    .gain
                    .stages
                    .iter()
                    .map(|stage| GainStageBody {
                        name: stage.name.clone(),
                        scale: match &stage.scale {
                            GainScale::Decibels(set) => GainScaleBody::Decibels {
                                values: value_set(set, |v| v.0),
                            },
                            GainScale::Index { max } => GainScaleBody::Index { max: *max },
                        },
                    })
                    .collect(),
                overall: caps.gain.overall.as_ref().map(|o| value_set(o, |v| v.0)),
                presets: caps
                    .gain
                    .presets
                    .iter()
                    .map(|p| GainPresetBody {
                        name: p.name.clone(),
                        max_index: p.max_index,
                    })
                    .collect(),
            },
            agc_modes: caps.agc_modes.clone(),
            bias_tee,
            temperature_sensor: caps.temperature_sensor,
            formats: caps
                .formats
                .iter()
                .map(|f| FormatBody {
                    format: f.format.name(),
                    resolution_bits: f.resolution_bits,
                })
                .collect(),
            streaming_changes: StreamingChangesBody {
                frequency: caps.streaming_changes.frequency,
                sample_rate: caps.streaming_changes.sample_rate,
                bandwidth: caps.streaming_changes.bandwidth,
                gain: caps.streaming_changes.gain,
                agc: caps.streaming_changes.agc,
                bias_tee: caps.streaming_changes.bias_tee,
            },
            device_settings: caps.device_settings.iter().map(device_setting).collect(),
        }
    }
}

/// Where the capabilities in an answer were read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// From the open device, now.
    Live,
    /// By opening the device briefly, now.
    Probed,
    /// Read earlier and kept since the application started.
    LastKnown,
    /// Never read.
    Unknown,
}

impl Source {
    fn name(self) -> &'static str {
        match self {
            Self::Live => "live",
            Self::Probed => "probed",
            Self::LastKnown => "lastKnown",
            Self::Unknown => "unknown",
        }
    }
}

/// `GET /api/v1/sdr/devices/{id}/capabilities` and the probe.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CapabilitiesAnswer {
    device: String,
    source: &'static str,
    observed_at: Option<String>,
    /// `null` when the capabilities were never read: nothing is guessed from the model.
    capabilities: Option<CapabilitiesBody>,
}

impl CapabilitiesAnswer {
    /// The answer for `device`; `read` is what was read and when.
    pub(crate) fn new(
        device: &DeviceId,
        source: Source,
        read: Option<(&Capabilities, SystemTime)>,
    ) -> Self {
        Self {
            device: device.as_str().to_owned(),
            source: source.name(),
            observed_at: read.map(|(_, at)| format_time(at)),
            capabilities: read.map(|(capabilities, _)| CapabilitiesBody::from(capabilities)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_serial_shows_at_most_its_last_four_characters() {
        assert_eq!(mask_serial("A74068C82F6B6D5F"), "************6D5F");
        assert_eq!(mask_serial("00000001"), "****0001");
    }

    #[test]
    fn a_short_serial_hides_at_least_half_of_itself() {
        assert_eq!(mask_serial("ABCDEF"), "***DEF");
        assert_eq!(mask_serial("AB"), "*B");
        assert_eq!(mask_serial("A"), "*");
        assert_eq!(mask_serial(""), "");
    }

    #[test]
    fn the_mask_never_shows_the_start_of_the_serial() {
        let serial = "SECRET-SERIAL-1234";
        let masked = mask_serial(serial);
        assert_eq!(masked.chars().count(), serial.chars().count());
        assert!(!masked.contains("SECRET"));
    }

    fn view(name: &str, source: &str, state: PipelineState) -> InstanceView {
        InstanceView {
            spec: swr_pipeline::InstanceSpec {
                name: name.to_owned(),
                plugin: "p".to_owned(),
                pipeline: "p".to_owned(),
                source: source.to_owned(),
                satellite: None,
                parameters: swr_pipeline::StageValues::new(),
                autostart: false,
            },
            state,
            since: SystemTime::UNIX_EPOCH,
            stage_states: Vec::new(),
            stages: Vec::new(),
            last_error: None,
            history: Vec::new(),
            restart_needed: false,
        }
    }

    #[test]
    fn the_owner_is_the_pipeline_that_reads_the_device_while_it_starts_or_runs() {
        let views = [
            view("idle", "airspy:sn:A", PipelineState::Available),
            view("stopped", "airspy:sn:A", PipelineState::Stopped),
            view("elsewhere", "airspy:sn:B", PipelineState::Running),
            view("main", "airspy:sn:A", PipelineState::Running),
        ];
        let owner = owner_of("airspy:sn:A", &views).unwrap();
        assert_eq!(owner.pipeline, "main");
        let starting = [view("boot", "airspy:sn:A", PipelineState::Initializing)];
        assert_eq!(owner_of("airspy:sn:A", &starting).unwrap().pipeline, "boot");
        assert!(owner_of("airspy:sn:A", &views[..3]).is_none());
        assert!(owner_of("airspy:sn:C", &views).is_none());
    }

    #[test]
    fn percent_encoded_serials_are_decoded_before_masking() {
        assert_eq!(decode("AB%20CD"), "AB CD");
        assert_eq!(decode("50%"), "50%");
        assert_eq!(decode("%zz"), "%zz");
    }
}
