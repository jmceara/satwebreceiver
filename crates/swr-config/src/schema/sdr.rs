// SPDX-License-Identifier: GPL-3.0-or-later

//! `sdr` section: how the device manager discovers receivers (task 037) and connects them
//! (task 038): the limit of connected devices and one entry per device (connect at startup,
//! reconnection policy, last applied settings).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Map, Value};

use super::remote_sources::{
    SdrRemoteIdentity, SdrRemoteSource, is_remote_device_id, remote_identity_from_value,
};

/// Default interval between two automatic device scans, in seconds.
pub const DEFAULT_SCAN_INTERVAL_SECONDS: u64 = 3;
/// Shortest accepted scan interval, in seconds.
pub const MIN_SCAN_INTERVAL_SECONDS: u64 = 1;
/// Longest accepted scan interval, in seconds.
pub const MAX_SCAN_INTERVAL_SECONDS: u64 = 60;
/// Default limit of simultaneously connected devices.
pub const DEFAULT_MAX_CONNECTED_DEVICES: u64 = 1;
/// Highest accepted limit of simultaneously connected devices.
pub const MAX_CONNECTED_DEVICES: u64 = 8;
/// Most device entries in `sdr.devices`.
pub const MAX_DEVICE_ENTRIES: usize = 64;
/// Longest device identifier accepted as a key of `sdr.devices`, in bytes.
pub const MAX_DEVICE_ID_BYTES: usize = 256;
/// Shortest reconnection interval, in milliseconds.
pub const MIN_RECONNECT_INTERVAL_MS: u64 = 100;
/// Longest reconnection interval, in milliseconds.
pub const MAX_RECONNECT_INTERVAL_MS: u64 = 600_000;
/// Default first reconnection interval, in milliseconds.
pub const DEFAULT_RECONNECT_INITIAL_MS: u64 = 1_000;
/// Default longest reconnection interval, in milliseconds.
pub const DEFAULT_RECONNECT_MAX_MS: u64 = 30_000;
/// Most device-specific settings stored for one device.
pub const MAX_DEVICE_SETTINGS: usize = 64;
/// Longest stage, preset, AGC mode or setting name, and longest choice, in bytes.
pub const MAX_SETTING_NAME_BYTES: usize = 64;
/// Sample formats accepted in stored settings.
pub const SAMPLE_FORMATS: &[&str] = &["cu8", "cs16", "cf32"];
/// Most raw files declared in `sdr.playbackFiles`.
pub const MAX_PLAYBACK_FILES: usize = 64;
/// Longest path of a declared raw file, in bytes.
pub const MAX_PLAYBACK_PATH_BYTES: usize = 4096;
/// Longest name of a declared raw file, in bytes.
pub const MAX_PLAYBACK_NAME_BYTES: usize = 128;
/// Highest sample rate of a declared raw file, in samples per second.
pub const MAX_PLAYBACK_SAMPLE_RATE: u64 = 1_000_000_000;
/// Highest center frequency of a declared raw file, in hertz.
pub const MAX_PLAYBACK_FREQUENCY_HZ: u64 = 40_000_000_000;

/// `sdr` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sdr {
    /// Interval between two automatic scans for plugged and removed devices, in seconds
    /// ([`MIN_SCAN_INTERVAL_SECONDS`] to [`MAX_SCAN_INTERVAL_SECONDS`]).
    pub scan_interval_seconds: u64,
    /// Whether the units of the simulated driver are listed (demonstration and tests). Off by
    /// default: a simulated unit is never shown unless the operator asks for it.
    pub simulated_devices_enabled: bool,
    /// Limit of simultaneously connected devices (1 to [`MAX_CONNECTED_DEVICES`]).
    pub max_connected_devices: u64,
    /// One entry per device identifier (`<driver>:sn:<serial>`, `<driver>:path:<path>` or, for a
    /// remote source, `<driver>:net:<source id>`). A remote identifier's entry is written without
    /// `reconnect`: its policy lives in [`Sdr::remote_sources`].
    #[serde(serialize_with = "serialize_devices")]
    pub devices: BTreeMap<String, SdrDevice>,
    /// Third-party raw IQ files (no `SigMF` metadata) offered to the IQ file source, by name
    /// (`docs/user-guide/iq-recording.md`, task 198). Read at startup.
    pub playback_files: BTreeMap<String, SdrPlaybackFile>,
    /// Receivers served over the network (task 280, ADR-034), at most
    /// [`super::MAX_REMOTE_SOURCES`].
    pub remote_sources: Vec<SdrRemoteSource>,
}

