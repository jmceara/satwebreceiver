// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `sdr.devices`: the key of each entry is a device identifier; each entry is an object
//! of known options with their types and limits (`docs/operations/configuration.md#sdr-devices`).
//! Whether a stored setting suits the device is decided by the device when it is applied.

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_DEVICE_ID_BYTES, MAX_DEVICE_SETTINGS, MAX_FREQUENCY_HZ, MAX_PLAYBACK_FREQUENCY_HZ,
    MAX_PLAYBACK_NAME_BYTES, MAX_PLAYBACK_PATH_BYTES, MAX_PLAYBACK_SAMPLE_RATE,
    MAX_RECONNECT_INTERVAL_MS, MAX_SETTING_NAME_BYTES, MIN_RECONNECT_INTERVAL_MS, SAMPLE_FORMATS,
};

/// Highest sample rate accepted in stored settings.
const MAX_SAMPLE_RATE: u64 = 1_000_000_000;
/// Longest key echoed in a path, in characters.
const MAX_KEY_CHARS: usize = 64;

pub(super) fn child(path: &str, key: &str) -> String {
    format!(
        "{path}.{}",
        key.chars().take(MAX_KEY_CHARS).collect::<String>()
    )
}

/// Whether `text` has the form of a device identifier: `<driver>:sn:<value>` or
/// `<driver>:path:<value>`, the driver in lowercase letters and digits, the value in letters,
/// digits, `.`, `_`, `-` and `%` (the identifier's own encoding); or, for a remote source,
/// `<driver>:net:<source id>` with a source identifier (task 280).
#[must_use]
pub(crate) fn is_device_id(text: &str) -> bool {
    let mut parts = text.splitn(3, ':');
    let (Some(driver), Some(kind), Some(value)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    text.len() <= MAX_DEVICE_ID_BYTES
        && !driver.is_empty()
        && driver
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && (matches!(kind, "sn" | "path")
            || (kind == crate::schema::REMOTE_ID_KIND
                && crate::schema::is_remote_source_id(value)))
        && !value.is_empty()
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'%'))
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_SETTING_NAME_BYTES && !text.contains('\0')
}

fn name_issue(path: &str, text: Option<&str>, value: &Value) -> Option<ValidationIssue> {
    match text {
        None => Some(wrong_type(path, "string", value)),
        Some(t) if t.len() > MAX_SETTING_NAME_BYTES => Some(
            ValidationIssue::error(path, code::TOO_LONG).with("maxLength", MAX_SETTING_NAME_BYTES),
        ),
        Some(t) if !is_name(t) => {
            Some(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "name"))
        }
        Some(_) => None,
    }
}

/// An object; reports the keys it may not have.
pub(super) fn object<'a>(
    path: &str,
    value: &'a Value,
    allowed: &[&str],
    report: &mut ValidationReport,
) -> Option<&'a Map<String, Value>> {
    let Value::Object(map) = value else {
        report.push(wrong_type(path, "object", value));
        return None;
    };
    for key in map.keys().filter(|k| !allowed.contains(&k.as_str())) {
        report.push(ValidationIssue::error(child(path, key), code::UNKNOWN_KEY));
    }
    Some(map)
}

pub(super) fn integer(
    path: &str,
    value: &Value,
    min: u64,
    max: u64,
    report: &mut ValidationReport,
) -> Option<u64> {
    let Value::Number(n) = value else {
        report.push(wrong_type(path, "integer", value));
        return None;
    };
    match n.as_u64() {
        Some(found) if (min..=max).contains(&found) => Some(found),
        // Too large, or negative: outside the limits.
        Some(_) => {
            report.push(range(path, min, max));
            None
        }
        None if n.is_i64() => {
            report.push(range(path, min, max));
            None
        }
        None => {
            report.push(wrong_type(path, "integer", value));
            None
        }
    }
}

fn range(path: &str, min: u64, max: u64) -> ValidationIssue {
    ValidationIssue::error(path, code::OUT_OF_RANGE)
        .with("minimum", min)
        .with("maximum", max)
}

pub(super) fn boolean(path: &str, value: Option<&Value>, report: &mut ValidationReport) {
    if let Some(value) = value
        && !value.is_boolean()
    {
        report.push(wrong_type(path, "boolean", value));
    }
}

pub(super) fn required<'a>(
    path: &str,
    map: &'a Map<String, Value>,
    key: &str,
    expected: &str,
    report: &mut ValidationReport,
) -> Option<&'a Value> {
    let value = map.get(key);
    if value.is_none() {
        report.push(wrong_type(&child(path, key), expected, &Value::Null));
    }
    value
}

