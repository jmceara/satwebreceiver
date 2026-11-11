// SPDX-License-Identifier: GPL-3.0-or-later

//! Capabilities of a connected unit: what it really supports, nothing presumed from its model.
//!
//! Every feature can be represented as absent: an empty set, `None`, `Unsupported` or `false`.

use swr_core::SampleFormat;

use super::settings::{GainLevel, SettingValue};
use super::units::{Decibels, Hertz, SamplesPerSecond, ValueSet};

/// Scale of a gain stage.
#[derive(Clone, Debug, PartialEq)]
pub enum GainScale {
    /// Gains in decibels.
    Decibels(ValueSet<Decibels>),
    /// Positions 0 to `max` with no calibrated decibel value.
    Index {
        /// Highest position.
        max: u32,
    },
}

impl GainScale {
    /// Whether the scale accepts the level (and the level is of the scale's kind).
    #[must_use]
    pub fn accepts(&self, level: GainLevel) -> bool {
        match (self, level) {
            (Self::Decibels(set), GainLevel::Decibels(db)) => set.contains(db),
            (Self::Index { max }, GainLevel::Index(i)) => i <= *max,
            _ => false,
        }
    }
}

/// A named gain stage (for example `lna`, `mixer`, `vga`).
#[derive(Clone, Debug, PartialEq)]
pub struct GainStage {
    /// Stable `snake_case` name.
    pub name: String,
    /// Accepted levels.
    pub scale: GainScale,
}

/// A named gain preset (for example a linearity or sensitivity table).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GainPreset {
    /// Stable `snake_case` name.
    pub name: String,
    /// Highest index of the preset; indexes run from 0.
    pub max_index: u32,
}

/// Gain model of the unit. A unit with no gain control has no stage, no overall range and no
/// preset.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GainModel {
    /// Stages that can be set individually.
    pub stages: Vec<GainStage>,
    /// Range of the overall gain mode, when the driver offers one.
    pub overall: Option<ValueSet<Decibels>>,
    /// Presets.
    pub presets: Vec<GainPreset>,
}

impl GainModel {
    /// The stage with this name.
    #[must_use]
    pub fn stage(&self, name: &str) -> Option<&GainStage> {
        self.stages.iter().find(|s| s.name == name)
    }

    /// The preset with this name.
    #[must_use]
    pub fn preset(&self, name: &str) -> Option<&GainPreset> {
        self.presets.iter().find(|p| p.name == name)
    }
}

/// Bias-T support of the unit.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum BiasTeeSupport {
    /// The unit has no Bias-T that the driver can control.
    #[default]
    Unsupported,
    /// The unit has a controllable Bias-T.
    Supported {
        /// Whether the driver can read the actual state back from the unit; otherwise the state
        /// reported is the last commanded one.
        readback: bool,
        /// Output voltage in millivolts, when documented.
        voltage_mv: Option<u32>,
        /// Maximum output current in milliamperes, when documented.
        max_current_ma: Option<u32>,
        /// Other limitations, as fixed English sentences written by the driver.
        limitations: Vec<String>,
    },
}

/// A stream format the unit can deliver.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StreamFormat {
    /// Sample format of the stream.
    pub format: SampleFormat,
    /// Significant bits per component (for example 12 for a 12-bit converter delivered as
    /// `cs16`); `None` when not known.
    pub resolution_bits: Option<u8>,
}

/// Which settings the unit accepts while the stream is running. Any other change needs the
/// stream stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)] // one flag per setting, read independently
pub struct StreamingChanges {
    /// Center frequency.
    pub frequency: bool,
    /// Sample rate.
    pub sample_rate: bool,
    /// Bandwidth.
    pub bandwidth: bool,
    /// Gain.
    pub gain: bool,
    /// Automatic gain control.
    pub agc: bool,
    /// Bias-T.
    pub bias_tee: bool,
}

