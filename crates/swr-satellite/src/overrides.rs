// SPDX-License-Identifier: GPL-3.0-or-later

//! Operator overrides of the frequencies of built-in profiles (`satellites.frequencyOverrides`).
//!
//! An override replaces the value the profile verified; it never edits the profile. The effective
//! frequency is shown next to the verified one and always identified as an override, so a
//! corrected value is never mistaken for verified data.

use serde::Serialize;
use swr_config::{Satellites, split_override_key};

use crate::catalog::Catalog;
use crate::profile::Profile;

/// Why an override entry was not applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IgnoredReason {
    /// The key is not `<profile id>/<transmission id>`.
    InvalidKey,
    /// No loaded profile has this identifier.
    UnknownProfile,
    /// The profile has no transmission with this identifier.
    UnknownTransmission,
}

/// An override entry that matches nothing; reported, never applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IgnoredOverride {
    /// The key as stored.
    pub key: String,
    /// Why it was not applied.
    pub reason: IgnoredReason,
}

/// A transmission with its effective frequency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EffectiveTransmission {
    /// Transmission identifier.
    pub id: String,
    /// Frequency in effect, in hertz: the override when there is one.
    pub frequency_hz: u64,
    /// The frequency the profile verified, in hertz.
    pub profile_frequency_hz: u64,
    /// The frequency in effect is an operator override.
    pub overridden: bool,
}

/// The effective transmissions of a profile under the configured overrides.
#[must_use]
pub fn effective_transmissions(
    profile: &Profile,
    satellites: &Satellites,
) -> Vec<EffectiveTransmission> {
    profile
        .transmissions
        .iter()
        .map(|transmission| {
            let key = swr_config::override_key(&profile.id, &transmission.id);
            let replaced = satellites.frequency_overrides.get(&key).copied();
            EffectiveTransmission {
                id: transmission.id.clone(),
                frequency_hz: replaced.unwrap_or(transmission.frequency_hz.value),
                profile_frequency_hz: transmission.frequency_hz.value,
                overridden: replaced.is_some(),
            }
        })
        .collect()
}

/// The override entries that match no loaded profile or transmission, in key order.
#[must_use]
pub fn ignored_overrides(catalog: &Catalog, satellites: &Satellites) -> Vec<IgnoredOverride> {
    satellites
        .frequency_overrides
        .keys()
        .filter_map(|key| {
            let reason = match split_override_key(key) {
                None => IgnoredReason::InvalidKey,
                Some((profile, transmission)) => match catalog.get(profile) {
                    None => IgnoredReason::UnknownProfile,
                    Some(found) if found.transmission(transmission).is_none() => {
                        IgnoredReason::UnknownTransmission
                    }
                    Some(_) => return None,
                },
            };
            Some(IgnoredOverride {
                key: key.clone(),
                reason,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{self, EXAMPLE};

    fn setup(overrides: &[(&str, u64)]) -> (Catalog, Satellites) {
        let catalog = Catalog::from_sources([("example.json", EXAMPLE)]);
        let mut satellites = Satellites::default();
        for (key, hz) in overrides {
            satellites
                .frequency_overrides
                .insert((*key).to_owned(), *hz);
        }
        (catalog, satellites)
    }

    #[test]
    fn without_overrides_the_profile_frequencies_apply() {
        let profile = profile::parse(EXAMPLE).unwrap();
        let effective = effective_transmissions(&profile, &Satellites::default());
        assert_eq!(effective.len(), 2);
        assert!(effective.iter().all(|t| !t.overridden));
        assert_eq!(effective[0].frequency_hz, 1_700_000_000);
        assert_eq!(effective[0].frequency_hz, effective[0].profile_frequency_hz);
    }

    #[test]
    fn an_override_replaces_one_transmission_and_is_identified() {
        let (catalog, satellites) = setup(&[("example-geo-1/main", 1_700_123_000)]);
        let profile = catalog.get("example-geo-1").unwrap();
        let effective = effective_transmissions(profile, &satellites);
        assert_eq!(effective[0].frequency_hz, 1_700_123_000);
        assert_eq!(effective[0].profile_frequency_hz, 1_700_000_000);
        assert!(effective[0].overridden);
        assert_eq!(effective[1].frequency_hz, 1_700_500_000);
        assert!(!effective[1].overridden);
        // The profile itself is untouched.
        assert_eq!(profile.transmissions[0].frequency_hz.value, 1_700_000_000);
        assert_eq!(ignored_overrides(&catalog, &satellites).len(), 0);
    }

    #[test]
    fn entries_that_match_nothing_are_reported_not_applied() {
        let (catalog, satellites) = setup(&[
            ("example-geo-1/missing", 1_700_000_000),
            ("other-sat/main", 1_700_000_000),
            ("not-a-key", 1_700_000_000),
        ]);
        let ignored = ignored_overrides(&catalog, &satellites);
        let reasons: Vec<(&str, IgnoredReason)> =
            ignored.iter().map(|i| (i.key.as_str(), i.reason)).collect();
        assert_eq!(
            reasons,
            [
                ("example-geo-1/missing", IgnoredReason::UnknownTransmission),
                ("not-a-key", IgnoredReason::InvalidKey),
                ("other-sat/main", IgnoredReason::UnknownProfile),
            ]
        );
        let profile = catalog.get("example-geo-1").unwrap();
        assert!(
            effective_transmissions(profile, &satellites)
                .iter()
                .all(|t| !t.overridden)
        );
    }
}
