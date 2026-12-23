// SPDX-License-Identifier: GPL-3.0-or-later

//! `pipelines` section (task 074): the pipeline instances of the station. Each instance names a
//! plugin and one of its pipelines, the source that feeds it, the satellite profile, the values of
//! the stage parameters and whether it starts with the application. Whether the plugin, the
//! pipeline, the satellite and the parameters exist is decided by the instance manager when the
//! instance is built; this section checks the shape and the limits only.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use super::sdr::Real;

/// Most instances in `pipelines.instances`.
pub const MAX_PIPELINE_INSTANCES: usize = 32;
/// Most stages with parameter values in one instance.
pub const MAX_INSTANCE_STAGES: usize = 64;
/// Most parameter values of one stage.
pub const MAX_STAGE_PARAMETERS: usize = 64;
/// Longest stage identifier or parameter key, in bytes.
pub const MAX_PARAMETER_NAME_BYTES: usize = 64;
/// Longest text value of a parameter, in bytes.
pub const MAX_PARAMETER_TEXT_BYTES: usize = 256;
/// Default margin of the pass gate before the rise and after the set, seconds (task 303).
pub const DEFAULT_PASS_MARGIN_SECONDS: u64 = 60;
/// Largest margin of the pass gate, seconds.
pub const MAX_PASS_MARGIN_SECONDS: u64 = 900;

/// `pipelines` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pipelines {
    /// One entry per instance, by instance name.
    pub instances: BTreeMap<String, PipelineInstance>,
}

/// What feeds an instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PipelineSource {
    /// A receiver, by device identifier (`<driver>:sn:<serial>`).
    Device(String),
    /// An IQ file of the file source, by name (`file:sn:<name>`).
    File(String),
}

impl PipelineSource {
    /// The device identifier the source resolves to.
    #[must_use]
    pub fn device_id(&self) -> String {
        match self {
            Self::Device(id) => id.clone(),
            Self::File(name) => format!("file:sn:{name}"),
        }
    }
}

/// The value of one stage parameter, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum PipelineParameter {
    /// On or off.
    Bool(bool),
    /// A whole number.
    Integer(i64),
    /// A real number (written with a decimal point).
    Float(Real),
    /// A choice or a text.
    Text(String),
}

/// One pipeline instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineInstance {
    /// Plugin identifier.
    pub plugin: String,
    /// Pipeline identifier, one of the pipelines the plugin declares.
    pub pipeline: String,
    /// What feeds the instance.
    pub source: PipelineSource,
    /// Satellite profile identifier, when the pipeline serves a satellite.
    pub satellite: Option<String>,
    /// Parameter values by stage identifier and key; a value not given takes the descriptor's
    /// default.
    pub parameters: BTreeMap<String, BTreeMap<String, PipelineParameter>>,
    /// Start the instance when the application starts.
    pub autostart: bool,
    /// Start and stop the instance with the predicted passes of its satellite (task 303);
    /// `None` when the instance is started by hand or by `autostart`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pass_gate: Option<PassGate>,
}

/// `passGate` of an instance (task 303): the instance is started `start_margin_seconds` before
/// each predicted rise of its satellite and stopped `stop_margin_seconds` after the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassGate {
    /// Seconds before the rise (acquisition of signal).
    pub start_margin_seconds: u64,
    /// Seconds after the set (loss of signal).
    pub stop_margin_seconds: u64,
    /// Record the IQ of the receiver while the gate has the instance running (task 310); needs a
    /// device source. Off by default.
    #[serde(skip_serializing_if = "is_false")]
    pub record_iq: bool,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "the signature serde's skip_serializing_if requires"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

impl Default for PassGate {
    fn default() -> Self {
        Self {
            start_margin_seconds: DEFAULT_PASS_MARGIN_SECONDS,
            stop_margin_seconds: DEFAULT_PASS_MARGIN_SECONDS,
            record_iq: false,
        }
    }
}

/// The entries of `pipelines.instances` from a value that passed validation; `None` when it does
/// not have the expected shape.
pub(crate) fn instances_from_value(value: &Value) -> Option<BTreeMap<String, PipelineInstance>> {
    value
        .as_object()?
        .iter()
        .map(|(name, entry)| Some((name.clone(), instance_from_value(entry.as_object()?)?)))
        .collect()
}

fn instance_from_value(entry: &Map<String, Value>) -> Option<PipelineInstance> {
    let source = entry.get("source")?.as_object()?;
    let source = match (source.get("device"), source.get("file")) {
        (Some(device), None) => PipelineSource::Device(device.as_str()?.to_owned()),
        (None, Some(file)) => PipelineSource::File(file.as_str()?.to_owned()),
        _ => return None,
    };
    let mut parameters = BTreeMap::new();
    if let Some(stages) = entry.get("parameters") {
        for (stage, values) in stages.as_object()? {
            let mut set = BTreeMap::new();
            for (key, value) in values.as_object()? {
                set.insert(key.clone(), parameter_from_value(value)?);
            }
            parameters.insert(stage.clone(), set);
        }
    }
    Some(PipelineInstance {
        plugin: entry.get("plugin")?.as_str()?.to_owned(),
        pipeline: entry.get("pipeline")?.as_str()?.to_owned(),
        source,
        satellite: match entry.get("satellite") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str()?.to_owned()),
        },
        parameters,
        autostart: match entry.get("autostart") {
            None => false,
            Some(v) => v.as_bool()?,
        },
        pass_gate: match entry.get("passGate") {
            None | Some(Value::Null) => None,
            Some(v) => Some(pass_gate_from_value(v.as_object()?)?),
        },
    })
}

