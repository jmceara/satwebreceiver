// SPDX-License-Identifier: GPL-3.0-or-later

//! Per-device entries in the `sdr` section, read and written only through `swr-config`
//! (`docs/modules/swr-device.md#persistence`).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use swr_config::{
    ConfigError, ConfigManager, Real, SdrDevice, SdrDeviceSettings, SdrGain, SdrReconnect,
    SdrSettingValue, SdrStageGain,
};
use swr_core::SampleFormat;
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSetting, DeviceSettings, GainLevel, GainMode, Hertz,
    SamplesPerSecond, SettingValue, StageGain,
};

use crate::identity::DeviceId;
use crate::manager::{DeviceStore, StoredDevice};
use crate::reconnect::ReconnectPolicy;
use crate::remote::{RemoteIdentity, RemoteSource, RemoteSourceProvider};

/// Attempts to store settings when the document changed meanwhile (stale revision).
const SAVE_ATTEMPTS: usize = 3;

/// The device entries of the configuration document.
#[derive(Debug, Clone)]
pub struct ConfigDeviceStore {
    config: Arc<ConfigManager>,
}

impl ConfigDeviceStore {
    /// The store over the application's configuration manager.
    #[must_use]
    pub fn new(config: Arc<ConfigManager>) -> Self {
        Self { config }
    }
}

impl DeviceStore for ConfigDeviceStore {
    fn device(&self, id: &DeviceId) -> Option<StoredDevice> {
        let snapshot = self.config.snapshot();
        let entry = snapshot.settings().sdr.devices.get(id.as_str())?;
        Some(StoredDevice {
            connect_at_startup: entry.connect_at_startup,
            reconnect: policy_from(entry.reconnect),
            settings: entry.settings.as_ref().and_then(settings_from),
            bias_tee: entry.bias_tee,
        })
    }

    fn startup_devices(&self) -> Vec<DeviceId> {
        self.config
            .snapshot()
            .settings()
            .sdr
            .devices
            .iter()
            .filter(|(_, entry)| entry.connect_at_startup)
            .filter_map(|(id, _)| DeviceId::parse(id))
            .collect()
    }

    fn save_settings(&self, id: &DeviceId, settings: &DeviceSettings) {
        let stored = stored_from(settings);
        self.update(id, "the applied settings", |entry| {
            if entry.settings.as_ref() == Some(&stored) {
                return false;
            }
            entry.settings = Some(stored.clone());
            true
        });
    }

    fn save_bias_tee(&self, id: &DeviceId, enabled: bool) {
        self.update(id, "the Bias-T choice", |entry| {
            let changed = entry.bias_tee != enabled;
            entry.bias_tee = enabled;
            changed
        });
    }

    fn remote_identity(&self, id: &DeviceId) -> Option<RemoteIdentity> {
        let snapshot = self.config.snapshot();
        let entry = snapshot.settings().sdr.devices.get(id.as_str())?;
        entry
            .remote_identity
            .as_ref()
            .map(RemoteIdentity::from_config)
    }

    fn save_remote_identity(&self, id: &DeviceId, identity: &RemoteIdentity) {
        let stored = identity.to_config();
        self.update(id, "the server identity", |entry| {
            if entry.remote_identity.as_ref() == Some(&stored) {
                return false;
            }
            entry.remote_identity = Some(stored.clone());
            true
        });
    }
}

/// The remote sources of the current configuration: a saved change is read at the next scan and
/// the next connection, without a restart (ADR-034 decision 1).
impl RemoteSourceProvider for ConfigDeviceStore {
    fn remote_sources(&self) -> Vec<RemoteSource> {
        RemoteSource::all_from_config(&self.config.snapshot().settings().sdr)
    }
}

impl ConfigDeviceStore {
    /// Changes the entry of a device through `ConfigManager::apply`, retried on a stale revision;
    /// nothing is written when `change` reports no change. A failure is logged, never raised.
    fn update(&self, id: &DeviceId, what: &str, change: impl Fn(&mut SdrDevice) -> bool) {
        for _ in 0..SAVE_ATTEMPTS {
            let snapshot = self.config.snapshot();
            let mut document = snapshot.settings().clone();
            let entry = document
                .sdr
                .devices
                .entry(id.as_str().to_owned())
                .or_default();
            if !change(entry) {
                return;
            }
            match self.config.apply(snapshot.revision(), document) {
                Ok(_) => return,
                Err(ConfigError::StaleRevision { .. }) => {}
                Err(error) => {
                    tracing::warn!(
                        category = "SDR",
                        device = id.as_str(),
                        code = error.code(),
                        "{what} was not stored: {error}"
                    );
                    return;
                }
            }
        }
        tracing::warn!(
            category = "SDR",
            device = id.as_str(),
            "{what} was not stored: the configuration kept changing"
        );
    }
}