/// Writes `sdr.devices`, leaving `reconnect` out of the entries of remote identifiers.
fn serialize_devices<S: Serializer>(
    devices: &BTreeMap<String, SdrDevice>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::SerializeMap;
    let mut map = serializer.serialize_map(Some(devices.len()))?;
    for (id, entry) in devices {
        map.serialize_entry(
            id,
            &DeviceView {
                entry,
                remote: is_remote_device_id(id),
            },
        )?;
    }
    map.end()
}

/// One entry of `sdr.devices` as written.
struct DeviceView<'a> {
    entry: &'a SdrDevice,
    remote: bool,
}

impl Serialize for DeviceView<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let e = self.entry;
        let mut out = serializer.serialize_struct("SdrDevice", 6)?;
        out.serialize_field("connectAtStartup", &e.connect_at_startup)?;
        if self.remote {
            out.skip_field("reconnect")?;
        } else {
            out.serialize_field("reconnect", &e.reconnect)?;
        }
        out.serialize_field("settings", &e.settings)?;
        out.serialize_field("biasTee", &e.bias_tee)?;
        out.serialize_field("recordAtStartup", &e.record_at_startup)?;
        if let Some(identity) = &e.remote_identity {
            out.serialize_field("remoteIdentity", identity)?;
        } else {
            out.skip_field("remoteIdentity")?;
        }
        out.end()
    }
}

/// A raw interleaved IQ file declared for playback.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrPlaybackFile {
    /// Path, absolute or relative to the data directory. The IQ file source plays it only inside
    /// the recordings or the playback directory.
    pub path: String,
    /// Sample format: `cu8`, `cs16` or `cf32`.
    pub format: String,
    /// Sample rate, in samples per second.
    pub sample_rate: u64,
    /// Center frequency the file was recorded at, in hertz.
    pub frequency_hz: u64,
}

impl Default for Sdr {
    fn default() -> Self {
        Self {
            scan_interval_seconds: DEFAULT_SCAN_INTERVAL_SECONDS,
            simulated_devices_enabled: false,
            max_connected_devices: DEFAULT_MAX_CONNECTED_DEVICES,
            devices: BTreeMap::new(),
            playback_files: BTreeMap::new(),
            remote_sources: Vec::new(),
        }
    }
}

/// The entry of one device.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrDevice {
    /// Connect the device when the application starts (once it is listed).
    pub connect_at_startup: bool,
    /// Automatic reconnection after an unexpected disconnection.
    pub reconnect: SdrReconnect,
    /// Last settings applied, re-applied when the device opens; `null` until the first one. The
    /// Bias-T is not part of them: it has its own option, [`SdrDevice::bias_tee`].
    pub settings: Option<SdrDeviceSettings>,
    /// The operator's Bias-T choice for this device: `true` powers the antenna input when the
    /// device connects (and reconnects), on a unit that has a Bias-T. `false` by default and
    /// for every new device; written only after an explicit operator command
    /// (`docs/modules/swr-device.md#bias-t-policy`).
    pub bias_tee: bool,
    /// Start an IQ recording of the device when the application starts, once it is connected
    /// (task 064, `docs/user-guide/iq-recording.md`). `false` by default.
    pub record_at_startup: bool,
    /// For a remote source: the last server identity seen, written only when it changes
    /// (ADR-034 decision 3). Absent for a device on USB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_identity: Option<SdrRemoteIdentity>,
}

