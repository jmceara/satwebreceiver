// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline Engine (layer 3).
//!
//! Today: the pipeline graph model and the definition validator (task 067,
//! `docs/architecture/pipelines.md`). Stage management, execution, states, errors and metrics are
//! added by tasks 069–073. Holds no protocol name, constant or satellite fact. Documentation:
//! `docs/modules/swr-pipeline.md`.

mod error;
mod graph;
mod ident;
mod validate;

pub use error::{DefinitionError, ERROR_CODES, IdentifierField, Issue, NonLinear};
pub use graph::{Link, Node, PipelineGraph, Port, Stage};
pub use ident::{Identifier, MAX_IDENTIFIER_LEN};
pub use validate::{MAX_LINKS, MAX_NAME_CHARS, MAX_STAGES, validate};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-pipeline",
        "Pipeline Engine",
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
        assert_eq!(d.id(), "swr-pipeline");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }

    #[test]
    fn every_code_is_namespaced() {
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("pipeline", code), "{code}");
        }
    }
}