/// `sdr.devices`.
pub(crate) fn check_devices(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let Value::Object(map) = value else {
        report.push(wrong_type(field.key, "object", value));
        return;
    };
    if let Some(max) = field.max_items.filter(|max| map.len() > *max) {
        report.push(ValidationIssue::error(field.key, code::TOO_MANY_ITEMS).with("maxItems", max));
        return;
    }
    for (id, entry) in map {
        let path = child(field.key, id);
        if !is_device_id(id) {
            report.push(
                ValidationIssue::error(path.clone(), code::INVALID_FORMAT)
                    .with("format", "device_identifier"),
            );
        }
        check_entry(&path, entry, crate::schema::is_remote_device_id(id), report);
    }
}

/// Whether `text` is a valid name of a declared raw file: letters, digits, `.`, `_` and `-`.
pub(super) fn is_playback_name(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_PLAYBACK_NAME_BYTES
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `sdr.playbackFiles`.
pub(crate) fn check_playback_files(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let Value::Object(map) = value else {
        report.push(wrong_type(field.key, "object", value));
        return;
    };
    if let Some(max) = field.max_items.filter(|max| map.len() > *max) {
        report.push(ValidationIssue::error(field.key, code::TOO_MANY_ITEMS).with("maxItems", max));
        return;
    }
    for (name, entry) in map {
        let path = child(field.key, name);
        if !is_playback_name(name) {
            report.push(
                ValidationIssue::error(path.clone(), code::INVALID_FORMAT)
                    .with("format", "file_name"),
            );
        }
        check_playback_entry(&path, entry, report);
    }
}

fn check_playback_entry(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(entry) = object(
        path,
        value,
        &["path", "format", "sampleRate", "frequencyHz"],
        report,
    ) else {
        return;
    };
    if let Some(v) = required(path, entry, "path", "string", report) {
        let at = child(path, "path");
        match v.as_str() {
            None => report.push(wrong_type(&at, "string", v)),
            Some(text) if text.len() > MAX_PLAYBACK_PATH_BYTES => report.push(
                ValidationIssue::error(at, code::TOO_LONG)
                    .with("maxLength", MAX_PLAYBACK_PATH_BYTES),
            ),
            Some(text) if text.is_empty() || text.contains('\0') => {
                report
                    .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "path"));
            }
            Some(_) => {}
        }
    }
    if let Some(v) = required(path, entry, "format", "string", report) {
        match v.as_str() {
            Some(text) if SAMPLE_FORMATS.contains(&text) => {}
            Some(_) => report.push(
                ValidationIssue::error(child(path, "format"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", SAMPLE_FORMATS),
            ),
            None => report.push(wrong_type(&child(path, "format"), "string", v)),
        }
    }
    if let Some(v) = required(path, entry, "sampleRate", "integer", report) {
        integer(
            &child(path, "sampleRate"),
            v,
            1,
            MAX_PLAYBACK_SAMPLE_RATE,
            report,
        );
    }
    if let Some(v) = required(path, entry, "frequencyHz", "integer", report) {
        integer(
            &child(path, "frequencyHz"),
            v,
            0,
            MAX_PLAYBACK_FREQUENCY_HZ,
            report,
        );
    }
}

fn check_entry(path: &str, value: &Value, remote: bool, report: &mut ValidationReport) {
    let Some(entry) = object(
        path,
        value,
        &[
            "connectAtStartup",
            "reconnect",
            "settings",
            "biasTee",
            "recordAtStartup",
            "remoteIdentity",
        ],
        report,
    ) else {
        return;
    };
    // The reconnection policy of a remote source lives only in `sdr.remoteSources` (ADR-034).
    if remote && entry.contains_key("reconnect") {
        report.push(
            ValidationIssue::error(child(path, "reconnect"), code::NOT_ALLOWED_VALUE)
                .with("reason", "remote_source_policy"),
        );
    }
    match entry.get("remoteIdentity") {
        None | Some(Value::Null) => {}
        Some(_) if !remote => report.push(ValidationIssue::error(
            child(path, "remoteIdentity"),
            code::UNKNOWN_KEY,
        )),
        Some(identity) => check_identity(&child(path, "remoteIdentity"), identity, report),
    }
    boolean(
        &child(path, "connectAtStartup"),
        entry.get("connectAtStartup"),
        report,
    );
    boolean(&child(path, "biasTee"), entry.get("biasTee"), report);
    boolean(
        &child(path, "recordAtStartup"),
        entry.get("recordAtStartup"),
        report,
    );
    if let Some(reconnect) = entry.get("reconnect") {
        check_reconnect(&child(path, "reconnect"), reconnect, report);
    }
    match entry.get("settings") {
        None | Some(Value::Null) => {}
        Some(settings) => check_settings(&child(path, "settings"), settings, report),
    }
}

fn check_identity(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(path, value, &["manufacturer", "model", "serial"], report) else {
        return;
    };
    for key in ["manufacturer", "model", "serial"] {
        let at = child(path, key);
        match map.get(key) {
            None | Some(Value::Null) if key == "serial" => {}
            None => report.push(wrong_type(&at, "string", &Value::Null)),
            Some(v) => match v.as_str() {
                Some(text) if text.len() > crate::schema::MAX_REMOTE_IDENTITY_BYTES => report.push(
                    ValidationIssue::error(at, code::TOO_LONG)
                        .with("maxLength", crate::schema::MAX_REMOTE_IDENTITY_BYTES),
                ),
                Some(text) if text.chars().any(char::is_control) => report
                    .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "text")),
                Some(_) => {}
                None => report.push(wrong_type(&at, "string", v)),
            },
        }
    }
}