fn pass_gate_from_value(entry: &Map<String, Value>) -> Option<PassGate> {
    let margin = |key: &str| match entry.get(key) {
        None => Some(DEFAULT_PASS_MARGIN_SECONDS),
        Some(v) => v.as_u64(),
    };
    Some(PassGate {
        start_margin_seconds: margin("startMarginSeconds")?,
        stop_margin_seconds: margin("stopMarginSeconds")?,
        record_iq: match entry.get("recordIq") {
            None => false,
            Some(v) => v.as_bool()?,
        },
    })
}

fn parameter_from_value(value: &Value) -> Option<PipelineParameter> {
    match value {
        Value::Bool(b) => Some(PipelineParameter::Bool(*b)),
        Value::Number(n) if n.is_f64() => Some(PipelineParameter::Float(Real(n.as_f64()?))),
        Value::Number(n) => Some(PipelineParameter::Integer(n.as_i64()?)),
        Value::String(s) => Some(PipelineParameter::Text(s.clone())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_section_is_empty_by_default() {
        assert_eq!(
            serde_json::to_value(Pipelines::default()).unwrap(),
            serde_json::json!({ "instances": {} })
        );
    }

    #[test]
    fn an_instance_round_trips() {
        let value = serde_json::json!({
            "main": {
                "plugin": "example", "pipeline": "chain", "satellite": "sat-a",
                "source": { "device": "airspy:sn:A1" },
                "parameters": { "filter": { "passband_hz": 50000.0, "taps": 31, "fast": true, "mode": "a" } },
                "autostart": true
            },
            "replay": {
                "plugin": "p", "pipeline": "q", "satellite": null,
                "source": { "file": "noaa19.raw" }, "parameters": {}, "autostart": false
            }
        });
        let instances = instances_from_value(&value).unwrap();
        assert_eq!(instances["main"].source.device_id(), "airspy:sn:A1");
        assert_eq!(instances["replay"].source.device_id(), "file:sn:noaa19.raw");
        assert!(instances["main"].autostart && !instances["replay"].autostart);
        assert_eq!(serde_json::to_value(&instances).unwrap(), value);
    }

    #[test]
    fn missing_options_take_their_defaults_and_a_source_needs_exactly_one_key() {
        let minimal = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "device": "x:sn:1" } }
        });
        let instances = instances_from_value(&minimal).unwrap();
        assert!(!instances["a"].autostart);
        assert!(instances["a"].parameters.is_empty());
        assert_eq!(instances["a"].satellite, None);
        let both = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "device": "x:sn:1", "file": "f" } }
        });
        assert_eq!(instances_from_value(&both), None);
    }

    #[test]
    fn the_iq_recording_switch_round_trips_and_is_off_by_default() {
        let value = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "device": "d" },
                   "passGate": { "recordIq": true } },
            "b": { "plugin": "p", "pipeline": "q", "source": { "device": "d" }, "passGate": {} }
        });
        let instances = instances_from_value(&value).unwrap();
        assert!(instances["a"].pass_gate.unwrap().record_iq);
        assert!(!instances["b"].pass_gate.unwrap().record_iq);
        let written = serde_json::to_value(&instances).unwrap();
        assert_eq!(written["a"]["passGate"]["recordIq"], true);
        assert!(written["b"]["passGate"].get("recordIq").is_none());
    }

    #[test]
    fn a_pass_gate_round_trips_and_its_margins_take_their_defaults() {
        let value = serde_json::json!({
            "meteor": {
                "plugin": "p", "pipeline": "q", "satellite": "meteor-m2-4",
                "source": { "device": "airspy:sn:A1" }, "parameters": {}, "autostart": false,
                "passGate": { "startMarginSeconds": 120, "stopMarginSeconds": 30 }
            }
        });
        let instances = instances_from_value(&value).unwrap();
        assert_eq!(
            instances["meteor"].pass_gate,
            Some(PassGate {
                start_margin_seconds: 120,
                stop_margin_seconds: 30,
                record_iq: false
            })
        );
        assert_eq!(serde_json::to_value(&instances).unwrap(), value);
        let defaults = serde_json::json!({
            "a": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "passGate": {} },
            "b": { "plugin": "p", "pipeline": "q", "source": { "file": "f" }, "passGate": null }
        });
        let instances = instances_from_value(&defaults).unwrap();
        assert_eq!(instances["a"].pass_gate, Some(PassGate::default()));
        assert_eq!(instances["b"].pass_gate, None);
    }
}
