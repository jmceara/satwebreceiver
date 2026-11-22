// SPDX-License-Identifier: GPL-3.0-or-later

//! An open RTL2832U unit: the control operations of the contract over the library seam.

use std::borrow::Cow;
use std::sync::Arc;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, ConnectionState, Device,
    DeviceDescriptor, DeviceSetting, DeviceSettings, DeviceStatus, GainMode, Hertz, Operation,
    SamplesPerSecond, SettingValue, StreamReader, StreamState, check_agc, check_bandwidth,
    check_frequency, check_gain, check_rate, validate_settings,
};
use crate::error::{AcceptedValues, SdrHalError};

use super::capabilities::{
    AGC_RTL, AGC_TUNER, AGC_TUNER_RTL, DIRECT_SAMPLING_KEY, OFFSET_TUNING_KEY, PPM_KEY,
    TEST_MODE_KEY, UnitFacts, build, input_name, requested_input, setting, tenths,
};
use super::library::{DirectSampling, LibCode, LibError, RtlLibrary, RtlUnit};
use super::stream::{BLOCK_SAMPLES, LossTotals, RING_BLOCKS, RtlReader, StreamShared};
use super::{Driver, UnitKey, library_error};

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

/// The device-specific settings as last written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Extras {
    ppm: i32,
    input: DirectSampling,
    offset_tuning: bool,
    test_mode: bool,
}

pub(crate) struct RtlDevice<L: RtlLibrary> {
    driver: Arc<Driver<L>>,
    key: UnitKey,
    /// `None` once closed.
    unit: Option<L::Unit>,
    descriptor: DeviceDescriptor,
    facts: UnitFacts,
    capabilities: Capabilities,
    applied: Option<DeviceSettings>,
    /// Gain as last written, in tenths of a decibel (the lowest of the table after Connect).
    gain: Option<i32>,
    extras: Extras,
    /// Bias-T as last commanded (switched off at Connect unless the EEPROM forces it on).
    bias_tee: bool,
    stream: Option<Arc<StreamShared>>,
    totals: Arc<LossTotals>,
    ring: RingSize,
    lost: bool,
    last_error: Option<SdrHalError>,
}

impl<L: RtlLibrary> RtlDevice<L> {
    pub(crate) fn new(
        driver: Arc<Driver<L>>,
        key: UnitKey,
        unit: L::Unit,
        descriptor: DeviceDescriptor,
        facts: UnitFacts,
        gain: Option<i32>,
        ring: RingSize,
    ) -> Self {
        let input = facts.initial_input();
        let capabilities = build(&facts, input, 1);
        Self {
            driver,
            key,
            unit: Some(unit),
            descriptor,
            bias_tee: facts.bias_tee_forced,
            capabilities,
            facts,
            applied: None,
            gain,
            extras: Extras {
                ppm: 0,
                input,
                offset_tuning: false,
                test_mode: false,
            },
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

    /// Whether the read loop ended on its own (unit lost).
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

    /// Maps a library failure; a failure after the read loop ended on its own, or a unit the
    /// library reports gone, is a disconnection.
    fn map(&mut self, operation: Operation, error: LibError) -> SdrHalError {
        if self.stream_lost() || error.code == LibCode::NoDevice {
            self.lost = true;
        }
        if self.lost {
            return SdrHalError::Disconnected;
        }
        library_error(operation, error)
    }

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

    /// The gain mode as applied: the overall gain as last written, or no gain on a tuner without
    /// a gain table.
    fn gain_mode(&self) -> GainMode {
        match self.gain {
            Some(value) => GainMode::Overall(super::capabilities::decibels(value)),
            None => GainMode::Stages(Vec::new()),
        }
    }

    /// Writes the gain and the AGC: the manual gain first (setting a gain selects the manual mode
    /// in the R82xx code, and switching to manual resets the gain there), then the AGC switches.
    fn write_gain_and_agc(
        &mut self,
        operation: Operation,
        gain: &GainMode,
        agc: &AgcSetting,
    ) -> Result<GainMode, SdrHalError> {
        let wanted = match gain {
            GainMode::Overall(db) => Some(tenths(*db)),
            // An empty stage list keeps the gain (the only stage command a unit without stages
            // accepts); presets do not exist here and the validation refuses them.
            GainMode::Stages(_) | GainMode::Preset { .. } => self.gain,
        };
        let (tuner_agc, rtl_agc) = match agc {
            AgcSetting::Off => (false, false),
            AgcSetting::Mode(mode) => (
                mode == AGC_TUNER || mode == AGC_TUNER_RTL,
                mode == AGC_RTL || mode == AGC_TUNER_RTL,
            ),
        };
        if let Some(value) = wanted {
            self.call(operation, |u| u.set_tuner_gain_mode(true))?;
            self.call(operation, |u| u.set_tuner_gain(value))?;
            self.gain = Some(value);
            if tuner_agc {
                self.call(operation, |u| u.set_tuner_gain_mode(false))?;
            }
        }
        self.call(operation, |u| u.set_rtl_agc(rtl_agc))?;
        Ok(self.gain_mode())
    }

    fn write_bias_tee(&mut self, operation: Operation, enabled: bool) -> Result<(), SdrHalError> {
        if !enabled && self.facts.bias_tee_forced {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee_off",
            });
        }
        self.call(operation, |u| u.set_bias_tee(enabled))?;
        self.bias_tee = enabled;
        Ok(())
    }

