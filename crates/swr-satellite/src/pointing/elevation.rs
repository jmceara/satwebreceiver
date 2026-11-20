// SPDX-License-Identifier: GPL-3.0-or-later

//! Elevation, atmospheric refraction and visibility.

use super::topocentric::Topocentric;

/// Elevation under which a visible satellite is flagged as low: obstructions, trees and roofs begin
/// to matter and the path through the atmosphere is long. A fixed, documented threshold.
pub const LOW_ELEVATION_WARNING_DEG: f64 = 10.0;
/// Under this elevation (degrees) no refraction is applied: the formula is not meant for a
/// satellite well below the horizon.
const REFRACTION_FLOOR_DEG: f64 = -1.0;

/// Whether a satellite can be pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    /// Below the horizon: the Earth is in the way.
    BelowHorizon,
    /// Above the horizon but under the operator's elevation mask.
    BelowMask,
    /// At or above the mask.
    Visible,
}

impl Visibility {
    /// Canonical name, as the API writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::BelowHorizon => "belowHorizon",
            Self::BelowMask => "belowMask",
            Self::Visible => "visible",
        }
    }
}

impl Topocentric {
    /// Geometric elevation above the local horizontal plane (the plane perpendicular to the
    /// ellipsoid normal), degrees from -90 to 90; negative below the horizon. No atmosphere.
    #[must_use]
    pub fn elevation_deg(&self) -> f64 {
        self.up_km.atan2(self.horizontal_km()).to_degrees()
    }
}

/// Atmospheric refraction to add to a **geometric** elevation to get the apparent one, degrees:
/// Sæmundsson's formula, `R = 1.02 / tan(h + 10.3 / (h + 5.11))` arcminutes with `h` the geometric
/// elevation in degrees, for standard conditions (1010 hPa, 10 degrees Celsius). It is 0.48 degrees
/// at the horizon, 0.09 at 10 degrees and 0.017 at 45 degrees. The pressure and the temperature of
/// the day are not read, so it is an approximation (a few hundredths of a degree at the horizon in
/// ordinary weather, more in extreme weather); `0` for an elevation under -1 degree.
///
/// Reference: G. Sæmundsson, "Astronomical refraction", Sky and Telescope 72, 70 (1986), as given
/// in J. Meeus, *Astronomical Algorithms*, 2nd edition, chapter 16.
#[must_use]
pub fn refraction_deg(geometric_elevation_deg: f64) -> f64 {
    if geometric_elevation_deg < REFRACTION_FLOOR_DEG {
        return 0.0;
    }
    let h = geometric_elevation_deg;
    let arcminutes = 1.02 / (h + 10.3 / (h + 5.11)).to_radians().tan();
    (arcminutes / 60.0).max(0.0)
}

/// The visibility of a satellite at `elevation_deg` (the apparent one when the refraction is
/// applied, the geometric one otherwise) with an elevation mask of `mask_deg`: under 0 it is below
/// the horizon, from 0 up to the mask it is below the mask, and at or above the mask it is visible.
#[must_use]
pub fn visibility(elevation_deg: f64, mask_deg: f64) -> Visibility {
    if elevation_deg < 0.0 {
        Visibility::BelowHorizon
    } else if elevation_deg < mask_deg {
        Visibility::BelowMask
    } else {
        Visibility::Visible
    }
}

/// Whether a visible satellite is low enough to warn about: above the mask and under
/// [`LOW_ELEVATION_WARNING_DEG`].
#[must_use]
pub fn is_low(elevation_deg: f64, visibility: Visibility) -> bool {
    visibility == Visibility::Visible && elevation_deg < LOW_ELEVATION_WARNING_DEG
}

#[cfg(test)]
mod tests {
    use swr_config::{AltitudeReference, StationLocation};

    use super::*;
    use crate::pointing::{GEO_RADIUS_KM, WGS84_A_KM, WGS84_F, geostationary_ecef_km, topocentric};

    fn station(latitude_deg: f64, longitude_deg: f64) -> StationLocation {
        StationLocation {
            latitude_deg,
            longitude_deg,
            altitude_m: None,
            altitude_reference: AltitudeReference::MeanSeaLevel,
        }
    }

    #[test]
    fn on_the_equator_the_elevation_is_exact() {
        // In the equatorial plane the ellipsoid is a circle of radius a: with d the longitude
        // difference, tan(el) = (cos d - a / R) / sin d.
        for delta in [5.0_f64, 30.0, 60.0, 81.0, 85.0, 90.0] {
            for sign in [1.0, -1.0] {
                let look = topocentric(
                    &station(0.0, 10.0),
                    geostationary_ecef_km(10.0 + sign * delta),
                );
                let d = delta.to_radians();
                let expected = ((d.cos() - WGS84_A_KM / GEO_RADIUS_KM) / d.sin())
                    .atan()
                    .to_degrees();
                assert!(
                    (look.elevation_deg() - expected).abs() < 1e-9,
                    "{delta}: {} vs {expected}",
                    look.elevation_deg()
                );
            }
        }
    }