/// Type and accepted values of a device-specific setting.
#[derive(Clone, Debug, PartialEq)]
pub enum SettingKind {
    /// On or off.
    Bool,
    /// A whole number in `[min, max]`, in steps of `step` counted from `min` (1 for every value).
    Integer {
        /// Lowest value.
        min: i64,
        /// Highest value.
        max: i64,
        /// Step, at least 1.
        step: i64,
    },
    /// A real number in `[min, max]`.
    Float {
        /// Lowest value.
        min: f64,
        /// Highest value.
        max: f64,
    },
    /// One of the listed stable identifiers.
    Choice(Vec<String>),
}

/// Description of a device-specific setting: everything that is particular to a model goes
/// through these descriptors, never through the contract itself.
#[derive(Clone, Debug, PartialEq)]
pub struct SettingDescriptor {
    /// Stable `snake_case` key, unique within the unit.
    pub key: String,
    /// Short English label for the interface.
    pub label: String,
    /// Type and accepted values.
    pub kind: SettingKind,
    /// Default value; accepted by the descriptor.
    pub default: SettingValue,
}

impl SettingDescriptor {
    /// Whether the descriptor accepts the value (right type, inside the accepted values).
    #[must_use]
    pub fn accepts(&self, value: &SettingValue) -> bool {
        match (&self.kind, value) {
            (SettingKind::Bool, SettingValue::Bool(_)) => true,
            (SettingKind::Integer { min, max, step }, SettingValue::Integer(v)) => {
                (min..=max).contains(&v)
                    && (*step <= 1 || (i128::from(*v) - i128::from(*min)) % i128::from(*step) == 0)
            }
            (SettingKind::Float { min, max }, SettingValue::Float(v)) => {
                v.is_finite() && (min..=max).contains(&v)
            }
            (SettingKind::Choice(choices), SettingValue::Choice(v)) => choices.contains(v),
            _ => false,
        }
    }
}

/// Capabilities of the connected unit, read from the unit where the library allows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Capabilities {
    /// Incremented by the driver each time the capabilities change (some change after a setting
    /// changes, for example the bandwidths after the sample rate). Starts at 1.
    pub revision: u32,
    /// Tunable center frequencies.
    pub frequencies: ValueSet<Hertz>,
    /// Sample rates.
    pub sample_rates: ValueSet<SamplesPerSecond>,
    /// Analog bandwidths; `None` when the bandwidth cannot be set.
    pub bandwidths: Option<ValueSet<Hertz>>,
    /// Gain model.
    pub gain: GainModel,
    /// AGC modes (stable `snake_case` identifiers); empty when the unit has no AGC.
    pub agc_modes: Vec<String>,
    /// Bias-T.
    pub bias_tee: BiasTeeSupport,
    /// Whether the unit has a temperature sensor the driver can read.
    pub temperature_sensor: bool,
    /// Stream formats; at least one. The first is the driver's preferred format.
    pub formats: Vec<StreamFormat>,
    /// Settings accepted while streaming.
    pub streaming_changes: StreamingChanges,
    /// Device-specific settings.
    pub device_settings: Vec<SettingDescriptor>,
}

impl Capabilities {
    /// Whether the unit can stream in this format.
    #[must_use]
    pub fn supports_format(&self, format: SampleFormat) -> bool {
        self.formats.iter().any(|f| f.format == format)
    }

    /// Whether the unit has a controllable Bias-T.
    #[must_use]
    pub fn has_bias_tee(&self) -> bool {
        matches!(self.bias_tee, BiasTeeSupport::Supported { .. })
    }

