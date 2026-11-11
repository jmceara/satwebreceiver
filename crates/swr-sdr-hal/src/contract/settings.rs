// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings of a device: the values a caller commands and the values a driver reports as applied.

use swr_core::SampleFormat;

use super::units::{Decibels, Hertz, SamplesPerSecond};

/// Level of one gain stage, in the scale the stage declares
/// ([`GainScale`](super::capabilities::GainScale)).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GainLevel {
    /// A gain in decibels.
    Decibels(Decibels),
    /// A position of a stage or preset without a calibrated decibel scale, from 0 to its maximum.
    Index(u32),
}

/// Gain of one named stage.
#[derive(Clone, Debug, PartialEq)]
pub struct StageGain {
    /// Stage name, as listed in the gain model.
    pub stage: String,
    /// Level of the stage.
    pub level: GainLevel,
}

/// How the gain of a device is set. Used by `SetGain`, `Configure` and the device status.
#[derive(Clone, Debug, PartialEq)]
pub enum GainMode {
    /// One overall gain, distributed over the stages by the driver.
    Overall(Decibels),
    /// Named stages set individually. As a command, the listed stages change and the others keep
    /// their level; as an applied value, every stage of the model is listed.
    Stages(Vec<StageGain>),
    /// A named preset of the device (a linearity or sensitivity table) at an index.
    Preset {
        /// Preset name, as listed in the gain model.
        name: String,
        /// Position in the preset, from 0 to its maximum.
        index: u32,
    },
}

/// Automatic gain control command or state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum AgcSetting {
    /// Automatic gain control off: the gain mode applies.
    #[default]
    Off,
    /// One of the AGC modes listed in the capabilities (stable `snake_case` identifier).
    Mode(String),
}

/// Value of a device-specific setting.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingValue {
    /// On or off.
    Bool(bool),
    /// A whole number.
    Integer(i64),
    /// A real number.
    Float(f64),
    /// One of the choices of the descriptor.
    Choice(String),
}

/// A device-specific setting: key of its descriptor and value.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSetting {
    /// Key of the setting descriptor.
    pub key: String,
    /// Value of the setting.
    pub value: SettingValue,
}

/// A complete set of device settings, the argument of `Configure`, validated as a whole before
/// anything is applied. The same type reports the settings actually applied.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceSettings {
    /// Center frequency.
    pub frequency: Hertz,
    /// Sample rate.
    pub sample_rate: SamplesPerSecond,
    /// Analog bandwidth; `None` lets the driver choose (or the device has no bandwidth setting).
    pub bandwidth: Option<Hertz>,
    /// Gain.
    pub gain: GainMode,
    /// Automatic gain control.
    pub agc: AgcSetting,
    /// Bias-T on or off; must be `false` on a device without Bias-T.
    pub bias_tee: bool,
    /// Sample format of the stream; one of the formats of the capabilities.
    pub format: SampleFormat,
    /// Device-specific settings; a setting not listed keeps its default.
    pub device_settings: Vec<DeviceSetting>,
}
