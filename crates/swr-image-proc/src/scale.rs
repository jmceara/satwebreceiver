// SPDX-License-Identifier: GPL-3.0-or-later

//! The scale of the counts of an image (task 244): what physical value each count stands for. The
//! Image Manager reads it from the image data function of the product and attaches it to the image
//! it decodes; the operations that are defined in physical units (the gradients of task 103) read
//! it. The values are kept as integer thousandths of the unit (237.999 K is 237 999), so a gradient
//! is computed with integers and gives the same octets on every platform.

/// Count to value: one entry per count of the bit depth, `None` for a count with no value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ValueScale {
    unit: String,
    milli: Vec<Option<i64>>,
}

impl ValueScale {
    /// A scale with `unit` and one value (in thousandths of the unit) per count, from 0.
    #[must_use]
    pub fn new(unit: impl Into<String>, milli: Vec<Option<i64>>) -> Self {
        Self {
            unit: unit.into(),
            milli,
        }
    }

    /// The unit of the values, as the product gives it.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// The value of `count` in thousandths of the unit, when there is one.
    #[must_use]
    pub fn milli(&self, count: u16) -> Option<i64> {
        self.milli.get(usize::from(count)).copied().flatten()
    }

    /// How many counts the scale has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.milli.len()
    }

    /// Whether the scale has no count.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.milli.is_empty()
    }

    /// Whether the unit is the kelvin (`K`, `kelvin`, in any case).
    #[must_use]
    pub fn is_kelvin(&self) -> bool {
        is_kelvin(&self.unit)
    }
}

/// Whether `unit` names the kelvin.
#[must_use]
pub fn is_kelvin(unit: &str) -> bool {
    let unit = unit.trim();
    unit.eq_ignore_ascii_case("k") || unit.eq_ignore_ascii_case("kelvin")
}

/// Converts a value to thousandths of the unit, rounded to the nearest; `None` when it is not a
/// finite number or does not fit.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn to_milli(value: f64) -> Option<i64> {
    let scaled = (value * 1000.0).round();
    (scaled.is_finite() && scaled.abs() < 1.0e15).then_some(scaled as i64)
}
