// SPDX-License-Identifier: GPL-3.0-or-later

//! Parsing and validation of orbital elements: the TLE text (two lines, or three with a name) and
//! OMM in JSON (one object or a list, the form `CelesTrak` serves). OMM in XML is not read: it
//! carries the same fields as the JSON form, and an XML parser would be a new dependency for no
//! data that cannot be had in JSON.
//!
//! One bad entry never hides the good ones: [`parse`] returns the accepted entries and, for each
//! refused one, the reason. Whole-input problems (too large, nothing recognizable) are an
//! [`InputError`]. Accepted entries keep their original text so what the operator sees is what
//! was received.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sgp4::Elements;

/// Largest text [`parse`] reads, in bytes.
pub const MAX_INPUT_BYTES: usize = 1_048_576;
/// Most entries one input is read for; a longer one is an [`InputError::TooMany`].
pub const MAX_ELEMENTS_PER_INPUT: usize = 1_000;
/// Longest satellite name kept, in characters.
const MAX_NAME_CHARS: usize = 64;
/// Largest NORAD catalog number accepted (nine digits).
const MAX_NORAD_ID: u64 = 999_999_999;
/// How far after `now` an epoch may be (clock differences between the source and the station).
const EPOCH_FUTURE_TOLERANCE: Duration = Duration::from_hours(24);
/// The first artificial satellite (Sputnik 1, 1957-10-04), as Unix seconds: no element set can
/// describe an instant before it.
const FIRST_SATELLITE_UNIX: i64 = -386_380_800;

/// The format a set of elements was received in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementsFormat {
    /// Two-line elements (with or without the name line).
    Tle,
    /// Orbit mean-elements message in JSON.
    OmmJson,
}

impl ElementsFormat {
    /// Every canonical name.
    pub const NAMES: [&'static str; 2] = ["tle", "omm-json"];

    /// Canonical name, as the configuration and the API write it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Tle => "tle",
            Self::OmmJson => "omm-json",
        }
    }

    /// The format with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "tle" => Some(Self::Tle),
            "omm-json" => Some(Self::OmmJson),
            _ => None,
        }
    }
}

/// Why one entry was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RejectReason {
    /// A TLE line checksum does not match (the line was damaged).
    BadChecksum,
    /// The text is not a valid TLE or OMM; the message says where.
    Malformed(String),
    /// The epoch is later than the station's clock allows.
    EpochInFuture,
    /// The epoch is before the first artificial satellite.
    EpochImplausible,
    /// The NORAD catalog number is outside 1 to 999999999.
    NoradOutOfRange,
    /// The values cannot describe an orbit the propagator accepts; the message says which.
    InvalidElements(String),
}

impl RejectReason {
    /// Stable code, as the API writes it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::BadChecksum => "orbital.bad_checksum",
            Self::Malformed(_) => "orbital.malformed",
            Self::EpochInFuture => "orbital.epoch_in_future",
            Self::EpochImplausible => "orbital.epoch_implausible",
            Self::NoradOutOfRange => "orbital.norad_out_of_range",
            Self::InvalidElements(_) => "orbital.invalid_elements",
        }
    }

    /// A technical description, in English, without the original text.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::BadChecksum => "a line checksum does not match".to_owned(),
            Self::Malformed(message) | Self::InvalidElements(message) => message.clone(),
            Self::EpochInFuture => "the epoch is in the future".to_owned(),
            Self::EpochImplausible => "the epoch is before the first satellite".to_owned(),
            Self::NoradOutOfRange => "the catalog number is out of range".to_owned(),
        }
    }
}

/// Why an input as a whole was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputError {
    /// The text is longer than [`MAX_INPUT_BYTES`].
    TooLarge,
    /// The input holds more than [`MAX_ELEMENTS_PER_INPUT`] entries.
    TooMany,
    /// JSON expected and the text is not JSON, or is not an object or a list of objects.
    NotJson,
    /// Nothing that looks like elements: a text with no TLE line pair, or an empty list. A source
    /// answers like this for an unknown catalog number.
    NoElements,
}

impl InputError {
    /// Stable code, as the API writes it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::TooLarge => "orbital.input_too_large",
            Self::TooMany => "orbital.input_too_many",
            Self::NotJson => "orbital.not_json",
            Self::NoElements => "orbital.no_elements",
        }
    }
}

