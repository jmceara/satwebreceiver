// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugin Manager (layer 3).
//!
//! The types with which a plugin declares a pipeline (task 067, `docs/architecture/pipelines.md`)
//! and the stage contract with its conformance kit (task 068, feature `test-support`). The
//! registry of internal plugins (task 164) is added by its task. Documentation:
//! `docs/modules/swr-plugin.md`.

mod factory;
mod pipeline;
mod stage;
#[cfg(feature = "test-support")]
pub mod testing;

pub use factory::{
    BuildContext, BuildError, MAX_PARAMETER_KEY, MAX_TEXT_PARAMETER, ParameterDescriptor,
    ParameterIssue, ParameterKind, ParameterSet, Requirement, StageFactory, check_descriptors,
    check_value, resolve,
};
pub use pipeline::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    MAX_LINK_CAPACITY, PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};
pub use stage::{
    ContractMismatch, ContractVersion, KnownCounters, Outcome, Output, ParameterError,
    ParameterValue, PortAttributes, PortMismatch, PortSpec, STAGE_CONTRACT, Stage, StageCounters,
    StageError, StageInfo, StageStatus, WellKnown, check_contract, compatible, unit_kind,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-plugin",
        "Plugin Manager",
        3,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented_in_layer_three() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-plugin");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
