// SPDX-License-Identifier: GPL-3.0-or-later

//! Stage factories and the parameter model (task 069, `docs/modules/swr-plugin.md#stage-factories`):
//! the descriptors of a stage's parameters (the single source for plugin metadata, the API and
//! the generated forms of the interface), their validation, and the factory that builds a stage
//! from a validated parameter set.

use std::collections::BTreeMap;
use std::fmt;

use swr_core::{Parameter, PerformanceProfile};

use crate::stage::{ParameterValue, Stage};

/// Longest parameter key, in bytes.
pub const MAX_PARAMETER_KEY: usize = 64;
/// Longest text value any parameter may declare.
pub const MAX_TEXT_PARAMETER: usize = 256;

/// The type and limits of a parameter.
#[derive(Clone, Debug, PartialEq)]
pub enum ParameterKind {
    /// A whole number in `[min, max]`, a multiple of `step` from `min`.
    Integer {
        /// Smallest value.
        min: i64,
        /// Largest value.
        max: i64,
        /// Step (1 for any).
        step: i64,
    },
    /// A finite real number in `[min, max]`.
    Float {
        /// Smallest value.
        min: f64,
        /// Largest value.
        max: f64,
    },
    /// On or off.
    Boolean,
    /// One of the listed names.
    Enumeration(Vec<String>),
    /// A text of at most `max_len` bytes, printable.
    Text {
        /// Longest text.
        max_len: usize,
    },
}

/// The descriptor of one parameter of a stage.
#[derive(Clone, Debug, PartialEq)]
pub struct ParameterDescriptor {
    /// Key, unique in the stage: lowercase letters, digits and `_`.
    pub key: String,
    /// Type and limits.
    pub kind: ParameterKind,
    /// Unit (`Hz`, `s`, `dB`), when it has one.
    pub unit: Option<String>,
    /// Value when none is given.
    pub default: ParameterValue,
    /// Key of the description text of the interface (`stage.<kind>.<key>`).
    pub description_key: String,
    /// Whether it may change while the pipeline runs; otherwise a change needs a restart.
    pub live: bool,
}

impl ParameterDescriptor {
    /// A descriptor; `description_key` defaults to `stage.<key>`.
    #[must_use]
    pub fn new(key: &str, kind: ParameterKind, default: ParameterValue) -> Self {
        Self {
            key: key.to_owned(),
            kind,
            unit: None,
            default,
            description_key: format!("stage.{key}"),
            live: false,
        }
    }

    /// The same with a unit.
    #[must_use]
    pub fn unit(self, unit: &str) -> Self {
        Self {
            unit: Some(unit.to_owned()),
            ..self
        }
    }

    /// The same, changeable while running.
    #[must_use]
    pub fn live(self) -> Self {
        Self { live: true, ..self }
    }

    /// The same with another description key.
    #[must_use]
    pub fn described_by(self, key: &str) -> Self {
        Self {
            description_key: key.to_owned(),
            ..self
        }
    }
}

/// Why a parameter value or set was refused. Names the parameter, never an internal structure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParameterIssue {
    /// The stage has no parameter with this key.
    Unknown(String),
    /// The value is of another type.
    WrongType(String),
    /// Outside the range, or not on the step.
    OutOfRange(String),
    /// Not one of the names of the enumeration.
    NotAChoice(String),
    /// Too long or not printable.
    InvalidText(String),
    /// The descriptor itself is wrong (default out of its own range, bad key, repeated key).
    InvalidDescriptor(String),
}

impl ParameterIssue {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unknown(_) => "pipeline.unknown_parameter",
            Self::WrongType(_) => "pipeline.parameter_type",
            Self::OutOfRange(_) => "pipeline.parameter_range",
            Self::NotAChoice(_) => "pipeline.parameter_choice",
            Self::InvalidText(_) => "pipeline.parameter_text",
            Self::InvalidDescriptor(_) => "pipeline.invalid_parameter_descriptor",
        }
    }

    /// The parameter concerned.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Unknown(k)
            | Self::WrongType(k)
            | Self::OutOfRange(k)
            | Self::NotAChoice(k)
            | Self::InvalidText(k)
            | Self::InvalidDescriptor(k) => k,
        }
    }
}