/// A set of validated orbital elements.
#[derive(Debug, Clone, PartialEq)]
pub struct OrbitalElements {
    elements: Elements,
    format: ElementsFormat,
}

impl OrbitalElements {
    /// The NORAD catalog number.
    #[must_use]
    pub fn norad_id(&self) -> u64 {
        self.elements.norad_id
    }

    /// The object name, when the source gave one (at most 64 characters).
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.elements.object_name.as_deref()
    }

    /// The instant the elements describe (UTC).
    #[must_use]
    pub fn epoch(&self) -> SystemTime {
        let seconds = self.epoch_unix_seconds();
        if seconds >= 0.0 {
            UNIX_EPOCH + Duration::from_secs_f64(seconds)
        } else {
            UNIX_EPOCH - Duration::from_secs_f64(-seconds)
        }
    }

    /// The epoch as Unix seconds with the fraction.
    #[must_use]
    pub fn epoch_unix_seconds(&self) -> f64 {
        let utc = self.elements.datetime.and_utc();
        // Whole seconds are far below 2^53, so the conversion is exact.
        #[allow(clippy::cast_precision_loss)]
        let whole = utc.timestamp() as f64;
        whole + f64::from(utc.timestamp_subsec_nanos()) / 1e9
    }

    /// The format it was received in.
    #[must_use]
    pub fn format(&self) -> ElementsFormat {
        self.format
    }

    /// Inclination, degrees.
    #[must_use]
    pub fn inclination_deg(&self) -> f64 {
        self.elements.inclination
    }

    /// Eccentricity.
    #[must_use]
    pub fn eccentricity(&self) -> f64 {
        self.elements.eccentricity
    }

    /// Mean motion, revolutions per day.
    #[must_use]
    pub fn mean_motion_rev_per_day(&self) -> f64 {
        self.elements.mean_motion
    }

    /// Whether the orbit is geosynchronous in practice: a period within five minutes of a
    /// sidereal day (mean motion near 1.0027 revolutions per day).
    #[must_use]
    pub fn is_geosynchronous(&self) -> bool {
        (self.elements.mean_motion - 1.002_737_9).abs() < 0.0035
    }

    pub(crate) fn raw(&self) -> &Elements {
        &self.elements
    }

    /// The elements parsed again from the stored text (`format` and `raw` as [`ParsedEntry`]
    /// gave them), validated against `now` like a new input.
    ///
    /// # Errors
    ///
    /// The reason the text is no longer accepted.
    pub fn from_stored(
        format: ElementsFormat,
        raw: &str,
        now: SystemTime,
    ) -> Result<Self, RejectReason> {
        let report = parse(format, raw, now).map_err(|error| {
            RejectReason::Malformed(format!("stored text unreadable ({})", error.code()))
        })?;
        match (
            report.accepted.into_iter().next(),
            report.rejected.into_iter().next(),
        ) {
            (Some(entry), _) => Ok(entry.elements),
            (None, Some(rejected)) => Err(rejected.reason),
            (None, None) => Err(RejectReason::Malformed("no elements".to_owned())),
        }
    }
}

/// An accepted entry with the text it was read from.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEntry {
    /// The validated elements.
    pub elements: OrbitalElements,
    /// The text of the entry as received: the TLE lines (with the name line when there was one)
    /// or the OMM object.
    pub raw: String,
}

/// An entry that was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// Position of the entry in the input, counting from 1.
    pub position: usize,
    /// The NORAD catalog number or the name, when it could be read.
    pub label: Option<String>,
    /// Why.
    pub reason: RejectReason,
}

/// The outcome of [`parse`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParseReport {
    /// Entries that passed every check.
    pub accepted: Vec<ParsedEntry>,
    /// Entries that did not.
    pub rejected: Vec<Rejected>,
}

/// Reads `text` as `format` and validates every entry against `now`.
///
/// # Errors
///
/// [`InputError`] when the input as a whole cannot be read.
pub fn parse(
    format: ElementsFormat,
    text: &str,
    now: SystemTime,
) -> Result<ParseReport, InputError> {
    if text.len() > MAX_INPUT_BYTES {
        return Err(InputError::TooLarge);
    }
    let report = match format {
        ElementsFormat::Tle => parse_tle(text, now)?,
        ElementsFormat::OmmJson => parse_omm_json(text, now)?,
    };
    if report.accepted.is_empty() && report.rejected.is_empty() {
        return Err(InputError::NoElements);
    }
    Ok(report)
}

