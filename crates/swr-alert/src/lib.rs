// SPDX-License-Identifier: GPL-3.0-or-later

//! Alert Engine (layer 3, ADR-039).
//!
//! Delivered so far (task 311): the rule types the evaluation reads. The rules as the operator
//! writes them, with their validation, belong to `swr-config`. Nothing evaluates a rule yet: the
//! module reports `Not Implemented` (`docs/modules/swr-alert.md`).

mod rule;

pub use rule::{Rule, Trigger, enabled_rules};
pub use swr_config::{AlertCondition, AlertSeverity, AlertSource};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-alert",
        "Alert Engine",
        3,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-alert");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
