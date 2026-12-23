// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `antenna.pointing` (task 109): an object with an optional `target` (an identifier)
//! and an optional `satellites` list of up to 16 operator satellites. Each has an `id` (unique,
//! lowercase letters, digits and hyphens), a `name`, an `orbit` (`geostationary` with a
//! `longitudeDegrees` from -180 to 180, or `other` with a `noradId`) and optional `notes`.
//! Whether the target names an existing satellite is decided by the page that shows it.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{child, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_DECLINATION_DEG, MAX_DECLINATION_SOURCE_CHARS, MAX_ELEVATION_MASK_DEG,
    MAX_HORIZON_MASK_ELEVATION_DEG, MAX_HORIZON_MASK_POINTS, MAX_PASS_WINDOW_HOURS,
    MAX_POINTING_NAME_CHARS, MAX_POINTING_NORAD_ID, MAX_POINTING_NOTES_CHARS,
    MAX_POINTING_SATELLITES, MIN_PASS_WINDOW_HOURS, POINTING_ORBITS, is_identifier,
};

const KEYS: [&str; 9] = [
    "target",
    "satellites",
    "magneticDeclinationDeg",
    "magneticDeclinationSource",
    "elevationMaskDeg",
    "refraction",
    "passWindowHours",
    "passMinElevationDeg",
    "horizonMask",
];
const MASK_POINT_KEYS: [&str; 2] = ["azimuthDeg", "elevationDeg"];
const SATELLITE_KEYS: [&str; 6] = [
    "id",
    "name",
    "orbit",
    "longitudeDegrees",
    "noradId",
    "notes",
];

/// `antenna.pointing`.
#[allow(clippy::too_many_lines)]
pub(crate) fn check_pointing(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    if let Some(target) = entry.get("target") {
        check_identifier(&child(path, "target"), target, report);
    }
    if let Some(declination) = entry.get("magneticDeclinationDeg") {
        check_declination(&child(path, "magneticDeclinationDeg"), declination, report);
    }
    if let Some(source) = entry.get("magneticDeclinationSource") {
        check_text(
            &child(path, "magneticDeclinationSource"),
            source,
            MAX_DECLINATION_SOURCE_CHARS,
            true,
            report,
        );
    }
    if let Some(mask) = entry.get("elevationMaskDeg") {
        check_mask(&child(path, "elevationMaskDeg"), mask, report);
    }
    if let Some(refraction) = entry.get("refraction")
        && !refraction.is_boolean()
    {
        report.push(wrong_type(
            &child(path, "refraction"),
            "boolean",
            refraction,
        ));
    }
    if let Some(hours) = entry.get("passWindowHours") {
        check_window(&child(path, "passWindowHours"), hours, report);
    }
    if let Some(minimum) = entry.get("passMinElevationDeg") {
        check_mask(&child(path, "passMinElevationDeg"), minimum, report);
    }
    if let Some(mask) = entry.get("horizonMask") {
        check_horizon_mask(&child(path, "horizonMask"), mask, report);
    }
    let Some(list) = entry.get("satellites") else {
        return;
    };
    let at = child(path, "satellites");
    let Some(items) = list.as_array() else {
        report.push(wrong_type(&at, "array", list));
        return;
    };
    if items.len() > MAX_POINTING_SATELLITES {
        report.push(
            ValidationIssue::error(at, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_POINTING_SATELLITES),
        );
        return;
    }
    let mut seen: Vec<&str> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}.{index}");
        let Some(item) = object(&at, item, &SATELLITE_KEYS, report) else {
            continue;
        };
        match item.get("id") {
            None => report.push(ValidationIssue::error(child(&at, "id"), code::REQUIRED)),
            Some(v) => {
                check_identifier(&child(&at, "id"), v, report);
                if let Some(id) = v.as_str() {
                    if seen.contains(&id) {
                        report.push(ValidationIssue::error(
                            child(&at, "id"),
                            code::DUPLICATE_ENTRY,
                        ));
                    }
                    seen.push(id);
                }
            }
        }
        match item.get("name") {
            None => report.push(ValidationIssue::error(child(&at, "name"), code::REQUIRED)),
            Some(v) => check_text(
                &child(&at, "name"),
                v,
                MAX_POINTING_NAME_CHARS,
                true,
                report,
            ),
        }
        if let Some(v) = item.get("notes") {
            check_text(
                &child(&at, "notes"),
                v,
                MAX_POINTING_NOTES_CHARS,
                false,
                report,
            );
        }
        let orbit = match item.get("orbit") {
            None => {
                report.push(ValidationIssue::error(child(&at, "orbit"), code::REQUIRED));
                None
            }
            Some(v) => match v.as_str() {
                Some(text) if POINTING_ORBITS.contains(&text) => Some(text),
                Some(_) => {
                    report.push(
                        ValidationIssue::error(child(&at, "orbit"), code::NOT_ALLOWED_VALUE)
                            .with("allowed", POINTING_ORBITS.to_vec()),
                    );
                    None
                }
                None => {
                    report.push(wrong_type(&child(&at, "orbit"), "string", v));
                    None
                }
            },
        };
        let longitude = item.get("longitudeDegrees");
        let norad = item.get("noradId");
        if let Some(v) = longitude {
            check_longitude(&child(&at, "longitudeDegrees"), v, report);
        }
        if let Some(v) = norad {
            check_norad(&child(&at, "noradId"), v, report);
        }
        match orbit {
            Some("geostationary") if longitude.is_none() => report.push(ValidationIssue::error(
                child(&at, "longitudeDegrees"),
                code::REQUIRED,
            )),
            Some("other") if norad.is_none() => {
                report.push(ValidationIssue::error(
                    child(&at, "noradId"),
                    code::REQUIRED,
                ));
            }
            _ => {}
        }
    }
}