fn is_line(line: &str, number: char) -> bool {
    let mut chars = line.chars();
    chars.next() == Some(number) && chars.next() == Some(' ')
}

fn clean_name(line: &str) -> Option<String> {
    let line = line.trim();
    let line = line.strip_prefix("0 ").unwrap_or(line).trim();
    if line.is_empty() || line.chars().any(char::is_control) {
        return None;
    }
    Some(line.chars().take(MAX_NAME_CHARS).collect())
}

fn parse_tle(text: &str, now: SystemTime) -> Result<ParseReport, InputError> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty())
        .collect();
    let mut report = ParseReport::default();
    let mut name: Option<&str> = None;
    let mut position = 0_usize;
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        if is_line(line, '1') {
            position += 1;
            if position > MAX_ELEMENTS_PER_INPUT {
                return Err(InputError::TooMany);
            }
            let second = lines.get(index + 1).copied().filter(|l| is_line(l, '2'));
            let label = name.and_then(clean_name);
            let Some(second) = second else {
                report.rejected.push(Rejected {
                    position,
                    label,
                    reason: RejectReason::Malformed("line 2 is missing".to_owned()),
                });
                name = None;
                index += 1;
                continue;
            };
            let mut raw = String::new();
            if let Some(name) = name {
                raw.push_str(name.trim());
                raw.push('\n');
            }
            raw.push_str(line.trim());
            raw.push('\n');
            raw.push_str(second.trim());
            let outcome = Elements::from_tle(
                label.clone(),
                line.trim().as_bytes(),
                second.trim().as_bytes(),
            )
            .map_err(|error| {
                if format!("{error}").contains("Bad line checksum") {
                    RejectReason::BadChecksum
                } else {
                    RejectReason::Malformed(format!("{error}"))
                }
            })
            .and_then(|elements| validate(elements, ElementsFormat::Tle, now));
            match outcome {
                Ok(elements) => report.accepted.push(ParsedEntry { elements, raw }),
                Err(reason) => report.rejected.push(Rejected {
                    position,
                    label,
                    reason,
                }),
            }
            name = None;
            index += 2;
        } else {
            // A name line, or noise before a pair; only the one right before a pair counts.
            name = if is_line(line, '2') { None } else { Some(line) };
            index += 1;
        }
    }
    Ok(report)
}

fn parse_omm_json(text: &str, now: SystemTime) -> Result<ParseReport, InputError> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| InputError::NotJson)?;
    let items = match value {
        serde_json::Value::Array(items) => items,
        object @ serde_json::Value::Object(_) => vec![object],
        _ => return Err(InputError::NotJson),
    };
    if items.len() > MAX_ELEMENTS_PER_INPUT {
        return Err(InputError::TooMany);
    }
    let mut report = ParseReport::default();
    for (index, item) in items.into_iter().enumerate() {
        let position = index + 1;
        if !item.is_object() {
            return Err(InputError::NotJson);
        }
        let label = item
            .get("OBJECT_NAME")
            .and_then(serde_json::Value::as_str)
            .and_then(clean_name);
        let raw = item.to_string();
        let outcome = serde_json::from_value::<Elements>(item)
            .map_err(|error| RejectReason::Malformed(error.to_string()))
            .and_then(|mut elements| {
                elements.object_name = elements
                    .object_name
                    .as_deref()
                    .and_then(clean_name)
                    .or_else(|| label.clone());
                validate(elements, ElementsFormat::OmmJson, now)
            });
        match outcome {
            Ok(elements) => report.accepted.push(ParsedEntry { elements, raw }),
            Err(reason) => report.rejected.push(Rejected {
                position,
                label,
                reason,
            }),
        }
    }
    Ok(report)
}

