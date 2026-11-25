// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugin Manager (layer 3).
//!
//! The types with which a plugin declares a pipeline (task 067, `docs/architecture/pipelines.md`)
//! and the stage contract with its conformance kit (task 068, feature `test-support`), the stage
//! factories (task 069), the plugin contract with the registry of internal plugins (task 164), and the
//! lossless PNG encoder of the image products of the protocol plugins ([`png`], task 302).
//! Documentation: `docs/modules/swr-plugin.md`.

mod factory;
mod metadata;
mod pipeline;
pub mod png;
mod registry;
mod stage;
#[cfg(feature = "test-support")]
pub mod testing;

pub use factory::{
    BuildContext, BuildError, MAX_PARAMETER_KEY, MAX_TEXT_PARAMETER, ParameterDescriptor,
    ParameterIssue, ParameterKind, ParameterSet, Requirement, StageFactory, check_descriptors,
    check_value, resolve,
};
pub use metadata::{
    Compatibility, Contract, Dependency, Field, HardwareRequirements, MAX_PLUGIN_DESCRIPTION,
    MAX_PLUGIN_IDENTIFIER, MAX_PLUGIN_LIST, MAX_PLUGIN_NAME, PLUGIN_CONTRACT, PlatformTarget,
    Plugin, PluginInfo, PluginIssue, PluginMetadata, check_metadata, is_plugin_identifier,
};
pub use pipeline::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    MAX_LINK_CAPACITY, PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};
pub use registry::{
    NoActivity, PipelineActivity, PipelineCheck, PluginEntry, PluginRegistry, PluginState,
    RegistryBuilder,
};
pub use stage::{
    ContractMismatch, ContractVersion, KnownCounters, Outcome, Output, ParameterError,
    ParameterValue, PortAttributes, PortMismatch, PortSpec, STAGE_CONTRACT, Stage, StageCounters,
    StageError, StageInfo, StageStatus, WellKnown, check_contract, compatible, unit_kind,
};

use swr_core::{ErrorClass, ModuleDescriptor, StandardState};

/// Error codes of this crate, namespaced by module and never reused: the API's unknown plugin and
/// the reasons a plugin is refused ([`PluginIssue::code`]).
pub const ERROR_CODES: &[&str] = &[
    "plugin.unknown_plugin",
    "plugin.invalid_identifier",
    "plugin.missing_field",
    "plugin.invalid_field",
    "plugin.duplicate_identifier",
    "plugin.incompatible_contract",
    "plugin.invalid_pipeline",
    "plugin.duplicate_pipeline",
    "plugin.invalid_parameter",
    "plugin.missing_dependency",
    "plugin.unsupported_platform",
];

/// The error of a request naming a plugin with a text that is not an identifier (`400`).
#[must_use]
pub fn invalid_identifier() -> swr_core::Error {
    swr_core::Error::new(
        "plugin",
        "plugin.invalid_identifier",
        ErrorClass::InvalidInput,
        "Plugin identifiers use lowercase letters, digits and hyphens, up to 64 characters.",
    )
}

/// The error of a request for a plugin no entry of the registry has (`404`).
#[must_use]
pub fn unknown_plugin() -> swr_core::Error {
    swr_core::Error::new(
        "plugin",
        "plugin.unknown_plugin",
        ErrorClass::NotFound,
        "No plugin is registered with the requested identifier.",
    )
}

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-plugin", "Plugin Manager", 3, StandardState::Available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available_in_layer_three() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-plugin");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::Available);
    }

    #[test]
    fn unknown_plugin_is_not_found_and_listed() {
        let error = unknown_plugin();
        assert_eq!(error.class(), ErrorClass::NotFound);
        assert!(ERROR_CODES.contains(&error.code()));
        let invalid = invalid_identifier();
        assert_eq!(invalid.class(), ErrorClass::InvalidInput);
        assert!(ERROR_CODES.contains(&invalid.code()));
    }
}
