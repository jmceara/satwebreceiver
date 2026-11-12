// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin contract (task 164): the 13 mandatory metadata fields an internal plugin declares,
//! their validation and the contract version (`docs/modules/swr-plugin.md#plugin-contract`).
//!
//! A plugin is a Rust value compiled with the application and registered by an explicit call at
//! the composition root; nothing is loaded at run time. Every field is an `Option` so that a
//! field the plugin forgot is told apart from a field it declared empty (no dependency, no
//! parameter): `None` is refused with the name of the field.

use std::fmt;

use crate::factory::{ParameterDescriptor, ParameterIssue, check_descriptors};
use crate::pipeline::{CONTRACT_VERSION, PipelineDescriptor, Version};
use crate::stage::{ContractVersion, STAGE_CONTRACT};

/// Version of the plugin contract (the metadata below), separate from the version of a plugin and
/// from the processing contracts. The stage contract is accepted by the same rule as
/// `check_contract`: same major version, minor version not newer. A new optional field is a new minor version; a plugin written
/// for a newer minor version, or for another major version, is refused.
pub const PLUGIN_CONTRACT: ContractVersion = ContractVersion { major: 1, minor: 0 };

/// Longest identifier (plugin, protocol, satellite, capability, output format), in bytes.
pub const MAX_PLUGIN_IDENTIFIER: usize = 64;

/// Longest name, in bytes.
pub const MAX_PLUGIN_NAME: usize = 128;

/// Longest description, in bytes.
pub const MAX_PLUGIN_DESCRIPTION: usize = 1024;

/// Most entries of one list field (satellites, capabilities, parameters, pipelines, formats,
/// dependencies, platforms).
pub const MAX_PLUGIN_LIST: usize = 64;

/// A platform the project builds for (64-bit only, `AGENTS.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PlatformTarget {
    /// Linux on ARM64 (Raspberry Pi 3, 4 and 5 with a 64-bit system).
    LinuxArm64,
    /// Linux on `x86_64`.
    LinuxX86_64,
    /// Windows on `x86_64`.
    WindowsX86_64,
}

impl PlatformTarget {
    /// Every platform.
    pub const ALL: [Self; 3] = [Self::LinuxArm64, Self::LinuxX86_64, Self::WindowsX86_64];

    /// Stable name (`linux-arm64`, `linux-x86_64`, `windows-x86_64`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::LinuxArm64 => "linux-arm64",
            Self::LinuxX86_64 => "linux-x86_64",
            Self::WindowsX86_64 => "windows-x86_64",
        }
    }

    /// The platform this binary was built for; `None` on a platform the project does not support.
    #[must_use]
    pub fn current() -> Option<Self> {
        if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
            Some(Self::LinuxArm64)
        } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            Some(Self::LinuxX86_64)
        } else if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
            Some(Self::WindowsX86_64)
        } else {
            None
        }
    }
}

impl fmt::Display for PlatformTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// What the receiving hardware and the platform must offer.
#[derive(Clone, Debug, PartialEq)]
pub struct HardwareRequirements {
    /// Lowest sample rate the plugin's pipelines work with, in samples per second.
    pub min_sample_rate: f64,
    /// Narrowest receiver bandwidth the signal needs, in hertz.
    pub min_bandwidth_hz: f64,
    /// Platforms the plugin runs on; empty means no platform constraint.
    pub platforms: Vec<PlatformTarget>,
}

/// Another plugin this one needs, at least at `min_version`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// Identifier of the plugin.
    pub plugin: String,
    /// Lowest acceptable version.
    pub min_version: Version,
}

/// The contract versions a plugin is written for and the platforms it was validated on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compatibility {
    /// Plugin contract ([`PLUGIN_CONTRACT`]).
    pub plugin_contract: ContractVersion,
    /// Pipeline contract ([`CONTRACT_VERSION`]).
    pub pipeline_contract: u32,
    /// Stage contract ([`STAGE_CONTRACT`]).
    pub stage_contract: ContractVersion,
    /// Platforms on which the plugin was validated by an executed test; may be empty.
    pub validated_platforms: Vec<PlatformTarget>,
}

