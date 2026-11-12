// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated device: the control operations of the contract on a simulated unit.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, Celsius, ConnectionState, Device,
    DeviceDescriptor, DeviceSetting, DeviceSettings, DeviceStatus, GainMode, Hertz, LossCounter,
    LossOrigin, Operation, SampleFormat, SamplesPerSecond, SettingValue, StageGain, StreamReader,
    StreamState, TemperatureReading,
};
use crate::error::{AcceptedValues, SdrHalError};

use super::Unit;
use super::generator::Tuning;
use super::profiles::{self, NOISE_KEY, PPM_KEY};
use super::stream::{LossCounters, SimulatedReader, StreamControl};

/// Simulated temperature while idle and while streaming (demonstration values).
const IDLE_TEMPERATURE: f32 = 38.0;
const STREAMING_TEMPERATURE: f32 = 43.0;

pub(crate) struct SimulatedDevice {
    unit: Arc<Unit>,
    capabilities: Capabilities,
    applied: Option<DeviceSettings>,
    /// Current level of every gain stage.
    stages: Vec<StageGain>,
    closed: bool,
    stream: Option<Arc<StreamControl>>,
    counters: Arc<LossCounters>,
    last_error: Option<SdrHalError>,
}

fn names<'a>(items: impl Iterator<Item = &'a str>) -> AcceptedValues {
    AcceptedValues::Names(items.map(str::to_owned).collect())
}

fn check_frequency(
    caps: &Capabilities,
    operation: Operation,
    frequency: Hertz,
) -> Result<(), SdrHalError> {
    if caps.frequencies.contains(frequency) {
        return Ok(());
    }
    Err(SdrHalError::OutOfRange {
        operation,
        setting: "frequency".into(),
        accepted: AcceptedValues::Hertz(caps.frequencies.clone()),
    })
}

fn check_rate(
    caps: &Capabilities,
    operation: Operation,
    rate: SamplesPerSecond,
) -> Result<(), SdrHalError> {
    if caps.sample_rates.contains(rate) {
        return Ok(());
    }
    Err(SdrHalError::OutOfRange {
        operation,
        setting: "sample_rate".into(),
        accepted: AcceptedValues::SamplesPerSecond(caps.sample_rates.clone()),
    })
}

fn check_bandwidth(
    caps: &Capabilities,
    operation: Operation,
    bandwidth: Option<Hertz>,
) -> Result<(), SdrHalError> {
    let Some(bandwidth) = bandwidth else {
        return Ok(());
    };
    let Some(set) = &caps.bandwidths else {
        return Err(SdrHalError::Unsupported {
            operation,
            feature: "bandwidth",
        });
    };
    if set.contains(bandwidth) {
        return Ok(());
    }
    Err(SdrHalError::OutOfRange {
        operation,
        setting: "bandwidth".into(),
        accepted: AcceptedValues::Hertz(set.clone()),
    })
}

fn check_gain(
    caps: &Capabilities,
    operation: Operation,
    gain: &GainMode,
) -> Result<(), SdrHalError> {
    let model = &caps.gain;
    match gain {
        GainMode::Overall(db) => match &model.overall {
            None => Err(SdrHalError::Unsupported {
                operation,
                feature: "overall_gain",
            }),
            Some(set) if set.contains(*db) => Ok(()),
            Some(set) => Err(SdrHalError::OutOfRange {
                operation,
                setting: "gain".into(),
                accepted: AcceptedValues::Decibels(set.clone()),
            }),
        },
        GainMode::Stages(stages) => {
            if model.stages.is_empty() && !stages.is_empty() {
                return Err(SdrHalError::Unsupported {
                    operation,
                    feature: "gain_stages",
                });
            }
            for stage in stages {
                let Some(declared) = model.stage(&stage.stage) else {
                    return Err(SdrHalError::OutOfRange {
                        operation,
                        setting: stage.stage.clone(),
                        accepted: names(model.stages.iter().map(|s| s.name.as_str())),
                    });
                };
                if !declared.scale.accepts(stage.level) {
                    return Err(SdrHalError::OutOfRange {
                        operation,
                        setting: stage.stage.clone(),
                        accepted: AcceptedValues::GainStage(declared.scale.clone()),
                    });
                }
            }
            Ok(())
        }
        GainMode::Preset { name, index } => {
            if model.presets.is_empty() {
                return Err(SdrHalError::Unsupported {
                    operation,
                    feature: "gain_preset",
                });
            }
            match model.preset(name) {
                None => Err(SdrHalError::OutOfRange {
                    operation,
                    setting: name.clone(),
                    accepted: names(model.presets.iter().map(|p| p.name.as_str())),
                }),
                Some(p) if *index > p.max_index => Err(SdrHalError::OutOfRange {
                    operation,
                    setting: name.clone(),
                    accepted: AcceptedValues::Index { max: p.max_index },
                }),
                Some(_) => Ok(()),
            }
        }
    }
}

