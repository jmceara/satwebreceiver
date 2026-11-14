// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin resources (task 164), read-only: the list of registered plugins with their state
//! and reasons, and the detail of one plugin with its 13 metadata fields.
//!
//! The answer is built here from the registry's types: `swr-plugin` knows no JSON. Plugins are
//! compiled with the application, so nothing here installs, removes or loads a plugin.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_plugin::{
    Compatibility, ContractVersion, Endpoint, HardwareRequirements, LinkCapacity, PLUGIN_CONTRACT,
    ParameterDescriptor, ParameterKind, ParameterValue, PipelineDescriptor, PluginEntry,
    PluginInfo, PluginIssue, PluginRegistry, PortDescriptor, is_plugin_identifier,
};

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the plugin list.
pub const PLUGINS_PATH: &str = "/api/v1/plugins";
/// Path of one plugin, with the identifier in the last segment.
pub const PLUGIN_PATH: &str = "/api/v1/plugins/{id}";

fn registry(context: &ApiContext) -> Result<&PluginRegistry, ApiFailure> {
    context
        .plugins()
        .map(AsRef::as_ref)
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn contract(version: ContractVersion) -> String {
    format!("{}.{}", version.major, version.minor)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Reason {
    code: &'static str,
    field: &'static str,
    message: String,
}

impl From<&PluginIssue> for Reason {
    fn from(issue: &PluginIssue) -> Self {
        Self {
            code: issue.code(),
            field: issue.field().key(),
            message: issue.to_string(),
        }
    }
}

/// One plugin as the list shows it. `id`, `name`, `protocol` and `version` are what the plugin
/// declares, `null` when missing.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Summary {
    position: usize,
    id: Option<String>,
    name: Option<String>,
    protocol: Option<String>,
    version: Option<String>,
    state: &'static str,
    reasons: Vec<Reason>,
}

fn summary(registry: &PluginRegistry, entry: &PluginEntry) -> Summary {
    let info = entry.info();
    Summary {
        position: entry.position(),
        id: entry.id().map(str::to_owned),
        name: entry.name().map(str::to_owned),
        protocol: info.map(|i| i.protocol.clone()),
        version: info.map(|i| i.version.to_string()),
        state: registry.state(entry).name(),
        reasons: entry.issues().iter().map(Reason::from).collect(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    /// The plugin contract of this build.
    contract: String,
    plugins: Vec<Summary>,
}

/// `GET /api/v1/plugins`: every registered plugin, valid or not, in registration order. An
/// empty list is a valid answer: no plugin ships yet.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let registry = registry(&context)?;
    let body = ListBody {
        contract: contract(PLUGIN_CONTRACT),
        plugins: registry
            .entries()
            .iter()
            .map(|entry| summary(registry, entry))
            .collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Hardware {
    min_sample_rate: f64,
    min_bandwidth_hz: f64,
    platforms: Vec<&'static str>,
}

impl From<&HardwareRequirements> for Hardware {
    fn from(hardware: &HardwareRequirements) -> Self {
        Self {
            min_sample_rate: hardware.min_sample_rate,
            min_bandwidth_hz: hardware.min_bandwidth_hz,
            platforms: hardware.platforms.iter().map(|p| p.name()).collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
enum Kind {
    Integer {
        min: i64,
        max: i64,
        step: i64,
    },
    Float {
        min: f64,
        max: f64,
    },
    Boolean,
    Enumeration {
        choices: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    Text {
        max_len: usize,
    },
}

pub(crate) fn value(value: &ParameterValue) -> Value {
    match value {
        ParameterValue::Bool(b) => Value::from(*b),
        ParameterValue::Integer(i) => Value::from(*i),
        ParameterValue::Float(f) => Value::from(*f),
        ParameterValue::Text(t) => Value::from(t.as_str()),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Parameter {
    key: String,
    kind: Kind,
    unit: Option<String>,
    default: Value,
    description_key: String,
    live: bool,
}

impl From<&ParameterDescriptor> for Parameter {
    fn from(descriptor: &ParameterDescriptor) -> Self {
        let kind = match &descriptor.kind {
            ParameterKind::Integer { min, max, step } => Kind::Integer {
                min: *min,
                max: *max,
                step: *step,
            },
            ParameterKind::Float { min, max } => Kind::Float {
                min: *min,
                max: *max,
            },
            ParameterKind::Boolean => Kind::Boolean,
            ParameterKind::Enumeration(choices) => Kind::Enumeration {
                choices: choices.clone(),
            },
            ParameterKind::Text { max_len } => Kind::Text { max_len: *max_len },
        };
        Self {
            key: descriptor.key.clone(),
            kind,
            unit: descriptor.unit.clone(),
            default: value(&descriptor.default),
            description_key: descriptor.description_key.clone(),
            live: descriptor.live,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Port {
    name: String,
    kind: &'static str,
}

impl From<&PortDescriptor> for Port {
    fn from(port: &PortDescriptor) -> Self {
        Self {
            name: port.name.clone(),
            kind: port.kind.name(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stage {
    id: String,
    kind: String,
    inputs: Vec<Port>,
    outputs: Vec<Port>,
    /// What an instance accepts for this stage (descriptor of each parameter); `null` when the
    /// application has no stage factory of this kind, so the parameters are not known.
    parameters: Option<Vec<Parameter>>,
}

/// The descriptors of the parameters of a stage kind, when the application knows them.
type Parameters<'a> = &'a dyn Fn(&str) -> Option<Vec<Parameter>>;

/// `source`, `sink` or `<stage>.<port>`.
fn endpoint(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Source => "source".to_owned(),
        Endpoint::Sink => "sink".to_owned(),
        Endpoint::Stage { stage, port } => format!("{stage}.{port}"),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    from: String,
    to: String,
    /// The capacity class, when the profile sizes the link.
    capacity_class: Option<&'static str>,
    /// The fixed capacity, when the plugin fixes it.
    capacity_fixed: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Pipeline {
    id: String,
    name: String,
    version: String,
    contract_version: u32,
    stages: Vec<Stage>,
    links: Vec<Link>,
}

impl Pipeline {
    fn new(pipeline: &PipelineDescriptor, parameters: Parameters<'_>) -> Self {
        Self {
            id: pipeline.id.clone(),
            name: pipeline.name.clone(),
            version: pipeline.version.to_string(),
            contract_version: pipeline.contract_version,
            stages: pipeline
                .stages
                .iter()
                .map(|s| Stage {
                    id: s.id.clone(),
                    kind: s.kind.clone(),
                    inputs: s.inputs.iter().map(Port::from).collect(),
                    outputs: s.outputs.iter().map(Port::from).collect(),
                    parameters: parameters(&s.kind),
                })
                .collect(),
            links: pipeline
                .links
                .iter()
                .map(|l| Link {
                    from: endpoint(&l.from),
                    to: endpoint(&l.to),
                    capacity_class: match l.capacity {
                        Some(LinkCapacity::Class(class)) => Some(class.name()),
                        _ => None,
                    },
                    capacity_fixed: match l.capacity {
                        Some(LinkCapacity::Fixed(count)) => Some(count),
                        _ => None,
                    },
                })
                .collect(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DependencyBody {
    plugin: String,
    min_version: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompatibilityBody {
    plugin_contract: String,
    pipeline_contract: u32,
    stage_contract: String,
    validated_platforms: Vec<&'static str>,
}

impl From<&Compatibility> for CompatibilityBody {
    fn from(compatibility: &Compatibility) -> Self {
        Self {
            plugin_contract: contract(compatibility.plugin_contract),
            pipeline_contract: compatibility.pipeline_contract,
            stage_contract: contract(compatibility.stage_contract),
            validated_platforms: compatibility
                .validated_platforms
                .iter()
                .map(|p| p.name())
                .collect(),
        }
    }
}

/// The 13 fields of a plugin whose metadata is valid.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Metadata {
    id: String,
    name: String,
    version: String,
    description: String,
    protocol: String,
    supported_satellites: Vec<String>,
    capabilities: Vec<String>,
    hardware_requirements: Hardware,
    configuration_parameters: Vec<Parameter>,
    available_pipelines: Vec<Pipeline>,
    output_formats: Vec<String>,
    dependencies: Vec<DependencyBody>,
    compatibility: CompatibilityBody,
}

impl Metadata {
    fn new(info: &PluginInfo, parameters: Parameters<'_>) -> Self {
        Self {
            id: info.id.clone(),
            name: info.name.clone(),
            version: info.version.to_string(),
            description: info.description.clone(),
            protocol: info.protocol.clone(),
            supported_satellites: info.supported_satellites.clone(),
            capabilities: info.capabilities.clone(),
            hardware_requirements: Hardware::from(&info.hardware_requirements),
            configuration_parameters: info
                .configuration_parameters
                .iter()
                .map(Parameter::from)
                .collect(),
            available_pipelines: info
                .available_pipelines
                .iter()
                .map(|pipeline| Pipeline::new(pipeline, parameters))
                .collect(),
            output_formats: info.output_formats.clone(),
            dependencies: info
                .dependencies
                .iter()
                .map(|d| DependencyBody {
                    plugin: d.plugin.clone(),
                    min_version: d.min_version.to_string(),
                })
                .collect(),
            compatibility: CompatibilityBody::from(&info.compatibility),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailBody {
    #[serde(flatten)]
    summary: Summary,
    /// The 13 fields; `null` when the metadata itself was refused (the reasons say which field).
    metadata: Option<Metadata>,
}

/// `GET /api/v1/plugins/{id}`: `400 plugin.invalid_identifier` for a text that is not an
/// identifier, `404 plugin.unknown_plugin` for an identifier no plugin declares.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let registry = registry(&context)?;
    if !is_plugin_identifier(&id) {
        return Err(ApiFailure::from(swr_plugin::invalid_identifier()));
    }
    let entry = registry
        .get(&id)
        .ok_or_else(|| ApiFailure::from(swr_plugin::unknown_plugin()))?;
    // The stage factories live with the instance manager; without one no stage is known.
    let manager = context.pipelines();
    let parameters = |kind: &str| -> Option<Vec<Parameter>> {
        manager?
            .stage_parameters(kind)
            .map(|list| list.iter().map(Parameter::from).collect())
    };
    let body = DetailBody {
        summary: summary(registry, entry),
        metadata: entry.info().map(|info| Metadata::new(info, &parameters)),
    };
    Ok(json_response(StatusCode::OK, &body))
}