/// The 13 mandatory fields, as a plugin declares them (`None` is a missing field).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginMetadata {
    /// Identifier: lowercase letters, digits and hyphens, unique in the application.
    pub id: Option<String>,
    /// Name shown to the operator.
    pub name: Option<String>,
    /// Version of the plugin.
    pub version: Option<Version>,
    /// What the plugin does.
    pub description: Option<String>,
    /// Stable protocol identifier, also used by the satellite profiles.
    pub protocol: Option<String>,
    /// Satellite profile identifiers.
    pub supported_satellites: Option<Vec<String>>,
    /// Capability identifiers.
    pub capabilities: Option<Vec<String>>,
    /// Hardware and platform requirements.
    pub hardware_requirements: Option<HardwareRequirements>,
    /// Configuration parameter descriptors (task 069).
    pub configuration_parameters: Option<Vec<ParameterDescriptor>>,
    /// Pipeline definitions (task 067).
    pub available_pipelines: Option<Vec<PipelineDescriptor>>,
    /// Output format identifiers.
    pub output_formats: Option<Vec<String>>,
    /// Plugins it needs.
    pub dependencies: Option<Vec<Dependency>>,
    /// Contract versions and validated platforms.
    pub compatibility: Option<Compatibility>,
}

/// One of the 13 mandatory fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// `id`.
    Identifier,
    /// `name`.
    Name,
    /// `version`.
    Version,
    /// `description`.
    Description,
    /// `protocol`.
    Protocol,
    /// `supportedSatellites`.
    SupportedSatellites,
    /// `capabilities`.
    Capabilities,
    /// `hardwareRequirements`.
    HardwareRequirements,
    /// `configurationParameters`.
    ConfigurationParameters,
    /// `availablePipelines`.
    AvailablePipelines,
    /// `outputFormats`.
    OutputFormats,
    /// `dependencies`.
    Dependencies,
    /// `compatibility`.
    Compatibility,
}

impl Field {
    /// The 13 fields, in the order of the requirement.
    pub const ALL: [Self; 13] = [
        Self::Identifier,
        Self::Name,
        Self::Version,
        Self::Description,
        Self::Protocol,
        Self::SupportedSatellites,
        Self::Capabilities,
        Self::HardwareRequirements,
        Self::ConfigurationParameters,
        Self::AvailablePipelines,
        Self::OutputFormats,
        Self::Dependencies,
        Self::Compatibility,
    ];

    /// Stable name, as the API writes it.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::Identifier => "id",
            Self::Name => "name",
            Self::Version => "version",
            Self::Description => "description",
            Self::Protocol => "protocol",
            Self::SupportedSatellites => "supportedSatellites",
            Self::Capabilities => "capabilities",
            Self::HardwareRequirements => "hardwareRequirements",
            Self::ConfigurationParameters => "configurationParameters",
            Self::AvailablePipelines => "availablePipelines",
            Self::OutputFormats => "outputFormats",
            Self::Dependencies => "dependencies",
            Self::Compatibility => "compatibility",
        }
    }
}

impl fmt::Display for Field {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

/// An internal plugin: a value compiled with the application, registered explicitly.
pub trait Plugin: Send + Sync {
    /// The plugin's metadata; read once, at registration.
    fn metadata(&self) -> PluginMetadata;
}

/// A plugin whose 13 fields are present and valid.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    /// Identifier.
    pub id: String,
    /// Name.
    pub name: String,
    /// Version.
    pub version: Version,
    /// Description.
    pub description: String,
    /// Protocol identifier.
    pub protocol: String,
    /// Satellite profile identifiers.
    pub supported_satellites: Vec<String>,
    /// Capability identifiers.
    pub capabilities: Vec<String>,
    /// Hardware and platform requirements.
    pub hardware_requirements: HardwareRequirements,
    /// Configuration parameter descriptors.
    pub configuration_parameters: Vec<ParameterDescriptor>,
    /// Pipeline definitions.
    pub available_pipelines: Vec<PipelineDescriptor>,
    /// Output format identifiers.
    pub output_formats: Vec<String>,
    /// Plugins it needs.
    pub dependencies: Vec<Dependency>,
    /// Contract versions and validated platforms.
    pub compatibility: Compatibility,
}

/// Which contract a plugin declares a version of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Contract {
    /// The plugin contract.
    Plugin,
    /// The pipeline contract.
    Pipeline,
    /// The stage contract.
    Stage,
}

impl Contract {
    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Plugin => "plugin",
            Self::Pipeline => "pipeline",
            Self::Stage => "stage",
        }
    }
}

