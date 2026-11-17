// SPDX-License-Identifier: GPL-3.0-or-later

//! Values of the portable data model (ADR-024): what a column holds on every engine.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A value read from or written to the database.
///
/// The portable model has no boolean, date or JSON type: a boolean is an [`DbValue::Integer`] 0 or
/// 1 ([`DbValue::from_bool`]), a time is microseconds since the Unix epoch in UTC
/// ([`micros_from_time`]) and a structured value is JSON in a [`DbValue::Text`], never queried by an
/// engine operator.
#[derive(Debug, Clone, PartialEq)]
pub enum DbValue {
    /// No value.
    Null,
    /// A signed 64-bit integer.
    Integer(i64),
    /// A finite 64-bit real (NaN and infinities are refused: not every engine stores them).
    Real(f64),
    /// UTF-8 text without NUL characters (PostgreSQL refuses them).
    Text(String),
    /// Bytes.
    Blob(Vec<u8>),
}

impl DbValue {
    /// A boolean, as 0 or 1.
    #[must_use]
    pub fn from_bool(value: bool) -> Self {
        Self::Integer(i64::from(value))
    }

    /// A time, as microseconds since the epoch (UTC).
    #[must_use]
    pub fn from_time(time: SystemTime) -> Self {
        Self::Integer(micros_from_time(time))
    }

    /// Text.
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self::Text(value.into())
    }

    /// The integer, when it is one.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// The real, when it is one.
    #[must_use]
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Real(value) => Some(*value),
            _ => None,
        }
    }

    /// The text, when it is one.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(value) => Some(value),
            _ => None,
        }
    }

    /// The boolean of a 0/1 integer.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Integer(0) => Some(false),
            Self::Integer(1) => Some(true),
            _ => None,
        }
    }

    /// Whether the value can be stored on every engine: text without NUL, a finite real.
    #[must_use]
    pub fn is_portable(&self) -> bool {
        match self {
            Self::Text(text) => !text.contains('\0'),
            Self::Real(value) => value.is_finite(),
            Self::Null | Self::Integer(_) | Self::Blob(_) => true,
        }
    }
}

/// Microseconds since the Unix epoch, negative before it, saturated at the limits of `i64`.
#[must_use]
pub fn micros_from_time(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_micros()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_micros()).map_or(i64::MIN, |m| -m),
    }
}

/// The time of a number of microseconds since the Unix epoch.
#[must_use]
pub fn time_from_micros(micros: i64) -> SystemTime {
    let magnitude = Duration::from_micros(micros.unsigned_abs());
    if micros >= 0 {
        UNIX_EPOCH + magnitude
    } else {
        UNIX_EPOCH - magnitude
    }
}

/// Rows of a query: the column names and the values of each row, in order.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rows {
    /// Column names.
    pub columns: Vec<String>,
    /// Values of each row, one per column.
    pub rows: Vec<Vec<DbValue>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_round_trip_at_microsecond_precision_before_and_after_the_epoch() {
        for micros in [0, 1, -1, 1_731_667_200_123_456, -86_400_000_000] {
            assert_eq!(micros_from_time(time_from_micros(micros)), micros);
        }
        assert_eq!(micros_from_time(UNIX_EPOCH), 0);
    }

    #[test]
    fn booleans_are_zero_or_one_and_only_finite_reals_and_nul_free_text_are_portable() {
        assert_eq!(DbValue::from_bool(true), DbValue::Integer(1));
        assert_eq!(DbValue::Integer(0).as_bool(), Some(false));
        assert_eq!(DbValue::Integer(2).as_bool(), None);
        assert!(DbValue::Real(1.5).is_portable());
        assert!(!DbValue::Real(f64::NAN).is_portable());
        assert!(!DbValue::Real(f64::INFINITY).is_portable());
        assert!(DbValue::text("é 🛰").is_portable());
        assert!(!DbValue::text("a\0b").is_portable());
    }
}
