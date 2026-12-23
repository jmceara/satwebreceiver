// SPDX-License-Identifier: GPL-3.0-or-later

//! An open unit: the control operations of the contract over the library seam.
//!
//! Values are read back after they are written, because a module may round a value or ignore a
//! call without an error; what is reported as applied is what the module says it uses.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

use crate::contract::{
    AgcSetting, BiasTeeOrigin, BiasTeeState, Capabilities, ConnectionState, Decibels, Device,
    DeviceDescriptor, DeviceSettings, DeviceStatus, GainLevel, GainMode, GainScale, Hertz,
    Operation, RangeValue, SamplesPerSecond, StageGain, StreamReader, StreamState, ValueSet,
    check_agc, check_bandwidth, check_frequency, check_gain, check_rate, validate_settings,
};
use crate::error::SdrHalError;

use super::capabilities::{Profile, to_f64, whole};
use super::library::{LibCode, LibError, LibResult, SoapyLibrary, SoapyUnit};
use super::stream::{LossTotals, RingSize, SoapyReader, StreamShared};
use super::{Driver, library_error};

/// Largest relative difference between a commanded and a reported value that is rounding.
const ROUNDING: f64 = 1e-3;

const CLOSED: &str = "the device is closed";

/// A running or ended stream, until its thread is joined.
struct Running {
    shared: Arc<StreamShared>,
    thread: JoinHandle<LibResult<()>>,
}

/// A gain as last commanded, written again when the AGC is switched off.
#[derive(Clone, Copy, Debug)]
enum Commanded {
    Stages,
    Overall(Decibels),
}

pub(crate) struct SoapyDevice<L: SoapyLibrary> {
    driver: Arc<Driver<L>>,
    /// Declared before `unit`: a stream is closed before its unit.
    stream: Option<Running>,
    /// `None` once closed.
    unit: Option<L::Unit>,
    descriptor: DeviceDescriptor,
    profile: Profile,
    applied: Option<DeviceSettings>,
    gain: Commanded,
    /// Level of each stage as last commanded or read, in the order of the capabilities.
    levels: Vec<Decibels>,
    /// Bandwidth the module had when it was opened, written back for "the driver chooses".
    default_bandwidth: Option<f64>,
    /// Bias-T as last commanded (switched off at Connect).
    bias_tee: bool,
    totals: Arc<LossTotals>,
    lost: Arc<AtomicBool>,
    last_error: Option<SdrHalError>,
}

/// A value read back after a command: the module's when it is one the capabilities accept, the
/// commanded one when they differ by rounding only, otherwise a failure of the command.
fn applied_value<T: RangeValue + PartialEq>(
    call: &'static str,
    set: &ValueSet<T>,
    commanded: (T, f64),
    reported: f64,
    unit: fn(u64) -> T,
) -> LibResult<T> {
    let (value, command) = commanded;
    if let Some(reported) = whole(reported).map(unit)
        && set.contains(reported)
    {
        return Ok(reported);
    }
    if (reported - command).abs() <= (command * ROUNDING).abs().max(1.0) {
        return Ok(value);
    }
    Err(LibError::new(
        call,
        LibCode::InvalidReply,
        format!("the module reports {reported} after {command} was set"),
    ))
}

/// A gain read back: the module's value when the capabilities accept it, else the commanded one.
#[allow(clippy::cast_possible_truncation)] // gains in decibels; the contract holds `f32`
fn applied_gain(set: &ValueSet<Decibels>, commanded: Decibels, reported: f64) -> Decibels {
    let reported = Decibels(reported as f32);
    if reported.0.is_finite() && set.contains(reported) {
        reported
    } else {
        commanded
    }
}

fn stage_set(scale: &GainScale) -> Option<&ValueSet<Decibels>> {
    match scale {
        GainScale::Decibels(set) => Some(set),
        GainScale::Index { .. } => None,
    }
}

