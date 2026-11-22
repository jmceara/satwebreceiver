// SPDX-License-Identifier: GPL-3.0-or-later

//! A connected `rtl_tcp` server: the control operations of the contract as `rtl_tcp` commands.
//!
//! The protocol never answers a command, so every applied value is the last one commanded
//! (`LastCommanded`): a command is applied once the transport wrote it.

use std::borrow::Cow;
use std::sync::Arc;

use swr_core::Cu8;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, ConnectionState, Device,
    DeviceDescriptor, DeviceSetting, DeviceSettings, DeviceStatus, GainLevel, GainMode, Hertz,
    LossCounter, Operation, SamplesPerSecond, SettingValue, StageGain, StreamReader, StreamState,
    check_agc, check_frequency, check_gain, check_rate, validate_settings,
};
use crate::drivers::net::{Connection, StreamSlot};
use crate::error::{AcceptedValues, SdrHalError};

use super::OpenGuard;
use super::capabilities::{
    AGC_RTL, AGC_TUNER, AGC_TUNER_RTL, DIRECT_SAMPLING_KEY, GainTable, INDEX_STAGE, Input,
    OFFSET_TUNING_KEY, PPM_KEY, ServerFacts, TEST_MODE_KEY, build, decibels, requested_input,
    setting, tenths,
};
use super::protocol::Command;

/// The gain as last commanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gain {
    /// Tenths of a decibel (command 0x04).
    Tenths(i32),
    /// Index of the server's table (command 0x0d).
    Index(u32),
    /// The server has no gain values.
    None,
}

/// The device-specific settings as last commanded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extras {
    ppm: i32,
    input: Input,
    offset_tuning: bool,
    test_mode: bool,
}

pub(crate) struct RtlTcpDevice {
    descriptor: DeviceDescriptor,
    facts: ServerFacts,
    capabilities: Capabilities,
    /// `None` once closed.
    connection: Option<Connection>,
    slot: Arc<StreamSlot<Cu8>>,
    applied: Option<DeviceSettings>,
    gain: Gain,
    extras: Extras,
    bias_tee: bool,
    last_error: Option<SdrHalError>,
    /// Released when the device closes: the source can be opened again.
    guard: Option<OpenGuard>,
}

impl RtlTcpDevice {
    /// The device of a connection whose greeting was read: puts the server in a known state (RTL
    /// AGC and test mode off, manual gain at the lowest value, Bias-T off when declared).
    pub(crate) fn open(
        descriptor: DeviceDescriptor,
        facts: ServerFacts,
        connection: Connection,
        slot: Arc<StreamSlot<Cu8>>,
        guard: OpenGuard,
    ) -> Result<Self, SdrHalError> {
        let input = facts.initial_input();
        let capabilities = build(&facts, input, 1);
        let mut device = Self {
            descriptor,
            capabilities,
            connection: Some(connection),
            slot,
            applied: None,
            gain: Gain::None,
            extras: Extras {
                ppm: 0,
                input,
                offset_tuning: false,
                test_mode: false,
            },
            bias_tee: false,
            last_error: None,
            guard: Some(guard),
            facts,
        };
        let operation = Operation::Connect;
        device.send(operation, Command::TestMode(false))?;
        device.send(operation, Command::RtlAgc(false))?;
        match device.facts.gain_table() {
            GainTable::Decibels(table) => {
                let lowest = table.iter().copied().min().unwrap_or(0);
                device.send(operation, Command::ManualGain(true))?;
                device.send(operation, Command::Gain(lowest))?;
                device.gain = Gain::Tenths(lowest);
            }
            GainTable::Index(_) => {
                device.send(operation, Command::ManualGain(true))?;
                device.send(operation, Command::GainIndex(0))?;
                device.gain = Gain::Index(0);
            }
            GainTable::None => {}
        }
        if device.facts.bias_tee_declared {
            device.send(operation, Command::BiasTee(false))?;
        }
        Ok(device)
    }

    fn record<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    /// The error of the loss that ended the connection, if any.
    fn loss(&self) -> Option<SdrHalError> {
        self.connection
            .as_ref()
            .and_then(Connection::loss)
            .map(crate::drivers::net::NetLoss::error)
    }

    fn streaming(&self) -> bool {
        self.slot.is_streaming() && self.loss().is_none()
    }

    fn usable(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.connection.is_none() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        }
        match self.loss() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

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

