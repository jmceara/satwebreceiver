// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `antenna.orbitalData` (task 110): an object with the optional keys `enabled` (a
//! boolean), `sources` (up to 8 objects with a unique `id`, a `name`, a `url` that
//! [`source_url_problem`] accepts and a `format` of `tle` or `omm-json`), `refreshHours` (1 to
//! 168) and `warnAfterDays` (1 to 365).

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{child, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_ORBITAL_NAME_CHARS, MAX_ORBITAL_SOURCES, MAX_REFRESH_HOURS, MAX_WARN_AFTER_DAYS,
    MIN_REFRESH_HOURS, MIN_WARN_AFTER_DAYS, ORBITAL_FORMATS, is_identifier, source_url_problem,
};

const KEYS: [&str; 4] = ["enabled", "sources", "refreshHours", "warnAfterDays"];
const SOURCE_KEYS: [&str; 4] = ["id", "name", "url", "format"];

/// `antenna.orbitalData`.
pub(crate) fn check_orbital_data(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    if let Some(v) = entry.get("enabled")
        && !v.is_boolean()
    {
        report.push(wrong_type(&child(path, "enabled"), "boolean", v));
    }
    if let Some(v) = entry.get("refreshHours") {
        check_whole(
            &child(path, "refreshHours"),
            v,
            MIN_REFRESH_HOURS,
            MAX_REFRESH_HOURS,
            report,
        );
    }
    if let Some(v) = entry.get("warnAfterDays") {
        check_whole(
            &child(path, "warnAfterDays"),
            v,
            MIN_WARN_AFTER_DAYS,
            MAX_WARN_AFTER_DAYS,
            report,
        );
    }
    let Some(list) = entry.get("sources") else {
        return;
    };
    let at = child(path, "sources");
    let Some(items) = list.as_array() else {
        report.push(wrong_type(&at, "array", list));
        return;
    };
    if items.len() > MAX_ORBITAL_SOURCES {
        report.push(
            ValidationIssue::error(at, code::TOO_MANY_ITEMS).with("maxItems", MAX_ORBITAL_SOURCES),
        );
        return;
    }
    let mut seen: Vec<&str> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}.{index}");
        let Some(item) = object(&at, item, &SOURCE_KEYS, report) else {
            continue;
        };
        match item.get("id") {
            None => report.push(ValidationIssue::error(child(&at, "id"), code::REQUIRED)),
            Some(v) => match v.as_str() {
                Some(id) if is_identifier(id) => {
                    if seen.contains(&id) {
                        report.push(ValidationIssue::error(
                            child(&at, "id"),
                            code::DUPLICATE_ENTRY,
                        ));
                    }
                    seen.push(id);
                }
                Some(_) => report.push(
                    ValidationIssue::error(child(&at, "id"), code::INVALID_FORMAT)
                        .with("format", "identifier"),
                ),
                None => report.push(wrong_type(&child(&at, "id"), "string", v)),
            },
        }
        match item.get("name") {
            None => report.push(ValidationIssue::error(child(&at, "name"), code::REQUIRED)),
            Some(v) => check_name(&child(&at, "name"), v, report),
        }
        match item.get("url") {
            None => report.push(ValidationIssue::error(child(&at, "url"), code::REQUIRED)),
            Some(v) => match v.as_str() {
                Some(url) => match source_url_problem(url) {
                    None => {}
                    Some("too_long") => report.push(
                        ValidationIssue::error(child(&at, "url"), code::TOO_LONG)
                            .with("maxLength", crate::schema::MAX_ORBITAL_URL_BYTES),
                    ),
                    Some(reason) => report.push(
                        ValidationIssue::error(child(&at, "url"), code::INVALID_FORMAT)
                            .with("format", "url")
                            .with("reason", reason),
                    ),
                },
                None => report.push(wrong_type(&child(&at, "url"), "string", v)),
            },
        }
        match item.get("format") {
            None => report.push(ValidationIssue::error(child(&at, "format"), code::REQUIRED)),
            Some(v) => match v.as_str() {
                Some(text) if ORBITAL_FORMATS.contains(&text) => {}
                Some(_) => report.push(
                    ValidationIssue::error(child(&at, "format"), code::NOT_ALLOWED_VALUE)
                        .with("allowed", ORBITAL_FORMATS.to_vec()),
                ),
                None => report.push(wrong_type(&child(&at, "format"), "string", v)),
            },
        }
    }
}

fn check_name(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(text) = value.as_str() else {
        report.push(wrong_type(path, "string", value));
        return;
    };
    if text.trim().is_empty() {
        report.push(ValidationIssue::error(path, code::REQUIRED));
    } else if text.chars().count() > MAX_ORBITAL_NAME_CHARS {
        report.push(
            ValidationIssue::error(path, code::TOO_LONG).with("maxLength", MAX_ORBITAL_NAME_CHARS),
        );
    } else if text.chars().any(char::is_control) {
        report.push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "text"));
    }
}