fn check_agc(
    caps: &Capabilities,
    operation: Operation,
    agc: &AgcSetting,
) -> Result<(), SdrHalError> {
    match agc {
        AgcSetting::Mode(mode) if !caps.agc_modes.contains(mode) => Err(SdrHalError::Unsupported {
            operation,
            feature: "agc",
        }),
        _ => Ok(()),
    }
}

fn check_format(
    caps: &Capabilities,
    operation: Operation,
    format: SampleFormat,
) -> Result<(), SdrHalError> {
    if caps.supports_format(format) {
        return Ok(());
    }
    Err(SdrHalError::OutOfRange {
        operation,
        setting: "format".into(),
        accepted: AcceptedValues::Formats(caps.formats.iter().map(|f| f.format).collect()),
    })
}

fn check_device_settings(
    caps: &Capabilities,
    operation: Operation,
    settings: &[DeviceSetting],
) -> Result<(), SdrHalError> {
    for setting in settings {
        let Some(descriptor) = caps.device_setting(&setting.key) else {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "device_setting",
            });
        };
        if !descriptor.accepts(&setting.value) {
            return Err(SdrHalError::OutOfRange {
                operation,
                setting: setting.key.clone(),
                accepted: AcceptedValues::Setting(descriptor.kind.clone()),
            });
        }
    }
    Ok(())
}

impl SimulatedDevice {
    pub(crate) fn new(unit: Arc<Unit>) -> Self {
        let capabilities = profiles::capabilities(unit.profile, None, 1);
        let stages = profiles::lowest_stages(&capabilities.gain);
        Self {
            unit,
            capabilities,
            applied: None,
            stages,
            closed: false,
            stream: None,
            counters: Arc::new(LossCounters::default()),
            last_error: None,
        }
    }

    fn record<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    fn is_lost(&self) -> bool {
        self.unit.faults.is_lost()
    }

    fn streaming(&self) -> bool {
        !self.is_lost() && self.stream.as_ref().is_some_and(|s| !s.is_stopped())
    }

