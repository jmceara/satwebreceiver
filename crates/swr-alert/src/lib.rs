// SPDX-License-Identifier: GPL-3.0-or-later

//! Alert Engine (layer 3, ADR-039).
//!
//! The rule types and their evaluation with noise control ([`Evaluator`]). The rules as the
//! operator writes them, with their validation, belong to `swr-config`. The application feeds the
//! evaluator, stores its records and carries the messages of [`delivery`] to the channels; which sources are read is in `docs/modules/swr-alert.md`.

mod clock;
pub mod delivery;
mod evaluator;
mod noise;
mod record;
mod rule;

pub use clock::Clock;
pub use evaluator::{
    Evaluator, MAX_LISTED_SUBJECTS, MAX_SUBJECT_BYTES, MAX_SUBJECTS, STATION_SUBJECT,
};
pub use record::{AlertEvent, AlertRecord, EvaluationCounters, Observation, Reading, RecordKind};
pub use rule::{Rule, Trigger, enabled_rules};
pub use swr_config::{AlertCondition, AlertSeverity, AlertSource};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-alert", "Alert Engine", 3, StandardState::Available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_the_module() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-alert");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