fn check_reconnect(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(
        path,
        value,
        &["enabled", "initialIntervalMs", "maxIntervalMs"],
        report,
    ) else {
        return;
    };
    boolean(&child(path, "enabled"), map.get("enabled"), report);
    let bound = |key: &str, report: &mut ValidationReport| {
        map.get(key).and_then(|v| {
            integer(
                &child(path, key),
                v,
                MIN_RECONNECT_INTERVAL_MS,
                MAX_RECONNECT_INTERVAL_MS,
                report,
            )
        })
    };
    let initial =
        bound("initialIntervalMs", report).unwrap_or(crate::schema::DEFAULT_RECONNECT_INITIAL_MS);
    if let Some(max) = bound("maxIntervalMs", report)
        && max < initial
    {
        report.push(range(
            &child(path, "maxIntervalMs"),
            initial,
            MAX_RECONNECT_INTERVAL_MS,
        ));
    }
}

fn check_settings(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(
        path,
        value,
        &[
            "frequencyHz",
            "sampleRate",
            "bandwidthHz",
            "gain",
            "agc",
            "format",
            "deviceSettings",
        ],
        report,
    ) else {
        return;
    };
    if let Some(v) = required(path, map, "frequencyHz", "integer", report) {
        integer(&child(path, "frequencyHz"), v, 1, MAX_FREQUENCY_HZ, report);
    }
    if let Some(v) = required(path, map, "sampleRate", "integer", report) {
        integer(&child(path, "sampleRate"), v, 1, MAX_SAMPLE_RATE, report);
    }
    match map.get("bandwidthHz") {
        None | Some(Value::Null) => {}
        Some(v) => {
            integer(&child(path, "bandwidthHz"), v, 1, MAX_FREQUENCY_HZ, report);
        }
    }
    if let Some(v) = required(path, map, "gain", "object", report) {
        check_gain(&child(path, "gain"), v, report);
    }
    match map.get("agc") {
        None | Some(Value::Null) => {}
        Some(v) => {
            if let Some(issue) = name_issue(&child(path, "agc"), v.as_str(), v) {
                report.push(issue);
            }
        }
    }
    if let Some(v) = required(path, map, "format", "string", report) {
        match v.as_str() {
            Some(text) if SAMPLE_FORMATS.contains(&text) => {}
            Some(_) => report.push(
                ValidationIssue::error(child(path, "format"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", SAMPLE_FORMATS),
            ),
            None => report.push(wrong_type(&child(path, "format"), "string", v)),
        }
    }
    if let Some(v) = map.get("deviceSettings") {
        check_device_settings(&child(path, "deviceSettings"), v, report);
    }
}

fn finite(path: &str, value: Option<&Value>, report: &mut ValidationReport) {
    match value {
        Some(Value::Number(n)) if n.as_f64().is_some_and(f64::is_finite) => {}
        Some(other) => report.push(wrong_type(path, "number", other)),
        None => report.push(wrong_type(path, "number", &Value::Null)),
    }
}

fn index(path: &str, value: Option<&Value>, report: &mut ValidationReport) {
    match value {
        Some(v) => {
            integer(path, v, 0, u64::from(u32::MAX), report);
        }
        None => report.push(wrong_type(path, "integer", &Value::Null)),
    }
}

fn check_gain(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(
        path,
        value,
        &["mode", "db", "stages", "name", "index"],
        report,
    ) else {
        return;
    };
    let mode_path = child(path, "mode");
    match map.get("mode").and_then(Value::as_str) {
        Some("overall") => finite(&child(path, "db"), map.get("db"), report),
        Some("preset") => {
            let name = map.get("name").unwrap_or(&Value::Null);
            if let Some(issue) = name_issue(&child(path, "name"), name.as_str(), name) {
                report.push(issue);
            }
            index(&child(path, "index"), map.get("index"), report);
        }
        Some("stages") => match map.get("stages") {
            Some(Value::Array(stages)) => {
                for (i, stage) in stages.iter().enumerate() {
                    check_stage(&format!("{path}.stages[{i}]"), stage, report);
                }
            }
            Some(other) => report.push(wrong_type(&child(path, "stages"), "array", other)),
            None => report.push(wrong_type(&child(path, "stages"), "array", &Value::Null)),
        },
        _ => report.push(
            ValidationIssue::error(mode_path, code::NOT_ALLOWED_VALUE)
                .with("allowed", ["overall", "stages", "preset"]),
        ),
    }
}

fn check_stage(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(path, value, &["stage", "db", "index"], report) else {
        return;
    };
    let name = map.get("stage").unwrap_or(&Value::Null);
    if let Some(issue) = name_issue(&child(path, "stage"), name.as_str(), name) {
        report.push(issue);
    }
    match (map.get("db"), map.get("index")) {
        (Some(_), None) => finite(&child(path, "db"), map.get("db"), report),
        (None, Some(_)) => index(&child(path, "index"), map.get("index"), report),
        _ => report
            .push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "db_or_index")),
    }
}