fn check_whole(path: &str, value: &Value, min: u64, max: u64, report: &mut ValidationReport) {
    let Some(number) = value.as_u64() else {
        report.push(wrong_type(path, "integer", value));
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
        check_orbital_data(&field("antenna.orbitalData").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[allow(clippy::needless_pass_by_value)]
    fn source(extra: Value) -> Value {
        let mut base = json!({
            "id": "a", "name": "A", "url": "https://example.org/gp?c={noradId}", "format": "tle"
        });
        base.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        base
    }

    #[test]
    fn an_empty_or_complete_record_is_accepted() {
        let none: Vec<(String, &str)> = Vec::new();
        assert_eq!(issues(&json!({})), none);
        assert_eq!(issues(&json!({ "sources": [] })), none);
        assert_eq!(
            issues(&json!({
                "enabled": true, "refreshHours": 6, "warnAfterDays": 10,
                "sources": [source(json!({})), source(json!({ "id": "b", "format": "omm-json" }))]
            })),
            none
        );
    }

    #[test]
    fn numbers_are_bounded() {
        assert_eq!(
            issues(&json!({ "refreshHours": 0, "warnAfterDays": 366 })),
            vec![
                (
                    "antenna.orbitalData.refreshHours".to_owned(),
                    code::OUT_OF_RANGE
                ),
                (
                    "antenna.orbitalData.warnAfterDays".to_owned(),
                    code::OUT_OF_RANGE
                ),
            ]
        );
        assert_eq!(
            issues(&json!({ "refreshHours": 169 })),
            vec![(
                "antenna.orbitalData.refreshHours".to_owned(),
                code::OUT_OF_RANGE
            )]
        );
        assert_eq!(
            issues(&json!({ "enabled": "yes", "refreshHours": 1.5 })),
            vec![
                ("antenna.orbitalData.enabled".to_owned(), code::INVALID_TYPE),
                (
                    "antenna.orbitalData.refreshHours".to_owned(),
                    code::INVALID_TYPE
                ),
            ]
        );
    }

    #[test]
    fn a_source_needs_every_field_and_a_safe_url() {
        assert_eq!(
            issues(&json!({ "sources": [{}] })),
            vec![
                (
                    "antenna.orbitalData.sources.0.id".to_owned(),
                    code::REQUIRED
                ),
                (
                    "antenna.orbitalData.sources.0.name".to_owned(),
                    code::REQUIRED
                ),
                (
                    "antenna.orbitalData.sources.0.url".to_owned(),
                    code::REQUIRED
                ),
                (
                    "antenna.orbitalData.sources.0.format".to_owned(),
                    code::REQUIRED
                ),
            ]
        );
        assert_eq!(
            issues(&json!({ "sources": [source(json!({ "url": "https://u:p@example.org/a" }))] })),
            vec![(
                "antenna.orbitalData.sources.0.url".to_owned(),
                code::INVALID_FORMAT
            )]
        );
        assert_eq!(
            issues(&json!({ "sources": [source(json!({ "url": "file:///etc/passwd" }))] })),
            vec![(
                "antenna.orbitalData.sources.0.url".to_owned(),
                code::INVALID_FORMAT
            )]
        );
        assert_eq!(
            issues(&json!({ "sources": [source(json!({ "format": "xml" }))] })),
            vec![(
                "antenna.orbitalData.sources.0.format".to_owned(),
                code::NOT_ALLOWED_VALUE
            )]
        );
        assert_eq!(
            issues(&json!({ "sources": [source(json!({ "id": "Bad Id" }))] })),
            vec![(
                "antenna.orbitalData.sources.0.id".to_owned(),
                code::INVALID_FORMAT
            )]
        );
    }

    #[test]
    fn duplicates_and_too_many_sources_are_refused() {
        assert_eq!(
            issues(&json!({ "sources": [source(json!({})), source(json!({}))] })),
            vec![(
                "antenna.orbitalData.sources.1.id".to_owned(),
                code::DUPLICATE_ENTRY
            )]
        );
        let many: Vec<Value> = (0..=MAX_ORBITAL_SOURCES)
            .map(|i| source(json!({ "id": format!("s{i}") })))
            .collect();
        assert_eq!(
            issues(&json!({ "sources": many })),
            vec![(
                "antenna.orbitalData.sources".to_owned(),
                code::TOO_MANY_ITEMS
            )]
        );
    }

    #[test]
    fn unknown_keys_are_refused() {
        assert_eq!(
            issues(&json!({ "token": "x" })),
            vec![("antenna.orbitalData.token".to_owned(), code::UNKNOWN_KEY)]
        );
    }
}
