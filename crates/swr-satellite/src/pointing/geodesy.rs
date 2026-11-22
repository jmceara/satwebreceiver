// SPDX-License-Identifier: GPL-3.0-or-later

//! WGS84 geodetic to Earth-fixed (ECEF) coordinates and the nominal position of a geostationary
//! satellite.

/// WGS84 equatorial radius, kilometers (NIMA TR8350.2, 2000).
pub const WGS84_A_KM: f64 = 6_378.137;
/// WGS84 flattening, 1 / 298.257223563.
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// Radius of the geostationary orbit from the center of the Earth, kilometers: the semi-major axis
/// of a circular orbit whose period is one sidereal day (86 164.0905 s) with the Earth's
/// gravitational parameter 398 600.4418 km^3/s^2.
pub const GEO_RADIUS_KM: f64 = 42_164.17;

/// ECEF position of a point at `latitude_deg`, `longitude_deg` and height `altitude_km` above the
/// WGS84 ellipsoid.
#[must_use]
pub fn geodetic_to_ecef_km(latitude_deg: f64, longitude_deg: f64, altitude_km: f64) -> [f64; 3] {
    let latitude = latitude_deg.to_radians();
    let longitude = longitude_deg.to_radians();
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let (sin_lat, cos_lat) = latitude.sin_cos();
    // Radius of curvature in the prime vertical.
    let n = WGS84_A_KM / (1.0 - e2 * sin_lat * sin_lat).sqrt();
    [
        (n + altitude_km) * cos_lat * longitude.cos(),
        (n + altitude_km) * cos_lat * longitude.sin(),
        (n * (1.0 - e2) + altitude_km) * sin_lat,
    ]
}

/// ECEF position of a geostationary satellite at its nominal `longitude_deg`: on the equator at
/// [`GEO_RADIUS_KM`]. The real satellite drifts a little around it (the orbital elements say how).
#[must_use]
pub fn geostationary_ecef_km(longitude_deg: f64) -> [f64; 3] {
    let longitude = longitude_deg.to_radians();
    [
        GEO_RADIUS_KM * longitude.cos(),
        GEO_RADIUS_KM * longitude.sin(),
        0.0,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_equator_the_pole_and_the_prime_meridian_are_where_they_should() {
        let on_equator = geodetic_to_ecef_km(0.0, 0.0, 0.0);
        assert!((on_equator[0] - WGS84_A_KM).abs() < 1e-9 && on_equator[1].abs() < 1e-9);
        let east = geodetic_to_ecef_km(0.0, 90.0, 1.0);
        assert!((east[1] - (WGS84_A_KM + 1.0)).abs() < 1e-9 && east[0].abs() < 1e-9);
        // The polar radius b = a (1 - f) = 6356.752314 km.
        let pole = geodetic_to_ecef_km(90.0, 0.0, 0.0);
        assert!(pole[0].abs() < 1e-9);
        assert!((pole[2] - 6_356.752_314_245).abs() < 1e-6, "{pole:?}");
    }

    #[test]
    fn a_mid_latitude_point_matches_the_conversion_worked_by_hand() {
        // 40 deg N, 0 deg E, height 0: N = a / sqrt(1 - e2 sin^2 40) = 6 386.98 km, so
        // x = N cos 40 = 4 892.7 km and z = N (1 - e2) sin 40 = 4 077.9 km.
        let point = geodetic_to_ecef_km(40.0, 0.0, 0.0);
        assert!((point[0] - 4_892.7).abs() < 0.5, "{point:?}");
        assert!((point[2] - 4_077.9).abs() < 0.5, "{point:?}");
        assert!(point[1].abs() < 1e-9);
    }

    #[test]
    fn the_geostationary_radius_follows_from_the_sidereal_day() {
        let mu = 398_600.441_8_f64;
        let period = 86_164.090_5_f64;
        let radius = (mu * period * period / (4.0 * std::f64::consts::PI.powi(2))).cbrt();
        assert!((radius - GEO_RADIUS_KM).abs() < 0.01, "{radius}");
    }

    #[test]
    fn a_geostationary_satellite_is_on_the_equator_at_its_longitude() {
        let position = geostationary_ecef_km(-75.0);
        assert!(position[2].abs() < 1e-12);
        let longitude = position[1].atan2(position[0]).to_degrees();
        assert!((longitude + 75.0).abs() < 1e-9);
        let radius = position.iter().map(|c| c * c).sum::<f64>().sqrt();
        assert!((radius - GEO_RADIUS_KM).abs() < 1e-9);
    }
}
