// SPDX-License-Identifier: GPL-3.0-or-later

//! SGP4/SDP4 propagation of a set of elements to a position at a given time.
//!
//! The propagator is the `sgp4` crate (a port of the reference implementation, 2.4.0) in its
//! **AFSPC compatibility mode**: the WGS72 constants and the sidereal time expression the element
//! sets are fitted with, so a position agrees with the official verification vectors (Vallado
//! et al., "Revisiting Spacetrack Report #3") to 1e-6 km. The result is in the **TEME** frame
//! (true equator, mean equinox of date), in kilometers. The ECEF position turns it by the
//! Greenwich mean sidereal time (UTC taken as UT1, polar motion ignored: meters to tens of
//! meters, far below the error of the elements themselves).

use std::fmt;
use std::time::{SystemTime, UNIX_EPOCH};

use sgp4::{Constants, MinutesSinceEpoch};

use super::elements::OrbitalElements;

/// WGS84 equatorial radius, kilometers.
const WGS84_A_KM: f64 = 6_378.137;
/// WGS84 flattening.
const WGS84_F: f64 = 1.0 / 298.257_223_563;

/// A position as geodetic coordinates on the WGS84 ellipsoid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geodetic {
    /// Latitude, degrees, north positive.
    pub latitude_deg: f64,
    /// Longitude, degrees, east positive, -180 to 180.
    pub longitude_deg: f64,
    /// Height above the ellipsoid, kilometers.
    pub altitude_km: f64,
}

/// The state of a satellite at an instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    /// Position in the TEME inertial frame, kilometers.
    pub eci_km: [f64; 3],
    /// Velocity in the TEME frame, kilometers per second.
    pub eci_velocity_km_s: [f64; 3],
    /// Position in the Earth-fixed frame (ECEF), kilometers.
    pub ecef_km: [f64; 3],
    /// The sub-satellite point.
    pub geodetic: Geodetic,
}

/// Why a position could not be calculated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropagationError {
    /// The propagator refused the orbit at that time (a decayed orbit, a diverging eccentricity);
    /// the message is the propagator's.
    Algorithm(String),
    /// The time is not a usable instant (before 1970).
    Time,
}

impl fmt::Display for PropagationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Algorithm(message) => write!(f, "propagation failed: {message}"),
            Self::Time => f.write_str("the time is not a usable instant"),
        }
    }
}

impl std::error::Error for PropagationError {}

/// Greenwich mean sidereal time at a UT1 instant given as Unix seconds, radians in [0, 2 pi)
/// (IAU 1982 expression).
#[must_use]
pub fn gmst_radians(unix_seconds: f64) -> f64 {
    let days = unix_seconds / 86_400.0 + 2_440_587.5 - 2_451_545.0;
    let centuries = days / 36_525.0;
    let degrees =
        280.460_618_37 + 360.985_647_366_29 * days + 0.000_387_933 * centuries * centuries
            - centuries * centuries * centuries / 38_710_000.0;
    degrees.rem_euclid(360.0).to_radians()
}

/// A propagator over a set of elements.
#[derive(Debug, Clone)]
pub struct Propagator {
    constants: Constants,
    epoch_unix: f64,
}

impl Propagator {
    /// A propagator for `elements`.
    ///
    /// # Errors
    ///
    /// [`PropagationError::Algorithm`] when the propagator cannot be initialized (the elements
    /// were validated when they were accepted, so this only happens for a set that was altered).
    pub fn new(elements: &OrbitalElements) -> Result<Self, PropagationError> {
        let constants = Constants::from_elements_afspc_compatibility_mode(elements.raw())
            .map_err(|error| PropagationError::Algorithm(error.to_string()))?;
        Ok(Self {
            constants,
            epoch_unix: elements.epoch_unix_seconds(),
        })
    }

    /// The position in TEME, in kilometers and kilometers per second, at `minutes` after the
    /// epoch of the elements (negative values are before it).
    ///
    /// # Errors
    ///
    /// [`PropagationError::Algorithm`] when the propagator refuses that time.
    pub fn teme_at_minutes(&self, minutes: f64) -> Result<([f64; 3], [f64; 3]), PropagationError> {
        let prediction = self
            .constants
            .propagate_afspc_compatibility_mode(MinutesSinceEpoch(minutes))
            .map_err(|error| PropagationError::Algorithm(error.to_string()))?;
        Ok((prediction.position, prediction.velocity))
    }

    /// The state at an instant.
    ///
    /// # Errors
    ///
    /// [`PropagationError::Time`] for an instant before 1970; [`PropagationError::Algorithm`].
    pub fn at(&self, time: SystemTime) -> Result<State, PropagationError> {
        let unix = time
            .duration_since(UNIX_EPOCH)
            .map_err(|_| PropagationError::Time)?
            .as_secs_f64();
        let (eci, velocity) = self.teme_at_minutes((unix - self.epoch_unix) / 60.0)?;
        let theta = gmst_radians(unix);
        let (sin, cos) = theta.sin_cos();
        let ecef = [
            cos * eci[0] + sin * eci[1],
            -sin * eci[0] + cos * eci[1],
            eci[2],
        ];
        Ok(State {
            eci_km: eci,
            eci_velocity_km_s: velocity,
            ecef_km: ecef,
            geodetic: geodetic(ecef),
        })
    }
}