    /// The device is open and its unit present.
    fn usable(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.closed {
            Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            })
        } else if self.is_lost() {
            Err(SdrHalError::Disconnected)
        } else {
            Ok(())
        }
    }

    /// The settings applied by `configure`.
    fn configured(&self, operation: Operation) -> Result<DeviceSettings, SdrHalError> {
        self.applied.clone().ok_or(SdrHalError::InvalidState {
            operation,
            reason: "the device is not configured",
        })
    }

    fn allowed_while_streaming(
        &self,
        operation: Operation,
        allowed: bool,
    ) -> Result<(), SdrHalError> {
        if self.streaming() && !allowed {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the setting cannot change while streaming",
            });
        }
        Ok(())
    }

    /// Replaces the capabilities for a new sample rate; the revision increases when they change.
    fn follow_rate(&mut self, rate: SamplesPerSecond) {
        let mut next =
            profiles::capabilities(self.unit.profile, Some(rate), self.capabilities.revision);
        if next != self.capabilities {
            next.revision = self.capabilities.revision.saturating_add(1);
            self.capabilities = next;
        }
    }

    fn tuning(settings: &DeviceSettings) -> Tuning {
        let mut ppm = 0;
        let mut noise = true;
        for setting in &settings.device_settings {
            match (setting.key.as_str(), &setting.value) {
                (PPM_KEY, SettingValue::Integer(v)) => ppm = *v,
                (NOISE_KEY, SettingValue::Bool(v)) => noise = *v,
                _ => {}
            }
        }
        #[allow(clippy::cast_precision_loss)] // frequencies and corrections are far below 2^53
        let center_hz = settings.frequency.0 as f64 * (1.0 + ppm as f64 / 1e6);
        let gain_db = match settings.agc {
            AgcSetting::Mode(_) => 0.0,
            AgcSetting::Off => profiles::gain_db(&settings.gain),
        };
        Tuning {
            center_hz,
            gain_db,
            noise,
        }
    }

    /// Stores applied settings and publishes them to a running stream.
    fn store(&mut self, settings: DeviceSettings) {
        if let Some(stream) = &self.stream {
            stream.publish(Self::tuning(&settings));
        }
        self.applied = Some(settings);
    }

    /// The gain as applied: stage commands update the listed stages and report every stage.
    fn apply_gain(&mut self, gain: &GainMode) -> GainMode {
        if let GainMode::Stages(commands) = gain {
            for command in commands {
                if let Some(stage) = self.stages.iter_mut().find(|s| s.stage == command.stage) {
                    stage.level = command.level;
                }
            }
            GainMode::Stages(self.stages.clone())
        } else {
            gain.clone()
        }
    }

    fn try_configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let operation = Operation::Configure;
        self.usable(operation)?;
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is running",
            });
        }
        // Validate the whole set first, against the capabilities at the requested rate.
        check_rate(&self.capabilities, operation, settings.sample_rate)?;
        let caps = profiles::capabilities(self.unit.profile, Some(settings.sample_rate), 1);
        check_frequency(&caps, operation, settings.frequency)?;
        check_bandwidth(&caps, operation, settings.bandwidth)?;
        check_gain(&caps, operation, &settings.gain)?;
        check_agc(&caps, operation, &settings.agc)?;
        if settings.bias_tee && !caps.has_bias_tee() {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        check_format(&caps, operation, settings.format)?;
        check_device_settings(&caps, operation, &settings.device_settings)?;

        self.follow_rate(settings.sample_rate);
        let gain = self.apply_gain(&settings.gain);
        let device_settings = self
            .capabilities
            .device_settings
            .iter()
            .map(|d| DeviceSetting {
                key: d.key.clone(),
                value: settings
                    .device_settings
                    .iter()
                    .rev()
                    .find(|s| s.key == d.key)
                    .map_or_else(|| d.default.clone(), |s| s.value.clone()),
            })
            .collect();
        let applied = DeviceSettings {
            frequency: settings.frequency,
            sample_rate: settings.sample_rate,
            bandwidth: settings
                .bandwidth
                .or_else(|| profiles::automatic_bandwidth(self.unit.profile, settings.sample_rate)),
            gain,
            agc: settings.agc.clone(),
            bias_tee: settings.bias_tee,
            format: settings.format,
            device_settings,
        };
        self.store(applied.clone());
        Ok(applied)
    }

    fn try_set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        self.usable(operation)?;
        check_frequency(&self.capabilities, operation, frequency)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.frequency)?;
        settings.frequency = frequency;
        self.store(settings);
        Ok(frequency)
    }

    fn try_set_sample_rate(
        &mut self,
        rate: SamplesPerSecond,
    ) -> Result<SamplesPerSecond, SdrHalError> {
        let operation = Operation::SetSampleRate;
        self.usable(operation)?;
        check_rate(&self.capabilities, operation, rate)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.sample_rate)?;
        self.follow_rate(rate);
        settings.sample_rate = rate;
        let still_valid = settings.bandwidth.is_some_and(|b| {
            self.capabilities
                .bandwidths
                .as_ref()
                .is_some_and(|set| set.contains(b))
        });
        if !still_valid {
            settings.bandwidth = profiles::automatic_bandwidth(self.unit.profile, rate);
        }
        self.store(settings);
        Ok(rate)
    }

    fn try_set_bandwidth(
        &mut self,
        bandwidth: Option<Hertz>,
    ) -> Result<Option<Hertz>, SdrHalError> {
        let operation = Operation::SetBandwidth;
        self.usable(operation)?;
        if self.capabilities.bandwidths.is_none() {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bandwidth",
            });
        }
        check_bandwidth(&self.capabilities, operation, bandwidth)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.bandwidth)?;
        settings.bandwidth = bandwidth
            .or_else(|| profiles::automatic_bandwidth(self.unit.profile, settings.sample_rate));
        let applied = settings.bandwidth;
        self.store(settings);
        Ok(applied)
    }

    fn try_set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let operation = Operation::SetGain;
        self.usable(operation)?;
        check_gain(&self.capabilities, operation, gain)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.gain)?;
        settings.gain = self.apply_gain(gain);
        let applied = settings.gain.clone();
        self.store(settings);
        Ok(applied)
    }

    fn try_set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let operation = Operation::SetAgc;
        self.usable(operation)?;
        check_agc(&self.capabilities, operation, agc)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.agc)?;
        settings.agc = agc.clone();
        self.store(settings);
        Ok(agc.clone())
    }

    fn try_set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        let operation = Operation::SetBiasTee;
        self.usable(operation)?;
        if !self.capabilities.has_bias_tee() {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.bias_tee)?;
        settings.bias_tee = enabled;
        self.store(settings);
        Ok(enabled)
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        let settings = self.configured(operation)?;
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        let control = Arc::new(StreamControl::new(Self::tuning(&settings)));
        self.stream = Some(Arc::clone(&control));
        Ok(Box::new(SimulatedReader::new(
            &self.unit.signal,
            settings.sample_rate.0,
            settings.format,
            self.unit.pacing,
            control,
            Arc::clone(&self.unit.faults),
            Arc::clone(&self.counters),
        )))
    }
}

