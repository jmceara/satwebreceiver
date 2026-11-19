// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `antenna.antenna` (task 108): an object whose keys are all optional: `type`
//! (dish, grid, patchHelix, other), `diameterM`, `widthM`, `heightM` (0.01 to 30 m), `feed` (up to
//! 64 characters), `polarization` (linear, rhcp, lhcp, dual), `mount` (fixed, polar, azEl),
//! `frontEnd` (up to 12 objects with a `kind` and an optional `description`) and `notes`.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{child, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    ANTENNA_TYPES, FRONT_END_KINDS, MAX_ANTENNA_DIMENSION_M, MAX_ANTENNA_NOTES_CHARS,
    MAX_ANTENNA_TEXT_CHARS, MAX_FRONT_END_ITEMS, MIN_ANTENNA_DIMENSION_M, MOUNTS, POLARIZATIONS,
};

const KEYS: [&str; 9] = [
    "type",
    "diameterM",
    "widthM",
    "heightM",
    "feed",
    "polarization",
    "mount",
    "frontEnd",
    "notes",
];

/// `antenna.antenna`.
pub(crate) fn check_antenna_unit(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    for (key, allowed) in [
        ("type", &ANTENNA_TYPES[..]),
        ("polarization", &POLARIZATIONS[..]),
        ("mount", &MOUNTS[..]),
    ] {
        if let Some(v) = entry.get(key) {
            check_choice(&child(path, key), v, allowed, report);
        }
    }
    for key in ["diameterM", "widthM", "heightM"] {
        if let Some(v) = entry.get(key) {
            check_dimension(&child(path, key), v, report);
        }
    }
    if let Some(v) = entry.get("feed") {
        check_text(&child(path, "feed"), v, MAX_ANTENNA_TEXT_CHARS, report);
    }
    if let Some(v) = entry.get("notes") {
        check_text(&child(path, "notes"), v, MAX_ANTENNA_NOTES_CHARS, report);
    }
    if let Some(list) = entry.get("frontEnd") {
        let at = child(path, "frontEnd");
        let Some(items) = list.as_array() else {
            report.push(wrong_type(&at, "array", list));
            return;
        };
        if items.len() > MAX_FRONT_END_ITEMS {
            report.push(
                ValidationIssue::error(at.clone(), code::TOO_MANY_ITEMS)
                    .with("maxItems", MAX_FRONT_END_ITEMS),
            );
            return;
        }
        for (index, item) in items.iter().enumerate() {
            let at = format!("{at}.{index}");
            let Some(item) = object(&at, item, &["kind", "description"], report) else {
                continue;
            };
            match item.get("kind") {
                None => report.push(ValidationIssue::error(child(&at, "kind"), code::REQUIRED)),
                Some(v) => check_choice(&child(&at, "kind"), v, &FRONT_END_KINDS, report),
            }
            if let Some(v) = item.get("description") {
                check_text(
                    &child(&at, "description"),
                    v,
                    MAX_ANTENNA_TEXT_CHARS,
                    report,
                );
            }
        }
    }
}

fn check_choice(path: &str, value: &Value, allowed: &[&str], report: &mut ValidationReport) {
    match value.as_str() {
        Some(text) if allowed.contains(&text) => {}
        Some(_) => report.push(
            ValidationIssue::error(path, code::NOT_ALLOWED_VALUE).with("allowed", allowed.to_vec()),
        ),
        None => report.push(wrong_type(path, "string", value)),
    }
}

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

fn check_dimension(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(number) = value.as_f64().filter(|_| value.is_number()) else {
        report.push(wrong_type(path, "number", value));
        return;
    };
    if !(MIN_ANTENNA_DIMENSION_M..=MAX_ANTENNA_DIMENSION_M).contains(&number) {
        report.push(
            ValidationIssue::error(path, code::OUT_OF_RANGE)
                .with("minimum", MIN_ANTENNA_DIMENSION_M)
                .with("maximum", MAX_ANTENNA_DIMENSION_M),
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
        check_antenna_unit(&field("antenna.antenna").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn an_empty_or_complete_record_is_accepted() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(issues(&json!({})), none);
        assert_eq!(
            issues(&json!({
                "type": "dish", "diameterM": 1.2, "widthM": 0.5, "heightM": 30, "feed": "f",
                "polarization": "rhcp", "mount": "polar", "notes": "a\nb",
                "frontEnd": [{ "kind": "lna", "description": "x" }, { "kind": "cable" }]
            })),
            none
        );
    }

    #[test]
    fn choices_dimensions_and_texts_are_checked() {
        assert_eq!(
            issues(&json!({ "type": "yagi" }))[0].1,
            code::NOT_ALLOWED_VALUE
        );
        assert_eq!(
            issues(&json!({ "polarization": "x" }))[0].1,
            code::NOT_ALLOWED_VALUE
        );
        assert_eq!(issues(&json!({ "mount": 1 }))[0].1, code::INVALID_TYPE);
        assert_eq!(
            issues(&json!({ "diameterM": 0.0 }))[0].1,
            code::OUT_OF_RANGE
        );
        assert_eq!(issues(&json!({ "widthM": 30.5 }))[0].1, code::OUT_OF_RANGE);
        assert_eq!(issues(&json!({ "heightM": "1" }))[0].1, code::INVALID_TYPE);
        assert_eq!(
            issues(&json!({ "feed": "x".repeat(MAX_ANTENNA_TEXT_CHARS + 1) }))[0].1,
            code::TOO_LONG
        );
        assert_eq!(
            issues(&json!({ "notes": "bell\u{7}" }))[0].1,
            code::INVALID_FORMAT
        );
        assert_eq!(issues(&json!({ "gain": 1 }))[0].1, code::UNKNOWN_KEY);
        assert_eq!(issues(&json!([]))[0].1, code::INVALID_TYPE);
    }

    #[test]
    fn the_front_end_chain_is_checked() {
        let many: Vec<Value> = (0..=MAX_FRONT_END_ITEMS)
            .map(|_| json!({ "kind": "lna" }))
            .collect();
        assert_eq!(
            issues(&json!({ "frontEnd": many }))[0].1,
            code::TOO_MANY_ITEMS
        );
        assert_eq!(
            issues(&json!({ "frontEnd": [{}] })),
            [("antenna.antenna.frontEnd.0.kind".to_owned(), code::REQUIRED)]
        );
        assert_eq!(
            issues(&json!({ "frontEnd": [{ "kind": "amp" }] }))[0].1,
            code::NOT_ALLOWED_VALUE
        );
        assert_eq!(issues(&json!({ "frontEnd": {} }))[0].1, code::INVALID_TYPE);
    }
}