fn policy_from(reconnect: SdrReconnect) -> ReconnectPolicy {
    ReconnectPolicy {
        enabled: reconnect.enabled,
        initial_interval: Duration::from_millis(reconnect.initial_interval_ms),
        max_interval: Duration::from_millis(reconnect.max_interval_ms),
    }
    .bounded()
}

fn format_name(format: SampleFormat) -> &'static str {
    match format {
        SampleFormat::Cu8 => "cu8",
        SampleFormat::Cs16 => "cs16",
        SampleFormat::Cf32 => "cf32",
    }
}

fn format_of(name: &str) -> Option<SampleFormat> {
    match name {
        "cu8" => Some(SampleFormat::Cu8),
        "cs16" => Some(SampleFormat::Cs16),
        "cf32" => Some(SampleFormat::Cf32),
        _ => None,
    }
}

/// A gain in decibels as stored: the shortest decimal text of the `f32`, so that `21.3` is
/// written `21.3` and reads back as the same `f32`.
fn real_of(value: f32) -> Real {
    Real(value.to_string().parse().unwrap_or(f64::from(value)))
}

#[allow(clippy::cast_possible_truncation)] // a stored gain is an f32 written as f64
fn decibels_of(value: Real) -> Decibels {
    Decibels(value.0 as f32)
}

/// The stored form of applied settings: Bias-T is not stored.
pub(crate) fn stored_from(settings: &DeviceSettings) -> SdrDeviceSettings {
    let gain = match &settings.gain {
        GainMode::Overall(db) => SdrGain::Overall { db: real_of(db.0) },
        GainMode::Stages(stages) => SdrGain::Stages {
            stages: stages
                .iter()
                .map(|s| match s.level {
                    GainLevel::Decibels(db) => SdrStageGain {
                        stage: s.stage.clone(),
                        db: Some(real_of(db.0)),
                        index: None,
                    },
                    GainLevel::Index(index) => SdrStageGain {
                        stage: s.stage.clone(),
                        db: None,
                        index: Some(index),
                    },
                })
                .collect(),
        },
        GainMode::Preset { name, index } => SdrGain::Preset {
            name: name.clone(),
            index: *index,
        },
    };
    let device_settings: BTreeMap<String, SdrSettingValue> = settings
        .device_settings
        .iter()
        .map(|s| {
            let value = match &s.value {
                SettingValue::Bool(b) => SdrSettingValue::Bool(*b),
                SettingValue::Integer(i) => SdrSettingValue::Integer(*i),
                SettingValue::Float(f) => SdrSettingValue::Float(Real(*f)),
                SettingValue::Choice(c) => SdrSettingValue::Choice(c.clone()),
            };
            (s.key.clone(), value)
        })
        .collect();
    SdrDeviceSettings {
        frequency_hz: settings.frequency.0,
        sample_rate: settings.sample_rate.0,
        bandwidth_hz: settings.bandwidth.map(|b| b.0),
        gain,
        agc: match &settings.agc {
            AgcSetting::Off => None,
            AgcSetting::Mode(mode) => Some(mode.clone()),
        },
        format: format_name(settings.format).to_owned(),
        device_settings,
    }
}

