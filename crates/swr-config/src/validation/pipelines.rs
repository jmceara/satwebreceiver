// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `pipelines.instances` (task 074): the key of each entry is an instance name; each
//! entry is an object of known options with their types and limits
//! (`docs/operations/configuration.md#pipeline-instances`). Whether the plugin, the pipeline, the
//! satellite and the parameter values exist is decided when the instance is built, against the
//! plugin's declarations.

use serde_json::Value;

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, is_device_id, is_playback_name, object, required};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_INSTANCE_STAGES, MAX_PARAMETER_NAME_BYTES, MAX_PARAMETER_TEXT_BYTES,
    MAX_PASS_MARGIN_SECONDS, MAX_STAGE_PARAMETERS, is_identifier,
};

fn identifier_issue(path: &str, value: &Value) -> Option<ValidationIssue> {
    match value.as_str() {
        None => Some(wrong_type(path, "string", value)),
        Some(text) if is_identifier(text) => None,
        Some(_) => {
            Some(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "identifier"))
        }
    }
}

/// A stage identifier or a parameter key: lowercase letters, digits, `-`, `_` and `.`.
fn is_parameter_name(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_PARAMETER_NAME_BYTES
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes.iter().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
        })
}

/// `pipelines.instances`.
pub(crate) fn check_instances(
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
        if !is_identifier(name) {
            report.push(
                ValidationIssue::error(path.clone(), code::INVALID_FORMAT)
                    .with("format", "identifier"),
            );
        }
        check_entry(&path, entry, report);
    }
}

fn check_entry(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(entry) = object(
        path,
        value,
        &[
            "plugin",
            "pipeline",
            "source",
            "satellite",
            "parameters",
            "autostart",
            "passGate",
        ],
        report,
    ) else {
        return;
    };
    for key in ["plugin", "pipeline"] {
        if let Some(v) = required(path, entry, key, "string", report)
            && let Some(issue) = identifier_issue(&child(path, key), v)
        {
            report.push(issue);
        }
    }
    if let Some(v) = required(path, entry, "source", "object", report) {
        check_source(&child(path, "source"), v, report);
    }
    match entry.get("satellite") {
        None | Some(Value::Null) => {}
        Some(v) => {
            if let Some(issue) = identifier_issue(&child(path, "satellite"), v) {
                report.push(issue);
            }
        }
    }
    boolean(&child(path, "autostart"), entry.get("autostart"), report);
    if let Some(v) = entry.get("parameters") {
        check_parameters(&child(path, "parameters"), v, report);
    }
    match entry.get("passGate") {
        None | Some(Value::Null) => {}
        Some(v) => check_pass_gate(path, entry, v, report),
    }
}

/// `passGate` (task 303): two bounded margins and the `recordIq` switch (task 310); a gated instance names its satellite and is not
/// also started by `autostart` (the gate decides when it runs).
fn check_pass_gate(
    path: &str,
    entry: &serde_json::Map<String, Value>,
    value: &Value,
    report: &mut ValidationReport,
) {
    let gate_path = child(path, "passGate");
    let Some(gate) = object(
        &gate_path,
        value,
        &["startMarginSeconds", "stopMarginSeconds", "recordIq"],
        report,
    ) else {
        return;
    };
    for key in ["startMarginSeconds", "stopMarginSeconds"] {
        if let Some(v) = gate.get(key) {
            integer(
                &child(&gate_path, key),
                v,
                0,
                MAX_PASS_MARGIN_SECONDS,
                report,
            );
        }
    }
    if let Some(v) = gate.get("recordIq") {
        boolean(&child(&gate_path, "recordIq"), Some(v), report);
        let from_file = entry
            .get("source")
            .and_then(Value::as_object)
            .is_some_and(|source| source.contains_key("file"));
        if v == &Value::Bool(true) && from_file {
            // A recording of a file would copy a recording: only a receiver has IQ to record.
            report.push(
                ValidationIssue::error(child(&gate_path, "recordIq"), code::NOT_ALLOWED_VALUE)
                    .with("requires", "source.device"),
            );
        }
    }
    if matches!(entry.get("satellite"), None | Some(Value::Null)) {
        report.push(
            ValidationIssue::error(child(path, "satellite"), code::REQUIRED)
                .with("requiredBy", "passGate"),
        );
    }
    if entry.get("autostart") == Some(&Value::Bool(true)) {
        report.push(
            ValidationIssue::error(child(path, "autostart"), code::NOT_ALLOWED_VALUE)
                .with("conflictsWith", "passGate"),
        );
    }
}