/// Why a plugin is refused or cannot be used. The text names fields and identifiers, never a
/// value supplied from outside the binary.
#[derive(Clone, Debug, PartialEq)]
pub enum PluginIssue {
    /// A mandatory field is missing.
    MissingField(Field),
    /// A field is present but not valid.
    InvalidField {
        /// The field.
        field: Field,
        /// Why.
        reason: String,
    },
    /// Another plugin registered earlier has the same identifier.
    DuplicateIdentifier,
    /// A declared contract version is not supported by this build.
    IncompatibleContract {
        /// Which contract.
        contract: Contract,
        /// Version the plugin declares.
        declared: String,
        /// Version of this build.
        supported: String,
    },
    /// A pipeline definition is refused by the validator of the Pipeline Engine (task 067).
    InvalidPipeline {
        /// Identifier of the pipeline.
        pipeline: String,
        /// The validator's reason.
        reason: String,
    },
    /// A pipeline identifier is already declared by another plugin.
    DuplicatePipeline {
        /// Identifier of the pipeline.
        pipeline: String,
    },
    /// A configuration parameter descriptor is refused.
    InvalidParameter(ParameterIssue),
    /// A plugin this one needs is absent, unusable or too old.
    MissingDependency {
        /// Identifier of the plugin needed.
        plugin: String,
        /// Lowest acceptable version.
        min_version: Version,
    },
    /// The plugin does not run on this platform.
    UnsupportedPlatform {
        /// This platform, if the project supports it.
        current: Option<PlatformTarget>,
    },
}

impl PluginIssue {
    /// Stable code, namespaced `plugin.*`.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingField(_) => "plugin.missing_field",
            Self::InvalidField { .. } => "plugin.invalid_field",
            Self::DuplicateIdentifier => "plugin.duplicate_identifier",
            Self::IncompatibleContract { .. } => "plugin.incompatible_contract",
            Self::InvalidPipeline { .. } => "plugin.invalid_pipeline",
            Self::DuplicatePipeline { .. } => "plugin.duplicate_pipeline",
            Self::InvalidParameter(_) => "plugin.invalid_parameter",
            Self::MissingDependency { .. } => "plugin.missing_dependency",
            Self::UnsupportedPlatform { .. } => "plugin.unsupported_platform",
        }
    }

    /// The field concerned.
    #[must_use]
    pub fn field(&self) -> Field {
        match self {
            Self::MissingField(field) | Self::InvalidField { field, .. } => *field,
            Self::DuplicateIdentifier => Field::Identifier,
            Self::IncompatibleContract { .. } => Field::Compatibility,
            Self::InvalidPipeline { .. } | Self::DuplicatePipeline { .. } => {
                Field::AvailablePipelines
            }
            Self::InvalidParameter(_) => Field::ConfigurationParameters,
            Self::MissingDependency { .. } => Field::Dependencies,
            Self::UnsupportedPlatform { .. } => Field::HardwareRequirements,
        }
    }

    /// Whether the issue makes the plugin `Unsupported` (this platform) rather than `Error`.
    #[must_use]
    pub fn is_unsupported(&self) -> bool {
        matches!(self, Self::UnsupportedPlatform { .. })
    }
}

impl fmt::Display for PluginIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingField(field) => write!(f, "the mandatory field `{field}` is missing"),
            Self::InvalidField { field, reason } => write!(f, "`{field}` {reason}"),
            Self::DuplicateIdentifier => {
                f.write_str("another plugin is already registered with this identifier")
            }
            Self::IncompatibleContract {
                contract,
                declared,
                supported,
            } => write!(
                f,
                "written for {} contract {declared}, this build supports {supported}",
                contract.name()
            ),
            Self::InvalidPipeline { pipeline, reason } => {
                write!(f, "pipeline `{pipeline}` is not valid: {reason}")
            }
            Self::DuplicatePipeline { pipeline } => write!(
                f,
                "pipeline `{pipeline}` is already declared by another plugin"
            ),
            Self::InvalidParameter(issue) => write!(f, "configuration parameter: {issue}"),
            Self::MissingDependency {
                plugin,
                min_version,
            } => write!(
                f,
                "needs plugin `{plugin}` {min_version} or later, which is not available"
            ),
            Self::UnsupportedPlatform { current } => match current {
                Some(platform) => write!(f, "does not run on {platform}"),
                None => f.write_str("does not run on this platform"),
            },
        }
    }
}

