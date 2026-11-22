// SPDX-License-Identifier: GPL-3.0-or-later

//! The vector from the station to a satellite in the local horizon frame (east, north, up) and
//! the angles taken from it: azimuth from true north, slant range, and the magnetic azimuth.

use swr_config::StationLocation;

use super::geodesy::geodetic_to_ecef_km;

/// Horizontal distance (kilometers) under which the azimuth is not defined: the satellite is at
/// the zenith (or the nadir) to the precision of the data.
const AZIMUTH_UNDEFINED_BELOW_KM: f64 = 1e-6;

/// The vector from the station to a satellite in the local frame, kilometers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Topocentric {
    /// Toward the local east.
    pub east_km: f64,
    /// Toward the local north.
    pub north_km: f64,
    /// Along the ellipsoid normal, upward.
    pub up_km: f64,
}

/// Degrees brought into [0, 360).
#[must_use]
pub fn normalize_degrees(degrees: f64) -> f64 {
    let wrapped = degrees.rem_euclid(360.0);
    // `rem_euclid` can return 360.0 for a tiny negative input.
    if wrapped >= 360.0 { 0.0 } else { wrapped }
}

/// The vector from `station` to a satellite at `satellite_ecef_km` (Earth-fixed, kilometers).
///
/// The station height is taken as given above the WGS84 ellipsoid; a height above mean sea level
/// differs from it by the geoid undulation (at most about 110 m), which moves a pointing angle by
/// far less than any antenna beamwidth.
#[must_use]
pub fn topocentric(station: &StationLocation, satellite_ecef_km: [f64; 3]) -> Topocentric {
    let altitude_km = station.altitude_m.unwrap_or(0.0) / 1_000.0;
    let origin = geodetic_to_ecef_km(station.latitude_deg, station.longitude_deg, altitude_km);
    let delta = [
        satellite_ecef_km[0] - origin[0],
        satellite_ecef_km[1] - origin[1],
        satellite_ecef_km[2] - origin[2],
    ];
    let (sin_lat, cos_lat) = station.latitude_deg.to_radians().sin_cos();
    let (sin_lon, cos_lon) = station.longitude_deg.to_radians().sin_cos();
    Topocentric {
        east_km: -sin_lon * delta[0] + cos_lon * delta[1],
        north_km: -sin_lat * cos_lon * delta[0] - sin_lat * sin_lon * delta[1] + cos_lat * delta[2],
        up_km: cos_lat * cos_lon * delta[0] + cos_lat * sin_lon * delta[1] + sin_lat * delta[2],
    }
}

impl Topocentric {
    /// Slant range, kilometers: the straight-line distance from the station to the satellite.
    #[must_use]
    pub fn range_km(&self) -> f64 {
        (self.east_km.powi(2) + self.north_km.powi(2) + self.up_km.powi(2)).sqrt()
    }

    /// Distance in the horizontal plane, kilometers.
    #[must_use]
    pub fn horizontal_km(&self) -> f64 {
        self.east_km.hypot(self.north_km)
    }

    /// True azimuth, degrees in [0, 360) from true north, clockwise (east is 90). `None` when the
    /// satellite is at the zenith or the nadir: every direction is then equally right.
    #[must_use]
    pub fn azimuth_deg(&self) -> Option<f64> {
        if self.horizontal_km() < AZIMUTH_UNDEFINED_BELOW_KM {
            return None;
        }
        Some(normalize_degrees(
            self.east_km.atan2(self.north_km).to_degrees(),
        ))
    }
}