    /// The descriptor of a device-specific setting.
    #[must_use]
    pub fn device_setting(&self, key: &str) -> Option<&SettingDescriptor> {
        self.device_settings.iter().find(|d| d.key == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract::units::ValueRange;

    fn integer(min: i64, max: i64, step: i64) -> SettingDescriptor {
        SettingDescriptor {
            key: "ppm".into(),
            label: "Frequency correction".into(),
            kind: SettingKind::Integer { min, max, step },
            default: SettingValue::Integer(0),
        }
    }

    #[test]
    fn integer_descriptors_check_range_and_step() {
        let d = integer(-100, 100, 1);
        assert!(d.accepts(&d.default));
        assert!(d.accepts(&SettingValue::Integer(-100)));
        assert!(!d.accepts(&SettingValue::Integer(101)));
        let stepped = integer(0, 30, 10);
        assert!(stepped.accepts(&SettingValue::Integer(20)));
        assert!(!stepped.accepts(&SettingValue::Integer(25)));
    }

    #[test]
    fn descriptors_refuse_a_value_of_another_type() {
        let d = integer(0, 10, 1);
        assert!(!d.accepts(&SettingValue::Bool(true)));
        assert!(!d.accepts(&SettingValue::Float(1.0)));
        assert!(!d.accepts(&SettingValue::Choice("1".into())));
    }

    #[test]
    fn float_bool_and_choice_descriptors() {
        let float = SettingDescriptor {
            key: "if_gain".into(),
            label: "IF gain".into(),
            kind: SettingKind::Float { min: 0.0, max: 1.5 },
            default: SettingValue::Float(0.5),
        };
        assert!(float.accepts(&SettingValue::Float(1.5)));
        assert!(!float.accepts(&SettingValue::Float(1.6)));
        assert!(!float.accepts(&SettingValue::Float(f64::NAN)));
        let flag = SettingDescriptor {
            key: "offset_tuning".into(),
            label: "Offset tuning".into(),
            kind: SettingKind::Bool,
            default: SettingValue::Bool(false),
        };
        assert!(flag.accepts(&SettingValue::Bool(true)));
        let choice = SettingDescriptor {
            key: "direct_sampling".into(),
            label: "Direct sampling".into(),
            kind: SettingKind::Choice(vec!["off".into(), "i_branch".into(), "q_branch".into()]),
            default: SettingValue::Choice("off".into()),
        };
        assert!(choice.accepts(&choice.default));
        assert!(!choice.accepts(&SettingValue::Choice("both".into())));
    }

    #[test]
    fn gain_scales_accept_only_their_kind() {
        let db = GainScale::Decibels(ValueSet::Ranges(vec![ValueRange::stepped(
            Decibels(0.0),
            Decibels(70.0),
            Decibels(1.0),
        )]));
        assert!(db.accepts(GainLevel::Decibels(Decibels(30.0))));
        assert!(!db.accepts(GainLevel::Decibels(Decibels(30.5))));
        assert!(!db.accepts(GainLevel::Index(3)));
        let index = GainScale::Index { max: 15 };
        assert!(index.accepts(GainLevel::Index(15)));
        assert!(!index.accepts(GainLevel::Index(16)));
        assert!(!index.accepts(GainLevel::Decibels(Decibels(1.0))));
    }

    #[test]
    fn a_unit_without_features_is_representable() {
        let caps = Capabilities {
            revision: 1,
            frequencies: ValueSet::Ranges(vec![ValueRange::continuous(Hertz(1), Hertz(2))]),
            sample_rates: ValueSet::List(vec![SamplesPerSecond(1)]),
            bandwidths: None,
            gain: GainModel::default(),
            agc_modes: Vec::new(),
            bias_tee: BiasTeeSupport::Unsupported,
            temperature_sensor: false,
            formats: vec![StreamFormat {
                format: SampleFormat::Cu8,
                resolution_bits: Some(8),
            }],
            streaming_changes: StreamingChanges::default(),
            device_settings: Vec::new(),
        };
        assert!(!caps.has_bias_tee());
        assert!(caps.supports_format(SampleFormat::Cu8));
        assert!(!caps.supports_format(SampleFormat::Cf32));
        assert!(caps.gain.stage("lna").is_none());
        assert!(caps.device_setting("ppm").is_none());
    }
}