fn check_device_settings(path: &str, value: &Value, report: &mut ValidationReport) {
    let Value::Object(map) = value else {
        report.push(wrong_type(path, "object", value));
        return;
    };
    if map.len() > MAX_DEVICE_SETTINGS {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_DEVICE_SETTINGS),
        );
        return;
    }
    for (key, value) in map {
        let entry = child(path, key);
        if !is_name(key) {
            report.push(
                ValidationIssue::error(entry.clone(), code::INVALID_FORMAT).with("format", "name"),
            );
        }
        match value {
            Value::Bool(_) => {}
            Value::Number(n) if n.as_i64().is_some() || n.as_f64().is_some_and(f64::is_finite) => {}
            Value::String(text) if text.len() <= MAX_SETTING_NAME_BYTES => {}
            Value::String(_) => report.push(
                ValidationIssue::error(entry, code::TOO_LONG)
                    .with("maxLength", MAX_SETTING_NAME_BYTES),
            ),
            other => report.push(wrong_type(&entry, "boolean, number or string", other)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor::field;

    fn issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::default();
        check_devices(&field("sdr.devices").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn device_identifiers_have_the_form_of_the_device_manager() {
        assert!(is_device_id("airspy:sn:A1B2"));
        assert!(is_device_id("rtlsdr:path:usb%3A1-2"));
        assert!(!is_device_id("airspy:A1B2"));
        assert!(!is_device_id("Airspy:sn:A1"));
        assert!(!is_device_id("airspy:sn:"));
        assert!(!is_device_id("airspy:serial:A1"));
        assert!(!is_device_id("airspy:sn:a b"));
        assert!(!is_device_id(&format!("airspy:sn:{}", "x".repeat(300))));
    }

    #[test]
    fn a_complete_entry_is_valid() {
        let value = serde_json::json!({
            "airspy:sn:A1": {
                "connectAtStartup": true,
                "reconnect": { "enabled": true, "initialIntervalMs": 500, "maxIntervalMs": 60000 },
                "settings": {
                    "frequencyHz": 1_694_100_000_u64,
                    "sampleRate": 3_000_000,
                    "bandwidthHz": null,
                    "gain": { "mode": "stages", "stages": [
                        { "stage": "lna", "db": 10.5 }, { "stage": "mixer", "index": 3 }
                    ] },
                    "agc": null,
                    "format": "cs16",
                    "deviceSettings": { "packing": true, "level": 2, "ratio": 1.5, "mode": "a" }
                }
            },
            "rtlsdr:path:1-2": {}
        });
        assert_eq!(issues(&value), Vec::new());
    }

    #[test]
    fn every_problem_is_reported_at_its_path() {
        let value = serde_json::json!({
            "bad id": {
                "connectAtStartup": 1,
                "unknown": true,
                "reconnect": { "initialIntervalMs": 5000, "maxIntervalMs": 1000 },
                "settings": {
                    "sampleRate": 0,
                    "gain": { "mode": "loud" },
                    "format": "cs8",
                    "deviceSettings": { "x": [1] }
                }
            }
        });
        let found = issues(&value);
        let expected = [
            ("sdr.devices.bad id", code::INVALID_FORMAT),
            ("sdr.devices.bad id.unknown", code::UNKNOWN_KEY),
            ("sdr.devices.bad id.connectAtStartup", code::INVALID_TYPE),
            (
                "sdr.devices.bad id.reconnect.maxIntervalMs",
                code::OUT_OF_RANGE,
            ),
            (
                "sdr.devices.bad id.settings.frequencyHz",
                code::INVALID_TYPE,
            ),
            ("sdr.devices.bad id.settings.sampleRate", code::OUT_OF_RANGE),
            (
                "sdr.devices.bad id.settings.gain.mode",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "sdr.devices.bad id.settings.format",
                code::NOT_ALLOWED_VALUE,
            ),
            (
                "sdr.devices.bad id.settings.deviceSettings.x",
                code::INVALID_TYPE,
            ),
        ];
        for (path, code) in expected {
            assert!(
                found.iter().any(|(p, c)| p == path && *c == code),
                "{path} {code} in {found:?}"
            );
        }
        assert_eq!(found.len(), expected.len(), "{found:?}");
    }

    fn playback_issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::default();
        check_playback_files(&field("sdr.playbackFiles").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn a_declared_raw_file_is_valid() {
        let value = serde_json::json!({
            "noaa19.raw": {
                "path": "playback/noaa19.raw", "format": "cs16",
                "sampleRate": 2_048_000, "frequencyHz": 137_100_000_u64
            },
            "a_b-c": { "path": "/data/x.iq", "format": "cf32", "sampleRate": 1, "frequencyHz": 0 }
        });
        assert_eq!(playback_issues(&value), Vec::new());
    }

    #[test]
    fn every_problem_of_a_declared_raw_file_is_reported_at_its_path() {
        let value = serde_json::json!({
            "bad name": { "path": "", "format": "cs8", "sampleRate": 0, "extra": 1 },
            "ok": { "path": "x", "format": "cu8", "sampleRate": 1, "frequencyHz": 40_000_000_001_u64 }
        });
        let found = playback_issues(&value);
        let expected = [
            ("sdr.playbackFiles.bad name", code::INVALID_FORMAT),
            ("sdr.playbackFiles.bad name.extra", code::UNKNOWN_KEY),
            ("sdr.playbackFiles.bad name.path", code::INVALID_FORMAT),
            ("sdr.playbackFiles.bad name.format", code::NOT_ALLOWED_VALUE),
            ("sdr.playbackFiles.bad name.sampleRate", code::OUT_OF_RANGE),
            ("sdr.playbackFiles.bad name.frequencyHz", code::INVALID_TYPE),
            ("sdr.playbackFiles.ok.frequencyHz", code::OUT_OF_RANGE),
        ];
        for (path, code) in expected {
            assert!(
                found.iter().any(|(p, c)| p == path && *c == code),
                "{path} {code} in {found:?}"
            );
        }
        assert_eq!(found.len(), expected.len(), "{found:?}");
    }

    #[test]
    fn the_path_is_bounded_and_the_entries_are_counted() {
        let long = "x".repeat(MAX_PLAYBACK_PATH_BYTES + 1);
        let value = serde_json::json!({
            "a": { "path": long, "format": "cu8", "sampleRate": 1, "frequencyHz": 1 }
        });
        assert_eq!(
            playback_issues(&value),
            [("sdr.playbackFiles.a.path".to_owned(), code::TOO_LONG)]
        );
        let many: Map<String, Value> = (0..=crate::MAX_PLAYBACK_FILES)
            .map(|i| (format!("f{i}"), serde_json::json!({})))
            .collect();
        assert_eq!(
            playback_issues(&Value::Object(many)),
            [("sdr.playbackFiles".to_owned(), code::TOO_MANY_ITEMS)]
        );
        assert_eq!(
            playback_issues(&serde_json::json!([])),
            [("sdr.playbackFiles".to_owned(), code::INVALID_TYPE)]
        );
    }

    #[test]
    fn a_stage_has_either_decibels_or_an_index() {
        let value = serde_json::json!({ "airspy:sn:A1": { "settings": {
            "frequencyHz": 100_000_000, "sampleRate": 1_000_000, "format": "cu8",
            "gain": { "mode": "stages", "stages": [ { "stage": "a", "db": 1.0, "index": 1 } ] }
        } } });
        assert_eq!(
            issues(&value),
            [(
                "sdr.devices.airspy:sn:A1.settings.gain.stages[0]".to_owned(),
                code::INVALID_FORMAT
            )]
        );
    }
}
