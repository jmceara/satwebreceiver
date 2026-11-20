// SPDX-License-Identifier: GPL-3.0-or-later

//! Polarization skew of a geostationary satellite with a linear polarization.

use swr_config::StationLocation;

use super::geodesy::geodetic_to_ecef_km;

/// Horizontal-plane norm (of the projected vectors) under which the skew is not defined.
const UNDEFINED_BELOW: f64 = 1e-9;

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn minus_scaled(vector: [f64; 3], along: [f64; 3], scale: f64) -> [f64; 3] {
    [
        vector[0] - along[0] * scale,
        vector[1] - along[1] * scale,
        vector[2] - along[2] * scale,
    ]
}

/// The skew of the feed, in degrees from -90 (excluded) to 90, for a **geostationary** satellite
/// whose linear polarization is referred to its equatorial plane (vertical polarization is parallel
/// to the Earth's axis, horizontal polarization lies in the equatorial plane), as seen from
/// `station`. `None` when the satellite is at the zenith, where the local reference does not exist.
///
/// **Definition.** Let `s` be the unit vector from the station to the satellite, `u` the local
/// vertical (the ellipsoid normal) and `z` the Earth's axis, each projected on the plane
/// perpendicular to `s` (the plane the wave's field lies in). The skew is the angle from the
/// projected local vertical to the projected axis, taken modulo 180 degrees because a polarization
/// is a line. The same rotation serves vertical and horizontal polarization: the feed is turned by
/// the skew from the position in which its probe is aligned with the local vertical (vertical) or
/// the local horizontal (horizontal).
///
/// **Sign.** Positive is **counter-clockwise as seen from behind the dish, looking toward the
/// satellite** (clockwise as seen from the satellite). For a station in the northern hemisphere a
/// satellite to the **east** of it gives a positive skew, one to the west a negative skew; in the
/// southern hemisphere it is the other way round. This is the sign of the usual closed form
/// `atan(sin d / tan phi)` with `d` the satellite longitude minus the station longitude.
///
/// The closed form for a spherical Earth is standard in satellite-communications texts (for
/// example G. Maral and M. Bousquet, *Satellite Communications Systems*); the vectors above give the
/// same angle on the ellipsoid without the approximation, and the tests compare the two.
#[must_use]
pub fn skew_deg(station: &StationLocation, satellite_ecef_km: [f64; 3]) -> Option<f64> {
    let altitude_km = station.altitude_m.unwrap_or(0.0) / 1_000.0;
    let origin = geodetic_to_ecef_km(station.latitude_deg, station.longitude_deg, altitude_km);
    let delta = [
        satellite_ecef_km[0] - origin[0],
        satellite_ecef_km[1] - origin[1],
        satellite_ecef_km[2] - origin[2],
    ];
    let range = dot(delta, delta).sqrt();
    let s = [delta[0] / range, delta[1] / range, delta[2] / range];
    let (sin_lat, cos_lat) = station.latitude_deg.to_radians().sin_cos();
    let (sin_lon, cos_lon) = station.longitude_deg.to_radians().sin_cos();
    let up = [cos_lat * cos_lon, cos_lat * sin_lon, sin_lat];
    let axis = [0.0, 0.0, 1.0];
    let local = minus_scaled(up, s, dot(up, s));
    let reference = minus_scaled(axis, s, dot(axis, s));
    if dot(local, local).sqrt() < UNDEFINED_BELOW
        || dot(reference, reference).sqrt() < UNDEFINED_BELOW
    {
        return None;
    }
    // The right-handed angle about +s from the local vertical to the axis; the sign is reversed so
    // that positive is counter-clockwise seen from behind the dish.
    let angle = dot(s, cross(local, reference))
        .atan2(dot(local, reference))
        .to_degrees();
    let skew = -angle;
    // A polarization is a line: bring the angle into (-90, 90].
    let folded = if skew > 90.0 {
        skew - 180.0
    } else if skew <= -90.0 {
        skew + 180.0
    } else {
        skew
    };
    Some(folded)
}