impl<L: SoapyLibrary> SoapyDevice<L> {
    pub(crate) fn new(
        driver: Arc<Driver<L>>,
        unit: L::Unit,
        descriptor: DeviceDescriptor,
        profile: Profile,
        lost: Arc<AtomicBool>,
    ) -> Self {
        let default_bandwidth = profile
            .capabilities
            .bandwidths
            .is_some()
            .then(|| unit.bandwidth().ok())
            .flatten()
            .filter(|b| b.is_finite());
        let levels = profile
            .capabilities
            .gain
            .stages
            .iter()
            .map(|s| lowest(&s.scale))
            .collect();
        Self {
            driver,
            stream: None,
            unit: Some(unit),
            descriptor,
            profile,
            applied: None,
            gain: Commanded::Stages,
            levels,
            default_bandwidth,
            bias_tee: false,
            totals: Arc::new(LossTotals::default()),
            lost,
            last_error: None,
        }
    }

    fn capabilities_ref(&self) -> &Capabilities {
        &self.profile.capabilities
    }

    fn record<T>(&mut self, result: Result<T, SdrHalError>) -> Result<T, SdrHalError> {
        if let Err(error) = &result {
            self.last_error = Some(error.clone());
        }
        result
    }

    fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    fn streaming(&self) -> bool {
        self.stream.as_ref().is_some_and(|s| s.shared.is_running())
    }