/// The settings of a stored entry, Bias-T off; `None` when the stored format is unknown.
pub(crate) fn settings_from(stored: &SdrDeviceSettings) -> Option<DeviceSettings> {
    let gain = match &stored.gain {
        SdrGain::Overall { db } => GainMode::Overall(decibels_of(*db)),
        SdrGain::Stages { stages } => GainMode::Stages(
            stages
                .iter()
                .map(|s| {
                    let level = match (s.db, s.index) {
                        (Some(db), _) => GainLevel::Decibels(decibels_of(db)),
                        (None, Some(index)) => GainLevel::Index(index),
                        (None, None) => return None,
                    };
                    Some(StageGain {
                        stage: s.stage.clone(),
                        level,
                    })
                })
                .collect::<Option<_>>()?,
        ),
        SdrGain::Preset { name, index } => GainMode::Preset {
            name: name.clone(),
            index: *index,
        },
    };
    Some(DeviceSettings {
        frequency: Hertz(stored.frequency_hz),
        sample_rate: SamplesPerSecond(stored.sample_rate),
        bandwidth: stored.bandwidth_hz.map(Hertz),
        gain,
        agc: stored.agc.clone().map_or(AgcSetting::Off, AgcSetting::Mode),
        bias_tee: false,
        format: format_of(&stored.format)?,
        device_settings: stored
            .device_settings
            .iter()
            .map(|(key, value)| DeviceSetting {
                key: key.clone(),
                value: match value {
                    SdrSettingValue::Bool(b) => SettingValue::Bool(*b),
                    SdrSettingValue::Integer(i) => SettingValue::Integer(*i),
                    SdrSettingValue::Float(f) => SettingValue::Float(f.0),
                    SdrSettingValue::Choice(c) => SettingValue::Choice(c.clone()),
                },
            })
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use swr_config::{Settings, Validator};
    use swr_core::EventBus;

    use super::*;

    fn settings(gain: GainMode) -> DeviceSettings {
        DeviceSettings {
            frequency: Hertz(1_694_100_000),
            sample_rate: SamplesPerSecond(3_000_000),
            bandwidth: Some(Hertz(2_500_000)),
            gain,
            agc: AgcSetting::Mode("fast".to_owned()),
            bias_tee: false,
            format: SampleFormat::Cs16,
            device_settings: vec![
                DeviceSetting {
                    key: "packing".to_owned(),
                    value: SettingValue::Bool(true),
                },
                DeviceSetting {
                    key: "ratio".to_owned(),
                    value: SettingValue::Float(0.25),
                },
            ],
        }
    }

    #[test]
    fn settings_round_trip_through_the_stored_form() {
        for gain in [
            GainMode::Overall(Decibels(21.3)),
            GainMode::Stages(vec![
                StageGain {
                    stage: "lna".to_owned(),
                    level: GainLevel::Decibels(Decibels(10.7)),
                },
                StageGain {
                    stage: "mixer".to_owned(),
                    level: GainLevel::Index(4),
                },
            ]),
            GainMode::Preset {
                name: "linearity".to_owned(),
                index: 12,
            },
        ] {
            let original = settings(gain);
            let stored = stored_from(&original);
            assert_eq!(settings_from(&stored), Some(original));
        }
        // The gain is written as typed, not with the digits of its binary value.
        let mut document = Settings::default();
        document.sdr.devices.insert(
            "airspy:sn:A1".to_owned(),
            swr_config::SdrDevice {
                settings: Some(stored_from(&settings(GainMode::Overall(Decibels(21.3))))),
                ..swr_config::SdrDevice::default()
            },
        );
        let text = document.to_json().unwrap_or_default();
        assert!(text.contains(r#""db": 21.3"#), "{text}");
    }

    #[test]
    fn the_bias_tee_is_never_stored_on() {
        let mut on = settings(GainMode::Overall(Decibels(1.0)));
        on.bias_tee = true;
        assert!(settings_from(&stored_from(&on)).is_some_and(|s| !s.bias_tee));
    }

    #[test]
    fn the_bias_tee_choice_is_stored_apart_from_the_settings_and_defaults_to_off() {
        let config = Arc::new(ConfigManager::with_validator(
            Settings::default(),
            EventBus::new(),
            Validator::default(),
        ));
        let store = ConfigDeviceStore::new(Arc::clone(&config));
        let id = DeviceId::parse("airspy:sn:A1").unwrap_or_else(|| unreachable!());
        // Saving settings creates the entry with the Bias-T off, whatever the settings carry.
        let mut on = settings(GainMode::Overall(Decibels(5.0)));
        on.bias_tee = true;
        store.save_settings(&id, &on);
        let stored = store.device(&id).unwrap_or_else(|| unreachable!());
        assert!(!stored.bias_tee);
        assert!(stored.settings.is_some_and(|s| !s.bias_tee));

        store.save_bias_tee(&id, true);
        assert!(store.device(&id).is_some_and(|s| s.bias_tee));
        assert!(config.snapshot().settings().sdr.devices["airspy:sn:A1"].bias_tee);
        // The settings written afterwards do not touch the choice.
        store.save_settings(&id, &settings(GainMode::Overall(Decibels(6.0))));
        assert!(store.device(&id).is_some_and(|s| s.bias_tee));
        // The same choice again writes nothing; the opposite one is written.
        let revision = config.snapshot().revision();
        store.save_bias_tee(&id, true);
        assert_eq!(config.snapshot().revision(), revision);
        store.save_bias_tee(&id, false);
        assert!(store.device(&id).is_some_and(|s| !s.bias_tee));
    }

    #[test]
    fn saved_settings_go_through_the_configuration_manager() {
        let config = Arc::new(ConfigManager::with_validator(
            Settings::default(),
            EventBus::new(),
            Validator::default(),
        ));
        let store = ConfigDeviceStore::new(Arc::clone(&config));
        let id = DeviceId::parse("airspy:sn:A1").unwrap_or_else(|| unreachable!());
        assert_eq!(store.device(&id), None);
        let applied = settings(GainMode::Overall(Decibels(5.0)));
        store.save_settings(&id, &applied);
        let revision = config.snapshot().revision();
        let stored = store.device(&id).unwrap_or_else(|| unreachable!());
        assert_eq!(stored.settings, Some(applied.clone()));
        assert!(!stored.connect_at_startup);
        assert_eq!(stored.reconnect, ReconnectPolicy::default());
        // The same settings again write nothing.
        store.save_settings(&id, &applied);
        assert_eq!(config.snapshot().revision(), revision);
        assert_eq!(store.startup_devices(), Vec::<DeviceId>::new());
    }
}