    /// The device-specific settings a set asks for, each its value or its default.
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
                value: SettingValue::Choice(input_name(self.extras.input).to_owned()),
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
    fn capabilities_on(&self, input: DirectSampling) -> Capabilities {
        if input == self.extras.input {
            return self.capabilities.clone();
        }
        build(&self.facts, input, self.capabilities.revision + 1)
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
        if !settings.bias_tee && self.facts.bias_tee_forced {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee_off",
            });
        }
        let rate = u32::try_from(settings.sample_rate.0)
            .map_err(|_| self.out_of_range(operation, "sample_rate"))?;
        let frequency = u32::try_from(settings.frequency.0)
            .map_err(|_| self.out_of_range(operation, "frequency"))?;
        let bandwidth = match settings.bandwidth {
            Some(b) => u32::try_from(b.0).map_err(|_| self.out_of_range(operation, "bandwidth"))?,
            None => 0,
        };
        // From here the unit changes; a library failure leaves it in an unknown state, so the
        // applied settings are forgotten and a new Configure is needed.
        self.applied = None;
        if extras.input != self.extras.input {
            self.call(operation, |u| u.set_direct_sampling(extras.input))?;
            self.extras.input = extras.input;
            self.capabilities = caps;
        }
        // The frequency before the rate: the rate and the bandwidth retune to the last frequency.
        self.call(operation, |u| u.set_center_freq(frequency))?;
        self.call(operation, |u| u.set_sample_rate(rate))?;
        let applied_rate = self.unit.as_mut().map_or(rate, RtlUnit::sample_rate);
        if self.capabilities.bandwidths.is_some() {
            self.call(operation, |u| u.set_tuner_bandwidth(bandwidth))?;
        }
        self.call(operation, |u| u.set_freq_correction(extras.ppm))?;
        self.extras.ppm = extras.ppm;
        if self.facts.offset_tuning() {
            self.call(operation, |u| u.set_offset_tuning(extras.offset_tuning))?;
            self.extras.offset_tuning = extras.offset_tuning;
        }
        let gain = self.write_gain_and_agc(operation, &settings.gain, &settings.agc)?;
        self.write_bias_tee(operation, settings.bias_tee)?;
        self.call(operation, |u| u.set_test_mode(extras.test_mode))?;
        self.extras.test_mode = extras.test_mode;
        let applied = DeviceSettings {
            frequency: settings.frequency,
            sample_rate: SamplesPerSecond(u64::from(applied_rate)),
            bandwidth: settings.bandwidth,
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
        self.call(operation, |u| u.set_center_freq(hz))?;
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
        let value =
            u32::try_from(rate.0).map_err(|_| self.out_of_range(operation, "sample_rate"))?;
        self.call(operation, |u| u.set_sample_rate(value))?;
        let applied = SamplesPerSecond(u64::from(
            self.unit.as_mut().map_or(value, RtlUnit::sample_rate),
        ));
        settings.sample_rate = applied;
        self.applied = Some(settings);
        Ok(applied)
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
        let value = match bandwidth {
            Some(b) => u32::try_from(b.0).map_err(|_| self.out_of_range(operation, "bandwidth"))?,
            None => 0,
        };
        self.call(operation, |u| u.set_tuner_bandwidth(value))?;
        settings.bandwidth = bandwidth;
        self.applied = Some(settings);
        Ok(bandwidth)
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
        let mut settings = self.configured(operation)?;
        self.allowed_while_streaming(operation, self.capabilities.streaming_changes.bias_tee)?;
        self.write_bias_tee(operation, enabled)?;
        settings.bias_tee = enabled;
        self.applied = Some(settings);
        Ok(enabled)
    }

    /// Completes the stop of a stream that ended on the library side or by a dropped reader: the
    /// stream thread is joined and the ring is released.
    fn finish_ended_stream(&mut self) {
        if self.stream.as_ref().is_some_and(|s| !s.is_running()) || self.stream_lost() {
            if self.stream_lost() {
                self.lost = true;
            }
            let _ = self.stop_library_stream();
        }
    }

    /// Stops the read loop, joins the stream thread and releases the ring; the reader then
    /// returns `Stopped`.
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
        self.configured(operation)?;
        self.finish_ended_stream();
        self.usable(operation)?;
        if self.stream.is_some() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        self.call(operation, RtlUnit::reset_buffer)?;
        let Some(shared) = StreamShared::new(
            Arc::clone(&self.totals),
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
        // The probe follows the thread the start created.
        let Some(unit) = self.unit.as_ref() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the device is closed",
            });
        };
        shared.set_probe(unit.probe());
        self.stream = Some(Arc::clone(&shared));
        Ok(Box::new(RtlReader::new(shared)))
    }

    fn close(&mut self) -> Result<(), SdrHalError> {
        let lost = self.lost || self.stream_lost();
        let stopped = self
            .stop_library_stream()
            .or_else(|e| if lost { Ok(()) } else { Err(e) });
        if self.unit.take().is_some() {
            self.driver.release(self.key);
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

impl<L: RtlLibrary> Drop for RtlDevice<L> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

impl<L: RtlLibrary> Device for RtlDevice<L> {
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
        let result = self.stop_library_stream();
        self.record(result)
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
            bias_tee: Some(BiasTeeState {
                enabled: self.bias_tee,
                origin: BiasTeeOrigin::LastCommanded,
            }),
            last_error,
        }
    }
}

/// Puts a freshly opened unit in a known state: Bias-T off (kept on by the library when the
/// EEPROM forces it), the RTL2832 AGC and the test mode off, the tuner in manual gain at the lowest
/// value of its table. Returns the gain written. The sampling input stays the one the library
/// opened the unit on: switching it before a frequency is set would retune to 0 Hz.
pub(crate) fn initialize<U: RtlUnit>(
    unit: &mut U,
    facts: &UnitFacts,
) -> Result<Option<i32>, LibError> {
    unit.set_bias_tee(false)?;
    unit.set_rtl_agc(false)?;
    unit.set_test_mode(false)?;
    let lowest = facts.gain_table().and_then(|t| t.iter().copied().min());
    if let Some(value) = lowest {
        unit.set_tuner_gain_mode(true)?;
        unit.set_tuner_gain(value)?;
    }
    Ok(lowest)
}