/// Reconnection policy of one device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrReconnect {
    /// Whether the device is reconnected automatically.
    pub enabled: bool,
    /// Wait before the first attempt, in milliseconds; doubled after each failure.
    pub initial_interval_ms: u64,
    /// Longest wait between two attempts, in milliseconds (not below the initial one).
    pub max_interval_ms: u64,
}

impl Default for SdrReconnect {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_interval_ms: DEFAULT_RECONNECT_INITIAL_MS,
            max_interval_ms: DEFAULT_RECONNECT_MAX_MS,
        }
    }
}

/// A finite real number, compared by its bits so that the document keeps `Eq`.
#[derive(Debug, Clone, Copy, Deserialize)]
pub struct Real(pub f64);

impl PartialEq for Real {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Real {}

impl Serialize for Real {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_f64(self.0)
    }
}

/// Settings applied to a device, as stored. Values are those of the SDR-HAL device contract
/// (`docs/modules/swr-sdr-hal.md#types`); the device decides what it accepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrDeviceSettings {
    /// Center frequency, in hertz.
    pub frequency_hz: u64,
    /// Sample rate, in samples per second.
    pub sample_rate: u64,
    /// Analog bandwidth in hertz; `null` lets the driver choose.
    pub bandwidth_hz: Option<u64>,
    /// Gain.
    pub gain: SdrGain,
    /// AGC mode; `null` is off.
    pub agc: Option<String>,
    /// Sample format of the stream: `cu8`, `cs16` or `cf32`.
    pub format: String,
    /// Device-specific settings by key.
    pub device_settings: BTreeMap<String, SdrSettingValue>,
}

/// Stored gain: `{"mode": "overall", "db": …}`, `{"mode": "stages", "stages": […]}` or
/// `{"mode": "preset", "name": …, "index": …}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "mode")]
pub enum SdrGain {
    /// One overall gain in decibels.
    Overall {
        /// Gain in decibels.
        db: Real,
    },
    /// Named stages.
    Stages {
        /// Level of each stage.
        stages: Vec<SdrStageGain>,
    },
    /// A preset at an index.
    Preset {
        /// Preset name.
        name: String,
        /// Position in the preset.
        index: u32,
    },
}

/// Level of one stage: `{"stage": …, "db": …}` or `{"stage": …, "index": …}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SdrStageGain {
    /// Stage name.
    pub stage: String,
    /// Level in decibels, or `None` for an index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub db: Option<Real>,
    /// Level as an index, or `None` for decibels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<u32>,
}

/// Value of a device-specific setting: `true`/`false`, an integer, a real or a choice text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SdrSettingValue {
    /// On or off.
    Bool(bool),
    /// A whole number.
    Integer(i64),
    /// A real number (written with a decimal point).
    Float(Real),
    /// One of the choices of the setting.
    Choice(String),
}

/// The entries of `sdr.devices` from a value that passed validation; `None` when it does not have
/// the expected shape.
pub(crate) fn devices_from_value(value: &Value) -> Option<BTreeMap<String, SdrDevice>> {
    value
        .as_object()?
        .iter()
        .map(|(id, entry)| Some((id.clone(), device_from_value(entry.as_object()?)?)))
        .collect()
}

/// The entries of `sdr.playbackFiles` from a value that passed validation; `None` when it does not
/// have the expected shape.
pub(crate) fn playback_files_from_value(
    value: &Value,
) -> Option<BTreeMap<String, SdrPlaybackFile>> {
    value
        .as_object()?
        .iter()
        .map(|(name, entry)| {
            let entry = entry.as_object()?;
            Some((
                name.clone(),
                SdrPlaybackFile {
                    path: entry.get("path")?.as_str()?.to_owned(),
                    format: entry.get("format")?.as_str()?.to_owned(),
                    sample_rate: entry.get("sampleRate")?.as_u64()?,
                    frequency_hz: entry.get("frequencyHz")?.as_u64()?,
                },
            ))
        })
        .collect()
}

