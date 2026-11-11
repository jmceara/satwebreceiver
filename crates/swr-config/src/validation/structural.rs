// SPDX-License-Identifier: GPL-3.0-or-later

//! Structural rules: valid JSON, an object at the top and in every section, the supported schema
//! version, no unknown key (a mistyped key must not fall back to a default unnoticed) and a size
//! limit.

use std::io;

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, json_type, wrong_type};
use crate::descriptor::FieldDescriptor;
use crate::loader::MAX_FILE_BYTES;
use crate::schema::{SCHEMA_VERSION, SCHEMA_VERSION_KEY, Section};

/// Longest key echoed in a path, in characters.
const MAX_KEY_CHARS: usize = 64;

/// Parses a candidate text. The text size is checked before any parsing.
pub(crate) fn parse_text(text: &str) -> Result<Value, ValidationIssue> {
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(too_large());
    }
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    serde_json::from_str(text).map_err(|error| {
        ValidationIssue::error("", code::MALFORMED_JSON)
            .with("line", error.line())
            .with("column", error.column())
    })
}

fn too_large() -> ValidationIssue {
    ValidationIssue::error("", code::DOCUMENT_TOO_LARGE).with("maxBytes", MAX_FILE_BYTES)
}

/// A writer that only counts.
struct Counter(u64);

impl io::Write for Counter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.0 += buffer.len() as u64;
        Ok(buffer.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Checks the shape of the document. Returns the top-level object when there is one.
pub(crate) fn check<'a>(
    document: &'a Value,
    fields: &[FieldDescriptor],
    report: &mut ValidationReport,
) -> Option<&'a Map<String, Value>> {
    let mut counter = Counter(0);
    if serde_json::to_writer(&mut counter, document).is_ok() && counter.0 > MAX_FILE_BYTES {
        report.push(too_large());
        return None;
    }
    let Value::Object(map) = document else {
        report.push(wrong_type("", "object", document));
        return None;
    };
    check_object(map, fields, report);
    Some(map)
}

/// Checks the shape of an already parsed top-level object (size excluded).
pub(crate) fn check_object(
    map: &Map<String, Value>,
    fields: &[FieldDescriptor],
    report: &mut ValidationReport,
) {
    for (name, value) in map {
        if name == SCHEMA_VERSION_KEY {
            check_version(value, report);
        } else if let Some(section) = Section::from_key(name) {
            check_section(section, value, fields, report);
        } else {
            report.push(ValidationIssue::error(shorten(name), code::UNKNOWN_KEY));
        }
    }
}

fn check_version(value: &Value, report: &mut ValidationReport) {
    match value.as_u64() {
        Some(SCHEMA_VERSION) => {}
        Some(found) => report.push(
            ValidationIssue::error(SCHEMA_VERSION_KEY, code::UNSUPPORTED_VERSION)
                .with("found", found)
                .with("supported", SCHEMA_VERSION),
        ),
        None => report.push(wrong_type(SCHEMA_VERSION_KEY, "positive integer", value)),
    }
}

fn check_section(
    section: Section,
    value: &Value,
    fields: &[FieldDescriptor],
    report: &mut ValidationReport,
) {
    let Value::Object(map) = value else {
        report.push(
            ValidationIssue::error(section.key(), code::INVALID_TYPE)
                .with("expected", "object")
                .with("found", json_type(value)),
        );
        return;
    };
    for key in map.keys() {
        let known = fields.iter().any(|field| {
            field
                .key
                .split_once('.')
                .is_some_and(|(s, option)| s == section.key() && option == key)
        });
        if !known {
            report.push(ValidationIssue::error(
                format!("{}.{}", section.key(), shorten(key)),
                code::UNKNOWN_KEY,
            ));
        }
    }
}

/// A key cut to a bounded length, so a hostile document cannot inflate a report.
fn shorten(key: &str) -> String {
    key.chars().take(MAX_KEY_CHARS).collect()
}