impl Drop for SimulatedDevice {
    fn drop(&mut self) {
        let _ = self.disconnect();
    }
}

impl Device for SimulatedDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.unit.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
        if !self.closed {
            self.closed = true;
            self.unit.open.store(false, Ordering::Release);
        }
        Ok(())
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let result = self.try_configure(settings);
        self.record(result)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let result = self.try_set_frequency(frequency);
        self.record(result)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        let result = self.try_set_sample_rate(rate);
        self.record(result)
    }

    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        let result = self.try_set_bandwidth(bandwidth);
        self.record(result)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let result = self.try_set_gain(gain);
        self.record(result)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let result = self.try_set_agc(agc);
        self.record(result)
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        let result = self.try_set_bias_tee(enabled);
        self.record(result)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let result = self.try_start_stream();
        self.record(result)
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        if let Some(stream) = self.stream.take() {
            stream.stop();
        }
        Ok(())
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&self) -> DeviceStatus {
        let connection = if self.closed {
            ConnectionState::Closed
        } else if self.is_lost() {
            ConnectionState::Lost
        } else {
            ConnectionState::Connected
        };
        let streaming = !self.closed && self.streaming();
        let open = connection == ConnectionState::Connected;
        let mut last_error = self.last_error.clone();
        if connection == ConnectionState::Lost {
            last_error = Some(SdrHalError::Disconnected);
        }
        DeviceStatus {
            connection,
            stream: if streaming {
                StreamState::Streaming
            } else {
                StreamState::Stopped
            },
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            sample_loss: vec![LossCounter {
                origin: LossOrigin::DetectedByDriver,
                events: Some(self.counters.events.load(Ordering::Relaxed)),
                samples: Some(self.counters.samples.load(Ordering::Relaxed)),
            }],
            temperature: (open && self.capabilities.temperature_sensor).then(|| {
                TemperatureReading {
                    value: Celsius(if streaming {
                        STREAMING_TEMPERATURE
                    } else {
                        IDLE_TEMPERATURE
                    }),
                    read_at: Instant::now(),
                }
            }),
            bias_tee: self.capabilities.has_bias_tee().then(|| BiasTeeState {
                enabled: self.applied.as_ref().is_some_and(|a| a.bias_tee),
                origin: BiasTeeOrigin::ReadBack,
            }),
            last_error,
        }
    }
}