fn check_source(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(source) = object(path, value, &["device", "file"], report) else {
        return;
    };
    match (source.get("device"), source.get("file")) {
        (Some(Value::String(id)), None) => {
            if !is_device_id(id) {
                report.push(
                    ValidationIssue::error(child(path, "device"), code::INVALID_FORMAT)
                        .with("format", "device_identifier"),
                );
            }
        }
        (None, Some(Value::String(name))) => {
            if !is_playback_name(name) {
                report.push(
                    ValidationIssue::error(child(path, "file"), code::INVALID_FORMAT)
                        .with("format", "file_name"),
                );
            }
        }
        (Some(other), None) => report.push(wrong_type(&child(path, "device"), "string", other)),
        (None, Some(other)) => report.push(wrong_type(&child(path, "file"), "string", other)),
        // None or both.
        _ => report.push(
            ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "device_or_file"),
        ),
    }
}

fn check_parameters(path: &str, value: &Value, report: &mut ValidationReport) {
    let Value::Object(stages) = value else {
        report.push(wrong_type(path, "object", value));
        return;
    };
    if stages.len() > MAX_INSTANCE_STAGES {
        report.push(
            ValidationIssue::error(path, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_INSTANCE_STAGES),
        );
        return;
    }
    for (stage, values) in stages {
        let stage_path = child(path, stage);
        if !is_parameter_name(stage) {
            report.push(
                ValidationIssue::error(stage_path.clone(), code::INVALID_FORMAT)
                    .with("format", "name"),
            );
        }
        let Value::Object(values) = values else {
            report.push(wrong_type(&stage_path, "object", values));
            continue;
        };
        if values.len() > MAX_STAGE_PARAMETERS {
            report.push(
                ValidationIssue::error(stage_path, code::TOO_MANY_ITEMS)
                    .with("maxItems", MAX_STAGE_PARAMETERS),
            );
            continue;
        }
        for (key, value) in values {
            let at = child(&stage_path, key);
            if !is_parameter_name(key) {
                report.push(
                    ValidationIssue::error(at.clone(), code::INVALID_FORMAT).with("format", "name"),
                );
            }
            match value {
                Value::Bool(_) => {}
                Value::Number(n)
                    if n.as_i64().is_some() || n.as_f64().is_some_and(f64::is_finite) => {}
                Value::String(text) if text.len() <= MAX_PARAMETER_TEXT_BYTES => {}
                Value::String(_) => report.push(
                    ValidationIssue::error(at, code::TOO_LONG)
                        .with("maxLength", MAX_PARAMETER_TEXT_BYTES),
                ),
                other => report.push(wrong_type(&at, "boolean, number or string", other)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::descriptor::field;

    fn issues(value: &Value) -> Vec<(String, &'static str)> {
        let mut report = ValidationReport::default();
        check_instances(&field("pipelines.instances").unwrap(), value, &mut report);
        report.errors().map(|i| (i.path.clone(), i.code)).collect()
    }

    #[test]
    fn a_complete_instance_is_valid() {
        let value = serde_json::json!({
            "main": {
                "plugin": "example", "pipeline": "chain", "satellite": "sat-a",
                "source": { "device": "airspy:sn:A1" },
                "parameters": { "filter": { "passband_hz": 50000.0, "taps": 31, "fast": true, "mode": "a" } },
                "autostart": true
            },
            "replay": { "plugin": "p", "pipeline": "q", "source": { "file": "noaa19.raw" } }
        });
        assert_eq!(issues(&value), Vec::new());
    }

    #[test]
    fn every_problem_is_reported_at_its_path() {
        let value = serde_json::json!({
            "Bad Name": {
                "plugin": "Plugin", "source": { "device": "nope" }, "autostart": 1,
                "satellite": 3, "unknown": 1,
                "parameters": { "Stage": { "k": [1] } }
            },
            "b": { "plugin": "p", "pipeline": "q", "source": { "device": "x:sn:1", "file": "f" } },
            "c": { "plugin": "p", "pipeline": "q", "source": {} }
        });
        let found = issues(&value);
        let expected = [
            ("pipelines.instances.Bad Name", code::INVALID_FORMAT),
            ("pipelines.instances.Bad Name.unknown", code::UNKNOWN_KEY),
            ("pipelines.instances.Bad Name.plugin", code::INVALID_FORMAT),
            ("pipelines.instances.Bad Name.pipeline", code::INVALID_TYPE),
            (
                "pipelines.instances.Bad Name.source.device",
                code::INVALID_FORMAT,
            ),
            ("pipelines.instances.Bad Name.satellite", code::INVALID_TYPE),
            ("pipelines.instances.Bad Name.autostart", code::INVALID_TYPE),
            (
                "pipelines.instances.Bad Name.parameters.Stage",
                code::INVALID_FORMAT,
            ),
            (
                "pipelines.instances.Bad Name.parameters.Stage.k",
                code::INVALID_TYPE,
            ),
            ("pipelines.instances.b.source", code::INVALID_FORMAT),
            ("pipelines.instances.c.source", code::INVALID_FORMAT),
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
    fn the_iq_recording_of_a_pass_gate_needs_a_device_and_a_boolean() {
        let good = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "device": "airspy:sn:A" },
                   "satellite": "s", "passGate": { "recordIq": true } },
            "b": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "satellite": "s",
                   "passGate": { "recordIq": false } }
        });
        assert_eq!(issues(&good), Vec::new());
        let bad = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "satellite": "s",
                   "passGate": { "recordIq": true } },
            "b": { "plugin": "p", "pipeline": "q", "source": { "device": "airspy:sn:A" },
                   "satellite": "s", "passGate": { "recordIq": "yes" } }
        });
        let found = issues(&bad);
        assert!(
            found
                .iter()
                .any(|(p, c)| p == "pipelines.instances.a.passGate.recordIq"
                    && *c == code::NOT_ALLOWED_VALUE),
            "{found:?}"
        );
        assert!(
            found
                .iter()
                .any(|(p, c)| p == "pipelines.instances.b.passGate.recordIq"
                    && *c == code::INVALID_TYPE),
            "{found:?}"
        );
        assert_eq!(found.len(), 2, "{found:?}");
    }

    #[test]
    fn a_pass_gate_is_checked() {
        let good = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "satellite": "s",
                   "passGate": { "startMarginSeconds": 0, "stopMarginSeconds": 900 } },
            "b": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "satellite": "s",
                   "passGate": {} },
            "c": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "autostart": true,
                   "passGate": null }
        });
        assert_eq!(issues(&good), Vec::new());
        let bad = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "autostart": true,
                   "passGate": { "startMarginSeconds": 901, "stopMarginSeconds": -1, "x": 1 } },
            "b": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "satellite": "s",
                   "passGate": true }
        });
        let found = issues(&bad);
        let expected = [
            ("pipelines.instances.a.passGate.x", code::UNKNOWN_KEY),
            (
                "pipelines.instances.a.passGate.startMarginSeconds",
                code::OUT_OF_RANGE,
            ),
            (
                "pipelines.instances.a.passGate.stopMarginSeconds",
                code::OUT_OF_RANGE,
            ),
            ("pipelines.instances.a.satellite", code::REQUIRED),
            ("pipelines.instances.a.autostart", code::NOT_ALLOWED_VALUE),
            ("pipelines.instances.b.passGate", code::INVALID_TYPE),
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
    fn the_instances_and_the_values_are_bounded() {
        let many: serde_json::Map<String, Value> = (0..=crate::MAX_PIPELINE_INSTANCES)
            .map(|i| (format!("i{i}"), serde_json::json!({})))
            .collect();
        assert_eq!(
            issues(&Value::Object(many)),
            [("pipelines.instances".to_owned(), code::TOO_MANY_ITEMS)]
        );
        let long = "x".repeat(MAX_PARAMETER_TEXT_BYTES + 1);
        let value = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "file": "f" },
                   "parameters": { "s": { "k": long } } }
        });
        assert_eq!(
            issues(&value),
            [(
                "pipelines.instances.a.parameters.s.k".to_owned(),
                code::TOO_LONG
            )]
        );
        assert_eq!(
            issues(&serde_json::json!([])),
            [("pipelines.instances".to_owned(), code::INVALID_TYPE)]
        );
    }
}
