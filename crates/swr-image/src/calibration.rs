// SPDX-License-Identifier: GPL-3.0-or-later

//! Physical values of image pixels (task 244): the image data function of an HRIT image (LRIT header
//! type 3, [LRIT-IMG-12]) turned into a calibration table, count to value and back.
//!
//! The function is kept verbatim in the product record (`lrit.data_function`, task 085) and is read
//! from there; the stored pixels are never changed. It arrives from the air, so the parser is
//! bounded (text size, number of lines, size of the table) and refuses what it cannot read: a
//! product without a usable function simply has **no physical value**, never an invented one.
//!
//! The text is a data definition block (S1 §4.3.2): `$HALFTONE:=<bits>`, `_NAME:=<quantity>`,
//! `_UNIT:=<unit>`, then one `<count>:=<value>` line per level. The scale of the brightness
//! temperature channels is inverted (255 is the coldest), so the table is read, not assumed: its
//! direction is part of the type. Only a continuous (`$HALFTONE`) scale is a calibration;
//! `$DISCRETE` and `$OVERLAY` blocks are labels, not measurements, and are refused.

use crate::extract::Record;

/// Key of the product record that holds the image data function.
pub const RECORD_KEY: &str = "lrit.data_function";
/// Largest function the parser reads, in octets. The record of a product is read up to 64 KiB, and
/// an LRIT header record has at most 65 532 octets of payload.
pub const MAX_TEXT_BYTES: usize = 64 * 1024;
/// Most lines of a function.
pub const MAX_LINES: usize = 4_096;
/// Most bits of a count: the table has `2^bits` entries at most. Every ABI and NWS image of the
/// broadcast has 8 ([LRIT-IMG-09]).
pub const MAX_BITS: u8 = 10;
/// Most characters of the quantity name.
pub const MAX_NAME_CHARS: usize = 128;
/// Most characters of the unit.
pub const MAX_UNIT_CHARS: usize = 16;

/// `_NAME` of the brightness temperature channels (CMI 07 to 16).
const NAME_BRIGHTNESS_TEMPERATURE: &str = "toa_brightness_temperature";
/// `_NAME` of the reflective channels (CMI 01 to 06), whose values are the reflectance factor
/// multiplied by the cosine of the solar zenith angle, unitless.
const NAME_REFLECTANCE_FACTOR: &str =
    "toa_lambertian_equivalent_albedo_multiplied_by_cosine_solar_zenith_angle";

/// What the values of a product measure, as far as the project names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quantity {
    /// Top-of-atmosphere brightness temperature, in kelvin (CMI infrared channels).
    BrightnessTemperature,
    /// Top-of-atmosphere reflectance factor, unitless (CMI reflective channels).
    ReflectanceFactor,
    /// Any other quantity, with the name and unit the product gives (Level 2+ products such as
    /// cloud top temperature or total precipitable water).
    Other,
}

impl Quantity {
    /// Stable identifier used by the API.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::BrightnessTemperature => "brightness_temperature",
            Self::ReflectanceFactor => "reflectance_factor",
            Self::Other => "other",
        }
    }

    fn of(name: &str) -> Self {
        match name {
            NAME_BRIGHTNESS_TEMPERATURE => Self::BrightnessTemperature,
            NAME_REFLECTANCE_FACTOR => Self::ReflectanceFactor,
            _ => Self::Other,
        }
    }
}

/// Which way the value goes as the count grows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// A higher count is a higher value (reflective channels).
    Increasing,
    /// A higher count is a lower value (brightness temperature: 255 is the coldest).
    Decreasing,
}

impl Direction {
    /// Stable identifier used by the API.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Increasing => "increasing",
            Self::Decreasing => "decreasing",
        }
    }
}

/// Why an image data function is not a calibration.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationError {
    /// More text, lines or levels than the limits.
    TooLarge,
    /// A line, number, count or duplicate that cannot be read.
    Malformed,
    /// A block that is not a continuous scale (`$DISCRETE`, `$OVERLAY`), or no `$HALFTONE`.
    Unsupported,
    /// Fewer than two levels, or every level the same.
    NoScale,
    /// The values go up and down: the scale cannot be inverted.
    NotMonotonic,
}