    /// The unit is open and present.
    fn usable(&self, operation: Operation) -> Result<(), SdrHalError> {
        if self.unit.is_none() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: CLOSED,
            });
        }
        if self.is_lost() {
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

    /// Runs library calls on the open unit; a failure on a unit that was lost is a disconnection.
    fn call<T>(
        &mut self,
        operation: Operation,
        f: impl FnOnce(&mut L::Unit) -> LibResult<T>,
    ) -> Result<T, SdrHalError> {
        let Some(unit) = self.unit.as_mut() else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: CLOSED,
            });
        };
        f(unit).map_err(|error| {
            if self.is_lost() {
                SdrHalError::Disconnected
            } else {
                library_error(operation, &error)
            }
        })
    }

    fn write_frequency(
        &mut self,
        operation: Operation,
        value: Hertz,
    ) -> Result<Hertz, SdrHalError> {
        let set = self.capabilities_ref().frequencies.clone();
        let command = to_f64(value.0);
        self.call(operation, |u| {
            u.set_frequency(command)?;
            applied_value(
                "getFrequency",
                &set,
                (value, command),
                u.frequency()?,
                Hertz,
            )
        })
    }

    fn write_rate(
        &mut self,
        operation: Operation,
        value: SamplesPerSecond,
    ) -> Result<SamplesPerSecond, SdrHalError> {
        let set = self.capabilities_ref().sample_rates.clone();
        let command = self.profile.rate_command(value);
        self.call(operation, |u| {
            u.set_sample_rate(command)?;
            applied_value(
                "getSampleRate",
                &set,
                (value, command),
                u.sample_rate()?,
                SamplesPerSecond,
            )
        })
    }

    /// Sets the bandwidth; `None` gives the module back the value it was opened with.
    fn write_bandwidth(
        &mut self,
        operation: Operation,
        value: Option<Hertz>,
    ) -> Result<Option<Hertz>, SdrHalError> {
        let Some(set) = self.capabilities_ref().bandwidths.clone() else {
            return Ok(None);
        };
        if let Some(value) = value {
            let command = to_f64(value.0);
            return self
                .call(operation, |u| {
                    u.set_bandwidth(command)?;
                    applied_value(
                        "getBandwidth",
                        &set,
                        (value, command),
                        u.bandwidth()?,
                        Hertz,
                    )
                })
                .map(Some);
        }
        if let Some(default) = self.default_bandwidth {
            self.call(operation, |u| u.set_bandwidth(default))?;
        }
        Ok(None)
    }

    /// The level of every stage, read back unless the AGC moves them.
    fn stage_levels(&mut self, operation: Operation, read: bool) -> Result<GainMode, SdrHalError> {
        let mut gains = Vec::with_capacity(self.levels.len());
        for index in 0..self.levels.len() {
            let stage = self.capabilities_ref().gain.stages[index].clone();
            if let Some(set) = stage_set(&stage.scale).filter(|_| read) {
                let element = self.profile.elements[index].clone();
                let reported = self.call(operation, |u| u.gain_element(&element))?;
                self.levels[index] = applied_gain(set, self.levels[index], reported);
            }
            gains.push(StageGain {
                stage: stage.name,
                level: GainLevel::Decibels(self.levels[index]),
            });
        }
        Ok(GainMode::Stages(gains))
    }

    /// Writes the commanded gain with the AGC off, then the AGC. Returns the gain as applied.
    fn write_gain(
        &mut self,
        operation: Operation,
        agc: &AgcSetting,
    ) -> Result<GainMode, SdrHalError> {
        let automatic = *agc != AgcSetting::Off;
        let has_agc = !self.capabilities_ref().agc_modes.is_empty();
        if has_agc {
            self.call(operation, |u| u.set_gain_mode(false))?;
        }
        let applied = match self.gain {
            Commanded::Overall(level) => {
                self.call(operation, |u| u.set_gain(f64::from(level.0)))?;
                let reported = self.call(operation, |u| u.gain())?;
                let set = self.capabilities_ref().gain.overall.as_ref();
                GainMode::Overall(set.map_or(level, |set| applied_gain(set, level, reported)))
            }
            Commanded::Stages => {
                // Every stage is written, so that the unit holds exactly the levels reported.
                for index in 0..self.levels.len() {
                    let element = self.profile.elements[index].clone();
                    let level = f64::from(self.levels[index].0);
                    self.call(operation, |u| u.set_gain_element(&element, level))?;
                }
                self.stage_levels(operation, true)?
            }
        };
        if has_agc && automatic {
            self.call(operation, |u| u.set_gain_mode(true))?;
        }
        Ok(applied)
    }

    /// Takes a validated gain as the commanded one.
    fn command_gain(&mut self, gain: &GainMode) {
        match gain {
            GainMode::Overall(level) => self.gain = Commanded::Overall(*level),
            GainMode::Stages(commands) => {
                self.gain = Commanded::Stages;
                for command in commands {
                    let stages = &self.profile.capabilities.gain.stages;
                    if let (Some(index), GainLevel::Decibels(level)) = (
                        stages.iter().position(|s| s.name == command.stage),
                        command.level,
                    ) {
                        self.levels[index] = level;
                    }
                }
            }
            // No preset is declared; the validation refuses it before this point.
            GainMode::Preset { .. } => {}
        }
    }

    fn write_bias_tee(&mut self, operation: Operation, enabled: bool) -> Result<(), SdrHalError> {
        if let Some(setting) = self.profile.bias_tee.clone() {
            self.call(operation, |u| u.write_bool_setting(&setting, enabled))?;
            self.bias_tee = enabled;
        }
        Ok(())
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
        validate_settings(self.capabilities_ref(), settings)?;
        // From here the unit changes; a library failure leaves it in an unknown state, so the
        // applied settings are forgotten and a new Configure is needed.
        self.applied = None;
        let sample_rate = self.write_rate(operation, settings.sample_rate)?;
        // The bandwidth after the rate: modules derive an automatic bandwidth from it.
        let bandwidth = self.write_bandwidth(operation, settings.bandwidth)?;
        let frequency = self.write_frequency(operation, settings.frequency)?;
        self.command_gain(&settings.gain);
        let gain = self.write_gain(operation, &settings.agc)?;
        self.write_bias_tee(operation, settings.bias_tee)?;
        let applied = DeviceSettings {
            frequency,
            sample_rate,
            bandwidth,
            gain,
            agc: settings.agc.clone(),
            bias_tee: self.bias_tee,
            format: settings.format,
            device_settings: Vec::new(),
        };
        self.applied = Some(applied.clone());
        Ok(applied)
    }

    fn try_set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        let operation = Operation::SetFrequency;
        self.usable(operation)?;
        check_frequency(self.capabilities_ref(), operation, frequency)?;
        let mut settings = self.configured(operation)?;
        let allowed = self.capabilities_ref().streaming_changes.frequency;
        self.allowed_while_streaming(operation, allowed)?;
        settings.frequency = self.write_frequency(operation, frequency)?;
        let applied = settings.frequency;
        self.applied = Some(settings);
        Ok(applied)
    }

    fn try_set_sample_rate(
        &mut self,
        rate: SamplesPerSecond,
    ) -> Result<SamplesPerSecond, SdrHalError> {
        let operation = Operation::SetSampleRate;
        self.usable(operation)?;
        check_rate(self.capabilities_ref(), operation, rate)?;
        let mut settings = self.configured(operation)?;
        self.finish_ended_stream();
        let allowed = self.capabilities_ref().streaming_changes.sample_rate;
        self.allowed_while_streaming(operation, allowed)?;
        settings.sample_rate = self.write_rate(operation, rate)?;
        let applied = settings.sample_rate;
        self.applied = Some(settings);
        Ok(applied)
    }

    fn try_set_bandwidth(&mut self, value: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        let operation = Operation::SetBandwidth;
        self.usable(operation)?;
        check_bandwidth(self.capabilities_ref(), operation, value)?;
        let mut settings = self.configured(operation)?;
        self.finish_ended_stream();
        let allowed = self.capabilities_ref().streaming_changes.bandwidth;
        self.allowed_while_streaming(operation, allowed)?;
        settings.bandwidth = self.write_bandwidth(operation, value)?;
        let applied = settings.bandwidth;
        self.applied = Some(settings);
        Ok(applied)
    }

    fn try_set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        let operation = Operation::SetGain;
        self.usable(operation)?;
        check_gain(self.capabilities_ref(), operation, gain)?;
        let mut settings = self.configured(operation)?;
        let allowed = self.capabilities_ref().streaming_changes.gain;
        self.allowed_while_streaming(operation, allowed)?;
        self.command_gain(gain);
        settings.gain = self.write_gain(operation, &settings.agc)?;
        let applied = settings.gain.clone();
        self.applied = Some(settings);
        Ok(applied)
    }

    fn try_set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        let operation = Operation::SetAgc;
        self.usable(operation)?;
        check_agc(self.capabilities_ref(), operation, agc)?;
        let mut settings = self.configured(operation)?;
        let allowed = self.capabilities_ref().streaming_changes.agc;
        self.allowed_while_streaming(operation, allowed)?;
        // The manual gain is written again: the AGC may have moved the stages.
        settings.gain = self.write_gain(operation, agc)?;
        settings.agc = agc.clone();
        self.applied = Some(settings);
        Ok(agc.clone())
    }

    fn try_set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        let operation = Operation::SetBiasTee;
        self.usable(operation)?;
        if !self.capabilities_ref().has_bias_tee() {
            return Err(SdrHalError::Unsupported {
                operation,
                feature: "bias_tee",
            });
        }
        let mut settings = self.configured(operation)?;
        let allowed = self.capabilities_ref().streaming_changes.bias_tee;
        self.allowed_while_streaming(operation, allowed)?;
        self.write_bias_tee(operation, enabled)?;
        settings.bias_tee = enabled;
        self.applied = Some(settings);
        Ok(enabled)
    }

    /// Joins the thread of a stream that ended on its own or by a dropped reader; its cause stays
    /// in the status.
    fn finish_ended_stream(&mut self) {
        if self.stream.is_some() && !self.streaming() {
            let _ = self.stop_library_stream();
        }
    }

    /// Stops the stream and waits for its thread, which closes it; the reader then returns
    /// `Stopped`. A stream the library ended has nothing left to report.
    fn stop_library_stream(&mut self) -> Result<(), SdrHalError> {
        let Some(running) = self.stream.take() else {
            return Ok(());
        };
        let operation = Operation::StopStream;
        let cause = running.shared.cause();
        running.shared.stop();
        let result = running.thread.join();
        if let Some(cause) = cause {
            self.last_error = Some(self.cause_error(&cause));
            return Ok(());
        }
        match result {
            Ok(result) => result.map_err(|error| library_error(operation, &error)),
            Err(_) => Err(SdrHalError::LibraryError {
                operation,
                code: "stream_thread_failed",
                context: "the reading thread panicked".to_owned(),
            }),
        }
    }

    /// The error of a stream the library ended.
    fn cause_error(&self, cause: &LibError) -> SdrHalError {
        if self.is_lost() {
            SdrHalError::Disconnected
        } else {
            library_error(Operation::ReadSamples, cause)
        }
    }

    fn try_start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        let operation = Operation::StartStream;
        self.usable(operation)?;
        let settings = self.configured(operation)?;
        self.finish_ended_stream();
        if self.stream.is_some() {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the stream is already running",
            });
        }
        let format = settings.format;
        let Some(wire) = self.profile.wire_format(format) else {
            return Err(SdrHalError::InvalidState {
                operation,
                reason: "the configured format is not delivered by this unit",
            });
        };
        // Dropping the stream on a failure below closes it.
        let mut stream = self.call(operation, |u| u.setup_stream(wire))?;
        let size = RingSize::for_transfer(stream.mtu());
        let Some(shared) = StreamShared::new(
            format,
            size,
            Arc::clone(&self.totals),
            Arc::clone(&self.lost),
        ) else {
            return Err(SdrHalError::LibraryError {
                operation,
                code: "ring_allocation_failed",
                context: format!("{} blocks of {} samples", size.blocks, size.block_samples),
            });
        };
        stream
            .activate()
            .map_err(|error| library_error(operation, &error))?;
        let thread = shared
            .spawn(stream, wire, self.driver.silence_limit)
            .map_err(|error| SdrHalError::LibraryError {
                operation,
                code: "thread_start_failed",
                context: error.to_string(),
            })?;
        self.stream = Some(Running {
            shared: Arc::clone(&shared),
            thread,
        });
        Ok(Box::new(SoapyReader::new(shared)))
    }

    fn close(&mut self) -> Result<(), SdrHalError> {
        let lost = self.is_lost();
        // After the unit was lost, a failure of the stop changes nothing: Disconnect succeeds.
        let stopped = self
            .stop_library_stream()
            .or_else(|e| if lost { Ok(()) } else { Err(e) });
        if let Some(unit) = self.unit.take() {
            drop(unit);
            self.driver.release(&self.descriptor.path);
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

impl<L: SoapyLibrary> Drop for SoapyDevice<L> {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

impl<L: SoapyLibrary> Device for SoapyDevice<L> {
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
        self.capabilities_ref()
    }

    fn status(&self) -> DeviceStatus {
        let lost = self.is_lost();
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
        // The cause of a stream that ended is not recorded until its thread is joined.
        let ended = self.stream.as_ref().and_then(|s| s.shared.cause());
        let last_error = if lost && self.unit.is_some() {
            Some(SdrHalError::Disconnected)
        } else if let Some(cause) = ended {
            Some(self.cause_error(&cause))
        } else {
            self.last_error.clone()
        };
        DeviceStatus {
            read_only: false,
            connection,
            stream,
            applied: self.applied.clone(),
            capabilities_revision: self.capabilities_ref().revision,
            sample_loss: self.totals.counters(),
            temperature: None,
            bias_tee: self
                .capabilities_ref()
                .has_bias_tee()
                .then_some(BiasTeeState {
                    enabled: self.bias_tee,
                    origin: BiasTeeOrigin::LastCommanded,
                }),
            last_error,
        }
    }
}

fn lowest(scale: &GainScale) -> Decibels {
    stage_set(scale)
        .and_then(ValueSet::min)
        .unwrap_or(Decibels(0.0))
}

/// Puts a freshly opened unit in a known state: every setting that feeds power to a port off
/// first (a module may open its unit with the Bias-T on), AGC off, every gain element at its
/// lowest value.
pub(crate) fn initialize<U: SoapyUnit>(unit: &mut U, profile: &Profile) -> LibResult<()> {
    for setting in profile.bias_tee.iter().chain(&profile.other_bias) {
        unit.write_bool_setting(setting, false)?;
    }
    if !profile.capabilities.agc_modes.is_empty() {
        unit.set_gain_mode(false)?;
    }
    for (element, stage) in profile
        .elements
        .iter()
        .zip(&profile.capabilities.gain.stages)
    {
        unit.set_gain_element(element, f64::from(lowest(&stage.scale).0))?;
    }
    Ok(())
}
