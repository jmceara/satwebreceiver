// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `monitoring.qualityHistory` (task 226): an object with the keys `enabled` (boolean),
//! `prefixes` (1 to 16 texts of 1 to 64 printable ASCII characters, without repetition) and
//! `keepDays` (1 to 365). A missing key takes its default.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_QUALITY_KEEP_DAYS, MAX_QUALITY_PREFIX_BYTES, MAX_QUALITY_PREFIXES, MIN_QUALITY_KEEP_DAYS,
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
        check_prefixes(&child(path, "prefixes"), prefixes, report);
    }
}

fn check_prefixes(path: &str, value: &Value, report: &mut ValidationReport) {
    let Value::Array(items) = value else {
        report.push(wrong_type(path, "array", value));
        return;
    };
    if items.is_empty() {
        // At least one prefix: an empty list would record nothing while claiming to be enabled.
        report.push(ValidationIssue::error(path, code::REQUIRED));
        return;
    }
    if items.len() > MAX_QUALITY_PREFIXES {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_QUALITY_PREFIXES),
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
        if text.len() > MAX_QUALITY_PREFIX_BYTES {
            report.push(
                ValidationIssue::error(at, code::TOO_LONG)
                    .with("maxLength", MAX_QUALITY_PREFIX_BYTES),
            );
        } else if !is_quality_prefix(text) {
            report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "printable_ascii"),
            );
        } else if seen.contains(&text) {
            report.push(ValidationIssue::error(at, code::DUPLICATE_ENTRY));
        } else {
            seen.push(text);
        }
    }
}
