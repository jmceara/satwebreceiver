// SPDX-License-Identifier: GPL-3.0-or-later

//! Units of the contract, ranges and sets of accepted values.
//!
//! Every quantity carries its unit in its type. An unknown value is absent (`Option`), never zero.

use std::cmp::Ordering;
use std::fmt;

/// A frequency or a bandwidth, in hertz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Hertz(pub u64);

/// A sample rate, in complex samples per second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SamplesPerSecond(pub u64);

/// A gain, in decibels.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Decibels(pub f32);

/// A temperature, in degrees Celsius.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
pub struct Celsius(pub f32);

impl fmt::Display for Hertz {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} Hz", self.0)
    }
}

impl fmt::Display for SamplesPerSecond {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} S/s", self.0)
    }
}

impl fmt::Display for Decibels {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} dB", self.0)
    }
}

/// Tolerance used to decide whether a gain lies on a step: gains are set in steps of at least
/// 0.1 dB by every supported library, so a millidecibel absorbs the rounding of `f32` only.
const DECIBEL_TOLERANCE: f32 = 1e-3;

/// A quantity that can bound a [`ValueRange`].
pub trait RangeValue: Copy + PartialOrd + fmt::Debug {
    /// Whether `value`, already within the range, lies on a step counted from `min`.
    fn on_step(min: Self, step: Self, value: Self) -> bool;
}

impl RangeValue for Hertz {
    fn on_step(min: Self, step: Self, value: Self) -> bool {
        step.0 == 0 || (value.0 - min.0).is_multiple_of(step.0)
    }
}

impl RangeValue for SamplesPerSecond {
    fn on_step(min: Self, step: Self, value: Self) -> bool {
        step.0 == 0 || (value.0 - min.0).is_multiple_of(step.0)
    }
}

impl RangeValue for Decibels {
    fn on_step(min: Self, step: Self, value: Self) -> bool {
        if step.0 <= 0.0 {
            return true;
        }
        let steps = (value.0 - min.0) / step.0;
        (steps - steps.round()).abs() * step.0 <= DECIBEL_TOLERANCE
    }
}

/// A closed range `[min, max]`, continuous or in steps counted from `min`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ValueRange<T> {
    /// Lowest accepted value.
    pub min: T,
    /// Highest accepted value.
    pub max: T,
    /// Step between accepted values, counted from `min`; `None` for a continuous range.
    pub step: Option<T>,
}

impl<T: RangeValue> ValueRange<T> {
    /// A continuous range.
    #[must_use]
    pub const fn continuous(min: T, max: T) -> Self {
        Self {
            min,
            max,
            step: None,
        }
    }

    /// A range in steps counted from `min`.
    #[must_use]
    pub const fn stepped(min: T, max: T, step: T) -> Self {
        Self {
            min,
            max,
            step: Some(step),
        }
    }

    /// Whether the range accepts `value`.
    #[must_use]
    pub fn contains(&self, value: T) -> bool {
        // Compared so that an unordered value (a NaN gain) is outside every range.
        let above_min = matches!(
            value.partial_cmp(&self.min),
            Some(Ordering::Greater | Ordering::Equal)
        );
        let below_max = matches!(
            value.partial_cmp(&self.max),
            Some(Ordering::Less | Ordering::Equal)
        );
        if !(above_min && below_max) {
            return false;
        }
        self.step
            .is_none_or(|step| T::on_step(self.min, step, value))
    }
}

/// The accepted values of a setting: one or more ranges, or a discrete list.
#[derive(Clone, Debug, PartialEq)]
pub enum ValueSet<T> {
    /// Any value inside one of the ranges.
    Ranges(Vec<ValueRange<T>>),
    /// Exactly one of the listed values.
    List(Vec<T>),
}

impl<T: RangeValue> ValueSet<T> {
    /// Whether the set accepts `value`.
    #[must_use]
    pub fn contains(&self, value: T) -> bool {
        match self {
            Self::Ranges(ranges) => ranges.iter().any(|r| r.contains(value)),
            // A list holds the library's own values, compared exactly.
            Self::List(values) => values
                .iter()
                .any(|v| v.partial_cmp(&value) == Some(Ordering::Equal)),
        }
    }

    /// Lowest accepted value, or `None` for an empty set.
    #[must_use]
    pub fn min(&self) -> Option<T> {
        let pick = |a: T, b: T| if b < a { b } else { a };
        match self {
            Self::Ranges(ranges) => ranges.iter().map(|r| r.min).reduce(pick),
            Self::List(values) => values.iter().copied().reduce(pick),
        }
    }