impl fmt::Display for ParameterIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(k) => write!(f, "no parameter `{k}`"),
            Self::WrongType(k) => write!(f, "parameter `{k}` has another type"),
            Self::OutOfRange(k) => write!(f, "parameter `{k}` is out of range"),
            Self::NotAChoice(k) => write!(f, "parameter `{k}` is not one of its choices"),
            Self::InvalidText(k) => write!(f, "parameter `{k}` is too long or not printable"),
            Self::InvalidDescriptor(k) => write!(f, "the descriptor of `{k}` is not valid"),
        }
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= MAX_PARAMETER_KEY
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// Checks one value against its descriptor.
///
/// # Errors
///
/// The [`ParameterIssue`] of the value.
pub fn check_value(
    descriptor: &ParameterDescriptor,
    value: &ParameterValue,
) -> Result<(), ParameterIssue> {
    let key = || descriptor.key.clone();
    match (&descriptor.kind, value) {
        (ParameterKind::Integer { min, max, step }, ParameterValue::Integer(v)) => {
            let on_step =
                *step <= 1 || (i128::from(*v) - i128::from(*min)) % i128::from(*step) == 0;
            if (min..=max).contains(&v) && on_step {
                Ok(())
            } else {
                Err(ParameterIssue::OutOfRange(key()))
            }
        }
        (ParameterKind::Float { min, max }, ParameterValue::Float(v)) => {
            if v.is_finite() && (min..=max).contains(&v) {
                Ok(())
            } else {
                Err(ParameterIssue::OutOfRange(key()))
            }
        }
        (ParameterKind::Boolean, ParameterValue::Bool(_)) => Ok(()),
        (ParameterKind::Enumeration(choices), ParameterValue::Text(v)) => {
            if choices.contains(v) {
                Ok(())
            } else {
                Err(ParameterIssue::NotAChoice(key()))
            }
        }
        (ParameterKind::Text { max_len }, ParameterValue::Text(v)) => {
            if v.len() <= (*max_len).min(MAX_TEXT_PARAMETER) && !v.chars().any(char::is_control) {
                Ok(())
            } else {
                Err(ParameterIssue::InvalidText(key()))
            }
        }
        _ => Err(ParameterIssue::WrongType(key())),
    }
}

/// Checks the descriptors themselves: valid, unique keys and defaults inside their own limits.
///
/// # Errors
///
/// Every [`ParameterIssue::InvalidDescriptor`].
pub fn check_descriptors(descriptors: &[ParameterDescriptor]) -> Result<(), Vec<ParameterIssue>> {
    let mut issues = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for descriptor in descriptors {
        if !valid_key(&descriptor.key)
            || !seen.insert(descriptor.key.as_str())
            || check_value(descriptor, &descriptor.default).is_err()
        {
            issues.push(ParameterIssue::InvalidDescriptor(descriptor.key.clone()));
        }
    }
    if issues.is_empty() {
        Ok(())
    } else {
        Err(issues)
    }
}

/// A validated set of parameter values: every parameter of the stage, the given value or its
/// default.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ParameterSet {
    values: BTreeMap<String, ParameterValue>,
}

impl ParameterSet {
    /// The value of `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&ParameterValue> {
        self.values.get(key)
    }

    /// A real value (an integer is converted).
    #[must_use]
    pub fn float(&self, key: &str) -> Option<f64> {
        match self.values.get(key)? {
            ParameterValue::Float(v) => Some(*v),
            #[allow(clippy::cast_precision_loss)] // parameter integers are small
            ParameterValue::Integer(v) => Some(*v as f64),
            _ => None,
        }
    }

    /// An integer value.
    #[must_use]
    pub fn integer(&self, key: &str) -> Option<i64> {
        match self.values.get(key)? {
            ParameterValue::Integer(v) => Some(*v),
            _ => None,
        }
    }

    /// Every value, by key.
    #[must_use]
    pub fn values(&self) -> &BTreeMap<String, ParameterValue> {
        &self.values
    }

    /// Replaces one value, already checked against its descriptor by the caller (a run-time
    /// change applied by the engine).
    pub fn set_value(&mut self, key: &str, value: ParameterValue) {
        self.values.insert(key.to_owned(), value);
    }
}

/// Resolves the values given for a stage against its descriptors: unknown keys refused, each value
/// checked, the defaults filled in.
///
/// # Errors
///
/// Every [`ParameterIssue`] found.
pub fn resolve(
    descriptors: &[ParameterDescriptor],
    given: &BTreeMap<String, ParameterValue>,
) -> Result<ParameterSet, Vec<ParameterIssue>> {
    let mut issues = Vec::new();
    for key in given.keys() {
        if !descriptors.iter().any(|d| &d.key == key) {
            issues.push(ParameterIssue::Unknown(key.clone()));
        }
    }
    let mut set = ParameterSet::default();
    for descriptor in descriptors {
        let value = given.get(&descriptor.key).unwrap_or(&descriptor.default);
        match check_value(descriptor, value) {
            Ok(()) => set.set_value(&descriptor.key, value.clone()),
            Err(issue) => issues.push(issue),
        }
    }
    if issues.is_empty() {
        Ok(set)
    } else {
        Err(issues)
    }
}

/// What a factory may read when it builds a stage: the performance profile (block sizes, buffer
/// limits) and the sample rate the stage's input will have.
#[derive(Clone, Copy, Debug)]
pub struct BuildContext<'a> {
    /// The profile of this machine.
    pub profile: &'a PerformanceProfile,
    /// Sample rate of the stage's input, samples per second (0 when the stage takes no samples).
    pub input_rate: f64,
}