/// Lowercase letters, digits and hyphens, starting with a letter, 1 to
/// [`MAX_PLUGIN_IDENTIFIER`] bytes.
#[must_use]
pub fn is_plugin_identifier(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_PLUGIN_IDENTIFIER
        && text.starts_with(|c: char| c.is_ascii_lowercase())
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn text_issue(field: Field, text: &str, max: usize, issues: &mut Vec<PluginIssue>) {
    let reason = if text.trim().is_empty() {
        Some("must not be blank".to_owned())
    } else if text.len() > max {
        Some(format!("must be at most {max} bytes"))
    } else if text.chars().any(char::is_control) {
        Some("must not contain control characters".to_owned())
    } else {
        None
    };
    if let Some(reason) = reason {
        issues.push(PluginIssue::InvalidField { field, reason });
    }
}

fn identifier_issue(field: Field, text: &str, issues: &mut Vec<PluginIssue>) {
    if !is_plugin_identifier(text) {
        issues.push(PluginIssue::InvalidField {
            field,
            reason: format!(
                "must be lowercase letters, digits and hyphens, starting with a letter \
                 (1 to {MAX_PLUGIN_IDENTIFIER} characters)"
            ),
        });
    }
}

fn list_issue(field: Field, len: usize, issues: &mut Vec<PluginIssue>) -> bool {
    if len > MAX_PLUGIN_LIST {
        issues.push(PluginIssue::InvalidField {
            field,
            reason: format!("must have at most {MAX_PLUGIN_LIST} entries"),
        });
        false
    } else {
        true
    }
}

fn identifier_list_issues(field: Field, list: &[String], issues: &mut Vec<PluginIssue>) {
    if !list_issue(field, list.len(), issues) {
        return;
    }
    if list.iter().any(|item| !is_plugin_identifier(item)) {
        identifier_issue(field, "", issues);
    }
    let mut seen = std::collections::BTreeSet::new();
    if list.iter().any(|item| !seen.insert(item.as_str())) {
        issues.push(PluginIssue::InvalidField {
            field,
            reason: "must not repeat an entry".to_owned(),
        });
    }
}

fn platforms_issue(field: Field, platforms: &[PlatformTarget], issues: &mut Vec<PluginIssue>) {
    let mut seen = std::collections::BTreeSet::new();
    if platforms.iter().any(|p| !seen.insert(*p)) {
        issues.push(PluginIssue::InvalidField {
            field,
            reason: "must not repeat a platform".to_owned(),
        });
    }
}

fn contract_issue(
    contract: Contract,
    declared: ContractVersion,
    supported: ContractVersion,
    issues: &mut Vec<PluginIssue>,
) {
    let compatible = declared.major == supported.major && declared.minor <= supported.minor;
    if !compatible {
        issues.push(PluginIssue::IncompatibleContract {
            contract,
            declared: format!("{}.{}", declared.major, declared.minor),
            supported: format!("{}.{}", supported.major, supported.minor),
        });
    }
}

fn hardware_issues(hardware: &HardwareRequirements, issues: &mut Vec<PluginIssue>) {
    let field = Field::HardwareRequirements;
    for (name, value) in [
        ("minimum sample rate", hardware.min_sample_rate),
        ("minimum bandwidth", hardware.min_bandwidth_hz),
    ] {
        if !value.is_finite() || value <= 0.0 {
            issues.push(PluginIssue::InvalidField {
                field,
                reason: format!("{name} must be a positive number"),
            });
        }
    }
    platforms_issue(field, &hardware.platforms, issues);
}

/// Checks a plugin's metadata on its own: every field present and well formed, the contract
/// versions supported, the parameter descriptors valid. Pipelines are checked by the registry,
/// which holds the validator of the Pipeline Engine.
///
/// # Errors
///
/// Every issue found, in the order of the fields.
pub fn check_metadata(metadata: PluginMetadata) -> Result<PluginInfo, Vec<PluginIssue>> {
    let mut issues = missing_fields(&metadata);
    form_issues(&metadata, &mut issues);
    if let Some(compatibility) = &metadata.compatibility {
        compatibility_issues(compatibility, &mut issues);
    }
    match assemble(metadata) {
        Some(info) if issues.is_empty() => Ok(info),
        _ => Err(issues),
    }
}

/// One issue per missing field, in the order of the requirement.
fn missing_fields(m: &PluginMetadata) -> Vec<PluginIssue> {
    [
        (Field::Identifier, m.id.is_some()),
        (Field::Name, m.name.is_some()),
        (Field::Version, m.version.is_some()),
        (Field::Description, m.description.is_some()),
        (Field::Protocol, m.protocol.is_some()),
        (Field::SupportedSatellites, m.supported_satellites.is_some()),
        (Field::Capabilities, m.capabilities.is_some()),
        (
            Field::HardwareRequirements,
            m.hardware_requirements.is_some(),
        ),
        (
            Field::ConfigurationParameters,
            m.configuration_parameters.is_some(),
        ),
        (Field::AvailablePipelines, m.available_pipelines.is_some()),
        (Field::OutputFormats, m.output_formats.is_some()),
        (Field::Dependencies, m.dependencies.is_some()),
        (Field::Compatibility, m.compatibility.is_some()),
    ]
    .into_iter()
    .filter(|(_, present)| !present)
    .map(|(field, _)| PluginIssue::MissingField(field))
    .collect()
}

/// The form of the present fields other than the compatibility.
fn form_issues(m: &PluginMetadata, issues: &mut Vec<PluginIssue>) {
    if let Some(id) = &m.id {
        identifier_issue(Field::Identifier, id, issues);
    }
    if let Some(name) = &m.name {
        text_issue(Field::Name, name, MAX_PLUGIN_NAME, issues);
    }
    if let Some(description) = &m.description {
        text_issue(
            Field::Description,
            description,
            MAX_PLUGIN_DESCRIPTION,
            issues,
        );
    }
    if let Some(protocol) = &m.protocol {
        identifier_issue(Field::Protocol, protocol, issues);
    }
    for (field, list) in [
        (Field::SupportedSatellites, &m.supported_satellites),
        (Field::Capabilities, &m.capabilities),
        (Field::OutputFormats, &m.output_formats),
    ] {
        if let Some(list) = list {
            identifier_list_issues(field, list, issues);
        }
    }
    if let Some(hardware) = &m.hardware_requirements {
        hardware_issues(hardware, issues);
    }
    if let Some(parameters) = &m.configuration_parameters
        && list_issue(Field::ConfigurationParameters, parameters.len(), issues)
        && let Err(found) = check_descriptors(parameters)
    {
        issues.extend(found.into_iter().map(PluginIssue::InvalidParameter));
    }
    if let Some(pipelines) = &m.available_pipelines {
        list_issue(Field::AvailablePipelines, pipelines.len(), issues);
    }
    if let Some(dependencies) = &m.dependencies
        && list_issue(Field::Dependencies, dependencies.len(), issues)
    {
        if dependencies
            .iter()
            .any(|d| !is_plugin_identifier(&d.plugin))
        {
            identifier_issue(Field::Dependencies, "", issues);
        }
        if m.id
            .as_deref()
            .is_some_and(|id| dependencies.iter().any(|d| d.plugin == id))
        {
            issues.push(PluginIssue::InvalidField {
                field: Field::Dependencies,
                reason: "must not name the plugin itself".to_owned(),
            });
        }
    }
}

/// The contract versions this build supports and the validated platforms.
fn compatibility_issues(compatibility: &Compatibility, issues: &mut Vec<PluginIssue>) {
    contract_issue(
        Contract::Plugin,
        compatibility.plugin_contract,
        PLUGIN_CONTRACT,
        issues,
    );
    if compatibility.pipeline_contract != CONTRACT_VERSION {
        issues.push(PluginIssue::IncompatibleContract {
            contract: Contract::Pipeline,
            declared: compatibility.pipeline_contract.to_string(),
            supported: CONTRACT_VERSION.to_string(),
        });
    }
    contract_issue(
        Contract::Stage,
        compatibility.stage_contract,
        STAGE_CONTRACT,
        issues,
    );
    platforms_issue(
        Field::Compatibility,
        &compatibility.validated_platforms,
        issues,
    );
}

/// The validated value when every field is present.
fn assemble(m: PluginMetadata) -> Option<PluginInfo> {
    Some(PluginInfo {
        id: m.id?,
        name: m.name?,
        version: m.version?,
        description: m.description?,
        protocol: m.protocol?,
        supported_satellites: m.supported_satellites?,
        capabilities: m.capabilities?,
        hardware_requirements: m.hardware_requirements?,
        configuration_parameters: m.configuration_parameters?,
        available_pipelines: m.available_pipelines?,
        output_formats: m.output_formats?,
        dependencies: m.dependencies?,
        compatibility: m.compatibility?,
    })
}