fn check_identifier(path: &str, value: &Value, report: &mut ValidationReport) {
    match value.as_str() {
        Some(text) if is_identifier(text) => {}
        Some(_) => report
            .push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "identifier")),
        None => report.push(wrong_type(path, "string", value)),
    }
}

fn check_text(
    path: &str,
    value: &Value,
    max: usize,
    required: bool,
    report: &mut ValidationReport,
) {
    let Some(text) = value.as_str() else {
        report.push(wrong_type(path, "string", value));
        return;
    };
    if required && text.trim().is_empty() {
        report.push(ValidationIssue::error(path, code::REQUIRED));
    } else if text.chars().count() > max {
        report.push(ValidationIssue::error(path, code::TOO_LONG).with("maxLength", max));
    } else if text.chars().any(|c| c.is_control() && c != '\n') {
        report.push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "text"));
    }
}

fn check_longitude(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(number) = value.as_f64().filter(|_| value.is_number()) else {
        report.push(wrong_type(path, "number", value));
        return;
    };
    if !(-180.0..=180.0).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", -180)
                .with("maximum", 180),
        );
    }
}

fn check_declination(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(number) = value.as_f64().filter(|_| value.is_number()) else {
        report.push(wrong_type(path, "number", value));
        return;
    };
    if !(-MAX_DECLINATION_DEG..=MAX_DECLINATION_DEG).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", -MAX_DECLINATION_DEG)
                .with("maximum", MAX_DECLINATION_DEG),
        );
    }
}

fn check_mask(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(number) = value.as_f64().filter(|_| value.is_number()) else {
        report.push(wrong_type(path, "number", value));
        return;
    };
    if !(0.0..=MAX_ELEVATION_MASK_DEG).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", 0)
                .with("maximum", MAX_ELEVATION_MASK_DEG),
        );
    }
}

fn check_window(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(hours) = value.as_u64() else {
        report.push(wrong_type(path, "integer", value));
        return;
    };
    if !(MIN_PASS_WINDOW_HOURS..=MAX_PASS_WINDOW_HOURS).contains(&hours) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", MIN_PASS_WINDOW_HOURS)
                .with("maximum", MAX_PASS_WINDOW_HOURS),
        );
    }
}

/// `horizonMask` (task 208): up to 36 points, each an azimuth in [0, 360) and an elevation from 0
/// to 60 degrees, no azimuth twice.
fn check_horizon_mask(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(items) = value.as_array() else {
        report.push(wrong_type(path, "array", value));
        return;
    };
    if items.len() > MAX_HORIZON_MASK_POINTS {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_HORIZON_MASK_POINTS),
        );
        return;
    }
    let mut seen: Vec<f64> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{path}.{index}");
        let Some(point) = object(&at, item, &MASK_POINT_KEYS, report) else {
            continue;
        };
        let azimuth_at = child(&at, "azimuthDeg");
        match point.get("azimuthDeg") {
            None => report.push(ValidationIssue::error(azimuth_at, code::REQUIRED)),
            Some(v) => match v.as_f64().filter(|_| v.is_number()) {
                None => report.push(wrong_type(&azimuth_at, "number", v)),
                Some(azimuth) if !(0.0..360.0).contains(&azimuth) => report.push(
                    ValidationIssue::error(azimuth_at, code::OUT_OF_RANGE)
                        .with("minimum", 0)
                        .with("exclusiveMaximum", 360),
                ),
                Some(azimuth) => {
                    if seen.contains(&azimuth) {
                        report.push(ValidationIssue::error(azimuth_at, code::DUPLICATE_ENTRY));
                    }
                    seen.push(azimuth);
                }
            },
        }
        let elevation_at = child(&at, "elevationDeg");
        match point.get("elevationDeg") {
            None => report.push(ValidationIssue::error(elevation_at, code::REQUIRED)),
            Some(v) => match v.as_f64().filter(|_| v.is_number()) {
                None => report.push(wrong_type(&elevation_at, "number", v)),
                Some(elevation) if !(0.0..=MAX_HORIZON_MASK_ELEVATION_DEG).contains(&elevation) => {
                    report.push(
                        ValidationIssue::error(elevation_at, code::OUT_OF_RANGE)
                            .with("minimum", 0)
                            .with("maximum", MAX_HORIZON_MASK_ELEVATION_DEG),
                    );
                }
                Some(_) => {}
            },
        }
    }
}