    /// Writes one command through the transport.
    fn send(&mut self, operation: Operation, command: Command) -> Result<(), SdrHalError> {
        let Some(connection) = self.connection.as_mut() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        };
        connection.send(&command.encode())
    }

    fn out_of_range(&self, operation: Operation, setting: &str) -> SdrHalError {
        let accepted = match setting {
            "sample_rate" => {
                AcceptedValues::SamplesPerSecond(self.capabilities.sample_rates.clone())
            }
            _ => AcceptedValues::Hertz(self.capabilities.frequencies.clone()),
        };
        SdrHalError::OutOfRange {
            operation,
            setting: setting.to_owned(),
            accepted,
        }
    }

    /// The gain mode as applied.
    fn gain_mode(&self) -> GainMode {
        match self.gain {
            Gain::Tenths(value) => GainMode::Overall(decibels(value)),
            Gain::Index(index) => GainMode::Stages(vec![StageGain {
                stage: INDEX_STAGE.to_owned(),
                level: GainLevel::Index(index),
            }]),
            Gain::None => GainMode::Stages(Vec::new()),
        }
    }

    /// The gain a validated mode asks for; the current one when it names none.
    fn wanted_gain(&self, gain: &GainMode) -> Gain {
        match gain {
            GainMode::Overall(db) => Gain::Tenths(tenths(*db)),
            GainMode::Stages(stages) => stages
                .iter()
                .find(|s| s.stage == INDEX_STAGE)
                .and_then(|s| match s.level {
                    GainLevel::Index(index) => Some(Gain::Index(index)),
                    GainLevel::Decibels(_) => None,
                })
                .unwrap_or(self.gain),
            GainMode::Preset { .. } => self.gain,
        }
    }

    /// Writes the gain and the AGC: the manual gain first (librtlsdr's R82xx code resets the gain
    /// when the manual mode is selected), then the tuner's AGC if asked, then the RTL2832's.
    fn write_gain_and_agc(
        &mut self,
        operation: Operation,
        gain: &GainMode,
        agc: &AgcSetting,
    ) -> Result<GainMode, SdrHalError> {
        let wanted = self.wanted_gain(gain);
        let (tuner_agc, rtl_agc) = match agc {
            AgcSetting::Off => (false, false),
            AgcSetting::Mode(mode) => (
                mode == AGC_TUNER || mode == AGC_TUNER_RTL,
                mode == AGC_RTL || mode == AGC_TUNER_RTL,
            ),
        };
        let command = match wanted {
            Gain::Tenths(value) => Some(Command::Gain(value)),
            Gain::Index(index) => Some(Command::GainIndex(index)),
            Gain::None => None,
        };
        if let Some(command) = command {
            self.send(operation, Command::ManualGain(true))?;
            self.send(operation, command)?;
            self.gain = wanted;
            if tuner_agc {
                self.send(operation, Command::ManualGain(false))?;
            }
        }
        self.send(operation, Command::RtlAgc(rtl_agc))?;
        Ok(self.gain_mode())
    }

    fn write_bias_tee(&mut self, operation: Operation, enabled: bool) -> Result<(), SdrHalError> {
        if !self.facts.bias_tee_declared {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        self.send(operation, Command::BiasTee(enabled))?;
        self.bias_tee = enabled;
        Ok(())
    }

    fn requested_extras(caps: &Capabilities, settings: &[DeviceSetting]) -> Option<Extras> {
        let int = |key| match setting(settings, caps, key) {
            Some(SettingValue::Integer(v)) => i32::try_from(*v).ok(),
            _ => None,
        };
        let flag = |key| match setting(settings, caps, key) {
            Some(SettingValue::Bool(v)) => *v,
            _ => false,
        };
        Some(Extras {
            ppm: int(PPM_KEY)?,
            input: requested_input(settings, caps)?,
            offset_tuning: flag(OFFSET_TUNING_KEY),
            test_mode: flag(TEST_MODE_KEY),
        })
    }

    fn applied_extras(&self) -> Vec<DeviceSetting> {
        let mut list = vec![
            DeviceSetting {
                key: PPM_KEY.to_owned(),
                value: SettingValue::Integer(i64::from(self.extras.ppm)),
            },
            DeviceSetting {
                key: DIRECT_SAMPLING_KEY.to_owned(),
                value: SettingValue::Choice(self.extras.input.name().to_owned()),
            },
        ];
        if self.facts.offset_tuning() {
            list.push(DeviceSetting {
                key: OFFSET_TUNING_KEY.to_owned(),
                value: SettingValue::Bool(self.extras.offset_tuning),
            });
        }
        list.push(DeviceSetting {
            key: TEST_MODE_KEY.to_owned(),
            value: SettingValue::Bool(self.extras.test_mode),
        });
        list
    }

    /// Capabilities on another sampling input, at the next revision.
    fn capabilities_on(&self, input: Input) -> Capabilities {
        if input == self.extras.input {
            return self.capabilities.clone();
        }
        build(&self.facts, input, self.capabilities.revision + 1)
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
        let input = requested_input(&settings.device_settings, &self.capabilities).ok_or(
            SdrHalError::OutOfRange {
                operation,
                setting: DIRECT_SAMPLING_KEY.to_owned(),
                accepted: AcceptedValues::Names(Vec::new()),
            },
        )?;
        let caps = self.capabilities_on(input);
        validate_settings(&caps, settings)?;
        let extras = Self::requested_extras(&caps, &settings.device_settings).ok_or(
            SdrHalError::Unsupported {
                operation,
                feature: "device_settings",
            },
        )?;
        if settings.bias_tee && !self.facts.bias_tee_declared {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        let rate = u32::try_from(settings.sample_rate.0)
            .map_err(|_| self.out_of_range(operation, "sample_rate"))?;
        let frequency = u32::try_from(settings.frequency.0)
            .map_err(|_| self.out_of_range(operation, "frequency"))?;
        // From here the server changes; a failed write ends the connection, so the applied
        // settings are forgotten.
        self.applied = None;
        if extras.input != self.extras.input {
            self.send(operation, Command::DirectSampling(extras.input.code()))?;
            self.extras.input = extras.input;
            self.capabilities = caps;
        }
        self.send(operation, Command::Frequency(frequency))?;
        self.send(operation, Command::SampleRate(rate))?;
        self.send(operation, Command::FrequencyCorrection(extras.ppm))?;
        self.extras.ppm = extras.ppm;
        if self.facts.offset_tuning() {
            self.send(operation, Command::OffsetTuning(extras.offset_tuning))?;
            self.extras.offset_tuning = extras.offset_tuning;
        }
        let gain = self.write_gain_and_agc(operation, &settings.gain, &settings.agc)?;
        if self.facts.bias_tee_declared {
            self.write_bias_tee(operation, settings.bias_tee)?;
        }
        self.send(operation, Command::TestMode(extras.test_mode))?;
        self.extras.test_mode = extras.test_mode;
        let applied = DeviceSettings {
            frequency: settings.frequency,
            sample_rate: settings.sample_rate,
            bandwidth: None,
            gain,
            agc: settings.agc.clone(),
            bias_tee: self.bias_tee,
            format: settings.format,
            device_settings: self.applied_extras(),
        };
        self.applied = Some(applied.clone());
        Ok(applied)
    }

    fn try_set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        self.usable(operation)?;
        check_frequency(&self.capabilities, operation, frequency)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.frequency)?;
        let hz =
            u32::try_from(frequency.0).map_err(|_| self.out_of_range(operation, "frequency"))?;
        self.send(operation, Command::Frequency(hz))?;
        settings.frequency = frequency;
        self.applied = Some(settings);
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
        let value =
            u32::try_from(rate.0).map_err(|_| self.out_of_range(operation, "sample_rate"))?;
        self.send(operation, Command::SampleRate(value))?;
        settings.sample_rate = rate;
        self.applied = Some(settings);
        Ok(rate)
    }

    fn try_set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let operation = Operation::SetGain;
        self.usable(operation)?;
        check_gain(&self.capabilities, operation, gain)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.gain)?;
        let applied = self.write_gain_and_agc(operation, gain, &settings.agc)?;
        settings.gain = applied.clone();
        self.applied = Some(settings);
        Ok(applied)
    }

    fn try_set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let operation = Operation::SetAgc;
        self.usable(operation)?;
        check_agc(&self.capabilities, operation, agc)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.agc)?;
        let gain = settings.gain.clone();
        self.write_gain_and_agc(operation, &gain, agc)?;
        settings.agc = agc.clone();
        self.applied = Some(settings);
        Ok(agc.clone())
    }

    fn try_set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        let operation = Operation::SetBiasTee;
        self.usable(operation)?;
        if !self.facts.bias_tee_declared {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.bias_tee)?;
        self.write_bias_tee(operation, enabled)?;
        settings.bias_tee = enabled;
        self.applied = Some(settings);
        Ok(enabled)
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        self.configured(operation)?;
        if self.slot.is_streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        // The server streams from its first client byte on; the slot only starts keeping it.
        let reader = self.slot.start()?;
        Ok(Box::new(reader))
    }

    fn close(&mut self) {
        self.slot.stop();
        if let Some(mut connection) = self.connection.take() {
            connection.close();
        }
        self.guard = None;
    }
}