impl CalibrationError {
    /// Stable reason text.
    #[must_use]
    pub const fn reason(self) -> &'static str {
        match self {
            Self::TooLarge => "the image data function is over the limits",
            Self::Malformed => "the image data function cannot be read",
            Self::Unsupported => "the image data function is not a continuous scale",
            Self::NoScale => "the image data function has no scale",
            Self::NotMonotonic => "the values of the image data function are not monotonic",
        }
    }
}

/// The calibration of an image: count to physical value, and back.
#[derive(Clone, Debug, PartialEq)]
pub struct Calibration {
    quantity: Quantity,
    name: String,
    unit: String,
    bits: u8,
    direction: Direction,
    /// The levels the function defines, by count, ascending.
    points: Vec<(u32, f64)>,
}

impl Calibration {
    /// Reads an image data function (the payload of the type 3 record, as text).
    ///
    /// # Errors
    ///
    /// [`CalibrationError`]: the text is over the limits, is not a continuous scale, or its values
    /// cannot be inverted.
    pub fn parse(text: &str) -> Result<Self, CalibrationError> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(CalibrationError::TooLarge);
        }
        let mut bits: Option<u8> = None;
        let mut name: Option<String> = None;
        let mut unit: Option<String> = None;
        let mut raw: Vec<(u32, f64)> = Vec::new();
        for (index, line) in text.lines().enumerate() {
            if index >= MAX_LINES {
                return Err(CalibrationError::TooLarge);
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let (key, value) = line.split_once(":=").ok_or(CalibrationError::Malformed)?;
            let (key, value) = (key.trim(), value.trim());
            match key {
                "$HALFTONE" => {
                    if bits.is_some() {
                        return Err(CalibrationError::Malformed);
                    }
                    let n: u8 = value.parse().map_err(|_| CalibrationError::Malformed)?;
                    if !(1..=MAX_BITS).contains(&n) {
                        return Err(CalibrationError::TooLarge);
                    }
                    bits = Some(n);
                }
                "$DISCRETE" | "$OVERLAY" => return Err(CalibrationError::Unsupported),
                "_NAME" => name = Some(text_field(value, MAX_NAME_CHARS, name.as_deref())?),
                "_UNIT" => unit = Some(text_field(value, MAX_UNIT_CHARS, unit.as_deref())?),
                k if k.starts_with('$') || k.starts_with('_') => {}
                k => {
                    if k.is_empty() || !k.bytes().all(|b| b.is_ascii_digit()) || k.len() > 5 {
                        return Err(CalibrationError::Malformed);
                    }
                    let count: u32 = k.parse().map_err(|_| CalibrationError::Malformed)?;
                    let v: f64 = value.parse().map_err(|_| CalibrationError::Malformed)?;
                    if !v.is_finite() {
                        return Err(CalibrationError::Malformed);
                    }
                    raw.push((count, v));
                }
            }
        }
        let bits = bits.ok_or(CalibrationError::Unsupported)?;
        let levels = 1_u32 << bits;
        raw.sort_by_key(|(count, _)| *count);
        if raw.iter().any(|(count, _)| *count >= levels)
            || raw.windows(2).any(|pair| pair[0].0 == pair[1].0)
        {
            return Err(CalibrationError::Malformed);
        }
        if raw.len() < 2 {
            return Err(CalibrationError::NoScale);
        }
        let direction = direction_of(&raw)?;
        let name = name.unwrap_or_default();
        Ok(Self {
            quantity: Quantity::of(&name),
            name,
            unit: unit.unwrap_or_default(),
            bits,
            direction,
            points: raw,
        })
    }

    /// The calibration a product record carries; `Ok(None)` when it has no image data function.
    ///
    /// # Errors
    ///
    /// [`CalibrationError`]: the function is there but is not a usable calibration.
    pub fn from_record(record: &Record) -> Result<Option<Self>, CalibrationError> {
        match record.get(RECORD_KEY) {
            None => Ok(None),
            Some(text) => Self::parse(text).map(Some),
        }
    }

    /// What the values measure.
    #[must_use]
    pub const fn quantity(&self) -> Quantity {
        self.quantity
    }

    /// The quantity name the product gives (`_NAME`), empty when it has none.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The unit the product gives (`_UNIT`): `K`, `mm`, `1` for unitless; empty when it has none.
    #[must_use]
    pub fn unit(&self) -> &str {
        &self.unit
    }

    /// Bits of a count (`$HALFTONE`).
    #[must_use]
    pub const fn bits(&self) -> u8 {
        self.bits
    }

    /// Which way the value goes as the count grows.
    #[must_use]
    pub const fn direction(&self) -> Direction {
        self.direction
    }

    /// The value of `count`; `None` when the function defines no value for it.
    #[must_use]
    pub fn value_of(&self, count: u32) -> Option<f64> {
        self.points
            .binary_search_by_key(&count, |(c, _)| *c)
            .ok()
            .map(|at| self.points[at].1)
    }

    /// The count whose value is nearest to `value` (for gradients defined in physical units); on a
    /// tie the lower count. `None` when `value` is not finite or lies outside the scale.
    #[must_use]
    pub fn count_of(&self, value: f64) -> Option<u32> {
        let (low, high) = self.value_range();
        if !value.is_finite() || value < low || value > high {
            return None;
        }
        self.points
            .iter()
            .min_by(|a, b| {
                (a.1 - value)
                    .abs()
                    .total_cmp(&(b.1 - value).abs())
                    .then(a.0.cmp(&b.0))
            })
            .map(|(count, _)| *count)
    }

    /// The smallest and the largest value of the scale.
    #[must_use]
    pub fn value_range(&self) -> (f64, f64) {
        let first = self.points.first().map_or(0.0, |p| p.1);
        let last = self.points.last().map_or(0.0, |p| p.1);
        (first.min(last), first.max(last))
    }

    /// The smallest and the largest count the function defines.
    #[must_use]
    pub fn count_range(&self) -> (u32, u32) {
        (
            self.points.first().map_or(0, |p| p.0),
            self.points.last().map_or(0, |p| p.0),
        )
    }

    /// The table by count, `2^bits` entries: the value of a count, `None` where none is defined.
    #[must_use]
    pub fn table(&self) -> Vec<Option<f64>> {
        let mut table = vec![None; 1_usize << self.bits];
        for (count, value) in &self.points {
            if let Some(slot) = table.get_mut(*count as usize) {
                *slot = Some(*value);
            }
        }
        table
    }
}

