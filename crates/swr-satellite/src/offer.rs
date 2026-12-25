// SPDX-License-Identifier: GPL-3.0-or-later

//! Which satellites a beginner can receive from a place, why not the others, and the best one (ADR-046, decision 4).
//!
//! A satellite is offered when it transmits, stays at one place in the sky, sends the one kind of signal that was tested with a
//! small dish and is at least [`LOWEST_RECEIVABLE_ELEVATION_DEG`] above the horizon. The best one is the highest. Without a place
//! no elevation is known: nothing is refused for its height and there is no best one. The Advanced mode is not bound by this.

use swr_config::StationLocation;

use crate::pointing::{geostationary_ecef_km, topocentric};
use crate::profile::{Orbit, Profile};

/// Below this elevation, in degrees, a satellite is too close to the horizon to be received.
pub const LOWEST_RECEIVABLE_ELEVATION_DEG: f64 = 5.0;
/// Below this elevation, in degrees, the station needs a clear horizon.
pub const CLEAR_HORIZON_ELEVATION_DEG: f64 = 15.0;
/// The protocol received with a small dish and tested.
const READY_PROTOCOL: &str = "goes-hrit";
/// A protocol that needs a large dish.
const LARGE_DISH_PROTOCOL: &str = "himawaricast";

/// Why a satellite cannot be chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OfferRefusal {
    /// It does not transmit what its profile describes.
    NotTransmitting,
    /// It passes over the place: another kind of antenna, still being tested.
    TestingPasses,
    /// The Earth is in the way.
    BelowHorizon,
    /// Above the horizon and under the lowest elevation.
    OnHorizon,
    /// It needs a large dish, still being tested.
    TestingLargeDish,
    /// Its kind of signal is still being tested.
    Testing,
}

impl OfferRefusal {
    /// The name in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::NotTransmitting => "notTransmitting",
            Self::TestingPasses => "testingPasses",
            Self::BelowHorizon => "belowHorizon",
            Self::OnHorizon => "onHorizon",
            Self::TestingLargeDish => "testingLargeDish",
            Self::Testing => "testing",
        }
    }
}

/// One satellite of the offer.
#[derive(Debug, Clone, PartialEq)]
pub struct OfferedSatellite {
    /// Identifier of the profile.
    pub id: String,
    /// Name of the profile.
    pub name: String,
    /// Geometric elevation from the nominal longitude; `None` without a place or for another orbit.
    pub elevation_deg: Option<f64>,
    /// Why it cannot be chosen; `None` when it can.
    pub refusal: Option<OfferRefusal>,
}

impl OfferedSatellite {
    /// Whether it can be chosen and sits so low that the station needs a clear horizon.
    #[must_use]
    pub fn needs_clear_horizon(&self) -> bool {
        self.refusal.is_none()
            && self
                .elevation_deg
                .is_some_and(|deg| deg < CLEAR_HORIZON_ELEVATION_DEG)
    }
}

/// The satellites that can be chosen, the highest first, then the refused ones, the closest to what is received first.
#[must_use]
pub fn offer(profiles: &[Profile], place: Option<&StationLocation>) -> Vec<OfferedSatellite> {
    let mut ranked: Vec<(u8, OfferedSatellite)> = profiles
        .iter()
        .filter(|profile| !profile.synthetic)
        .map(|profile| {
            let elevation = elevation_of(profile, place);
            let satellite = OfferedSatellite {
                id: profile.id.clone(),
                name: profile.name.clone(),
                elevation_deg: elevation,
                refusal: refusal_of(profile, elevation),
            };
            (rank_of(profile, &satellite), satellite)
        })
        .collect();
    ranked.sort_by(|(rank_a, a), (rank_b, b)| {
        let height = |s: &OfferedSatellite| match s.refusal {
            None => s.elevation_deg.unwrap_or(-90.0),
            Some(_) => 0.0,
        };
        rank_a
            .cmp(rank_b)
            .then(height(b).total_cmp(&height(a)))
            .then(b.name.cmp(&a.name))
    });
    ranked.into_iter().map(|(_, satellite)| satellite).collect()
}

/// The best of an offer: the first one that can be chosen, when its elevation is known.
#[must_use]
pub fn best(offer: &[OfferedSatellite]) -> Option<&OfferedSatellite> {
    offer
        .first()
        .filter(|s| s.refusal.is_none() && s.elevation_deg.is_some())
}

fn elevation_of(profile: &Profile, place: Option<&StationLocation>) -> Option<f64> {
    let Orbit::Geostationary { longitude_degrees } = &profile.orbit else {
        return None;
    };
    place.map(|p| topocentric(p, geostationary_ecef_km(longitude_degrees.value)).elevation_deg())
}

fn sends(profile: &Profile, protocol: &str) -> bool {
    profile.transmissions.iter().any(|t| t.plugin == protocol)
}