/// Geodetic coordinates of an ECEF position in kilometers (iterative, WGS84).
#[allow(clippy::many_single_char_names)] // The names of the geodesy formulas.
fn geodetic(ecef: [f64; 3]) -> Geodetic {
    let [x, y, z] = ecef;
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let p = x.hypot(y);
    if p < 1e-9 {
        // On the polar axis the longitude is undefined: zero, the height from the pole radius.
        let b = WGS84_A_KM * (1.0 - WGS84_F);
        return Geodetic {
            latitude_deg: 90.0_f64.copysign(z),
            longitude_deg: 0.0,
            altitude_km: z.abs() - b,
        };
    }
    let mut latitude = z.atan2(p * (1.0 - e2));
    let mut altitude = 0.0;
    for _ in 0..8 {
        let sin = latitude.sin();
        let n = WGS84_A_KM / (1.0 - e2 * sin * sin).sqrt();
        altitude = p / latitude.cos() - n;
        latitude = z.atan2(p * (1.0 - e2 * n / (n + altitude)));
    }
    Geodetic {
        latitude_deg: latitude.to_degrees(),
        longitude_deg: y.atan2(x).to_degrees(),
        altitude_km: altitude,
    }
}

#[cfg(test)]
#[allow(clippy::unreadable_literal)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::orbit::{ElementsFormat, parse};

    fn elements(line1: &str, line2: &str) -> OrbitalElements {
        // The verification element sets are decades old: judge them against a later clock.
        let text = format!("{line1}\n{line2}");
        let now = UNIX_EPOCH + Duration::from_secs(1_300_000_000);
        let mut report = parse(ElementsFormat::Tle, &text, now).unwrap();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
        report.accepted.remove(0).elements
    }

    /// One official state: minutes since the epoch, position (km), velocity (km/s).
    type Vector = (f64, [f64; 3], [f64; 3]);

    fn check(line1: &str, line2: &str, vectors: &[Vector]) {
        let propagator = Propagator::new(&elements(line1, line2)).unwrap();
        for (minutes, position, velocity) in vectors {
            let (p, v) = propagator.teme_at_minutes(*minutes).unwrap();
            for i in 0..3 {
                assert!(
                    (p[i] - position[i]).abs() < 1e-6,
                    "t={minutes} p[{i}] {} vs {}",
                    p[i],
                    position[i]
                );
                assert!(
                    (v[i] - velocity[i]).abs() < 1e-9,
                    "t={minutes} v[{i}] {} vs {}",
                    v[i],
                    velocity[i]
                );
            }
        }
    }

    // The element sets and the states below are verification cases of "Revisiting Spacetrack
    // Report #3" (Vallado, Crawford, Hujsak, Kelso, 2006; `SGP4-VER.TLE` and `tcppver.out`), as
    // the `sgp4` crate repeats them in its own test suite.

    #[test]
    fn the_near_earth_verification_case_agrees_with_the_official_vectors() {
        check(
            "1 00005U 58002B   00179.78495062  .00000023  00000-0  28098-4 0  4753",
            "2 00005  34.2682 348.7242 1859667 331.7664  19.3264 10.82419157413667",
            &[
                (
                    0.0,
                    [7022.46529266, -1400.08296755, 0.03995155],
                    [1.893841015, 6.405893759, 4.534807250],
                ),
                (
                    360.0,
                    [-7154.03120202, -3783.17682504, -3536.19412294],
                    [4.741887409, -4.151817765, -2.093935425],
                ),
                (
                    720.0,
                    [-7134.59340119, 6531.68641334, 3260.27186483],
                    [-4.113793027, -2.911922039, -2.557327851],
                ),
                (
                    1080.0,
                    [5568.53901181, 4492.06992591, 3863.87641983],
                    [-4.209106476, 5.159719888, 2.744852980],
                ),
                (
                    1440.0,
                    [-938.55923943, -6268.18748831, -4294.02924751],
                    [7.536105209, -0.427127707, 0.989878080],
                ),
            ],
        );
    }

    #[test]
    fn the_geosynchronous_verification_cases_agree_with_the_official_vectors() {
        check(
            "1 24208U 96044A   06177.04061740 -.00000094  00000-0  10000-3 0  1600",
            "2 24208   3.8536  80.0121 0026640 311.0977  48.3000  1.00778054 36119",
            &[
                (
                    0.0,
                    [7534.10987189, 41266.39266843, -0.10801028],
                    [-3.027168008, 0.558848996, 0.207982755],
                ),
                (
                    120.0,
                    [-14289.19940414, 39469.05530051, 1428.62838591],
                    [-2.893205245, -1.045447840, 0.179634249],
                ),
                (
                    240.0,
                    [-32222.92014955, 26916.25425799, 2468.59996594],
                    [-1.973007929, -2.359335071, 0.102539376],
                ),
                (
                    360.0,
                    [-41413.95109398, 7055.51656639, 2838.90906671],
                    [-0.521665080, -3.029172207, -0.002066843],
                ),
            ],
        );
        check(
            "1 26900U 01039A   06106.74503247  .00000045  00000-0  10000-3 0  8290",
            "2 26900   0.0164 266.5378 0003319  86.1794 182.2590  1.00273847 16981",
            &[
                (
                    0.0,
                    [-42014.83795787, 3702.34357772, -26.67500257],
                    [-0.269775247, -3.061854393, 0.000336726],
                ),
                (
                    9300.0,
                    [40968.68133298, -9905.99156086, 11.84946837],
                    [0.722756848, 2.989645389, -0.000161261],
                ),
                (
                    9360.0,
                    [42135.66858481, 1072.99195618, 10.83481752],
                    [-0.078150602, 3.074772455, -0.000380063],
                ),
            ],
        );
    }

    #[test]
    fn the_molniya_verification_case_uses_the_deep_space_resonance_code() {
        check(
            "1 08195U 75081A   06176.33215444  .00000099  00000-0  11873-3 0   813",
            "2 08195  64.1586 279.0717 6877146 264.7651  20.2257  2.00491383225656",
            &[
                (
                    0.0,
                    [2349.89483350, -14785.93811562, 0.02119378],
                    [2.721488096, -3.256811655, 4.498416672],
                ),
                (
                    120.0,
                    [15223.91713658, -17852.95881713, 25280.39558224],
                    [1.079041732, 0.875187372, 2.485682813],
                ),
                (
                    240.0,
                    [19752.78050009, -8600.07130962, 37522.72921090],
                    [0.238105279, 1.546110924, 0.986410447],
                ),
            ],
        );
    }

    #[test]
    fn greenwich_sidereal_time_matches_the_textbook_example() {
        // Vallado, Fundamentals of Astrodynamics and Applications, example 3-5:
        // 1992-08-20 12:14:00 UT1 gives 152.578787810 degrees.
        let unix = 714_312_840.0;
        let degrees = gmst_radians(unix).to_degrees();
        assert!((degrees - 152.578_787_81).abs() < 1e-3, "{degrees}");
    }

    #[test]
    fn a_geostationary_satellite_stays_near_its_longitude_and_the_equator() {
        let geo = elements(
            "1 26900U 01039A   06106.74503247  .00000045  00000-0  10000-3 0  8290",
            "2 26900   0.0164 266.5378 0003319  86.1794 182.2590  1.00273847 16981",
        );
        let epoch = geo.epoch();
        let propagator = Propagator::new(&geo).unwrap();
        let a = propagator.at(epoch).unwrap().geodetic;
        let b = propagator
            .at(epoch + Duration::from_hours(6))
            .unwrap()
            .geodetic;
        assert!(a.latitude_deg.abs() < 0.1, "{a:?}");
        assert!((a.altitude_km - 35_786.0).abs() < 30.0, "{a:?}");
        assert!(
            (a.longitude_deg - b.longitude_deg).abs() < 0.1,
            "{a:?} {b:?}"
        );
        let state = propagator.at(epoch).unwrap();
        let radius = state.ecef_km.iter().map(|c| c * c).sum::<f64>().sqrt();
        let eci_radius = state.eci_km.iter().map(|c| c * c).sum::<f64>().sqrt();
        assert!((radius - eci_radius).abs() < 1e-6);
    }

    #[test]
    fn the_geodetic_conversion_is_exact_on_known_points() {
        let equator = geodetic([WGS84_A_KM + 100.0, 0.0, 0.0]);
        assert!(equator.latitude_deg.abs() < 1e-9 && equator.longitude_deg.abs() < 1e-9);
        assert!((equator.altitude_km - 100.0).abs() < 1e-6);
        let b = WGS84_A_KM * (1.0 - WGS84_F);
        let pole = geodetic([0.0, 0.0, b + 10.0]);
        assert!((pole.latitude_deg - 90.0).abs() < 1e-9);
        assert!((pole.altitude_km - 10.0).abs() < 1e-6);
        let west = geodetic([-(WGS84_A_KM + 1.0), 0.0, 0.0]);
        assert!((west.longitude_deg.abs() - 180.0).abs() < 1e-9);
    }

    #[test]
    fn a_time_before_1970_is_refused() {
        let propagator = Propagator::new(&elements(
            "1 00005U 58002B   00179.78495062  .00000023  00000-0  28098-4 0  4753",
            "2 00005  34.2682 348.7242 1859667 331.7664  19.3264 10.82419157413667",
        ))
        .unwrap();
        assert_eq!(
            propagator.at(UNIX_EPOCH - Duration::from_secs(1)),
            Err(PropagationError::Time)
        );
    }
}
