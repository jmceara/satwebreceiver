// SPDX-License-Identifier: GPL-3.0-or-later

//! Capability rules applied by the HAL to every driver (task 039).
//!
//! - [`check_capabilities`]: the sanity check of a capability set; a malformed set fails Connect.
//! - [`validate`]: a pure function of a command, the capabilities and the stream state that says
//!   whether the command may reach the driver, and if not, the precise error (what was asked,
//!   what is accepted).
//! - `ValidatedDevice`: the wrapper the registry puts around every device it hands out, so that
//!   a command the unit cannot execute is refused before it reaches the driver. `ReadSamples` is
//!   not involved: the reader of the driver is returned untouched.
//!
//! Rules: `docs/modules/swr-sdr-hal.md#capability-detection`.

use std::borrow::Cow;
use std::collections::BTreeSet;

use swr_core::SampleFormat;

use crate::error::{AcceptedValues, SdrHalError};

use super::capabilities::{Capabilities, GainScale, SettingKind};
use super::device::{Device, DeviceDescriptor, Operation};
use super::settings::{AgcSetting, DeviceSetting, DeviceSettings, GainMode};
use super::status::{DeviceStatus, StreamState};
use super::stream::StreamReader;
use super::units::{Hertz, RangeValue, SamplesPerSecond, ValueSet};

/// Error code of a Connect refused because the driver returned a malformed capability set.
pub const MALFORMED_CAPABILITIES_CODE: &str = "malformed_capabilities";

/// A command of the contract that changes a setting, as seen by the validator.
#[derive(Clone, Copy, Debug)]
pub enum Command<'a> {
    /// `Configure` with a complete set.
    Configure(&'a DeviceSettings),
    /// `SetFrequency`.
    Frequency(Hertz),
    /// `SetSampleRate`.
    SampleRate(SamplesPerSecond),
    /// `SetBandwidth`; `None` lets the driver choose.
    Bandwidth(Option<Hertz>),
    /// `SetGain`.
    Gain(&'a GainMode),
    /// `SetAGC`.
    Agc(&'a AgcSetting),
    /// `SetBiasTee`.
    BiasTee(bool),
}

impl Command<'_> {
    /// The operation of the command.
    #[must_use]
    pub fn operation(&self) -> Operation {
        match self {
            Self::Configure(_) => Operation::Configure,
            Self::Frequency(_) => Operation::SetFrequency,
            Self::SampleRate(_) => Operation::SetSampleRate,
            Self::Bandwidth(_) => Operation::SetBandwidth,
            Self::Gain(_) => Operation::SetGain,
            Self::Agc(_) => Operation::SetAgc,
            Self::BiasTee(_) => Operation::SetBiasTee,
        }
    }

    /// Whether the unit accepts the command while a stream runs. `Configure` never is.
    #[must_use]
    pub fn allowed_while_streaming(&self, caps: &Capabilities) -> bool {
        let changes = caps.streaming_changes;
        match self {
            Self::Configure(_) => false,
            Self::Frequency(_) => changes.frequency,
            Self::SampleRate(_) => changes.sample_rate,
            Self::Bandwidth(_) => changes.bandwidth,
            Self::Gain(_) => changes.gain,
            Self::Agc(_) => changes.agc,
            Self::BiasTee(_) => changes.bias_tee,
        }
    }
}

/// Whether the command may reach the driver. Order of the checks: an absent feature
/// (`Unsupported`), then a value outside the declared limits (`OutOfRange`, carrying the accepted
/// values), then the stream state (`InvalidState` for a change not allowed while streaming).
///
/// For `Configure`, `caps` are the capabilities that apply to the requested set
/// ([`Device::capabilities_for`]); every value is checked before anything is applied.
///
/// Discrete values (lists and stepped ranges) are accepted only exactly; a continuous range
/// accepts every value inside it, and the driver returns the value the hardware applied.
///
/// # Errors
///
/// `Unsupported`, `OutOfRange` or `InvalidState`, as above.
pub fn validate(
    command: Command<'_>,
    caps: &Capabilities,
    stream: StreamState,
) -> Result<(), SdrHalError> {
    let operation = command.operation();
    match command {
        Command::Configure(settings) => validate_settings(caps, settings)?,
        Command::Frequency(frequency) => check_frequency(caps, operation, frequency)?,
        Command::SampleRate(rate) => check_rate(caps, operation, rate)?,
        Command::Bandwidth(bandwidth) => {
            if caps.bandwidths.is_none() {
                return Err(unsupported(operation, "bandwidth"));
            }
            check_bandwidth(caps, operation, bandwidth)?;
        }
        Command::Gain(gain) => check_gain(caps, operation, gain)?,
        Command::Agc(agc) => check_agc(caps, operation, agc)?,
        Command::BiasTee(_) => {
            // Switching off an absent Bias-T is refused too: nothing is simulated.
            if !caps.has_bias_tee() {
                return Err(unsupported(operation, "bias_tee"));
            }
        }
    }
    if stream == StreamState::Streaming && !command.allowed_while_streaming(caps) {
        return Err(SdrHalError::InvalidState {
            operation,
            reason: if matches!(command, Command::Configure(_)) {
                "the stream is running"
            } else {
                "the setting cannot change while streaming"
            },
        });
    }
    Ok(())
}

/// Checks a complete set of settings against the capabilities, as `Configure` does.
///
/// # Errors
///
/// The first `Unsupported` or `OutOfRange` found.
pub fn validate_settings(
    caps: &Capabilities,
    settings: &DeviceSettings,
) -> Result<(), SdrHalError> {
    let operation = Operation::Configure;
    check_rate(caps, operation, settings.sample_rate)?;
    check_frequency(caps, operation, settings.frequency)?;
    check_bandwidth(caps, operation, settings.bandwidth)?;
    check_gain(caps, operation, &settings.gain)?;
    check_agc(caps, operation, &settings.agc)?;
    if settings.bias_tee && !caps.has_bias_tee() {
        return Err(unsupported(operation, "bias_tee"));
    }
    check_format(caps, operation, settings.format)?;
    check_device_settings(caps, operation, &settings.device_settings)
}

fn unsupported(operation: Operation, feature: &'static str) -> SdrHalError {
    SdrHalError::Unsupported { operation, feature }
}

fn names<'a>(items: impl Iterator<Item = &'a str>) -> AcceptedValues {
    AcceptedValues::Names(items.map(str::to_owned).collect())
}

