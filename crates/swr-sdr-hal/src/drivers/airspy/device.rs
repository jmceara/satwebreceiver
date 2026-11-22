// SPDX-License-Identifier: GPL-3.0-or-later

//! An open Airspy-family unit: the control operations of the contract over the library seam.

use std::sync::Arc;

use swr_core::SampleFormat;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, ConnectionState, Device,
    DeviceDescriptor, DeviceSetting, DeviceSettings, DeviceStatus, GainLevel, GainMode, Hertz,
    Operation, SamplesPerSecond, SettingValue, StageGain, StreamReader, StreamState, check_agc,
    check_frequency, check_gain, check_rate, validate_settings,
};
use crate::error::SdrHalError;

use super::capabilities::{LINEARITY, PACKING_KEY, SENSITIVITY, STAGES, agc_switches};
use super::library::{AirspyLibrary, AirspyUnit, LibCode, LibError, SampleType};
use super::model::FirmwareLimitation;
use super::stream::{AirspyReader, BLOCK_SAMPLES, LossTotals, RING_BLOCKS, StreamShared};
use super::{Driver, library_error};

/// Ring size of a stream: blocks and samples per block.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RingSize {
    pub(crate) blocks: usize,
    pub(crate) block_samples: usize,
}

impl Default for RingSize {
    fn default() -> Self {
        Self {
            blocks: RING_BLOCKS,
            block_samples: BLOCK_SAMPLES,
        }
    }
}

pub(crate) struct AirspyDevice<L: AirspyLibrary> {
    driver: Arc<Driver<L>>,
    serial: u64,
    /// `None` once closed.
    unit: Option<L::Unit>,
    descriptor: DeviceDescriptor,
    capabilities: Capabilities,
    /// Library functions the unit's firmware lacks, with the reason (left out of the
    /// capabilities; a command that uses one is `Unsupported` with its key).
    firmware_limitations: Vec<FirmwareLimitation>,
    applied: Option<DeviceSettings>,
    /// Level of each stage as last written, in the order of `STAGES`.
    stages: [u8; 3],
    /// Bias-T as last commanded (switched off at Connect).
    bias_tee: bool,
    stream: Option<Arc<StreamShared>>,
    totals: Arc<LossTotals>,
    ring: RingSize,
    lost: bool,
    last_error: Option<SdrHalError>,
}

