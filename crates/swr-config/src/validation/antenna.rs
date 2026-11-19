// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `antenna.station` (task 107): an object whose keys are all optional: `name` (up to 64
//! characters), `latitude` (-90 to 90), `longitude` (-180 to 180), `altitudeM` (-500 to 9000),
//! `altitudeReference` (`msl` or `ellipsoid`), `timeZone` (an IANA name) and `notes` (up to 500
//! characters). The coordinates come together: one without the other is refused.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{child, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    AltitudeReference, MAX_STATION_ALTITUDE_M, MAX_STATION_NAME_CHARS, MAX_STATION_NOTES_CHARS,
    MAX_STATION_TIME_ZONE_BYTES, MIN_STATION_ALTITUDE_M, is_time_zone_name,
};

/// The keys the object may have.
const KEYS: [&str; 7] = [
    "name",
    "latitude",
    "longitude",
    "altitudeM",
    "altitudeReference",
    "timeZone",
    "notes",
];

/// `antenna.station`.
pub(crate) fn check_station(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    if let Some(name) = entry.get("name") {
        check_text(&child(path, "name"), name, MAX_STATION_NAME_CHARS, report);
    }
    if let Some(notes) = entry.get("notes") {
        check_text(
            &child(path, "notes"),
            notes,
            MAX_STATION_NOTES_CHARS,
            report,
        );
    }
    check_number(
        entry.get("latitude"),
        &child(path, "latitude"),
        -90.0,
        90.0,
        report,
    );
    check_number(
        entry.get("longitude"),
        &child(path, "longitude"),
        -180.0,
        180.0,
        report,
    );
    check_number(
        entry.get("altitudeM"),
        &child(path, "altitudeM"),
        MIN_STATION_ALTITUDE_M,
        MAX_STATION_ALTITUDE_M,
        report,
    );
    // The two coordinates come together: a half location would look registered and be wrong.
    for (present, missing) in [("latitude", "longitude"), ("longitude", "latitude")] {
        if entry.contains_key(present) && !entry.contains_key(missing) {
            report.push(ValidationIssue::error(child(path, missing), code::REQUIRED));
        }
    }
    if let Some(reference) = entry.get("altitudeReference") {
        let at = child(path, "altitudeReference");
        match reference.as_str() {
            Some(text) if AltitudeReference::parse(text).is_some() => {}
            Some(_) => report.push(
                ValidationIssue::error(at, code::NOT_ALLOWED_VALUE)
                    .with("allowed", AltitudeReference::NAMES.to_vec()),
            ),
            None => report.push(wrong_type(&at, "string", reference)),
        }
    }
    if let Some(zone) = entry.get("timeZone") {
        let at = child(path, "timeZone");
        match zone.as_str() {
            Some(text) if text.len() > MAX_STATION_TIME_ZONE_BYTES => report.push(
                ValidationIssue::error(at, code::TOO_LONG)
                    .with("maxLength", MAX_STATION_TIME_ZONE_BYTES),
            ),
            Some(text) if is_time_zone_name(text) => {}
            Some(_) => report
                .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "time_zone")),
            None => report.push(wrong_type(&at, "string", zone)),
        }
    }
}

/// Free text of at most `max` characters without control characters other than the line break.
fn check_text(path: &str, value: &Value, max: usize, report: &mut ValidationReport) {
    let Some(text) = value.as_str() else {
        report.push(wrong_type(path, "string", value));
        return;
    };
    if text.chars().count() > max {
        report.push(ValidationIssue::error(path, code::TOO_LONG).with("maxLength", max));
    } else if text.chars().any(|c| c.is_control() && c != '\n') {
        report.push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "text"));
    }
}

fn check_number(
    value: Option<&Value>,
    path: &str,
    min: f64,
    max: f64,
    report: &mut ValidationReport,
) {
    let Some(value) = value else {
        return;
    };
    let Some(number) = value.as_f64().filter(|_| value.is_number()) else {
        report.push(wrong_type(path, "number", value));
        return;
    };
    if !(min..=max).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", min)
                .with("maximum", max),
        );
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::descriptor::field;

    fn issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::new();
        check_station(&field("antenna.station").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn an_empty_or_complete_station_is_accepted() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(issues(&json!({})), none);
        assert_eq!(
            issues(&json!({
                "name": "Home", "latitude": -90, "longitude": 180.0, "altitudeM": 0,
                "altitudeReference": "MSL", "timeZone": "UTC", "notes": "line\nbreak"
            })),
            none
        );
    }

    #[test]
    fn coordinates_are_ranged_and_come_together() {
        let bad = issues(&json!({ "latitude": 90.1, "longitude": -180.5 }));
        assert_eq!(bad.len(), 2);
        assert!(bad.iter().all(|(_, c)| *c == code::OUT_OF_RANGE));
        assert_eq!(
            issues(&json!({ "latitude": 10.0 })),
            [("antenna.station.longitude".to_owned(), code::REQUIRED)]
        );
        assert_eq!(
            issues(&json!({ "longitude": 10.0 })),
            [("antenna.station.latitude".to_owned(), code::REQUIRED)]
        );
        assert_eq!(issues(&json!({ "latitude": "1", "longitude": 1 })).len(), 1);
    }

    #[test]
    fn altitude_reference_zone_and_texts_are_checked() {
        assert_eq!(
            issues(&json!({ "altitudeM": 9000.5 }))[0].1,
            code::OUT_OF_RANGE
        );
        assert_eq!(
            issues(&json!({ "altitudeM": -501 }))[0].1,
            code::OUT_OF_RANGE
        );
        assert_eq!(
            issues(&json!({ "altitudeReference": "agl" }))[0].1,
            code::NOT_ALLOWED_VALUE
        );
        assert_eq!(
            issues(&json!({ "timeZone": "Sao Paulo" }))[0].1,
            code::INVALID_FORMAT
        );
        assert_eq!(
            issues(&json!({ "name": "x".repeat(MAX_STATION_NAME_CHARS + 1) }))[0].1,
            code::TOO_LONG
        );
        assert_eq!(
            issues(&json!({ "notes": "bell\u{7}" }))[0].1,
            code::INVALID_FORMAT
        );
        assert_eq!(issues(&json!({ "elevation": 1 }))[0].1, code::UNKNOWN_KEY);
        assert_eq!(issues(&json!([]))[0].1, code::INVALID_TYPE);
    }
}