impl BuildContext<'_> {
    /// The block size of the profile, samples.
    #[must_use]
    pub fn block_samples(&self) -> usize {
        self.profile.count(Parameter::BlockSizeSamples)
    }
}

/// Why a factory could not build its stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildError {
    /// Stable code.
    pub code: &'static str,
    /// Safe message, naming the parameter when one is the cause.
    pub message: String,
}

/// A minimum value of a performance-profile parameter a stage needs (for example a larger FFT
/// than the smallest profile allows).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requirement {
    /// The parameter.
    pub parameter: Parameter,
    /// Its smallest acceptable value.
    pub minimum: u32,
}

/// Builds the stages of one kind.
pub trait StageFactory: Send + Sync {
    /// Stage kind it builds (`<plugin>.<stage>` or `engine.<stage>`).
    fn kind(&self) -> &str;

    /// Descriptors of the parameters.
    fn parameters(&self) -> &[ParameterDescriptor];

    /// What the stage needs from the performance profile; empty by default.
    fn requirements(&self) -> &[Requirement] {
        &[]
    }

    /// Sample rate of the stage's output for `input_rate` (a resampler changes it); the input rate
    /// by default.
    fn output_rate(&self, _parameters: &ParameterSet, input_rate: f64) -> f64 {
        input_rate
    }

    /// Builds a stage. Every allocation of the stage happens here (buffers, tables, filter
    /// state), so its steady state allocates nothing.
    ///
    /// # Errors
    ///
    /// [`BuildError`].
    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn descriptors() -> Vec<ParameterDescriptor> {
        vec![
            ParameterDescriptor::new(
                "taps",
                ParameterKind::Integer {
                    min: 3,
                    max: 99,
                    step: 2,
                },
                ParameterValue::Integer(11),
            ),
            ParameterDescriptor::new(
                "shift_hz",
                ParameterKind::Float {
                    min: -1e6,
                    max: 1e6,
                },
                ParameterValue::Float(0.0),
            )
            .unit("Hz")
            .live(),
            ParameterDescriptor::new(
                "enabled",
                ParameterKind::Boolean,
                ParameterValue::Bool(true),
            ),
            ParameterDescriptor::new(
                "mode",
                ParameterKind::Enumeration(vec!["a".to_owned(), "b".to_owned()]),
                ParameterValue::Text("a".to_owned()),
            ),
            ParameterDescriptor::new(
                "label",
                ParameterKind::Text { max_len: 8 },
                ParameterValue::Text(String::new()),
            ),
        ]
    }

    fn given(pairs: &[(&str, ParameterValue)]) -> BTreeMap<String, ParameterValue> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn defaults_fill_what_is_not_given() {
        let set = resolve(&descriptors(), &BTreeMap::new()).unwrap_or_default();
        assert_eq!(set.integer("taps"), Some(11));
        assert_eq!(set.float("shift_hz"), Some(0.0));
        assert_eq!(set.float("taps"), Some(11.0));
        assert_eq!(set.values().len(), 5);
        assert!(check_descriptors(&descriptors()).is_ok());
    }

    #[test]
    fn every_kind_of_wrong_value_is_named() {
        let issues = resolve(
            &descriptors(),
            &given(&[
                ("taps", ParameterValue::Integer(12)),
                ("shift_hz", ParameterValue::Float(f64::NAN)),
                ("enabled", ParameterValue::Integer(1)),
                ("mode", ParameterValue::Text("c".to_owned())),
                ("label", ParameterValue::Text("much too long".to_owned())),
                ("nope", ParameterValue::Bool(true)),
            ]),
        )
        .unwrap_err();
        let codes: Vec<_> = issues
            .iter()
            .map(|i| (i.key().to_owned(), i.code()))
            .collect();
        assert!(codes.contains(&("nope".to_owned(), "pipeline.unknown_parameter")));
        assert!(codes.contains(&("taps".to_owned(), "pipeline.parameter_range")));
        assert!(codes.contains(&("shift_hz".to_owned(), "pipeline.parameter_range")));
        assert!(codes.contains(&("enabled".to_owned(), "pipeline.parameter_type")));
        assert!(codes.contains(&("mode".to_owned(), "pipeline.parameter_choice")));
        assert!(codes.contains(&("label".to_owned(), "pipeline.parameter_text")));
        assert_eq!(issues.len(), 6);
    }

    #[test]
    fn bad_descriptors_are_refused() {
        let mut bad = descriptors();
        bad.push(bad[0].clone());
        bad.push(ParameterDescriptor::new(
            "Bad Key",
            ParameterKind::Boolean,
            ParameterValue::Bool(false),
        ));
        bad.push(ParameterDescriptor::new(
            "wrong_default",
            ParameterKind::Integer {
                min: 0,
                max: 1,
                step: 1,
            },
            ParameterValue::Integer(5),
        ));
        let issues = check_descriptors(&bad).unwrap_err();
        assert_eq!(issues.len(), 3);
    }
}