fn device_from_value(entry: &Map<String, Value>) -> Option<SdrDevice> {
    let defaults = SdrReconnect::default();
    let reconnect = match entry.get("reconnect") {
        None => defaults,
        Some(value) => {
            let object = value.as_object()?;
            let number = |key: &str, default: u64| match object.get(key) {
                None => Some(default),
                Some(v) => v.as_u64(),
            };
            SdrReconnect {
                enabled: match object.get("enabled") {
                    None => defaults.enabled,
                    Some(v) => v.as_bool()?,
                },
                initial_interval_ms: number("initialIntervalMs", defaults.initial_interval_ms)?,
                max_interval_ms: number("maxIntervalMs", defaults.max_interval_ms)?,
            }
        }
    };
    let settings = match entry.get("settings") {
        None | Some(Value::Null) => None,
        Some(value) => Some(settings_from_value(value.as_object()?)?),
    };
    Some(SdrDevice {
        connect_at_startup: match entry.get("connectAtStartup") {
            None => false,
            Some(v) => v.as_bool()?,
        },
        reconnect,
        settings,
        bias_tee: match entry.get("biasTee") {
            None => false,
            Some(v) => v.as_bool()?,
        },
        record_at_startup: match entry.get("recordAtStartup") {
            None => false,
            Some(v) => v.as_bool()?,
        },
        remote_identity: match entry.get("remoteIdentity") {
            None | Some(Value::Null) => None,
            Some(v) => Some(remote_identity_from_value(v)?),
        },
    })
}

fn settings_from_value(object: &Map<String, Value>) -> Option<SdrDeviceSettings> {
    let device_settings = match object.get("deviceSettings") {
        None => BTreeMap::new(),
        Some(value) => value
            .as_object()?
            .iter()
            .map(|(key, value)| Some((key.clone(), setting_from_value(value)?)))
            .collect::<Option<_>>()?,
    };
    Some(SdrDeviceSettings {
        frequency_hz: object.get("frequencyHz")?.as_u64()?,
        sample_rate: object.get("sampleRate")?.as_u64()?,
        bandwidth_hz: match object.get("bandwidthHz") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_u64()?),
        },
        gain: gain_from_value(object.get("gain")?.as_object()?)?,
        agc: match object.get("agc") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str()?.to_owned()),
        },
        format: object.get("format")?.as_str()?.to_owned(),
        device_settings,
    })
}

fn u32_of(value: &Value) -> Option<u32> {
    u32::try_from(value.as_u64()?).ok()
}

fn gain_from_value(object: &Map<String, Value>) -> Option<SdrGain> {
    match object.get("mode")?.as_str()? {
        "overall" => Some(SdrGain::Overall {
            db: Real(object.get("db")?.as_f64()?),
        }),
        "stages" => Some(SdrGain::Stages {
            stages: object
                .get("stages")?
                .as_array()?
                .iter()
                .map(|stage| {
                    let stage = stage.as_object()?;
                    Some(SdrStageGain {
                        stage: stage.get("stage")?.as_str()?.to_owned(),
                        db: stage.get("db").and_then(Value::as_f64).map(Real),
                        index: stage.get("index").and_then(u32_of),
                    })
                })
                .collect::<Option<_>>()?,
        }),
        "preset" => Some(SdrGain::Preset {
            name: object.get("name")?.as_str()?.to_owned(),
            index: u32_of(object.get("index")?)?,
        }),
        _ => None,
    }
}

