// SPDX-License-Identifier: GPL-3.0-or-later

//! Selection of the active satellite per pipeline.
//!
//! No pipeline exists yet, so the selection is stored per pipeline identifier in the
//! `satellites.selection` option; [`DEFAULT_PIPELINE_ID`] is the identifier used until pipelines
//! (Phase 7) give their own. Rules:
//!
//! - Nothing is selected until the operator selects. The first-use suggestion is the first
//!   transmitting profile in identifier order; it is shown as a suggestion and is never stored or
//!   applied by itself.
//! - A satellite that is not transmitting is never suggested. The operator can still select one
//!   (a pass of a standby satellite may be of interest); the status is shown with the selection.
//! - A stored selection whose profile is no longer loaded is reported as stale and is not used.

use serde::Serialize;
use swr_config::Satellites;

use crate::catalog::Catalog;
use crate::profile::{OperationalStatus, Profile};

/// Pipeline identifier used while no pipeline exists.
pub const DEFAULT_PIPELINE_ID: &str = "default";

/// Where the satellite shown for a pipeline comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SelectionSource {
    /// The operator selected it.
    Configured,
    /// Nothing is selected; this is the first-use suggestion, not yet applied.
    Suggested,
    /// Nothing is selected and nothing can be suggested.
    None,
}

/// The satellite of one pipeline.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionView {
    /// Pipeline identifier.
    pub pipeline_id: String,
    /// The satellite profile; for [`SelectionSource::Suggested`] it is only the suggestion.
    pub profile_id: Option<String>,
    /// Where `profile_id` comes from.
    pub source: SelectionSource,
    /// Operational status of that profile.
    pub status: Option<OperationalStatus>,
    /// The stored profile identifier when it matches no loaded profile.
    pub stale_profile_id: Option<String>,
}

/// The first-use suggestion: the first transmitting profile in identifier order.
#[must_use]
pub fn suggest(catalog: &Catalog) -> Option<&Profile> {
    catalog
        .profiles()
        .iter()
        .find(|profile| profile.status.value.is_transmitting())
}

/// The satellite of `pipeline_id` under the stored selection.
#[must_use]
pub fn resolve(catalog: &Catalog, satellites: &Satellites, pipeline_id: &str) -> SelectionView {
    let stored = satellites.selection.get(pipeline_id);
    let configured = stored.and_then(|id| catalog.get(id));
    let (profile, source) = match configured {
        Some(profile) => (Some(profile), SelectionSource::Configured),
        None => match suggest(catalog) {
            Some(profile) => (Some(profile), SelectionSource::Suggested),
            None => (None, SelectionSource::None),
        },
    };
    SelectionView {
        pipeline_id: pipeline_id.to_owned(),
        profile_id: profile.map(|p| p.id.clone()),
        source,
        status: profile.map(|p| p.status.value),
        stale_profile_id: stored.filter(|_| configured.is_none()).cloned(),
    }
}

/// The selection of every pipeline that has one stored, and of [`DEFAULT_PIPELINE_ID`] always.
#[must_use]
pub fn resolve_all(catalog: &Catalog, satellites: &Satellites) -> Vec<SelectionView> {
    let mut ids: Vec<&str> = satellites.selection.keys().map(String::as_str).collect();
    if !ids.contains(&DEFAULT_PIPELINE_ID) {
        ids.push(DEFAULT_PIPELINE_ID);
    }
    ids.sort_unstable();
    ids.into_iter()
        .map(|id| resolve(catalog, satellites, id))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::EXAMPLE;

    fn catalog(statuses: &[(&str, &str)]) -> Catalog {
        let texts: Vec<(String, String)> = statuses
            .iter()
            .map(|(id, status)| {
                let text = EXAMPLE.replace("example-geo-1", id).replacen(
                    "\"value\": \"transmitting\"",
                    &format!("\"value\": \"{status}\""),
                    1,
                );
                (format!("{id}.json"), text)
            })
            .collect();
        Catalog::from_sources(texts.iter().map(|(o, t)| (o.as_str(), t.as_str())))
    }

    fn selected(pipeline: &str, profile: &str) -> Satellites {
        let mut satellites = Satellites::default();
        satellites
            .selection
            .insert(pipeline.to_owned(), profile.to_owned());
        satellites
    }

    #[test]
    fn the_suggestion_is_the_first_transmitting_profile_never_a_silent_one() {
        let catalog = catalog(&[
            ("aaa-silent", "not-transmitting"),
            ("bbb-standby", "standby"),
            ("ccc-gone", "decommissioned"),
            ("ddd-live", "transmitting"),
            ("eee-live", "transmitting"),
        ]);
        assert_eq!(suggest(&catalog).unwrap().id, "ddd-live");
    }

    #[test]
    fn nothing_is_suggested_when_no_profile_transmits_or_none_is_loaded() {
        assert!(suggest(&Catalog::empty()).is_none());
        assert!(suggest(&catalog(&[("only-silent", "not-transmitting")])).is_none());
        let view = resolve(
            &Catalog::empty(),
            &Satellites::default(),
            DEFAULT_PIPELINE_ID,
        );
        assert_eq!(view.source, SelectionSource::None);
        assert_eq!(view.profile_id, None);
        assert_eq!(view.status, None);
    }

    #[test]
    fn first_use_shows_the_suggestion_without_storing_it() {
        let catalog = catalog(&[
            ("aaa-silent", "not-transmitting"),
            ("bbb-live", "transmitting"),
        ]);
        let satellites = Satellites::default();
        let view = resolve(&catalog, &satellites, DEFAULT_PIPELINE_ID);
        assert_eq!(view.source, SelectionSource::Suggested);
        assert_eq!(view.profile_id.as_deref(), Some("bbb-live"));
        assert!(satellites.selection.is_empty());
    }

    #[test]
    fn a_non_transmitting_satellite_can_be_selected_and_shows_its_status() {
        let catalog = catalog(&[
            ("aaa-silent", "not-transmitting"),
            ("bbb-live", "transmitting"),
        ]);
        let view = resolve(&catalog, &selected("default", "aaa-silent"), "default");
        assert_eq!(view.source, SelectionSource::Configured);
        assert_eq!(view.profile_id.as_deref(), Some("aaa-silent"));
        assert_eq!(view.status, Some(OperationalStatus::NotTransmitting));
    }

    #[test]
    fn a_selection_of_a_missing_profile_is_stale_and_falls_back_to_the_suggestion() {
        let catalog = catalog(&[("bbb-live", "transmitting")]);
        let view = resolve(&catalog, &selected("default", "gone"), "default");
        assert_eq!(view.source, SelectionSource::Suggested);
        assert_eq!(view.stale_profile_id.as_deref(), Some("gone"));
        assert_eq!(view.profile_id.as_deref(), Some("bbb-live"));
    }

    #[test]
    fn every_stored_pipeline_and_the_default_are_listed_in_order() {
        let catalog = catalog(&[("bbb-live", "transmitting")]);
        let mut satellites = selected("zeta", "bbb-live");
        satellites
            .selection
            .insert("alpha".to_owned(), "bbb-live".to_owned());
        let ids: Vec<String> = resolve_all(&catalog, &satellites)
            .into_iter()
            .map(|v| v.pipeline_id)
            .collect();
        assert_eq!(ids, ["alpha", "default", "zeta"]);
        assert_eq!(resolve_all(&catalog, &Satellites::default()).len(), 1);
    }
}
