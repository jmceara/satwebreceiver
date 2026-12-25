// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `monitoring.qualityHistory` (task 226): an object with the keys `enabled` (boolean),
//! `prefixes` (1 to 16 texts of 1 to 64 printable ASCII characters, without repetition) and
//! `keepDays` (1 to 365). A missing key takes its default.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_METRICS_FLUSH_MINUTES, MAX_METRICS_KEEP_DAYS, MAX_METRICS_SERIES, MAX_METRICS_SERIES_BYTES,
    MAX_QUALITY_KEEP_DAYS, MAX_QUALITY_PREFIX_BYTES, MAX_QUALITY_PREFIXES,
    MIN_METRICS_FLUSH_MINUTES, MIN_METRICS_KEEP_DAYS, MIN_QUALITY_KEEP_DAYS, is_metrics_series,
    is_quality_prefix,
};

/// The keys the object may have.
const KEYS: [&str; 3] = ["enabled", "prefixes", "keepDays"];

/// `monitoring.qualityHistory`.
pub(crate) fn check_quality_history(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &KEYS, report) else {
        return;
    };
    boolean(&child(path, "enabled"), entry.get("enabled"), report);
    if let Some(days) = entry.get("keepDays") {
        integer(
            &child(path, "keepDays"),
            days,
            u64::from(MIN_QUALITY_KEEP_DAYS),
            u64::from(MAX_QUALITY_KEEP_DAYS),
            report,
        );
    }
    if let Some(prefixes) = entry.get("prefixes") {
        check_names(
            &child(path, "prefixes"),
            prefixes,
            &NameRules {
                max_items: MAX_QUALITY_PREFIXES,
                max_bytes: MAX_QUALITY_PREFIX_BYTES,
                valid: is_quality_prefix,
                format: "printable_ascii",
            },
            report,
        );
    }
}

/// The keys of `monitoring.metricsHistory`.
const METRICS_KEYS: [&str; 4] = ["enabled", "flushMinutes", "keepDays", "series"];

/// `monitoring.metricsHistory` (task 406): `enabled` (boolean), `flushMinutes` (5 to 1440),
/// `keepDays` (1 to 7) and `series` (1 to 96 names or prefixes, task 425). A missing key takes its default.
pub(crate) fn check_metrics_history(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let path = field.key;
    let Some(entry) = object(path, value, &METRICS_KEYS, report) else {
        return;
    };
    boolean(&child(path, "enabled"), entry.get("enabled"), report);
    if let Some(minutes) = entry.get("flushMinutes") {
        integer(
            &child(path, "flushMinutes"),
            minutes,
            u64::from(MIN_METRICS_FLUSH_MINUTES),
            u64::from(MAX_METRICS_FLUSH_MINUTES),
            report,
        );
    }
    if let Some(days) = entry.get("keepDays") {
        integer(
            &child(path, "keepDays"),
            days,
            u64::from(MIN_METRICS_KEEP_DAYS),
            u64::from(MAX_METRICS_KEEP_DAYS),
            report,
        );
    }
    if let Some(series) = entry.get("series") {
        check_names(
            &child(path, "series"),
            series,
            &NameRules {
                max_items: MAX_METRICS_SERIES,
                max_bytes: MAX_METRICS_SERIES_BYTES,
                valid: is_metrics_series,
                format: "measurement_name",
            },
            report,
        );
    }
}

/// The rules of a list of names or prefixes.
struct NameRules {
    max_items: usize,
    max_bytes: usize,
    valid: fn(&str) -> bool,
    format: &'static str,
}

fn check_names(path: &str, value: &Value, rules: &NameRules, report: &mut ValidationReport) {
    let Value::Array(items) = value else {
        report.push(wrong_type(path, "array", value));
        return;
    };
    if items.is_empty() {
        // At least one entry: an empty list would record nothing while claiming to be enabled.
        report.push(ValidationIssue::error(path, code::REQUIRED));
        return;
    }
    if items.len() > rules.max_items {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS).with("maxItems", rules.max_items),
        );
        return;
    }
    let mut seen: Vec<&str> = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let at = format!("{path}[{index}]");
        let Some(text) = item.as_str() else {
            report.push(wrong_type(&at, "string", item));
            continue;
        };
        if text.len() > rules.max_bytes {
            report.push(
                ValidationIssue::error(at, code::TOO_LONG).with("maxLength", rules.max_bytes),
            );
        } else if !(rules.valid)(text) {
            report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT).with("format", rules.format),
            );
        } else if seen.contains(&text) {
            report.push(ValidationIssue::error(at, code::DUPLICATE_ENTRY));
        } else {
            seen.push(text);
        }
    }
}
