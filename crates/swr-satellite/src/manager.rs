// SPDX-License-Identifier: GPL-3.0-or-later

//! The Satellite Manager: the loaded catalog read together with the `satellites` section of the
//! configuration. It holds no mutable state; the section is passed in on every call and a change
//! is returned as a new section for the caller to save through the configuration manager.

use serde::Serialize;
use swr_config::{Satellites, is_identifier};

use crate::catalog::{Catalog, SkippedProfile};
use crate::error::SatelliteError;
use crate::overrides::{
    EffectiveTransmission, IgnoredOverride, effective_transmissions, ignored_overrides,
};
use crate::profile::{OperationalStatus, Profile};
use crate::selection::{SelectionView, resolve_all, suggest};

/// A profile as shown to the operator: the verified data, the frequencies in effect and how the
/// profile is used.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileView {
    /// The profile as verified, with its sources and dates.
    pub profile: Profile,
    /// Frequencies in effect, with the overrides identified.
    pub effective_transmissions: Vec<EffectiveTransmission>,
    /// The first-use suggestion while nothing is selected.
    pub suggested: bool,
    /// Pipelines that have selected this profile.
    pub selected_by: Vec<String>,
}

/// Everything the Satellite Manager screen shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    /// The loaded profiles, sorted by identifier.
    pub profiles: Vec<ProfileView>,
    /// Profile sources that were not accepted.
    pub skipped: Vec<SkippedProfile>,
    /// Override entries that match no loaded profile or transmission.
    pub ignored_overrides: Vec<IgnoredOverride>,
    /// The satellite of each pipeline.
    pub selections: Vec<SelectionView>,
    /// Identifier of the first-use suggestion, when there is one.
    pub suggestion: Option<String>,
}

/// The result of a selection: the section to save and what the operator must be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selected {
    /// The `satellites` section with the selection applied.
    pub satellites: Satellites,
    /// Operational status of the selected profile.
    pub status: OperationalStatus,
}

impl Selected {
    /// The selected satellite is not transmitting and the screen must say so.
    #[must_use]
    pub fn not_transmitting(&self) -> bool {
        !self.status.is_transmitting()
    }
}

/// The Satellite Manager.
#[derive(Debug, Clone)]
pub struct SatelliteManager {
    catalog: Catalog,
}

impl SatelliteManager {
    /// A manager over a catalog.
    #[must_use]
    pub fn new(catalog: Catalog) -> Self {
        Self { catalog }
    }

    /// The catalog.
    #[must_use]
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    fn view(&self, profile: &Profile, satellites: &Satellites) -> ProfileView {
        let selected_by: Vec<String> = resolve_all(&self.catalog, satellites)
            .into_iter()
            .filter(|s| s.source == crate::selection::SelectionSource::Configured)
            .filter(|s| s.profile_id.as_deref() == Some(profile.id.as_str()))
            .map(|s| s.pipeline_id)
            .collect();
        let suggestion = suggest(&self.catalog).map(|p| p.id.as_str());
        ProfileView {
            profile: profile.clone(),
            effective_transmissions: effective_transmissions(profile, satellites),
            suggested: suggestion == Some(profile.id.as_str()),
            selected_by,
        }
    }

    /// The overview under the current section.
    #[must_use]
    pub fn overview(&self, satellites: &Satellites) -> Overview {
        Overview {
            profiles: self
                .catalog
                .profiles()
                .iter()
                .map(|profile| self.view(profile, satellites))
                .collect(),
            skipped: self.catalog.skipped().to_vec(),
            ignored_overrides: ignored_overrides(&self.catalog, satellites),
            selections: resolve_all(&self.catalog, satellites),
            suggestion: suggest(&self.catalog).map(|p| p.id.clone()),
        }
    }

    /// One profile under the current section.
    ///
    /// # Errors
    /// [`SatelliteError::UnknownProfile`] when no loaded profile has this identifier.
    pub fn detail(
        &self,
        satellites: &Satellites,
        profile_id: &str,
    ) -> Result<ProfileView, SatelliteError> {
        let profile = self
            .catalog
            .get(profile_id)
            .ok_or(SatelliteError::UnknownProfile)?;
        Ok(self.view(profile, satellites))
    }