/// A text field: no control characters, at most `limit` characters, not given twice.
fn text_field(
    value: &str,
    limit: usize,
    earlier: Option<&str>,
) -> Result<String, CalibrationError> {
    if earlier.is_some() || value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(CalibrationError::Malformed);
    }
    Ok(value.to_owned())
}

/// Increasing, decreasing, or refused when the values change direction or never change.
fn direction_of(points: &[(u32, f64)]) -> Result<Direction, CalibrationError> {
    let (mut up, mut down) = (false, false);
    for pair in points.windows(2) {
        match pair[1].1.total_cmp(&pair[0].1) {
            std::cmp::Ordering::Greater => up = true,
            std::cmp::Ordering::Less => down = true,
            std::cmp::Ordering::Equal => {}
        }
    }
    match (up, down) {
        (true, false) => Ok(Direction::Increasing),
        (false, true) => Ok(Direction::Decreasing),
        (false, false) => Err(CalibrationError::NoScale),
        (true, true) => Err(CalibrationError::NotMonotonic),
    }
}

/// The unit of a calibration as shown: `K` is kelvin, `1` is unitless (shown empty).
#[must_use]
pub fn is_kelvin(unit: &str) -> bool {
    unit == "K"
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;

    /// A function as the plugin writes it, from `(count, value)` pairs, highest count first.
    fn function(name: &str, unit: &str, levels: &[(u32, f64)]) -> String {
        let mut text = format!("$HALFTONE:=8\n_NAME:={name}\n_UNIT:={unit}\n");
        for (count, value) in levels {
            let _ = writeln!(text, "{count}:={value:.4}");
        }
        text
    }

    /// Real functions of the CMI channels of GOES-19 (recording of task 200, 2026-11-14), one file per
    /// channel: the text of the type 3 header record, 256 levels each.
    const CH02: &str = include_str!("../tests/data/data-functions/ch02.txt");
    const CH07: &str = include_str!("../tests/data/data-functions/ch07.txt");
    const CH08: &str = include_str!("../tests/data/data-functions/ch08.txt");
    const CH09: &str = include_str!("../tests/data/data-functions/ch09.txt");
    const CH13: &str = include_str!("../tests/data/data-functions/ch13.txt");
    const CH14: &str = include_str!("../tests/data/data-functions/ch14.txt");
    const CH15: &str = include_str!("../tests/data/data-functions/ch15.txt");

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn channel_13_matches_the_values_goestools_gives() {
        let c = Calibration::parse(CH13).unwrap();
        assert_eq!(c.quantity(), Quantity::BrightnessTemperature);
        assert_eq!(
            (c.name(), c.unit(), c.bits()),
            ("toa_brightness_temperature", "K", 8)
        );
        assert_eq!(c.direction(), Direction::Decreasing);
        // Task 242: 255 is 89.62 K and 0 is 340.35 K (340.3495 as transmitted).
        assert!(close(c.value_of(255).unwrap(), 89.62));
        assert!(close(c.value_of(0).unwrap(), 340.3495));
        assert!(close(c.value_of(1).unwrap(), 339.3663));
        assert_eq!(c.count_range(), (0, 255));
        let (low, high) = c.value_range();
        assert!(close(low, 89.62) && close(high, 340.3495));
    }

    #[test]
    fn every_real_channel_is_a_scale_with_the_documented_ends() {
        // (text, quantity, direction, value at 0, value at 255)
        let cases = [
            (
                CH02,
                Quantity::ReflectanceFactor,
                Direction::Increasing,
                0.0,
                1.2952,
            ),
            (
                CH07,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                411.0397,
                197.31,
            ),
            (
                CH08,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                310.4294,
                138.05,
            ),
            (
                CH09,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                310.4436,
                137.7,
            ),
            (
                CH13,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                340.3495,
                89.62,
            ),
            (
                CH14,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                340.3811,
                96.19,
            ),
            (
                CH15,
                Quantity::BrightnessTemperature,
                Direction::Decreasing,
                340.3881,
                97.38,
            ),
        ];
        for (text, quantity, direction, at_0, at_255) in cases {
            let c = Calibration::parse(text).unwrap();
            assert_eq!(c.quantity(), quantity);
            assert_eq!(c.direction(), direction);
            assert!(close(c.value_of(0).unwrap(), at_0), "{at_0}");
            assert!(close(c.value_of(255).unwrap(), at_255), "{at_255}");
            assert_eq!(c.table().iter().filter(|v| v.is_some()).count(), 256);
        }
        let ch02 = Calibration::parse(CH02).unwrap();
        assert_eq!(ch02.unit(), "1");
    }

    #[test]
    fn the_scale_inverts_with_a_round_trip_on_every_count() {
        for text in [CH02, CH07, CH13, CH15] {
            let c = Calibration::parse(text).unwrap();
            for count in 0..=255 {
                let value = c.value_of(count).unwrap();
                assert_eq!(c.count_of(value), Some(count), "count {count}");
            }
        }
    }

    #[test]
    fn a_value_between_two_levels_takes_the_nearest_and_one_outside_the_scale_none() {
        let c = Calibration::parse(CH13).unwrap();
        // 254 is 90.6033 and 255 is 89.6200: 90.0 is nearer to 89.62 and 90.2 to 90.6033.
        assert_eq!(c.count_of(90.0), Some(255));
        assert_eq!(c.count_of(90.2), Some(254));
        // Midway (exactly, in binary): the lower count wins the tie.
        let tie = Calibration::parse("$HALFTONE:=8\n0:=0\n1:=2\n").unwrap();
        assert_eq!(tie.count_of(1.0), Some(0));
        assert_eq!(c.count_of(89.0), None);
        assert_eq!(c.count_of(341.0), None);
        assert_eq!(c.count_of(f64::NAN), None);
        assert_eq!(c.count_of(f64::INFINITY), None);
    }

    #[test]
    fn a_level_two_product_keeps_its_own_name_and_unit() {
        // Built from the documented ends of the cloud top temperature product (LRIT-IMG-12):
        // 255 is 180.00 K and 0 is 339.39 K. Not a recorded function: the middle is interpolated.
        let levels: Vec<(u32, f64)> = (0..=255)
            .map(|c| (c, 339.39 + (180.0 - 339.39) * f64::from(c) / 255.0))
            .collect();
        let c = Calibration::parse(&function("cloud_top_temperature", "K", &levels)).unwrap();
        assert_eq!(c.quantity(), Quantity::Other);
        assert_eq!((c.name(), c.unit()), ("cloud_top_temperature", "K"));
        assert_eq!(c.direction(), Direction::Decreasing);
        assert!(close(c.value_of(255).unwrap(), 180.0));
        // Another unit, increasing: total precipitable water in millimetres.
        let levels: Vec<(u32, f64)> = (0..=255).map(|c| (c, f64::from(c) * 0.39)).collect();
        let c = Calibration::parse(&function("total_precipitable_water", "mm", &levels)).unwrap();
        assert_eq!((c.unit(), c.direction()), ("mm", Direction::Increasing));
    }

    #[test]
    fn a_table_with_gaps_has_no_value_where_nothing_is_defined() {
        let c = Calibration::parse("$HALFTONE:=8\n_UNIT:=K\n0:=300\n10:=290\n255:=200\n").unwrap();
        assert_eq!(c.value_of(10), Some(290.0));
        assert_eq!(c.value_of(11), None);
        assert_eq!(c.table().iter().filter(|v| v.is_some()).count(), 3);
        // The name is optional: the quantity is then "other".
        assert_eq!((c.quantity(), c.name()), (Quantity::Other, ""));
    }

    #[test]
    fn crlf_blank_lines_and_unknown_keys_are_read() {
        let c = Calibration::parse(
            "$HALFTONE:=8\r\n\r\n_NAME:=x\r\n_UNIT:=K\r\n_OTHER:=ignored\r\n $COMMENT:=ignored\r\n1:=2.5\r\n0:=1.5\r\n",
        )
        .unwrap();
        assert_eq!(c.value_of(0), Some(1.5));
        assert_eq!(c.direction(), Direction::Increasing);
    }

    #[test]
    fn what_is_not_a_clean_continuous_scale_is_refused() {
        let ok = "$HALFTONE:=8\n0:=1\n1:=2\n";
        assert!(Calibration::parse(ok).is_ok());
        let cases: [(&str, CalibrationError); 14] = [
            ("", CalibrationError::Unsupported),
            ("0:=1\n1:=2\n", CalibrationError::Unsupported),
            ("$HALFTONE:=8\n", CalibrationError::NoScale),
            ("$HALFTONE:=8\n0:=1\n", CalibrationError::NoScale),
            ("$HALFTONE:=8\n0:=5\n1:=5\n", CalibrationError::NoScale),
            (
                "$HALFTONE:=8\n0:=1\n1:=3\n2:=2\n",
                CalibrationError::NotMonotonic,
            ),
            (
                "$HALFTONE:=8\n$DISCRETE:=3\n0:=1\n1:=2\n",
                CalibrationError::Unsupported,
            ),
            (
                "$HALFTONE:=8\n$OVERLAY:=1\n0:=1\n1:=2\n",
                CalibrationError::Unsupported,
            ),
            (
                "$HALFTONE:=8\n$HALFTONE:=8\n0:=1\n1:=2\n",
                CalibrationError::Malformed,
            ),
            ("$HALFTONE:=8\n0:=1\n0:=2\n", CalibrationError::Malformed),
            ("$HALFTONE:=8\n0:=1\n256:=2\n", CalibrationError::Malformed),
            ("$HALFTONE:=8\n0:=abc\n1:=2\n", CalibrationError::Malformed),
            ("$HALFTONE:=8\n0:=inf\n1:=2\n", CalibrationError::Malformed),
            ("$HALFTONE:=8\nnonsense\n", CalibrationError::Malformed),
        ];
        for (text, error) in cases {
            assert_eq!(Calibration::parse(text).unwrap_err(), error, "{text:?}");
        }
        for text in ["$HALFTONE:=0\n0:=1\n1:=2\n", "$HALFTONE:=11\n0:=1\n1:=2\n"] {
            assert_eq!(
                Calibration::parse(text).unwrap_err(),
                CalibrationError::TooLarge
            );
        }
        for text in [
            "$HALFTONE:=x\n0:=1\n",
            "$HALFTONE:=-1\n0:=1\n",
            "$HALFTONE:=300\n0:=1\n",
        ] {
            assert!(Calibration::parse(text).is_err());
        }
        assert_eq!(
            Calibration::parse("$HALFTONE:=8\n_UNIT:=K\n_UNIT:=C\n0:=1\n1:=2\n").unwrap_err(),
            CalibrationError::Malformed
        );
        assert_eq!(
            Calibration::parse("$HALFTONE:=8\n_NAME:=a\u{1b}b\n0:=1\n1:=2\n").unwrap_err(),
            CalibrationError::Malformed
        );
    }

    #[test]
    fn oversized_input_is_refused_before_it_is_read() {
        let many_bytes = format!("$HALFTONE:=8\n_NAME:={}\n", "a".repeat(MAX_TEXT_BYTES));
        assert_eq!(
            Calibration::parse(&many_bytes).unwrap_err(),
            CalibrationError::TooLarge
        );
        let many_lines = format!("$HALFTONE:=8\n{}", "_X:=1\n".repeat(MAX_LINES + 1));
        assert_eq!(
            Calibration::parse(&many_lines).unwrap_err(),
            CalibrationError::TooLarge
        );
        let long_name = format!(
            "$HALFTONE:=8\n_NAME:={}\n0:=1\n1:=2\n",
            "n".repeat(MAX_NAME_CHARS + 1)
        );
        assert_eq!(
            Calibration::parse(&long_name).unwrap_err(),
            CalibrationError::Malformed
        );
        let long_unit = format!(
            "$HALFTONE:=8\n_UNIT:={}\n0:=1\n1:=2\n",
            "u".repeat(MAX_UNIT_CHARS + 1)
        );
        assert_eq!(
            Calibration::parse(&long_unit).unwrap_err(),
            CalibrationError::Malformed
        );
        // Ten bits is the largest table.
        let mut table = String::new();
        for c in 0..1024 {
            let _ = writeln!(table, "{c}:={c}");
        }
        let c = Calibration::parse(&format!("$HALFTONE:=10\n{table}")).unwrap();
        assert_eq!(c.table().len(), 1024);
    }

    #[test]
    fn a_record_with_the_function_gives_its_calibration_and_one_without_gives_none() {
        let escaped = CH13.replace('\\', "\\\\").replace('\n', "\\x0A");
        let record = Record::parse(&format!(
            "format=swr-product-record/1\nlrit.data_function={escaped}\n"
        ))
        .unwrap();
        let c = Calibration::from_record(&record).unwrap().unwrap();
        assert!(close(c.value_of(255).unwrap(), 89.62));
        let bare = Record::parse("format=swr-product-record/1\nimage.channel=13\n").unwrap();
        assert_eq!(Calibration::from_record(&bare), Ok(None));
        let bad =
            Record::parse("format=swr-product-record/1\nlrit.data_function=nonsense\n").unwrap();
        assert_eq!(
            Calibration::from_record(&bad),
            Err(CalibrationError::Malformed)
        );
    }

    #[test]
    fn only_kelvin_is_kelvin() {
        assert!(is_kelvin("K"));
        assert!(!is_kelvin("k") && !is_kelvin("mm") && !is_kelvin("1") && !is_kelvin(""));
    }
}