#[cfg(test)]
mod tests {
    use swr_config::AltitudeReference;

    use super::*;
    use crate::pointing::geostationary_ecef_km;

    fn station(latitude_deg: f64, longitude_deg: f64) -> StationLocation {
        StationLocation {
            latitude_deg,
            longitude_deg,
            altitude_m: None,
            altitude_reference: AltitudeReference::MeanSeaLevel,
        }
    }

    #[test]
    fn on_the_satellite_meridian_the_skew_is_zero() {
        for latitude in [-60.0, -20.0, 15.0, 45.0, 70.0] {
            let skew = skew_deg(&station(latitude, -75.0), geostationary_ecef_km(-75.0)).unwrap();
            assert!(skew.abs() < 1e-9, "{latitude}: {skew}");
        }
    }

    #[test]
    fn on_the_equator_off_the_meridian_the_skew_is_ninety_degrees() {
        let east = skew_deg(&station(0.0, 10.0), geostationary_ecef_km(40.0)).unwrap();
        assert!(
            (east - 90.0).abs() < 1e-9 || (east + 90.0).abs() < 1e-9,
            "{east}"
        );
        // Positive for an eastern satellite, as the sign convention says (the fold keeps 90).
        assert!((east - 90.0).abs() < 1e-9, "{east}");
    }

    #[test]
    fn the_sign_follows_the_hemisphere_and_the_side_of_the_satellite() {
        let east_north = skew_deg(&station(45.0, 0.0), geostationary_ecef_km(30.0)).unwrap();
        let west_north = skew_deg(&station(45.0, 0.0), geostationary_ecef_km(-30.0)).unwrap();
        let east_south = skew_deg(&station(-45.0, 0.0), geostationary_ecef_km(30.0)).unwrap();
        let west_south = skew_deg(&station(-45.0, 0.0), geostationary_ecef_km(-30.0)).unwrap();
        assert!(
            east_north > 20.0 && west_north < -20.0,
            "{east_north} {west_north}"
        );
        assert!(
            east_south < -20.0 && west_south > 20.0,
            "{east_south} {west_south}"
        );
        // Mirror images: the same size.
        assert!((east_north + west_north).abs() < 1e-9);
        assert!((east_north + east_south).abs() < 0.2);
    }

    #[test]
    fn the_skew_agrees_with_the_closed_form_for_a_spherical_earth() {
        // skew = atan(sin d / tan phi), d = satellite longitude - station longitude. The flattening
        // changes it by a fraction of a degree; the tolerance is 0.5 degrees.
        let cases = [
            (-23.5, -46.6, -75.2),
            (39.0, -104.9, -137.2),
            (51.5, -0.1, -75.2),
            (-33.9, 151.2, -137.2),
            (64.1, -21.9, -75.2),
            (-54.8, -68.3, -75.2),
            (10.0, 20.0, 60.0),
            (-10.0, 20.0, -20.0),
            (35.7, 139.7, 179.0),
        ];
        for (latitude, longitude, satellite) in cases {
            let delta = (satellite - longitude + 180.0_f64).rem_euclid(360.0) - 180.0;
            let closed = (delta.to_radians().sin() / f64::to_radians(latitude).tan())
                .atan()
                .to_degrees();
            let skew = skew_deg(
                &station(latitude, longitude),
                geostationary_ecef_km(satellite),
            )
            .unwrap();
            assert!(
                (skew - closed).abs() < 0.5,
                "{latitude},{longitude} -> {satellite}: {skew} vs {closed}"
            );
        }
    }

    #[test]
    fn the_skew_is_undefined_at_the_zenith() {
        assert_eq!(
            skew_deg(&station(0.0, -75.0), geostationary_ecef_km(-75.0)),
            None
        );
    }
}