/// The reading of a magnetic compass for a true azimuth, degrees in [0, 360): the true azimuth
/// minus the declination, which is positive when magnetic north lies east of true north.
#[must_use]
pub fn magnetic_azimuth_deg(true_azimuth_deg: f64, declination_deg: f64) -> f64 {
    normalize_degrees(true_azimuth_deg - declination_deg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointing::{GEO_RADIUS_KM, WGS84_A_KM, geostationary_ecef_km};
    use swr_config::AltitudeReference;

    fn station(latitude_deg: f64, longitude_deg: f64) -> StationLocation {
        StationLocation {
            latitude_deg,
            longitude_deg,
            altitude_m: None,
            altitude_reference: AltitudeReference::MeanSeaLevel,
        }
    }

    /// The difference of two azimuths on the circle.
    fn circular_difference(a: f64, b: f64) -> f64 {
        let d = (a - b).rem_euclid(360.0);
        d.min(360.0 - d)
    }

    #[test]
    fn on_the_equator_the_azimuth_is_due_east_or_west_and_the_range_is_exact() {
        // In the equatorial plane the ellipsoid is a circle of radius a, so the range is the third
        // side of a triangle with sides a and R and the angle between them.
        for delta in [5.0_f64, 30.0, 60.0, 81.0] {
            for sign in [1.0, -1.0] {
                let look = topocentric(
                    &station(0.0, 10.0),
                    geostationary_ecef_km(10.0 + sign * delta),
                );
                let expected = (GEO_RADIUS_KM.powi(2) + WGS84_A_KM.powi(2)
                    - 2.0 * GEO_RADIUS_KM * WGS84_A_KM * delta.to_radians().cos())
                .sqrt();
                assert!((look.range_km() - expected).abs() < 1e-6, "{delta} {sign}");
                let azimuth = look.azimuth_deg().unwrap();
                let wanted = if sign > 0.0 { 90.0 } else { 270.0 };
                assert!(
                    circular_difference(azimuth, wanted) < 1e-9,
                    "{delta}: {azimuth}"
                );
            }
        }
    }

    #[test]
    fn the_range_straight_below_the_satellite_is_the_height_of_the_orbit() {
        let look = topocentric(&station(0.0, -75.0), geostationary_ecef_km(-75.0));
        assert!((look.range_km() - (GEO_RADIUS_KM - WGS84_A_KM)).abs() < 1e-6);
        assert!((look.up_km - look.range_km()).abs() < 1e-6);
    }

    #[test]
    fn the_azimuth_is_undefined_under_the_satellite() {
        let look = topocentric(&station(0.0, -75.0), geostationary_ecef_km(-75.0));
        assert_eq!(look.azimuth_deg(), None);
    }

    #[test]
    fn on_the_satellite_meridian_the_azimuth_is_due_south_in_the_north_and_due_north_in_the_south()
    {
        for latitude in [10.0, 45.0, 70.0] {
            let look = topocentric(&station(latitude, -75.0), geostationary_ecef_km(-75.0));
            assert!(circular_difference(look.azimuth_deg().unwrap(), 180.0) < 1e-9);
        }
        for latitude in [-10.0, -45.0, -70.0] {
            let look = topocentric(&station(latitude, -75.0), geostationary_ecef_km(-75.0));
            assert!(circular_difference(look.azimuth_deg().unwrap(), 0.0) < 1e-9);
        }
    }

    #[test]
    fn the_azimuth_agrees_with_the_closed_form_for_a_spherical_earth_in_both_hemispheres() {
        // The textbook formula for a geostationary satellite on a spherical Earth, with
        // d = satellite longitude - station longitude in (-180, 180]:
        //   northern hemisphere: A = 180 - atan(tan d / sin phi)
        //   southern hemisphere: A = atan(tan d / sin |phi|)  (east), 360 - the same for west.
        // The flattening of the WGS84 ellipsoid moves the angle by under a tenth of a degree; the
        // tolerance is 0.25 degrees. Pairs: stations of both hemispheres, the satellite east and
        // west of each.
        let cases = [
            (-23.5, -46.6, -75.2),
            (39.0, -104.9, -137.2),
            (51.5, -0.1, -75.2),
            (-33.9, 151.2, -137.2),
            (64.1, -21.9, -75.2),
            (-54.8, -68.3, -75.2),
            (35.7, 139.7, 179.0),
            (10.0, 20.0, 60.0),
            (-10.0, 20.0, -20.0),
        ];
        for (latitude, longitude, satellite) in cases {
            let mut delta = (satellite - longitude + 180.0_f64).rem_euclid(360.0) - 180.0;
            if delta <= -180.0 {
                delta = 180.0;
            }
            let phi = f64::to_radians(latitude);
            let spherical = if latitude > 0.0 {
                180.0 - (delta.to_radians().tan() / phi.sin()).atan().to_degrees()
            } else {
                let base = (delta.abs().to_radians().tan() / phi.abs().sin())
                    .atan()
                    .to_degrees();
                if delta >= 0.0 { base } else { 360.0 - base }
            };
            let look = topocentric(
                &station(latitude, longitude),
                geostationary_ecef_km(satellite),
            );
            let azimuth = look.azimuth_deg().unwrap();
            assert!(
                circular_difference(azimuth, spherical) < 0.25,
                "{latitude},{longitude} -> {satellite}: {azimuth} vs {spherical}"
            );
            let range = look.range_km();
            assert!((35_700.0..=41_800.0).contains(&range), "{range}");
        }
    }

    #[test]
    fn the_height_of_the_station_moves_the_range_by_that_height_under_the_satellite() {
        let mut high = station(0.0, -75.0);
        high.altitude_m = Some(3_000.0);
        let look = topocentric(&high, geostationary_ecef_km(-75.0));
        assert!((look.range_km() - (GEO_RADIUS_KM - WGS84_A_KM - 3.0)).abs() < 1e-6);
    }

    #[test]
    fn the_magnetic_azimuth_is_the_true_azimuth_minus_the_declination() {
        assert!((magnetic_azimuth_deg(140.8, -21.5) - 162.3).abs() < 1e-9);
        assert!((magnetic_azimuth_deg(140.8, 10.0) - 130.8).abs() < 1e-9);
        assert!((magnetic_azimuth_deg(5.0, 10.0) - 355.0).abs() < 1e-9);
        assert!((magnetic_azimuth_deg(350.0, -20.0) - 10.0).abs() < 1e-9);
        assert!((magnetic_azimuth_deg(90.0, 0.0) - 90.0).abs() < 1e-12);
    }

    #[test]
    fn degrees_are_wrapped_into_a_turn() {
        assert!(
            (normalize_degrees(-1e-15) - 0.0).abs() < 1e-9 || normalize_degrees(-1e-15) > 359.0
        );
        assert!(normalize_degrees(-1e-15) < 360.0);
        assert!((normalize_degrees(725.0) - 5.0).abs() < 1e-9);
        assert!((normalize_degrees(-90.0) - 270.0).abs() < 1e-9);
    }
}
