// SPDX-License-Identifier: GPL-3.0-or-later

//! The measurement source contract: named measurements with unit, value and provenance.

use std::fmt;

/// Where a value comes from. The interface labels everything that is not `Measured`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provenance {
    /// Read from the system or counted by the application.
    Measured,
    /// Computed from measured values (a rate, a percentage of a total).
    Calculated,
    /// A guess the application cannot verify; always shown as an estimate.
    Estimate,
    /// The source could not provide the value; there is no value.
    Unavailable,
}

impl Provenance {
    /// Stable name used in the API: `measured`, `calculated`, `estimate`, `unavailable`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Measured => "measured",
            Self::Calculated => "calculated",
            Self::Estimate => "estimate",
            Self::Unavailable => "unavailable",
        }
    }
}

/// The value of a measurement.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A whole number (seconds, bytes, counts).
    Integer(u64),
    /// A real number (percentages, temperatures).
    Number(f64),
    /// A text (operating system, version).
    Text(String),
}

impl Value {
    /// The value as a number, when it is numeric.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Integer(value) => Some(*value as f64),
            Self::Number(value) => Some(*value),
            Self::Text(_) => None,
        }
    }
}

/// Values from which the interface shows a measurement as a warning and as an error. They come
/// from the performance profile (and its overrides), never from the interface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    /// The value from which a warning is shown.
    pub warning: f64,
    /// The value from which an error is shown; never below `warning`.
    pub error: f64,
}

impl Thresholds {
    /// Thresholds with the error value raised to the warning value when it is below it, so a
    /// profile override that inverts them cannot produce an error before a warning.
    #[must_use]
    pub fn new(warning: f64, error: f64) -> Self {
        Self {
            warning,
            error: error.max(warning),
        }
    }
}

/// How a numeric measurement behaves over time, for its history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MeasurementKind {
    /// A level that goes up and down (a percentage, a temperature, a size).
    #[default]
    Gauge,
    /// A count that only grows and returns to 0 at a restart; a drop is a reset, never a
    /// negative increase.
    Counter,
}

impl MeasurementKind {
    /// Stable name used in the API: `gauge`, `counter`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gauge => "gauge",
            Self::Counter => "counter",
        }
    }
}

/// Declaration of a measurement a source provides. Declared once at registration, so a failing
/// source can still report each of its measurements as `unavailable`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasurementSpec {
    /// Name, `<group>.<subject>` in lowercase letters, digits, `_` and `.`: a stable contract.
    pub name: &'static str,
    /// Unit: `s`, `bytes`, `percent`, `celsius`, or `text` for texts.
    pub unit: &'static str,
    /// Whether the numeric values are kept in a history (texts never are).
    pub history: bool,
    /// Warning and error thresholds, when the measurement has them.
    pub thresholds: Option<Thresholds>,
    /// Whether the measurement is a level or a count that only grows.
    pub kind: MeasurementKind,
}

impl MeasurementSpec {
    /// A measurement without thresholds.
    #[must_use]
    pub fn new(name: &'static str, unit: &'static str, history: bool) -> Self {
        Self {
            name,
            unit,
            history,
            thresholds: None,
            kind: MeasurementKind::Gauge,
        }
    }

    /// The same measurement declared as a count that only grows.
    #[must_use]
    pub fn counter(mut self) -> Self {
        self.kind = MeasurementKind::Counter;
        self
    }

    /// The same measurement with warning and error thresholds.
    #[must_use]
    pub fn with_thresholds(mut self, warning: f64, error: f64) -> Self {
        self.thresholds = Some(Thresholds::new(warning, error));
        self
    }
}

/// One reading of a measurement, returned by a source.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    /// Name declared in the source's [`MeasurementSpec`] list.
    pub name: &'static str,
    /// The value; `None` with [`Provenance::Unavailable`].
    pub value: Option<Value>,
    /// Where the value comes from.
    pub provenance: Provenance,
}