impl<L: AirspyLibrary> AirspyDevice<L> {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        driver: Arc<Driver<L>>,
        serial: u64,
        unit: L::Unit,
        descriptor: DeviceDescriptor,
        capabilities: Capabilities,
        firmware_limitations: Vec<FirmwareLimitation>,
        ring: RingSize,
    ) -> Self {
        Self {
            driver,
            serial,
            unit: Some(unit),
            descriptor,
            capabilities,
            firmware_limitations,
            applied: None,
            stages: [0; 3],
            bias_tee: false,
            stream: None,
            totals: Arc::new(LossTotals::default()),
            ring,
            lost: false,
            last_error: None,
        }
    }

    fn record<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    /// Whether the library stopped a running stream on its own (unit lost or callback fault).
    fn stream_lost(&self) -> bool {
        match (&self.stream, &self.unit) {
            (Some(stream), Some(unit)) => {
                stream.is_running() && !unit.is_streaming() && !stream.is_faulted()
            }
            _ => false,
        }
    }

    fn streaming(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| s.is_running()) && !self.stream_lost()
    }

    /// Maps a library failure; a USB failure after the stream was lost is a disconnection.
    fn map(&mut self, operation: Operation, error: LibError) -> SdrHalError {
        if self.stream_lost() {
            self.lost = true;
        }
        if self.lost && error.code == LibCode::Usb {
            return SdrHalError::Disconnected;
        }
        library_error(operation, error)
    }

    /// The unit, when open and present.
    fn usable(&mut self, operation: Operation) -> Result<(), SdrHalError> {
        if self.unit.is_none() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        }
        if self.stream_lost() {
            self.lost = true;
        }
        if self.lost {
            return Err(SdrHalError::Disconnected);
        }
        Ok(())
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

    /// Runs one library call on the open unit.
    fn call(
        &mut self,
        operation: Operation,
        f: impl FnOnce(&mut L::Unit) -> Result<(), LibError>,
    ) -> Result<(), SdrHalError> {
        let Some(unit) = self.unit.as_mut() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        };
        match f(unit) {
            Ok(()) => Ok(()),
            Err(error) => Err(self.map(operation, error)),
        }
    }

    fn stage_index(name: &str) -> Option<usize> {
        STAGES.iter().position(|(stage, _)| *stage == name)
    }

    fn stage_levels(&self) -> GainMode {
        GainMode::Stages(
            STAGES
                .iter()
                .zip(self.stages)
                .map(|(&(name, _), level)| StageGain {
                    stage: name.to_owned(),
                    level: GainLevel::Index(u32::from(level)),
                })
                .collect(),
        )
    }

    /// Writes a validated gain and re-applies the AGC switches (a preset switches them off in the
    /// library). Returns the gain as applied.
    fn write_gain(
        &mut self,
        operation: Operation,
        gain: &GainMode,
        agc: &AgcSetting,
    ) -> Result<GainMode, SdrHalError> {
        let applied = match gain {
            GainMode::Stages(commands) => {
                let mut levels = self.stages;
                for command in commands {
                    if let (Some(index), GainLevel::Index(level)) =
                        (Self::stage_index(&command.stage), command.level)
                    {
                        levels[index] = u8::try_from(level).unwrap_or(u8::MAX);
                    }
                }
                // Every stage is written, so that the unit holds exactly the levels reported.
                let [lna, mixer, vga] = levels;
                self.call(operation, |u| u.set_lna_gain(lna))?;
                self.call(operation, |u| u.set_mixer_gain(mixer))?;
                self.call(operation, |u| u.set_vga_gain(vga))?;
                self.stages = levels;
                self.stage_levels()
            }
            GainMode::Preset { name, index } => {
                let value = u8::try_from(*index).unwrap_or(u8::MAX);
                if name == LINEARITY {
                    self.call(operation, |u| u.set_linearity_gain(value))?;
                } else if name == SENSITIVITY {
                    self.call(operation, |u| u.set_sensitivity_gain(value))?;
                }
                gain.clone()
            }
            // No overall gain is declared; the validation refuses it before this point.
            GainMode::Overall(_) => {
                return Err(SdrHalError::Unsupported {
                    operation,
                    feature: "overall_gain",
                });
            }
        };
        self.write_agc(operation, agc)?;
        Ok(applied)
    }

    fn write_agc(&mut self, operation: Operation, agc: &AgcSetting) -> Result<(), SdrHalError> {
        let mode = match agc {
            AgcSetting::Off => None,
            AgcSetting::Mode(mode) => Some(mode.as_str()),
        };
        let (lna, mixer) = agc_switches(mode);
        self.call(operation, |u| u.set_lna_agc(lna))?;
        self.call(operation, |u| u.set_mixer_agc(mixer))
    }

    fn packing(settings: &DeviceSettings) -> bool {
        settings
            .device_settings
            .iter()
            .rev()
            .find(|s| s.key == PACKING_KEY)
            .is_some_and(|s| s.value == SettingValue::Bool(true))
    }

    fn try_configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let operation = Operation::Configure;
        self.usable(operation)?;
        self.finish_ended_stream();
        if self.streaming() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is running",
            });
        }
        if let Some(limit) = settings.device_settings.iter().find_map(|s| {
            self.firmware_limitations
                .iter()
                .find(|limit| limit.feature == s.key)
        }) {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: limit.feature,
            });
        }
        validate_settings(&self.capabilities, settings)?;
        let rate =
            u32::try_from(settings.sample_rate.0).map_err(|_| self.out_of_rate(operation))?;
        let frequency =
            u32::try_from(settings.frequency.0).map_err(|_| self.out_of_frequency(operation))?;
        let packing_supported = self.capabilities.device_setting(PACKING_KEY).is_some();
        let packing = Self::packing(settings);
        // From here the unit changes; a library failure leaves it in an unknown state, so the
        // applied settings are forgotten and a new Configure is needed.
        self.applied = None;
        self.call(operation, |u| u.set_sample_rate(rate))?;
        // A firmware without packing is never asked (the validation refused the setting).
        if packing_supported {
            self.call(operation, |u| u.set_packing(packing))?;
        }
        self.call(operation, |u| u.set_frequency(frequency))?;
        let gain = self.write_gain(operation, &settings.gain, &settings.agc)?;
        if self.capabilities.has_bias_tee() {
            let enabled = settings.bias_tee;
            self.call(operation, |u| u.set_rf_bias(enabled))?;
            self.bias_tee = enabled;
        }
        let applied = DeviceSettings {
            frequency: settings.frequency,
            sample_rate: settings.sample_rate,
            bandwidth: None,
            gain,
            agc: settings.agc.clone(),
            bias_tee: settings.bias_tee && self.capabilities.has_bias_tee(),
            format: settings.format,
            device_settings: if packing_supported {
                vec![DeviceSetting {
                    key: PACKING_KEY.to_owned(),
                    value: SettingValue::Bool(packing),
                }]
            } else {
                Vec::new()
            },
        };
        self.applied = Some(applied.clone());
        Ok(applied)
    }

    fn out_of_rate(&self, operation: Operation) -> SdrHalError {
        SdrHalError::OutOfRange {
            operation,
            setting: "sample_rate".to_owned(),
            accepted: crate::error::AcceptedValues::SamplesPerSecond(
                self.capabilities.sample_rates.clone(),
            ),
        }
    }

    fn out_of_frequency(&self, operation: Operation) -> SdrHalError {
        SdrHalError::OutOfRange {
            operation,
            setting: "frequency".to_owned(),
            accepted: crate::error::AcceptedValues::Hertz(self.capabilities.frequencies.clone()),
        }
    }

    fn try_set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        self.usable(operation)?;
        check_frequency(&self.capabilities, operation, frequency)?;
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.frequency)?;
        let hz = u32::try_from(frequency.0).map_err(|_| self.out_of_frequency(operation))?;
        self.call(operation, |u| u.set_frequency(hz))?;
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
        self.finish_ended_stream();
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.sample_rate)?;
        let value = u32::try_from(rate.0).map_err(|_| self.out_of_rate(operation))?;
        self.call(operation, |u| u.set_sample_rate(value))?;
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
        let applied = self.write_gain(operation, gain, &settings.agc)?;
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
        self.write_agc(operation, agc)?;
        settings.agc = agc.clone();
        self.applied = Some(settings);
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
        self.call(operation, |u| u.set_rf_bias(enabled))?;
        self.bias_tee = enabled;
        settings.bias_tee = enabled;
        self.applied = Some(settings);
        Ok(enabled)
    }

    /// Completes the stop of a stream that ended on the library side or by a dropped reader: the
    /// library threads are joined and the ring is released.
    fn finish_ended_stream(&mut self) {
        if self.stream.as_ref().is_some_and(|s| !s.is_running()) || self.stream_lost() {
            if self.stream_lost() {
                self.lost = true;
            }
            let _ = self.stop_library_stream();
        }
    }

    /// Stops the library stream and releases the ring; the reader then returns `Stopped`.
    fn stop_library_stream(&mut self) -> Result<(), SdrHalError> {
        let Some(stream) = self.stream.take() else {
            return Ok(());
        };
        stream.stop();
        let result = match self.unit.as_mut() {
            Some(unit) => unit.stop_rx(),
            None => Ok(()),
        };
        result.map_err(|error| library_error(Operation::StopStream, error))
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        let settings = self.configured(operation)?;
        self.finish_ended_stream();
        self.usable(operation)?;
        if self.stream.is_some() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        let sample_type = match settings.format {
            SampleFormat::Cs16 => SampleType::Int16Iq,
            SampleFormat::Cf32 => SampleType::Float32Iq,
            SampleFormat::Cu8 => {
                return Err(SdrHalError::InvalidState {
                    operation,
                    reason: "the configured format is not delivered by this unit",
                });
            }
        };
        self.call(operation, |u| u.set_sample_type(sample_type))?;
        let Some(unit) = self.unit.as_ref() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        };
        let Some(shared) = StreamShared::new(
            settings.format,
            Arc::clone(&self.totals),
            unit.probe(),
            self.ring.blocks,
            self.ring.block_samples,
        ) else {
            return Err(SdrHalError::LibraryError {
                operation,
                code: "ring_allocation_failed",
                context: format!(
                    "{} blocks of {} samples",
                    self.ring.blocks, self.ring.block_samples
                ),
            });
        };
        let sink = Arc::clone(&shared);
        if let Err(error) = self.call(operation, |u| u.start_rx(sink)) {
            shared.stop();
            return Err(error);
        }
        self.stream = Some(Arc::clone(&shared));
        Ok(Box::new(AirspyReader::new(shared)))
    }

    fn close(&mut self) -> Result<(), SdrHalError> {
        let lost = self.lost || self.stream_lost();
        // After the unit was lost, a failure of the stop changes nothing: Disconnect succeeds.
        let stopped = self
            .stop_library_stream()
            .or_else(|e| if lost { Ok(()) } else { Err(e) });
        if self.unit.take().is_some() {
            self.driver.release(self.serial, lost);
        }
        stopped.map_err(|error| match error {
            SdrHalError::LibraryError { code, context, .. } => SdrHalError::LibraryError {
                operation: Operation::Disconnect,
                code,
                context,
            },
            other => other,
        })
    }
}