    /// Highest accepted value, or `None` for an empty set.
    #[must_use]
    pub fn max(&self) -> Option<T> {
        let pick = |a: T, b: T| if b > a { b } else { a };
        match self {
            Self::Ranges(ranges) => ranges.iter().map(|r| r.max).reduce(pick),
            Self::List(values) => values.iter().copied().reduce(pick),
        }
    }

    /// Whether the set accepts nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Ranges(ranges) => ranges.is_empty(),
            Self::List(values) => values.is_empty(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn continuous_ranges_are_closed() {
        let r = ValueRange::continuous(Hertz(24_000_000), Hertz(1_766_000_000));
        assert!(r.contains(Hertz(24_000_000)));
        assert!(r.contains(Hertz(1_766_000_000)));
        assert!(r.contains(Hertz(137_100_000)));
        assert!(!r.contains(Hertz(23_999_999)));
        assert!(!r.contains(Hertz(1_766_000_001)));
    }

    #[test]
    fn stepped_ranges_accept_only_the_steps() {
        let r = ValueRange::stepped(
            SamplesPerSecond(1_000),
            SamplesPerSecond(2_000),
            SamplesPerSecond(250),
        );
        assert!(r.contains(SamplesPerSecond(1_000)));
        assert!(r.contains(SamplesPerSecond(1_750)));
        assert!(!r.contains(SamplesPerSecond(1_800)));
        assert!(!r.contains(SamplesPerSecond(2_250)));
    }

    #[test]
    fn decibel_steps_tolerate_float_rounding() {
        let r = ValueRange::stepped(Decibels(0.0), Decibels(49.6), Decibels(0.1));
        assert!(r.contains(Decibels(37.2)));
        assert!(r.contains(Decibels(0.3)));
        assert!(!r.contains(Decibels(0.35)));
        assert!(!r.contains(Decibels(-0.1)));
        assert!(!r.contains(Decibels(49.7)));
    }

    #[test]
    fn a_nan_gain_is_outside_every_range() {
        let continuous = ValueRange::continuous(Decibels(0.0), Decibels(50.0));
        assert!(!continuous.contains(Decibels(f32::NAN)));
        let list = ValueSet::List(vec![Decibels(0.0)]);
        assert!(!list.contains(Decibels(f32::NAN)));
    }

    #[test]
    fn a_zero_step_is_continuous() {
        let r = ValueRange::stepped(Hertz(10), Hertz(20), Hertz(0));
        assert!(r.contains(Hertz(13)));
    }

    #[test]
    fn discrete_lists_accept_only_their_values() {
        let set = ValueSet::List(vec![
            SamplesPerSecond(3_000_000),
            SamplesPerSecond(6_000_000),
        ]);
        assert!(set.contains(SamplesPerSecond(6_000_000)));
        assert!(!set.contains(SamplesPerSecond(4_000_000)));
        assert_eq!(set.min(), Some(SamplesPerSecond(3_000_000)));
        assert_eq!(set.max(), Some(SamplesPerSecond(6_000_000)));
        let gains = ValueSet::List(vec![Decibels(0.0), Decibels(0.9), Decibels(49.6)]);
        assert!(gains.contains(Decibels(0.9)));
        assert!(!gains.contains(Decibels(1.0)));
    }

    #[test]
    fn several_ranges_accept_the_union_and_report_the_extremes() {
        let set = ValueSet::Ranges(vec![
            ValueRange::continuous(Hertz(900_001), Hertz(3_200_000)),
            ValueRange::continuous(Hertz(225_001), Hertz(300_000)),
        ]);
        assert!(set.contains(Hertz(250_000)));
        assert!(set.contains(Hertz(2_400_000)));
        assert!(!set.contains(Hertz(500_000)));
        assert_eq!(set.min(), Some(Hertz(225_001)));
        assert_eq!(set.max(), Some(Hertz(3_200_000)));
    }

    #[test]
    fn empty_sets_accept_nothing() {
        let set: ValueSet<Hertz> = ValueSet::List(Vec::new());
        assert!(set.is_empty());
        assert!(!set.contains(Hertz(1)));
        assert_eq!(set.min(), None);
        assert!(ValueSet::<Hertz>::Ranges(Vec::new()).is_empty());
    }

    #[test]
    fn units_display_their_symbol() {
        assert_eq!(Hertz(5).to_string(), "5 Hz");
        assert_eq!(SamplesPerSecond(5).to_string(), "5 S/s");
        assert_eq!(Decibels(1.5).to_string(), "1.5 dB");
    }
}