/// A frequency inside the declared frequencies.
///
/// # Errors
///
/// `OutOfRange` with the declared frequencies.
pub fn check_frequency(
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

/// A sample rate inside the declared rates.
///
/// # Errors
///
/// `OutOfRange` with the declared rates.
pub fn check_rate(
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

/// A bandwidth inside the declared bandwidths; `None` (the driver chooses) is always accepted.
///
/// # Errors
///
/// `Unsupported` for a value on a unit without bandwidth setting; `OutOfRange` with the declared
/// bandwidths.
pub fn check_bandwidth(
    caps: &Capabilities,
    operation: Operation,
    bandwidth: Option<Hertz>,
) -> Result<(), SdrHalError> {
    let Some(bandwidth) = bandwidth else {
        return Ok(());
    };
    let Some(set) = &caps.bandwidths else {
        return Err(unsupported(operation, "bandwidth"));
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

/// A gain mode the gain model offers, at a level it accepts.
///
/// # Errors
///
/// `Unsupported` for a mode the unit lacks (overall, stages, presets); `OutOfRange` for an
/// unknown stage or preset (with the declared names) or a level outside its scale.
pub fn check_gain(
    caps: &Capabilities,
    operation: Operation,
    gain: &GainMode,
) -> Result<(), SdrHalError> {
    let model = &caps.gain;
    match gain {
        GainMode::Overall(db) => match &model.overall {
            None => Err(unsupported(operation, "overall_gain")),
            Some(set) if set.contains(*db) => Ok(()),
            Some(set) => Err(SdrHalError::OutOfRange {
                operation,
                setting: "gain".into(),
                accepted: AcceptedValues::Decibels(set.clone()),
            }),
        },
        GainMode::Stages(stages) => {
            if model.stages.is_empty() && !stages.is_empty() {
                return Err(unsupported(operation, "gain_stages"));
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
                return Err(unsupported(operation, "gain_preset"));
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

/// AGC off, or one of the declared AGC modes.
///
/// # Errors
///
/// `Unsupported` for any mode on a unit without AGC; `OutOfRange` with the declared modes for an
/// unknown mode.
pub fn check_agc(
    caps: &Capabilities,
    operation: Operation,
    agc: &AgcSetting,
) -> Result<(), SdrHalError> {
    match agc {
        AgcSetting::Off => Ok(()),
        AgcSetting::Mode(_) if caps.agc_modes.is_empty() => Err(unsupported(operation, "agc")),
        AgcSetting::Mode(mode) if caps.agc_modes.contains(mode) => Ok(()),
        AgcSetting::Mode(_) => Err(SdrHalError::OutOfRange {
            operation,
            setting: "agc".into(),
            accepted: names(caps.agc_modes.iter().map(String::as_str)),
        }),
    }
}

/// One of the declared stream formats.
///
/// # Errors
///
/// `OutOfRange` with the declared formats.
pub fn check_format(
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

/// Device-specific settings with declared keys and accepted values.
///
/// # Errors
///
/// `Unsupported` for a key on a unit without device-specific settings; `OutOfRange` with the
/// declared keys for an unknown key, or with the accepted values of the descriptor.
pub fn check_device_settings(
    caps: &Capabilities,
    operation: Operation,
    settings: &[DeviceSetting],
) -> Result<(), SdrHalError> {
    for setting in settings {
        if caps.device_settings.is_empty() {
            return Err(unsupported(operation, "device_settings"));
        }
        let Some(descriptor) = caps.device_setting(&setting.key) else {
            return Err(SdrHalError::OutOfRange {
                operation,
                setting: setting.key.clone(),
                accepted: names(caps.device_settings.iter().map(|d| d.key.as_str())),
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

/// Problems of a set: empty, a range with `min > max`, a negative or non-finite decibel bound.
fn set_problem<T: RangeValue>(set: &ValueSet<T>) -> Option<&'static str> {
    match set {
        ValueSet::Ranges(ranges) if ranges.is_empty() => Some("empty"),
        ValueSet::List(values) if values.is_empty() => Some("empty"),
        ValueSet::Ranges(ranges) if ranges.iter().any(|r| r.min > r.max) => Some("inverted range"),
        ValueSet::Ranges(ranges) if ranges.iter().any(|r| r.min.partial_cmp(&r.max).is_none()) => {
            Some("unordered bound")
        }
        _ => None,
    }
}

fn unique<'a>(names: impl ExactSizeIterator<Item = &'a str>) -> bool {
    let len = names.len();
    let set: BTreeSet<_> = names.collect();
    set.len() == len && !set.contains("")
}

/// Sanity check of a capability set returned by a driver. Lists every problem found; an empty
/// list means the set is well-formed.
#[must_use]
pub fn check_capabilities(caps: &Capabilities) -> Vec<String> {
    let mut problems = Vec::new();
    let mut push = |what: &str, problem: &str| problems.push(format!("{what}: {problem}"));
    if caps.revision < 1 {
        push("revision", "below 1");
    }
    if let Some(p) = set_problem(&caps.frequencies) {
        push("frequencies", p);
    }
    if let Some(p) = set_problem(&caps.sample_rates) {
        push("sample rates", p);
    }
    if let Some(p) = caps.bandwidths.as_ref().and_then(set_problem) {
        push("bandwidths", p);
    }
    if caps.formats.is_empty() {
        push("formats", "empty");
    }
    let formats: BTreeSet<_> = caps.formats.iter().map(|f| f.format.name()).collect();
    if formats.len() != caps.formats.len() {
        push("formats", "listed twice");
    }
    if !unique(caps.gain.stages.iter().map(|s| s.name.as_str())) {
        push("gain stages", "names empty or repeated");
    }
    for stage in &caps.gain.stages {
        if let GainScale::Decibels(set) = &stage.scale
            && let Some(p) = set_problem(set)
        {
            push("gain stage scale", p);
        }
    }
    if let Some(p) = caps.gain.overall.as_ref().and_then(set_problem) {
        push("overall gain", p);
    }
    if !unique(caps.gain.presets.iter().map(|p| p.name.as_str())) {
        push("gain presets", "names empty or repeated");
    }
    if !unique(caps.agc_modes.iter().map(String::as_str)) {
        push("AGC modes", "empty or repeated");
    }
    if !unique(caps.device_settings.iter().map(|d| d.key.as_str())) {
        push("device settings", "keys empty or repeated");
    }
    for descriptor in &caps.device_settings {
        let malformed = match &descriptor.kind {
            SettingKind::Bool => false,
            SettingKind::Integer { min, max, step } => min > max || *step < 1,
            SettingKind::Float { min, max } => !(min.is_finite() && max.is_finite() && min <= max),
            SettingKind::Choice(choices) => {
                choices.is_empty() || !unique(choices.iter().map(String::as_str))
            }
        };
        if malformed {
            push("device setting", "malformed accepted values");
        } else if !descriptor.accepts(&descriptor.default) {
            push("device setting", "refuses its own default");
        }
    }
    problems
}

/// The device as handed out by the registry: every command checked by [`validate`] before it
/// reaches the driver; the status cleaned of any value the unit cannot have.
pub(crate) struct ValidatedDevice {
    inner: Box<dyn Device>,
}

impl ValidatedDevice {
    /// Wraps a device just opened; a malformed capability set closes it and fails Connect.
    pub(crate) fn wrap(mut inner: Box<dyn Device>) -> Result<Box<dyn Device>, SdrHalError> {
        let problems = check_capabilities(inner.capabilities());
        if !problems.is_empty() {
            let _ = inner.disconnect();
            return Err(SdrHalError::LibraryError {
                operation: Operation::Connect,
                code: MALFORMED_CAPABILITIES_CODE,
                context: format!(
                    "the driver reported malformed capabilities: {}",
                    problems.join("; ")
                ),
            });
        }
        Ok(Box::new(Self { inner }))
    }

    /// Validates against the current capabilities; the stream state is asked of the driver only
    /// when the command is not allowed while streaming.
    fn check(&self, command: Command<'_>) -> Result<(), SdrHalError> {
        let caps = self.inner.capabilities();
        let stream = if command.allowed_while_streaming(caps) {
            StreamState::Stopped
        } else {
            self.inner.status().stream
        };
        validate(command, caps, stream)
    }
}

impl Device for ValidatedDevice {
    fn descriptor(&self) -> &DeviceDescriptor {
        self.inner.descriptor()
    }

    fn disconnect(&mut self) -> Result<(), SdrHalError> {
        self.inner.disconnect()
    }

    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError> {
        let stream = self.inner.status().stream;
        let caps = self.inner.capabilities_for(settings);
        validate(Command::Configure(settings), &caps, stream)?;
        drop(caps);
        self.inner.configure(settings)
    }

    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError> {
        self.check(Command::Frequency(frequency))?;
        self.inner.set_frequency(frequency)
    }

    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError> {
        self.check(Command::SampleRate(rate))?;
        self.inner.set_sample_rate(rate)
    }

    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError> {
        self.check(Command::Bandwidth(bandwidth))?;
        self.inner.set_bandwidth(bandwidth)
    }

    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError> {
        self.check(Command::Gain(gain))?;
        self.inner.set_gain(gain)
    }

    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError> {
        self.check(Command::Agc(agc))?;
        self.inner.set_agc(agc)
    }

    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError> {
        self.check(Command::BiasTee(enabled))?;
        self.inner.set_bias_tee(enabled)
    }

    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError> {
        // The driver's reader, untouched: no check, no allocation, no lock on the sample path.
        self.inner.start_stream()
    }

    fn stop_stream(&mut self) -> Result<(), SdrHalError> {
        self.inner.stop_stream()
    }

    fn capabilities(&self) -> &Capabilities {
        self.inner.capabilities()
    }

    fn capabilities_for(&self, settings: &DeviceSettings) -> Cow<'_, Capabilities> {
        self.inner.capabilities_for(settings)
    }

    fn status(&self) -> DeviceStatus {
        let mut status = self.inner.status();
        let caps = self.inner.capabilities();
        // No value the unit cannot have: no temperature without a sensor, no Bias-T state
        // without a Bias-T.
        if !caps.temperature_sensor {
            status.temperature = None;
        }
        if !caps.has_bias_tee() {
            status.bias_tee = None;
        }
        status
    }
}

#[cfg(test)]
mod tests;