    #[test]
    fn straight_below_the_satellite_the_elevation_is_ninety_degrees() {
        let look = topocentric(&station(0.0, -75.0), geostationary_ecef_km(-75.0));
        assert!((look.elevation_deg() - 90.0).abs() < 1e-9);
    }

    #[test]
    fn the_horizon_of_a_geostationary_satellite_is_at_about_81_degrees_of_arc() {
        // cos d = a / R: 81.3 degrees from the sub-satellite point on the equator.
        let limit = (WGS84_A_KM / GEO_RADIUS_KM).acos().to_degrees();
        assert!((limit - 81.30).abs() < 0.01, "{limit}");
        let at = |delta: f64| {
            topocentric(&station(0.0, 0.0), geostationary_ecef_km(delta)).elevation_deg()
        };
        assert!(at(limit - 0.2) > 0.0 && at(limit + 0.2) < 0.0);
        assert!(at(limit).abs() < 1e-6);
    }

    #[test]
    fn the_elevation_agrees_with_the_closed_form_for_a_spherical_earth() {
        // tan(el) = (cos g - Re / R) / sin g with cos g = cos phi cos d; Re is the radius of the
        // ellipsoid at the station latitude. Tolerance 0.3 degrees (the geocentric and the geodetic
        // latitudes differ by up to 0.19 degrees).
        let cases = [
            (-23.5, -46.6, -75.2),
            (39.0, -104.9, -137.2),
            (51.5, -0.1, -75.2),
            (-33.9, 151.2, -137.2),
            (64.1, -21.9, -75.2),
            (-54.8, -68.3, -75.2),
            (10.0, 20.0, 60.0),
            (-10.0, 20.0, -20.0),
            (0.0, 0.0, 45.0),
        ];
        for (latitude, longitude, satellite) in cases {
            let delta = (satellite - longitude + 180.0_f64).rem_euclid(360.0) - 180.0;
            let phi = f64::to_radians(latitude);
            let gamma = (phi.cos() * delta.to_radians().cos()).acos();
            let radius = WGS84_A_KM * (1.0 - WGS84_F * phi.sin().powi(2));
            let spherical = ((gamma.cos() - radius / GEO_RADIUS_KM) / gamma.sin())
                .atan()
                .to_degrees();
            let look = topocentric(
                &station(latitude, longitude),
                geostationary_ecef_km(satellite),
            );
            assert!(
                (look.elevation_deg() - spherical).abs() < 0.3,
                "{latitude},{longitude} -> {satellite}: {} vs {spherical}",
                look.elevation_deg()
            );
        }
    }

    #[test]
    fn the_refraction_follows_saemundssons_values() {
        // Values of the formula, and the orders of magnitude of the tables of refraction: about
        // half a degree at the horizon, 5.4 arcminutes at 10 degrees, one arcminute at 45.
        assert!((refraction_deg(0.0) - 0.48303).abs() < 1e-4);
        assert!((refraction_deg(10.0) - 0.09013).abs() < 1e-4);
        assert!((refraction_deg(45.0) - 0.01688).abs() < 1e-4);
        assert!(refraction_deg(90.0) >= 0.0 && refraction_deg(90.0) < 1e-3);
        assert!((0.4..0.6).contains(&refraction_deg(0.0)));
        // It decreases as the satellite goes up, and is not applied well below the horizon.
        let mut last = f64::MAX;
        for h in [-0.5, 0.0, 1.0, 5.0, 20.0, 60.0, 89.0] {
            let r = refraction_deg(h);
            assert!(r < last, "{h}");
            last = r;
        }
        assert!(refraction_deg(-0.5) > 0.5);
        assert_eq!(refraction_deg(-1.5), 0.0);
        assert_eq!(refraction_deg(-60.0), 0.0);
    }

    #[test]
    fn visibility_has_three_states_and_the_mask_is_inclusive() {
        assert_eq!(visibility(-0.01, 0.0), Visibility::BelowHorizon);
        assert_eq!(visibility(0.0, 0.0), Visibility::Visible);
        assert_eq!(visibility(4.99, 5.0), Visibility::BelowMask);
        assert_eq!(visibility(5.0, 5.0), Visibility::Visible);
        assert_eq!(visibility(-3.0, 5.0), Visibility::BelowHorizon);
        assert_eq!(visibility(89.0, 60.0), Visibility::Visible);
        assert_eq!(Visibility::BelowMask.name(), "belowMask");
    }

    #[test]
    fn a_low_satellite_is_flagged_only_when_it_is_visible() {
        assert!(is_low(7.0, visibility(7.0, 5.0)));
        assert!(!is_low(7.0, visibility(7.0, 8.0)));
        assert!(!is_low(-2.0, visibility(-2.0, 0.0)));
        assert!(!is_low(10.0, visibility(10.0, 0.0)));
        assert!(is_low(9.99, visibility(9.99, 0.0)));
    }
}