impl Drop for RtlTcpDevice {
    fn drop(&mut self) {
        self.close();
    }
}

impl Device for RtlTcpDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.close();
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

    fn set_bandwidth(&mut self, _bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        let operation = Operation::SetBandwidth;
        let result = self.usable(operation).and(Err(SdrHalError::Unsupported {
            operation,
            feature: "bandwidth",
        }));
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
        self.slot.stop();
        Ok(())
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn capabilities_for(&self, settings: &DeviceSettings) -> Cow<'_, Capabilities> {
        match requested_input(&settings.device_settings, &self.capabilities) {
            Some(input) if input != self.extras.input => Cow::Owned(self.capabilities_on(input)),
            _ => Cow::Borrowed(&self.capabilities),
        }
    }

    fn status(&self) -> DeviceStatus {
        let loss = self.loss();
        let connection = if self.connection.is_none() {
            ConnectionState::Closed
        } else if loss.is_some() {
            ConnectionState::Lost
        } else {
            ConnectionState::Connected
        };
        let stream = if self.streaming() {
            StreamState::Streaming
        } else {
            StreamState::Stopped
        };
        DeviceStatus {
            read_only: false,
            connection,
            stream,
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            // Losses on the server (its queue of buffers) are not reported by the protocol; the
            // station's ring counts its own.
            sample_loss: vec![LossCounter::NOT_OBSERVABLE, self.slot.loss_counter()],
            temperature: None,
            bias_tee: self.facts.bias_tee_declared.then_some(BiasTeeState {
                enabled: self.bias_tee,
                origin: BiasTeeOrigin::LastCommanded,
            }),
            last_error: loss.or_else(|| self.last_error.clone()),
        }
    }
}