impl<L: AirspyLibrary> Drop for AirspyDevice<L> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

impl<L: AirspyLibrary> Device for AirspyDevice<L> {
    fn descriptor(&self) -> &DeviceDescriptor {
        &self.descriptor
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        let result = self.close();
        self.record(result)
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
        // libairspy has no bandwidth control.
        let result = Err(SdrHalError::Unsupported {
            operation: Operation::SetBandwidth,
            feature: "bandwidth",
        });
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
        let result = self.stop_library_stream();
        self.record(result)
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn status(&self) -> DeviceStatus {
        let lost = self.lost || self.stream_lost();
        let connection = if self.unit.is_none() {
            ConnectionState::Closed
        } else if lost {
            ConnectionState::Lost
        } else {
            ConnectionState::Connected
        };
        let stream = if self.streaming() {
            StreamState::Streaming
        } else {
            StreamState::Stopped
        };
        let last_error = if lost && self.unit.is_some() {
            Some(SdrHalError::Disconnected)
        } else {
            self.last_error.clone()
        };
        DeviceStatus {
            read_only: false,
            connection,
            stream,
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities.revision,
            sample_loss: self.totals.counters(),
            temperature: None,
            bias_tee: self.capabilities.has_bias_tee().then_some(BiasTeeState {
                enabled: self.bias_tee,
                origin: BiasTeeOrigin::LastCommanded,
            }),
            last_error,
        }
    }
}

/// Puts a freshly opened unit in a known state: RF bias off (also on a unit whose Bias-T is not
/// declared), AGC off, every stage at 0. The library's open sets none of them.
pub(crate) fn initialize<U: AirspyUnit>(unit: &mut U) -> Result<(), LibError> {
    unit.set_rf_bias(false)?;
    unit.set_lna_agc(false)?;
    unit.set_mixer_agc(false)?;
    unit.set_lna_gain(0)?;
    unit.set_mixer_gain(0)?;
    unit.set_vga_gain(0)?;
    Ok(())
}