fn refusal_of(profile: &Profile, elevation: Option<f64>) -> Option<OfferRefusal> {
    if !profile.status.value.is_transmitting() {
        return Some(OfferRefusal::NotTransmitting);
    }
    if !matches!(profile.orbit, Orbit::Geostationary { .. }) {
        return Some(OfferRefusal::TestingPasses);
    }
    match elevation {
        Some(deg) if deg < 0.0 => return Some(OfferRefusal::BelowHorizon),
        Some(deg) if deg < LOWEST_RECEIVABLE_ELEVATION_DEG => return Some(OfferRefusal::OnHorizon),
        _ => {}
    }
    if sends(profile, READY_PROTOCOL) {
        None
    } else if sends(profile, LARGE_DISH_PROTOCOL) {
        Some(OfferRefusal::TestingLargeDish)
    } else {
        Some(OfferRefusal::Testing)
    }
}

fn rank_of(profile: &Profile, satellite: &OfferedSatellite) -> u8 {
    if satellite.refusal.is_none() {
        0
    } else if !matches!(profile.orbit, Orbit::Geostationary { .. }) {
        4
    } else if !sends(profile, READY_PROTOCOL) {
        3
    } else if profile.status.value.is_transmitting() {
        1
    } else {
        2
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::Catalog;

    fn from(latitude_deg: f64, longitude_deg: f64) -> Vec<OfferedSatellite> {
        let place = StationLocation {
            latitude_deg,
            longitude_deg,
            altitude_m: None,
            altitude_reference: swr_config::AltitudeReference::MeanSeaLevel,
        };
        offer(Catalog::builtin().profiles(), Some(&place))
    }

    fn can(offer: &[OfferedSatellite]) -> Vec<&str> {
        offer
            .iter()
            .filter(|s| s.refusal.is_none())
            .map(|s| s.id.as_str())
            .collect()
    }

    fn refusal(offer: &[OfferedSatellite], id: &str) -> Option<OfferRefusal> {
        offer.iter().find(|s| s.id == id).unwrap().refusal
    }

    #[test]
    fn the_americas_get_the_highest_satellite() {
        let sao_paulo = from(-23.55, -46.63);
        assert_eq!(can(&sao_paulo), ["goes-19"]);
        assert_eq!(best(&sao_paulo).unwrap().id, "goes-19");
        assert_eq!(
            refusal(&sao_paulo, "goes-18"),
            Some(OfferRefusal::BelowHorizon)
        );
        // Both are in the sky of Mexico City, GOES-19 higher; Los Angeles sees GOES-18 higher.
        assert_eq!(can(&from(19.43, -99.13)), ["goes-19", "goes-18"]);
        assert_eq!(can(&from(34.05, -118.24)), ["goes-18", "goes-19"]);
        let ids: Vec<_> = sao_paulo.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "goes-19",
                "goes-18",
                "goes-16",
                "jcsat-2b",
                "meteor-m2-4",
                "meteor-m2-3"
            ]
        );
    }

    #[test]
    fn europe_and_asia_get_none_and_the_reason() {
        let london = from(51.51, -0.13);
        assert!(can(&london).is_empty(), "{london:?}");
        assert!(best(&london).is_none());
        let tokyo = from(35.68, 139.69);
        assert!(can(&tokyo).is_empty(), "{tokyo:?}");
        assert_eq!(
            refusal(&tokyo, "jcsat-2b"),
            Some(OfferRefusal::TestingLargeDish)
        );
        assert_eq!(
            refusal(&tokyo, "meteor-m2-4"),
            Some(OfferRefusal::TestingPasses)
        );
        assert_eq!(
            refusal(&tokyo, "goes-16"),
            Some(OfferRefusal::NotTransmitting)
        );
    }

    #[test]
    fn the_limit_is_five_degrees() {
        // On the equator, walking east away from GOES-19: the elevation falls through 5 degrees once.
        let elevation = |longitude: f64| {
            from(0.0, longitude)
                .iter()
                .find(|s| s.id == "goes-19")
                .unwrap()
                .elevation_deg
                .unwrap()
        };
        let (mut above, mut below) = (-30.0, 20.0);
        while below - above > 1e-6 {
            let middle = f64::midpoint(above, below);
            if elevation(middle) >= LOWEST_RECEIVABLE_ELEVATION_DEG {
                above = middle;
            } else {
                below = middle;
            }
        }
        let inside = from(0.0, above);
        assert_eq!(can(&inside), ["goes-19"]);
        assert!(inside[0].needs_clear_horizon());
        assert_eq!(
            refusal(&from(0.0, below), "goes-19"),
            Some(OfferRefusal::OnHorizon)
        );
    }

    #[test]
    fn without_a_place_nothing_is_the_best() {
        let nowhere = offer(Catalog::builtin().profiles(), None);
        assert_eq!(can(&nowhere), ["goes-19", "goes-18"]);
        assert!(best(&nowhere).is_none());
        assert!(nowhere.iter().all(|s| s.elevation_deg.is_none()));
    }
}