fn check_norad(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(number) = value.as_u64() else {
        report.push(wrong_type(path, "integer", value));
        return;
    };
    if !(1..=MAX_POINTING_NORAD_ID).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", 1)
                .with("maximum", MAX_POINTING_NORAD_ID),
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
        check_pointing(&field("antenna.pointing").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[allow(clippy::needless_pass_by_value)]
    fn geo(extra: Value) -> Value {
        let mut base =
            json!({ "id": "a", "name": "A", "orbit": "geostationary", "longitudeDegrees": -60 });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        base
    }

    #[test]
    fn an_empty_or_complete_record_is_accepted() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(issues(&json!({})), none);
        assert_eq!(
            issues(&json!({
                "target": "goes-19",
                "satellites": [
                    geo(json!({ "notes": "a\nb" })),
                    { "id": "b", "name": "B", "orbit": "other", "noradId": 25544 }
                ]
            })),
            none
        );
    }

    #[test]
    fn the_magnetic_declination_is_a_bounded_number_with_a_source() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(
            issues(
                &json!({ "magneticDeclinationDeg": -21.5, "magneticDeclinationSource": "NOAA" })
            ),
            none
        );
        assert_eq!(
            issues(&json!({ "magneticDeclinationDeg": 181 })),
            vec![(
                "antenna.pointing.magneticDeclinationDeg".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            issues(&json!({ "magneticDeclinationDeg": "east", "magneticDeclinationSource": "" })),
            vec![
                (
                    "antenna.pointing.magneticDeclinationDeg".to_owned(),
                    code::INVALID_TYPE
                ),
                (
                    "antenna.pointing.magneticDeclinationSource".to_owned(),
                    code::REQUIRED
                ),
            ]
        );
    }

    #[test]
    fn the_elevation_mask_is_bounded_and_the_refraction_is_a_boolean() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(
            issues(&json!({ "elevationMaskDeg": 0, "refraction": false })),
            none
        );
        assert_eq!(
            issues(&json!({ "elevationMaskDeg": 60.0, "refraction": true })),
            none
        );
        assert_eq!(
            issues(&json!({ "elevationMaskDeg": -1 })),
            vec![(
                "antenna.pointing.elevationMaskDeg".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            issues(&json!({ "elevationMaskDeg": 61 })),
            vec![(
                "antenna.pointing.elevationMaskDeg".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            issues(&json!({ "elevationMaskDeg": "5", "refraction": 1 })),
            vec![
                (
                    "antenna.pointing.elevationMaskDeg".to_owned(),
                    code::INVALID_TYPE
                ),
                ("antenna.pointing.refraction".to_owned(), code::INVALID_TYPE),
            ]
        );
    }

    #[test]
    fn the_pass_settings_are_bounded() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(
            issues(&json!({
                "passWindowHours": 48,
                "passMinElevationDeg": 10,
                "horizonMask": [
                    { "azimuthDeg": 0, "elevationDeg": 5 },
                    { "azimuthDeg": 359.5, "elevationDeg": 60 }
                ]
            })),
            none
        );
        assert_eq!(
            issues(&json!({ "passWindowHours": 0, "passMinElevationDeg": 61 })),
            vec![
                (
                    "antenna.pointing.passWindowHours".to_owned(),
                    code::OUT_OF_RANGE
                ),
                (
                    "antenna.pointing.passMinElevationDeg".to_owned(),
                    code::OUT_OF_RANGE
                ),
            ]
        );
        assert_eq!(
            issues(&json!({ "passWindowHours": 169 }))[0].1,
            code::OUT_OF_RANGE
        );
        assert_eq!(
            issues(&json!({ "passWindowHours": 2.5 }))[0].1,
            code::INVALID_TYPE
        );
        assert_eq!(
            issues(&json!({ "horizonMask": [
                { "azimuthDeg": 360, "elevationDeg": 5 },
                { "azimuthDeg": 10, "elevationDeg": -1 },
                { "azimuthDeg": 10, "elevationDeg": 5 },
                { "elevationDeg": 5 },
                { "azimuthDeg": 20, "elevationDeg": 5, "height": 2 }
            ] })),
            vec![
                (
                    "antenna.pointing.horizonMask.0.azimuthDeg".to_owned(),
                    code::OUT_OF_RANGE
                ),
                (
                    "antenna.pointing.horizonMask.1.elevationDeg".to_owned(),
                    code::OUT_OF_RANGE
                ),
                (
                    "antenna.pointing.horizonMask.2.azimuthDeg".to_owned(),
                    code::DUPLICATE_ENTRY
                ),
                (
                    "antenna.pointing.horizonMask.3.azimuthDeg".to_owned(),
                    code::REQUIRED
                ),
                (
                    "antenna.pointing.horizonMask.4.height".to_owned(),
                    code::UNKNOWN_KEY
                ),
            ]
        );
        let many: Vec<Value> = (0..=MAX_HORIZON_MASK_POINTS)
            .map(|i| json!({ "azimuthDeg": i, "elevationDeg": 1 }))
            .collect();
        assert_eq!(
            issues(&json!({ "horizonMask": many }))[0].1,
            code::TOO_MANY_ITEMS
        );
        assert_eq!(
            issues(&json!({ "horizonMask": {} }))[0].1,
            code::INVALID_TYPE
        );
    }

    #[test]
    fn the_orbit_decides_which_value_is_required() {
        assert_eq!(
            issues(
                &json!({ "satellites": [{ "id": "a", "name": "A", "orbit": "geostationary" }] })
            ),
            [(
                "antenna.pointing.satellites.0.longitudeDegrees".to_owned(),
                code::REQUIRED
            )]
        );
        assert_eq!(
            issues(&json!({ "satellites": [{ "id": "a", "name": "A", "orbit": "other" }] })),
            [(
                "antenna.pointing.satellites.0.noradId".to_owned(),
                code::REQUIRED
            )]
        );
        assert_eq!(
            issues(&json!({ "satellites": [geo(json!({ "orbit": "lunar" }))] }))[0].1,
            code::NOT_ALLOWED_VALUE
        );
    }

    #[test]
    fn values_are_range_and_format_checked() {
        let one = |extra: Value| issues(&json!({ "satellites": [geo(extra)] }));
        assert_eq!(
            one(json!({ "longitudeDegrees": 181 }))[0].1,
            code::OUT_OF_RANGE
        );
        assert_eq!(
            one(json!({ "longitudeDegrees": "1" }))[0].1,
            code::INVALID_TYPE
        );
        assert_eq!(one(json!({ "noradId": 0 }))[0].1, code::OUT_OF_RANGE);
        assert_eq!(one(json!({ "noradId": 1.5 }))[0].1, code::INVALID_TYPE);
        assert_eq!(one(json!({ "id": "Bad Id" }))[0].1, code::INVALID_FORMAT);
        assert_eq!(one(json!({ "name": "  " }))[0].1, code::REQUIRED);
        assert_eq!(
            one(json!({ "name": "x".repeat(MAX_POINTING_NAME_CHARS + 1) }))[0].1,
            code::TOO_LONG
        );
        assert_eq!(
            one(json!({ "notes": "bell\u{7}" }))[0].1,
            code::INVALID_FORMAT
        );
        assert_eq!(one(json!({ "gain": 1 }))[0].1, code::UNKNOWN_KEY);
        assert_eq!(
            issues(&json!({ "target": "Bad Id" }))[0].1,
            code::INVALID_FORMAT
        );
        assert_eq!(issues(&json!([]))[0].1, code::INVALID_TYPE);
    }

    #[test]
    fn identifiers_are_unique_and_the_list_is_bounded() {
        assert_eq!(
            issues(&json!({ "satellites": [geo(json!({})), geo(json!({}))] })),
            [(
                "antenna.pointing.satellites.1.id".to_owned(),
                code::DUPLICATE_ENTRY
            )]
        );
        let many: Vec<Value> = (0..=MAX_POINTING_SATELLITES)
            .map(|i| geo(json!({ "id": format!("s{i}") })))
            .collect();
        assert_eq!(
            issues(&json!({ "satellites": many }))[0].1,
            code::TOO_MANY_ITEMS
        );
        assert_eq!(
            issues(&json!({ "satellites": {} }))[0].1,
            code::INVALID_TYPE
        );
    }
}