impl Reading {
    /// A value read from the system.
    #[must_use]
    pub fn measured(name: &'static str, value: Value) -> Self {
        Self {
            name,
            value: Some(value),
            provenance: Provenance::Measured,
        }
    }

    /// A value computed from measured values.
    #[must_use]
    pub fn calculated(name: &'static str, value: Value) -> Self {
        Self {
            name,
            value: Some(value),
            provenance: Provenance::Calculated,
        }
    }

    /// A value the application cannot verify.
    #[must_use]
    pub fn estimate(name: &'static str, value: Value) -> Self {
        Self {
            name,
            value: Some(value),
            provenance: Provenance::Estimate,
        }
    }

    /// No value could be obtained.
    #[must_use]
    pub fn unavailable(name: &'static str) -> Self {
        Self {
            name,
            value: None,
            provenance: Provenance::Unavailable,
        }
    }
}

/// How often a source is sampled, relative to the monitoring interval of the performance profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IntervalGroup {
    /// Every `monitoringIntervalMs` (CPU, memory, processing metrics).
    Fast,
    /// Every sixth interval (storage, general information): values that change slowly.
    Slow,
}

impl IntervalGroup {
    /// Both groups.
    pub const ALL: [Self; 2] = [Self::Fast, Self::Slow];

    /// How many monitoring intervals one period of the group lasts.
    #[must_use]
    pub fn multiplier(self) -> u32 {
        match self {
            Self::Fast => 1,
            Self::Slow => 6,
        }
    }

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Slow => "slow",
        }
    }
}

/// Failure of a source while sampling. The measurements of the source become `unavailable` and
/// the service continues.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFailure(String);

impl SourceFailure {
    /// A failure with a message that contains no secret.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for SourceFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for SourceFailure {}

/// A provider of measurements. Registered at the composition root; the service never depends on
/// what a source reads.
pub trait MeasurementSource: Send {
    /// Stable identifier of the source.
    fn id(&self) -> &'static str;

    /// How often the source is sampled.
    fn group(&self) -> IntervalGroup;

    /// The measurements the source provides, fixed for the life of the source.
    fn specs(&self) -> Vec<MeasurementSpec>;

    /// Takes a sample. May block briefly (system calls); it runs off the acquisition threads and
    /// off the asynchronous workers. A measurement missing from the result is `unavailable`.
    ///
    /// # Errors
    /// A failure makes every measurement of the source `unavailable` until the next sample.
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure>;
}

/// A name is valid when it is lowercase letters, digits, `_` and `.`, with `.` neither first,
/// last nor repeated, and at most 64 characters.
#[must_use]
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('.')
        && !name.ends_with('.')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provenance_names_are_stable() {
        let names: Vec<_> = [
            Provenance::Measured,
            Provenance::Calculated,
            Provenance::Estimate,
            Provenance::Unavailable,
        ]
        .into_iter()
        .map(Provenance::name)
        .collect();
        assert_eq!(names, ["measured", "calculated", "estimate", "unavailable"]);
    }

    #[test]
    fn unavailable_has_no_value() {
        let reading = Reading::unavailable("cpu.usage");
        assert_eq!(reading.value, None);
        assert_eq!(reading.provenance, Provenance::Unavailable);
    }

    #[test]
    fn names_are_validated() {
        for ok in ["general.uptime", "cpu.usage_percent", "a1"] {
            assert!(is_valid_name(ok), "{ok}");
        }
        for bad in ["", ".a", "a.", "a..b", "A.b", "a b", "a-b"] {
            assert!(!is_valid_name(bad), "{bad:?}");
        }
        assert!(!is_valid_name(&"a".repeat(65)));
    }

    #[test]
    fn numeric_values_convert() {
        assert_eq!(Value::Integer(3).as_f64(), Some(3.0));
        assert_eq!(Value::Number(1.5).as_f64(), Some(1.5));
        assert_eq!(Value::Text("x".into()).as_f64(), None);
    }
}
