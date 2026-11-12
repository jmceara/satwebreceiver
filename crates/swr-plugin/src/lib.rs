// SPDX-License-Identifier: GPL-3.0-or-later

//! Plugin Manager (layer 3).
//!
//! Today: the types with which a plugin declares a pipeline (task 067,
//! `docs/architecture/pipelines.md`). The stage contract (task 068) and the registry of internal
//! plugins (task 164) are added by their tasks. Documentation: `docs/modules/swr-plugin.md`.

mod pipeline;

pub use pipeline::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    MAX_LINK_CAPACITY, PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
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
