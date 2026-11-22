// SPDX-License-Identifier: GPL-3.0-or-later

//! The simulated device: the control operations of the contract on a simulated unit.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, Celsius, ConnectionState, Device,
    DeviceDescriptor, DeviceSetting, DeviceSettings, DeviceStatus, GainMode, Hertz, LossCounter,
    LossOrigin, Operation, SamplesPerSecond, SettingValue, StageGain, StreamReader, StreamState,
    TemperatureSampler, check_agc, check_bandwidth, check_frequency, check_gain, check_rate,
    validate_settings,
};
use crate::error::SdrHalError;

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
    /// Rate limit of the simulated temperature sensor.
    temperature: TemperatureSampler,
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
            temperature: TemperatureSampler::default(),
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
        if self.capabilities.has_bias_tee() {
            self.unit
                .faults
                .bias_output
                .store(settings.bias_tee, Ordering::Release);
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
        validate_settings(&self.capabilities_for(settings), settings)?;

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
            frequency: profiles::applied_frequency(self.unit.profile, settings.frequency),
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
        let applied = profiles::applied_frequency(self.unit.profile, frequency);
        settings.frequency = applied;
        self.store(settings);
        Ok(applied)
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

    fn capabilities_for(&self, settings: &DeviceSettings) -> Cow<'_, Capabilities> {
        // The bandwidths of the full profile follow the sample rate.
        Cow::Owned(profiles::capabilities(
            self.unit.profile,
            Some(settings.sample_rate),
            self.capabilities.revision,
        ))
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
            read_only: false,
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
            // Read at most once per interval, on the control side; no sensor, no value.
            temperature: if open && self.capabilities.temperature_sensor {
                self.temperature.reading(Instant::now(), || {
                    Some(Celsius(if streaming {
                        STREAMING_TEMPERATURE
                    } else {
                        IDLE_TEMPERATURE
                    }))
                })
            } else {
                None
            },
            bias_tee: self.capabilities.has_bias_tee().then(|| BiasTeeState {
                enabled: self.applied.as_ref().is_some_and(|a| a.bias_tee),
                origin: BiasTeeOrigin::ReadBack,
            }),
            last_error,
        }
    }
}