fn setting_from_value(value: &Value) -> Option<SdrSettingValue> {
    match value {
        Value::Bool(b) => Some(SdrSettingValue::Bool(*b)),
        Value::Number(n) if n.is_f64() => Some(SdrSettingValue::Float(Real(n.as_f64()?))),
        Value::Number(n) => Some(SdrSettingValue::Integer(n.as_i64()?)),
        Value::String(s) => Some(SdrSettingValue::Choice(s.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_is_written_in_camel_case_with_its_defaults() {
        assert_eq!(
            serde_json::to_value(Sdr::default()).unwrap(),
            serde_json::json!({
                "scanIntervalSeconds": 3,
                "simulatedDevicesEnabled": false,
                "maxConnectedDevices": 1,
                "devices": {},
                "playbackFiles": {},
                "remoteSources": []
            })
        );
        assert!(
            (MIN_SCAN_INTERVAL_SECONDS..=MAX_SCAN_INTERVAL_SECONDS)
                .contains(&DEFAULT_SCAN_INTERVAL_SECONDS)
        );
    }

    #[test]
    fn a_device_entry_round_trips() {
        let entry = SdrDevice {
            connect_at_startup: true,
            reconnect: SdrReconnect::default(),
            bias_tee: true,
            record_at_startup: true,
            remote_identity: None,
            settings: Some(SdrDeviceSettings {
                frequency_hz: 1_694_100_000,
                sample_rate: 3_000_000,
                bandwidth_hz: None,
                gain: SdrGain::Stages {
                    stages: vec![
                        SdrStageGain {
                            stage: "lna".to_owned(),
                            db: Some(Real(10.5)),
                            index: None,
                        },
                        SdrStageGain {
                            stage: "mixer".to_owned(),
                            db: None,
                            index: Some(3),
                        },
                    ],
                },
                agc: None,
                format: "cs16".to_owned(),
                device_settings: BTreeMap::from([
                    ("packing".to_owned(), SdrSettingValue::Bool(true)),
                    ("level".to_owned(), SdrSettingValue::Integer(2)),
                    ("ratio".to_owned(), SdrSettingValue::Float(Real(1.0))),
                    ("mode".to_owned(), SdrSettingValue::Choice("a".to_owned())),
                ]),
            }),
        };
        let devices = BTreeMap::from([("airspy:sn:A1".to_owned(), entry)]);
        let value = serde_json::to_value(&devices).unwrap();
        assert_eq!(value["airspy:sn:A1"]["settings"]["gain"]["mode"], "stages");
        assert_eq!(value["airspy:sn:A1"]["biasTee"], true);
        assert_eq!(devices_from_value(&value), Some(devices));
        let preset = SdrGain::Preset {
            name: "linearity".to_owned(),
            index: 7,
        };
        let value = serde_json::to_value(&preset).unwrap();
        assert_eq!(gain_from_value(value.as_object().unwrap()), Some(preset));
    }

    #[test]
    fn a_playback_file_entry_round_trips() {
        let files = BTreeMap::from([(
            "noaa19.raw".to_owned(),
            SdrPlaybackFile {
                path: "playback/noaa19.raw".to_owned(),
                format: "cs16".to_owned(),
                sample_rate: 2_048_000,
                frequency_hz: 137_100_000,
            },
        )]);
        let value = serde_json::to_value(&files).unwrap();
        assert_eq!(value["noaa19.raw"]["sampleRate"], 2_048_000);
        assert_eq!(playback_files_from_value(&value), Some(files));
        assert_eq!(
            playback_files_from_value(&serde_json::json!({ "a": { "path": "x" } })),
            None
        );
    }

    #[test]
    fn missing_entry_options_take_their_defaults() {
        let value = serde_json::json!({ "rtlsdr:path:1-2": {} });
        let devices = devices_from_value(&value).unwrap();
        assert_eq!(devices["rtlsdr:path:1-2"], SdrDevice::default());
        // A device never has its Bias-T on unless the operator's choice says so.
        assert!(!devices["rtlsdr:path:1-2"].bias_tee);
    }
}
