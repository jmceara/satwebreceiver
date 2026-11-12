// SPDX-License-Identifier: GPL-3.0-or-later

//! The platform: identification (task 024), measured description, performance profile and
//! degradation levels (task 153). Detected once at startup; immutable afterwards.
//!
//! Detection reads only local sources (device tree, `/proc`, `/sys`, operating system calls) and
//! never fails: an unreadable source leaves its field unknown, and an unknown platform gets the
//! conservative fallback profile (`docs/requirements/platforms.md`).

mod board;
mod cpu;
mod degradation;
mod description;
mod info;
mod profile;
mod sources;
mod storage;

use std::path::Path;

pub use board::Board;
pub use cpu::SimdFeatures;
pub use degradation::{
    DegradationChanged, DegradationController, DegradationLevel, DegradationState,
    DegradationThresholds, HYSTERESIS_PERCENT, LoadInput, LoadSignal, Priority, Treatment,
};
pub use description::PlatformDescription;
pub use info::PlatformInfo;
pub use profile::{
    LimitError, Parameter, ParameterKind, PerformanceProfile, ProfileId, ProfileOverrides,
    SelectionReason,
};
pub use sources::{OsCounts, OsFamily, PlatformSources, SystemSources};
pub use storage::StorageClass;

/// The platform the process runs on: its description and the profile selected for it, with the
/// overrides applied. Cheap to share behind an `Arc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    description: PlatformDescription,
    profile: PerformanceProfile,
}

impl Platform {
    /// Detects the running platform and selects its profile, then applies the overrides.
    #[must_use]
    pub fn detect(data_dir: &Path, overrides: &ProfileOverrides) -> Self {
        Self::from_description(PlatformDescription::detect(data_dir), overrides)
    }

    /// Selects the profile of a description and applies the overrides.
    #[must_use]
    pub fn from_description(
        description: PlatformDescription,
        overrides: &ProfileOverrides,
    ) -> Self {
        let profile = PerformanceProfile::select(&description).with_overrides(overrides);
        Self {
            description,
            profile,
        }
    }

    /// The description.
    #[must_use]
    pub fn description(&self) -> &PlatformDescription {
        &self.description
    }

    /// The selected profile, overrides applied.
    #[must_use]
    pub fn profile(&self) -> &PerformanceProfile {
        &self.profile
    }
}