    /// Selects a profile for a pipeline: the section with the selection applied. Nothing is
    /// saved here.
    ///
    /// # Errors
    /// [`SatelliteError::InvalidIdentifier`] for a malformed pipeline identifier and
    /// [`SatelliteError::UnknownProfile`] when no loaded profile has this identifier.
    pub fn select(
        &self,
        satellites: &Satellites,
        pipeline_id: &str,
        profile_id: &str,
    ) -> Result<Selected, SatelliteError> {
        if !is_identifier(pipeline_id) || !is_identifier(profile_id) {
            return Err(SatelliteError::InvalidIdentifier);
        }
        let profile = self
            .catalog
            .get(profile_id)
            .ok_or(SatelliteError::UnknownProfile)?;
        let mut satellites = satellites.clone();
        satellites
            .selection
            .insert(pipeline_id.to_owned(), profile.id.clone());
        Ok(Selected {
            satellites,
            status: profile.status.value,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::EXAMPLE;
    use crate::selection::{DEFAULT_PIPELINE_ID, SelectionSource};

    fn manager() -> SatelliteManager {
        let silent = EXAMPLE.replace("example-geo-1", "silent-1").replacen(
            "\"value\": \"transmitting\"",
            "\"value\": \"not-transmitting\"",
            1,
        );
        SatelliteManager::new(Catalog::from_sources([
            ("silent.json", silent.as_str()),
            ("example.json", EXAMPLE),
            ("broken.json", "{}"),
        ]))
    }

    #[test]
    fn the_overview_lists_profiles_selections_suggestion_and_problems() {
        let overview = manager().overview(&Satellites::default());
        let ids: Vec<&str> = overview
            .profiles
            .iter()
            .map(|p| p.profile.id.as_str())
            .collect();
        assert_eq!(ids, ["example-geo-1", "silent-1"]);
        assert_eq!(overview.suggestion.as_deref(), Some("example-geo-1"));
        assert!(overview.profiles[0].suggested);
        assert!(!overview.profiles[1].suggested);
        assert_eq!(overview.skipped.len(), 1);
        assert_eq!(overview.ignored_overrides.len(), 0);
        assert_eq!(overview.selections.len(), 1);
        assert_eq!(overview.selections[0].source, SelectionSource::Suggested);
    }

    #[test]
    fn selecting_returns_the_new_section_and_leaves_the_input_untouched() {
        let manager = manager();
        let before = Satellites::default();
        let selected = manager
            .select(&before, DEFAULT_PIPELINE_ID, "example-geo-1")
            .unwrap();
        assert!(!selected.not_transmitting());
        assert_eq!(selected.satellites.selection["default"], "example-geo-1");
        assert!(before.selection.is_empty());
        let overview = manager.overview(&selected.satellites);
        assert_eq!(overview.selections[0].source, SelectionSource::Configured);
        assert_eq!(overview.profiles[0].selected_by, ["default"]);
    }

    #[test]
    fn selecting_a_silent_satellite_is_allowed_and_flagged() {
        let selected = manager()
            .select(&Satellites::default(), "default", "silent-1")
            .unwrap();
        assert!(selected.not_transmitting());
        assert_eq!(selected.status, OperationalStatus::NotTransmitting);
    }

    #[test]
    fn selection_refuses_unknown_profiles_and_malformed_identifiers() {
        let manager = manager();
        let none = Satellites::default();
        assert!(matches!(
            manager.select(&none, "default", "nope"),
            Err(SatelliteError::UnknownProfile)
        ));
        assert!(matches!(
            manager.select(&none, "Bad Pipeline", "example-geo-1"),
            Err(SatelliteError::InvalidIdentifier)
        ));
        assert!(matches!(
            manager.select(&none, "default", "../etc"),
            Err(SatelliteError::InvalidIdentifier)
        ));
        assert!(matches!(
            manager.detail(&none, "nope"),
            Err(SatelliteError::UnknownProfile)
        ));
    }

    #[test]
    fn detail_carries_the_effective_frequencies_under_overrides() {
        let mut satellites = Satellites::default();
        satellites
            .frequency_overrides
            .insert("example-geo-1/main".to_owned(), 1_700_100_000);
        satellites
            .frequency_overrides
            .insert("ghost/main".to_owned(), 1_700_100_000);
        let manager = manager();
        let view = manager.detail(&satellites, "example-geo-1").unwrap();
        assert!(view.effective_transmissions[0].overridden);
        assert_eq!(view.effective_transmissions[0].frequency_hz, 1_700_100_000);
        assert_eq!(manager.overview(&satellites).ignored_overrides.len(), 1);
    }

    #[test]
    fn the_overview_serializes_with_camel_case_keys() {
        let value = serde_json::to_value(manager().overview(&Satellites::default())).unwrap();
        assert!(value["profiles"][0]["effectiveTransmissions"].is_array());
        assert_eq!(value["profiles"][0]["profile"]["id"], "example-geo-1");
        assert_eq!(value["selections"][0]["pipelineId"], "default");
        assert_eq!(value["selections"][0]["source"], "suggested");
        assert_eq!(value["skipped"][0]["origin"], "broken.json");
    }
}