/// The checks every entry passes, whatever its format: the catalog number, the epoch against
/// `now`, finite values in the physical ranges, and the propagator accepting the orbit (the
/// position at the epoch is calculated).
fn validate(
    elements: Elements,
    format: ElementsFormat,
    now: SystemTime,
) -> Result<OrbitalElements, RejectReason> {
    if !(1..=MAX_NORAD_ID).contains(&elements.norad_id) {
        return Err(RejectReason::NoradOutOfRange);
    }
    let epoch_seconds = elements.datetime.and_utc().timestamp();
    if epoch_seconds < FIRST_SATELLITE_UNIX {
        return Err(RejectReason::EpochImplausible);
    }
    let latest = now + EPOCH_FUTURE_TOLERANCE;
    let latest_seconds = latest.duration_since(UNIX_EPOCH).map_or(0, |after| {
        i64::try_from(after.as_secs()).unwrap_or(i64::MAX)
    });
    if epoch_seconds > latest_seconds {
        return Err(RejectReason::EpochInFuture);
    }
    let finite = [
        elements.inclination,
        elements.right_ascension,
        elements.eccentricity,
        elements.argument_of_perigee,
        elements.mean_anomaly,
        elements.mean_motion,
        elements.mean_motion_dot,
        elements.mean_motion_ddot,
        elements.drag_term,
    ];
    if finite.iter().any(|v| !v.is_finite()) {
        return Err(RejectReason::InvalidElements(
            "a value is not a finite number".to_owned(),
        ));
    }
    if !(0.0..=180.0).contains(&elements.inclination) {
        return Err(RejectReason::InvalidElements(
            "the inclination is outside 0 to 180 degrees".to_owned(),
        ));
    }
    if !(0.0..1.0).contains(&elements.eccentricity) {
        return Err(RejectReason::InvalidElements(
            "the eccentricity is outside 0 to 1".to_owned(),
        ));
    }
    if elements.mean_motion <= 0.0 || elements.mean_motion > 20.0 {
        return Err(RejectReason::InvalidElements(
            "the mean motion is outside 0 to 20 revolutions per day".to_owned(),
        ));
    }
    let constants = sgp4::Constants::from_elements_afspc_compatibility_mode(&elements)
        .map_err(|error| RejectReason::InvalidElements(error.to_string()))?;
    constants
        .propagate_afspc_compatibility_mode(sgp4::MinutesSinceEpoch(0.0))
        .map_err(|error| RejectReason::InvalidElements(error.to_string()))?;
    Ok(OrbitalElements { elements, format })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GOES-16 element set (`CelesTrak`, a historical 2026 epoch used only as test data).
    const GEO_NAME: &str = "GOES 16";
    const GEO_1: &str = "1 41866U 16071A   26322.50000000  .00000100  00000-0  00000+0 0  9998";
    const GEO_2: &str = "2 41866   0.0200 270.0000 0001000  90.0000 270.0000  1.00271000 10000";

    /// Vallado's verification element set 00005 (epoch 2000-06-27).
    const V5_1: &str = "1 00005U 58002B   00179.78495062  .00000023  00000-0  28098-4 0  4753";
    const V5_2: &str = "2 00005  34.2682 348.7242 1859667 331.7664  19.3264 10.82419157413667";

    fn at(unix: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(unix)
    }

    /// 2000-07-01.
    const AFTER_V5: u64 = 962_409_600;

    fn with_checksum(line: &str) -> String {
        let body: String = line.chars().take(68).collect();
        let sum: u32 = body
            .chars()
            .map(|c| match c {
                '0'..='9' => c.to_digit(10).unwrap_or(0),
                '-' => 1,
                _ => 0,
            })
            .sum();
        format!("{body}{}", sum % 10)
    }

    #[test]
    fn a_two_line_set_with_a_name_is_accepted_and_keeps_its_text() {
        let text = format!(
            "{GEO_NAME}\n{}\n{}\n",
            with_checksum(GEO_1),
            with_checksum(GEO_2)
        );
        let report = parse(ElementsFormat::Tle, &text, at(1_800_000_000)).unwrap();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
        let entry = &report.accepted[0];
        assert_eq!(entry.elements.norad_id(), 41866);
        assert_eq!(entry.elements.name(), Some("GOES 16"));
        assert_eq!(entry.elements.format(), ElementsFormat::Tle);
        assert!(entry.elements.is_geosynchronous());
        assert!(entry.raw.starts_with("GOES 16\n1 41866U"));
        // Stored text reads back to the same elements.
        let again =
            OrbitalElements::from_stored(ElementsFormat::Tle, &entry.raw, at(1_800_000_000))
                .unwrap();
        assert_eq!(again, entry.elements);
    }

    #[test]
    fn a_set_without_a_name_and_with_the_zero_prefix_is_accepted() {
        let plain = format!("{V5_1}\n{V5_2}");
        let report = parse(ElementsFormat::Tle, &plain, at(AFTER_V5)).unwrap();
        assert_eq!(report.accepted.len(), 1);
        assert_eq!(report.accepted[0].elements.name(), None);
        assert!(!report.accepted[0].elements.is_geosynchronous());
        let named = format!("0 VANGUARD 1\r\n{V5_1}\r\n{V5_2}\r\n");
        let report = parse(ElementsFormat::Tle, &named, at(AFTER_V5)).unwrap();
        assert_eq!(report.accepted[0].elements.name(), Some("VANGUARD 1"));
    }

    #[test]
    fn a_damaged_checksum_is_refused_and_the_other_entries_survive() {
        let bad = format!("{}9", &V5_1[..68]);
        let text = format!("A\n{bad}\n{V5_2}\nB\n{V5_1}\n{V5_2}\n");
        let report = parse(ElementsFormat::Tle, &text, at(AFTER_V5)).unwrap();
        assert_eq!(report.accepted.len(), 1);
        assert_eq!(report.accepted[0].elements.name(), Some("B"));
        assert_eq!(report.rejected.len(), 1);
        assert_eq!(report.rejected[0].position, 1);
        assert_eq!(report.rejected[0].label.as_deref(), Some("A"));
        assert_eq!(report.rejected[0].reason, RejectReason::BadChecksum);
        assert_eq!(report.rejected[0].reason.code(), "orbital.bad_checksum");
    }

    #[test]
    fn malformed_text_and_a_missing_second_line_are_refused() {
        let report = parse(
            ElementsFormat::Tle,
            &format!("{V5_1}\nnot a line\n"),
            at(AFTER_V5),
        )
        .unwrap();
        assert!(matches!(
            report.rejected[0].reason,
            RejectReason::Malformed(_)
        ));
        let short = &V5_2[..40];
        let report = parse(
            ElementsFormat::Tle,
            &format!("{V5_1}\n{short}"),
            at(AFTER_V5),
        )
        .unwrap();
        assert!(matches!(
            report.rejected[0].reason,
            RejectReason::Malformed(_)
        ));
        // Lines 1 and 2 of different objects.
        let other = V5_2.replacen("00005", "00006", 1);
        let report = parse(
            ElementsFormat::Tle,
            &format!("{V5_1}\n{other}"),
            at(AFTER_V5),
        )
        .unwrap();
        assert_eq!(report.accepted.len() + report.rejected.len(), 1);
        assert!(report.accepted.is_empty());
    }

    #[test]
    fn an_answer_with_no_elements_is_an_input_error() {
        assert_eq!(
            parse(ElementsFormat::Tle, "No GP data found\n", at(AFTER_V5)),
            Err(InputError::NoElements)
        );
        assert_eq!(
            parse(ElementsFormat::Tle, "", at(AFTER_V5)),
            Err(InputError::NoElements)
        );
        assert_eq!(
            parse(ElementsFormat::OmmJson, "[]", at(AFTER_V5)),
            Err(InputError::NoElements)
        );
        assert_eq!(
            parse(ElementsFormat::OmmJson, "No GP data found", at(AFTER_V5)),
            Err(InputError::NotJson)
        );
        assert_eq!(
            parse(ElementsFormat::OmmJson, "3", at(AFTER_V5)),
            Err(InputError::NotJson)
        );
        assert_eq!(
            parse(ElementsFormat::OmmJson, "[1]", at(AFTER_V5)),
            Err(InputError::NotJson)
        );
    }

    #[test]
    fn the_input_is_bounded() {
        let big = "x".repeat(MAX_INPUT_BYTES + 1);
        assert_eq!(
            parse(ElementsFormat::Tle, &big, at(AFTER_V5)),
            Err(InputError::TooLarge)
        );
        let many = format!("{V5_1}\n{V5_2}\n").repeat(MAX_ELEMENTS_PER_INPUT + 1);
        assert_eq!(
            parse(ElementsFormat::Tle, &many, at(AFTER_V5)),
            Err(InputError::TooMany)
        );
    }

    fn omm(extra: &serde_json::Value) -> String {
        let mut value = serde_json::json!({
            "OBJECT_NAME": "GOES 19", "OBJECT_ID": "2024-119A",
            "EPOCH": "2026-11-18T12:00:00.000000", "MEAN_MOTION": 1.0027,
            "ECCENTRICITY": 0.0001, "INCLINATION": 0.02, "RA_OF_ASC_NODE": 270.0,
            "ARG_OF_PERICENTER": 90.0, "MEAN_ANOMALY": 270.0, "EPHEMERIS_TYPE": 0,
            "CLASSIFICATION_TYPE": "U", "NORAD_CAT_ID": 60133, "ELEMENT_SET_NO": 999,
            "REV_AT_EPOCH": 100, "BSTAR": 0.0, "MEAN_MOTION_DOT": 0.0, "MEAN_MOTION_DDOT": 0.0
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        serde_json::to_string(&serde_json::json!([value])).unwrap()
    }

    #[test]
    fn omm_json_is_accepted_as_a_list_or_one_object() {
        let now = at(1_800_000_000);
        let report = parse(ElementsFormat::OmmJson, &omm(&serde_json::json!({})), now).unwrap();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
        let entry = &report.accepted[0];
        assert_eq!(entry.elements.norad_id(), 60133);
        assert_eq!(entry.elements.name(), Some("GOES 19"));
        assert_eq!(entry.elements.format(), ElementsFormat::OmmJson);
        // The stored text is the one object, and reads back.
        let again = OrbitalElements::from_stored(ElementsFormat::OmmJson, &entry.raw, now).unwrap();
        assert_eq!(again, entry.elements);
        assert!(!entry.raw.starts_with('['));
    }

    #[test]
    fn omm_values_out_of_range_are_refused_with_a_reason() {
        let now = at(1_800_000_000);
        for (extra, code) in [
            (
                serde_json::json!({ "ECCENTRICITY": 1.5 }),
                "orbital.invalid_elements",
            ),
            (
                serde_json::json!({ "MEAN_MOTION": 0.0 }),
                "orbital.invalid_elements",
            ),
            (
                serde_json::json!({ "INCLINATION": 200.0 }),
                "orbital.invalid_elements",
            ),
            (
                serde_json::json!({ "NORAD_CAT_ID": 0 }),
                "orbital.norad_out_of_range",
            ),
            (
                serde_json::json!({ "NORAD_CAT_ID": 1_000_000_000_u64 }),
                "orbital.norad_out_of_range",
            ),
            (
                serde_json::json!({ "EPOCH": "2030-01-01T00:00:00" }),
                "orbital.epoch_in_future",
            ),
            (
                serde_json::json!({ "EPOCH": "1950-01-01T00:00:00" }),
                "orbital.epoch_implausible",
            ),
            (
                serde_json::json!({ "MEAN_MOTION": "fast" }),
                "orbital.malformed",
            ),
        ] {
            let report = parse(ElementsFormat::OmmJson, &omm(&extra), now).unwrap();
            assert!(report.accepted.is_empty(), "{extra}");
            assert_eq!(report.rejected[0].reason.code(), code, "{extra}");
        }
    }

    #[test]
    fn an_epoch_a_little_ahead_of_the_clock_is_tolerated_but_not_a_week() {
        let now = at(1_800_000_000);
        // 2026-11-18T12:00:00Z is 1_795_003_200; the clock is 4_996_800 s later: far in the past.
        let near = parse(
            ElementsFormat::OmmJson,
            &omm(&serde_json::json!({})),
            at(1_795_003_200 - 3_600),
        )
        .unwrap();
        assert_eq!(near.accepted.len(), 1);
        let week = parse(
            ElementsFormat::OmmJson,
            &omm(&serde_json::json!({})),
            at(1_795_003_200 - 7 * 86_400),
        )
        .unwrap();
        assert_eq!(week.rejected[0].reason, RejectReason::EpochInFuture);
        let _ = now;
    }

    #[test]
    fn the_names_of_the_formats_round_trip() {
        for name in ElementsFormat::NAMES {
            assert_eq!(ElementsFormat::parse(name).unwrap().name(), name);
        }
        assert_eq!(ElementsFormat::parse("xml"), None);
    }
}
