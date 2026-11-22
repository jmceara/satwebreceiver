// SPDX-License-Identifier: GPL-3.0-or-later

//! Pass prediction (task 208): when a satellite that is not geostationary rises over the station,
//! when it is highest and when it sets, with the sky path and the Doppler shift of a frequency.
//!
//! Pure calculation: the position of the satellite comes from a function of time (in practice the
//! SGP4 propagator of task 110 turned to the Earth-fixed frame), so the engine is tested with fixed
//! elements and a fixed window and never reads a clock, a file or the network.
//!
//! **Method.** The "clearance" is the elevation (apparent when the refraction is on) minus the
//! threshold in the direction of the satellite: the larger of the minimum elevation and the horizon
//! mask at that azimuth. It is sampled every [`SCAN_STEP_S`] seconds; each change of sign is a rise
//! or a set, found by bisection to [`TIME_TOLERANCE_S`]. A low pass whose clearance is positive only
//! between two samples is caught at the sampled local maximum: the maximum is searched by golden
//! section and, when it clears the threshold, both crossings are found around it. The culmination
//! is the maximum of the elevation between rise and set, again by golden section. The step is well
//! below the shortest pass of a low orbit that clears the horizon by a usable margin; the search at
//! the local maxima keeps the grazing ones.

use swr_config::StationLocation;

use super::elevation::refraction_deg;
use super::topocentric::{normalize_degrees, topocentric};

/// Speed of light, kilometers per second.
pub const SPEED_OF_LIGHT_KM_S: f64 = 299_792.458;
/// Sampling step of the scan, seconds.
pub const SCAN_STEP_S: f64 = 30.0;
/// Accuracy of a rise or set time, seconds.
pub const TIME_TOLERANCE_S: f64 = 0.05;
/// Accuracy of a culmination time, seconds: tighter, because near the zenith the elevation peaks
/// sharply (0.005 s is about 0.003 degrees there).
const CULMINATION_TOLERANCE_S: f64 = 0.005;
/// Most points of a horizon mask.
pub const MAX_HORIZON_POINTS: usize = 36;
/// Half of the interval of the numerical range rate, seconds.
const RATE_HALF_STEP_S: f64 = 0.5;
/// Samples of the elevation used to bracket the culmination before the golden-section search.
const CULMINATION_SAMPLES: usize = 24;
/// Golden ratio conjugate, (sqrt 5 - 1) / 2.
const GOLDEN: f64 = 0.618_033_988_749_894_8;

/// The elevation of the local obstructions as a function of the azimuth: points (azimuth, elevation)
/// in degrees, joined by straight lines around the full circle. Empty is no obstruction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HorizonMask {
    /// Sorted by azimuth, in [0, 360).
    points: Vec<(f64, f64)>,
}

impl HorizonMask {
    /// A mask from (azimuth, elevation) pairs in degrees; the azimuths are brought into [0, 360) and
    /// sorted. Validation (count, ranges, unique azimuths) is the configuration's.
    #[must_use]
    pub fn new(points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        let mut points: Vec<(f64, f64)> = points
            .into_iter()
            .map(|(azimuth, elevation)| (normalize_degrees(azimuth), elevation))
            .collect();
        points.sort_by(|a, b| a.0.total_cmp(&b.0));
        Self { points }
    }

    /// Whether the mask has no point.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The points, sorted by azimuth.
    #[must_use]
    pub fn points(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// The elevation of the obstruction at `azimuth_deg`, degrees: linear between the two
    /// neighbouring points, wrapping through north; constant with one point; 0 with none.
    #[must_use]
    pub fn elevation_at(&self, azimuth_deg: f64) -> f64 {
        match self.points.as_slice() {
            [] => 0.0,
            [(_, only)] => *only,
            points => {
                let azimuth = normalize_degrees(azimuth_deg);
                let after = points.iter().position(|(a, _)| *a >= azimuth);
                let (lower, upper) = match after {
                    Some(0) | None => {
                        // Between the last point and the first, through north.
                        let last = points[points.len() - 1];
                        let first = points[0];
                        (last, (first.0 + 360.0, first.1))
                    }
                    Some(index) => (points[index - 1], points[index]),
                };
                let azimuth = if azimuth < lower.0 {
                    azimuth + 360.0
                } else {
                    azimuth
                };
                let span = upper.0 - lower.0;
                if span <= 0.0 {
                    return lower.1.max(upper.1);
                }
                lower.1 + (upper.1 - lower.1) * (azimuth - lower.0) / span
            }
        }
    }
}

/// What to predict.
#[derive(Debug, Clone, Copy)]
pub struct PassOptions<'a> {
    /// Start of the window, Unix seconds.
    pub start_unix: f64,
    /// End of the window, Unix seconds.
    pub end_unix: f64,
    /// Elevation a pass must clear, degrees.
    pub min_elevation_deg: f64,
    /// Local obstructions; a pass must also clear them.
    pub horizon: Option<&'a HorizonMask>,
    /// Whether the atmospheric refraction is added to the elevation.
    pub refraction: bool,
    /// Points of the sky path from rise to set (at least 2).
    pub path_points: usize,
    /// Frequency whose Doppler shift is given, hertz.
    pub frequency_hz: Option<f64>,
}

/// The satellite seen from the station at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PassPoint {
    /// Unix seconds.
    pub unix: f64,
    /// True azimuth, degrees; `None` at the zenith.
    pub azimuth_deg: Option<f64>,
    /// Elevation, degrees (apparent when the refraction is on).
    pub elevation_deg: f64,
    /// Slant range, kilometers.
    pub range_km: f64,
    /// Rate of change of the range, kilometers per second; negative while it approaches.
    pub range_rate_km_s: f64,
    /// Doppler shift of the requested frequency, hertz: `-f * rate / c` (first order).
    pub doppler_hz: Option<f64>,
}

/// The direction the sub-satellite point moves in at the culmination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Moving north: the ascending part of the orbit.
    Northbound,
    /// Moving south: the descending part.
    Southbound,
}

impl Direction {
    /// Canonical name, as the API writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Northbound => "northbound",
            Self::Southbound => "southbound",
        }
    }
}

/// One pass over the station.
#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    /// Acquisition of signal: the clearance turns positive (or the start of the window).
    pub rise: PassPoint,
    /// The highest elevation of the pass.
    pub culmination: PassPoint,
    /// Loss of signal: the clearance turns negative (or the end of the window).
    pub set: PassPoint,
    /// The satellite was already up at the start of the window: `rise` is the start.
    pub starts_before_window: bool,
    /// The satellite is still up at the end of the window: `set` is the end.
    pub ends_after_window: bool,
    /// Direction of travel at the culmination.
    pub direction: Direction,
    /// The sky path, evenly spaced in time from rise to set.
    pub path: Vec<PassPoint>,
}

impl Pass {
    /// Seconds from rise to set.
    #[must_use]
    pub fn duration_s(&self) -> f64 {
        self.set.unix - self.rise.unix
    }

    /// The highest elevation, degrees.
    #[must_use]
    pub fn max_elevation_deg(&self) -> f64 {
        self.culmination.elevation_deg
    }
}

/// The look from the station at one instant, before the rate.
#[derive(Debug, Clone, Copy)]
struct Look {
    azimuth_deg: Option<f64>,
    elevation_deg: f64,
    range_km: f64,
    ecef_z_km: f64,
}

struct Engine<'a, F> {
    position: F,
    station: &'a StationLocation,
    options: PassOptions<'a>,
}

impl<E, F: Fn(f64) -> Result<[f64; 3], E>> Engine<'_, F> {
    fn look(&self, unix: f64) -> Result<Look, E> {
        let ecef = (self.position)(unix)?;
        let local = topocentric(self.station, ecef);
        let geometric = local.elevation_deg();
        let elevation = if self.options.refraction {
            geometric + refraction_deg(geometric)
        } else {
            geometric
        };
        Ok(Look {
            azimuth_deg: local.azimuth_deg(),
            elevation_deg: elevation,
            range_km: local.range_km(),
            ecef_z_km: ecef[2],
        })
    }

    /// The elevation the satellite must clear in the direction of `look`.
    fn threshold(&self, look: &Look) -> f64 {
        let mask = match (self.options.horizon, look.azimuth_deg) {
            (Some(mask), Some(azimuth)) => mask.elevation_at(azimuth),
            _ => 0.0,
        };
        self.options.min_elevation_deg.max(mask)
    }

    fn clearance(&self, unix: f64) -> Result<f64, E> {
        let look = self.look(unix)?;
        Ok(look.elevation_deg - self.threshold(&look))
    }

    fn point(&self, unix: f64) -> Result<PassPoint, E> {
        let look = self.look(unix)?;
        let before = self.look(unix - RATE_HALF_STEP_S)?.range_km;
        let after = self.look(unix + RATE_HALF_STEP_S)?.range_km;
        let rate = (after - before) / (2.0 * RATE_HALF_STEP_S);
        Ok(PassPoint {
            unix,
            azimuth_deg: look.azimuth_deg,
            elevation_deg: look.elevation_deg,
            range_km: look.range_km,
            range_rate_km_s: rate,
            doppler_hz: self
                .options
                .frequency_hz
                .map(|frequency| -frequency * rate / SPEED_OF_LIGHT_KM_S),
        })
    }

    /// The crossing of zero between `low` (clearance <= 0 side) and `high` (> 0 side), in either
    /// order of time.
    fn crossing(&self, mut outside: f64, mut inside: f64) -> Result<f64, E> {
        while (inside - outside).abs() > TIME_TOLERANCE_S {
            let middle = f64::midpoint(outside, inside);
            if self.clearance(middle)? > 0.0 {
                inside = middle;
            } else {
                outside = middle;
            }
        }
        Ok(f64::midpoint(outside, inside))
    }

    fn elevation(&self, unix: f64) -> Result<f64, E> {
        Ok(self.look(unix)?.elevation_deg)
    }

    /// Builds a pass between two times where the clearance is positive.
    // The counts are a few dozen points: exact in a float.
    #[allow(clippy::cast_precision_loss)]
    fn pass(
        &self,
        rise: f64,
        set: f64,
        starts_before_window: bool,
        ends_after_window: bool,
    ) -> Result<Pass, E> {
        // Bracket the culmination on a coarse grid, then refine it.
        let span = set - rise;
        let step = span / CULMINATION_SAMPLES as f64;
        let mut best = (rise, f64::NEG_INFINITY);
        for index in 0..=CULMINATION_SAMPLES {
            let t = rise + step * index as f64;
            let elevation = self.elevation(t)?;
            if elevation > best.1 {
                best = (t, elevation);
            }
        }
        let low = (best.0 - step).max(rise);
        let high = (best.0 + step).min(set);
        let (mut top, top_elevation) =
            golden_maximum(low, high, CULMINATION_TOLERANCE_S, |t| self.elevation(t))?;
        if best.1 > top_elevation {
            top = best.0;
        }
        let before = self.look(top - 1.0)?.ecef_z_km;
        let after = self.look(top + 1.0)?.ecef_z_km;
        let direction = if after >= before {
            Direction::Northbound
        } else {
            Direction::Southbound
        };
        let count = self.options.path_points.max(2);
        let mut path = Vec::with_capacity(count);
        for index in 0..count {
            let t = rise + span * index as f64 / (count - 1) as f64;
            path.push(self.point(t)?);
        }
        Ok(Pass {
            rise: self.point(rise)?,
            culmination: self.point(top)?,
            set: self.point(set)?,
            starts_before_window,
            ends_after_window,
            direction,
            path,
        })
    }
}

/// The time of the maximum of `value` in [a, b] (golden section; one maximum assumed).
#[allow(clippy::many_single_char_names)] // The names of the golden-section formulas.
fn golden_maximum<E>(
    mut a: f64,
    mut b: f64,
    tolerance: f64,
    value: impl Fn(f64) -> Result<f64, E>,
) -> Result<(f64, f64), E> {
    let mut c = b - GOLDEN * (b - a);
    let mut d = a + GOLDEN * (b - a);
    let mut fc = value(c)?;
    let mut fd = value(d)?;
    while (b - a).abs() > tolerance {
        if fc >= fd {
            b = d;
            d = c;
            fd = fc;
            c = b - GOLDEN * (b - a);
            fc = value(c)?;
        } else {
            a = c;
            c = d;
            fc = fd;
            d = a + GOLDEN * (b - a);
            fd = value(d)?;
        }
    }
    let t = f64::midpoint(a, b);
    Ok((t, value(t)?))
}

/// The passes of a satellite over `station` within the window of `options`, in time order.
///
/// `position` gives the Earth-fixed (ECEF) position of the satellite in kilometers at a Unix time.
/// A pass cut by the start or the end of the window is returned with the window edge as its rise or
/// set and the corresponding flag.
///
/// # Errors
///
/// The first error of `position`.
pub fn predict_passes<E>(
    position: impl Fn(f64) -> Result<[f64; 3], E>,
    station: &StationLocation,
    options: PassOptions<'_>,
) -> Result<Vec<Pass>, E> {
    let engine = Engine {
        position,
        station,
        options,
    };
    let (start, end) = (options.start_unix, options.end_unix);
    if start.is_nan() || end.is_nan() || end <= start {
        return Ok(Vec::new());
    }
    let mut times = Vec::new();
    let mut t = start;
    while t < end {
        times.push(t);
        t += SCAN_STEP_S;
    }
    times.push(end);
    let values: Vec<f64> = times
        .iter()
        .map(|&t| engine.clearance(t))
        .collect::<Result<_, E>>()?;

    let mut passes = Vec::new();
    let mut open: Option<(f64, bool)> = (values[0] > 0.0).then_some((start, true));
    for index in 0..times.len() - 1 {
        let (t0, t1) = (times[index], times[index + 1]);
        let (v0, v1) = (values[index], values[index + 1]);
        if v0 <= 0.0 && v1 > 0.0 {
            open = Some((engine.crossing(t0, t1)?, false));
        } else if v0 > 0.0 && v1 <= 0.0 {
            let set = engine.crossing(t1, t0)?;
            if let Some((rise, truncated)) = open.take() {
                passes.push(engine.pass(rise, set, truncated, false)?);
            }
        }
    }
    if let Some((rise, truncated)) = open {
        passes.push(engine.pass(rise, end, truncated, true)?);
    }

    // Grazing passes: positive only between samples, seen as a local maximum at or below zero.
    for index in 1..times.len().saturating_sub(1) {
        let (before, here, after) = (values[index - 1], values[index], values[index + 1]);
        if here > 0.0 || before > 0.0 || after > 0.0 || here < before || here < after {
            continue;
        }
        let (top, peak) =
            golden_maximum(times[index - 1], times[index + 1], TIME_TOLERANCE_S, |t| {
                engine.clearance(t)
            })?;
        if peak > 0.0 {
            let rise = engine.crossing(times[index - 1], top)?;
            let set = engine.crossing(times[index + 1], top)?;
            if set > rise {
                passes.push(engine.pass(rise, set, false, false)?);
            }
        }
    }
    passes.sort_by(|a, b| a.rise.unix.total_cmp(&b.rise.unix));
    Ok(passes)
}

#[cfg(test)]
#[allow(clippy::unreadable_literal, clippy::float_cmp)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use swr_config::AltitudeReference;

    use super::*;
    use crate::orbit::{ElementsFormat, OrbitalElements, PropagationError, Propagator, parse};

    /// A sun-synchronous low orbit like the NOAA polar satellites (fixed elements, checksums valid).
    const POLAR: &str = "1 33591U 09005A   26320.50000000  .00000050  00000-0  50000-4 0  9997\n\
                         2 33591  99.1900 330.0000 0013000 200.0000 160.0000 14.13000000 90008";
    /// A low orbit inclined 5 degrees: never seen from high latitudes.
    const EQUATORIAL: &str = "1 99001U 26001A   26320.50000000  .00000000  00000-0  00000-0 0  9996\n\
                              2 99001   5.0000 100.0000 0001000   0.0000   0.0000 15.00000000 10005";
    /// 2026-11-16T12:00:00Z, the epoch of both sets.
    const EPOCH: f64 = 1_794_830_400.0;

    fn elements(text: &str) -> OrbitalElements {
        let now = UNIX_EPOCH + Duration::from_hours(498_564 + 24);
        let mut report = parse(ElementsFormat::Tle, text, now).unwrap();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
        report.accepted.remove(0).elements
    }

    fn position(text: &str) -> impl Fn(f64) -> Result<[f64; 3], PropagationError> {
        let propagator = Propagator::new(&elements(text)).unwrap();
        move |unix: f64| {
            propagator
                .at(UNIX_EPOCH + Duration::from_secs_f64(unix))
                .map(|state| state.ecef_km)
        }
    }

    fn station(latitude_deg: f64, longitude_deg: f64) -> StationLocation {
        StationLocation {
            latitude_deg,
            longitude_deg,
            altitude_m: Some(760.0),
            altitude_reference: AltitudeReference::MeanSeaLevel,
        }
    }

    fn options(hours: f64) -> PassOptions<'static> {
        PassOptions {
            start_unix: EPOCH,
            end_unix: EPOCH + hours * 3_600.0,
            min_elevation_deg: 0.0,
            horizon: None,
            refraction: false,
            path_points: 25,
            frequency_hz: None,
        }
    }

    /// The reference: the elevation every second with no root finding, judged against the same
    /// threshold. Returns (rise, set, max elevation) of each run of positive clearance, the rise and
    /// set being the first and last positive second; the maximum is sampled again every 0.01 s
    /// around the highest second (near the zenith the elevation changes by up to a degree a second).
    fn brute_force(
        position: &impl Fn(f64) -> Result<[f64; 3], PropagationError>,
        station: &StationLocation,
        options: &PassOptions<'_>,
    ) -> Vec<(f64, f64, f64)> {
        let mut runs = Vec::new();
        let mut current: Option<(f64, f64, f64)> = None;
        let mut t = options.start_unix;
        while t <= options.end_unix {
            let local = topocentric(station, position(t).unwrap());
            let elevation = local.elevation_deg();
            let mask = options
                .horizon
                .zip(local.azimuth_deg())
                .map_or(0.0, |(m, a)| m.elevation_at(a));
            if elevation - options.min_elevation_deg.max(mask) > 0.0 {
                let run = current.get_or_insert((t, t, elevation));
                run.1 = t;
                run.2 = run.2.max(elevation);
            } else if let Some(run) = current.take() {
                runs.push(run);
            }
            t += 1.0;
        }
        runs.extend(current);
        for run in &mut runs {
            let mut best = (run.0, f64::NEG_INFINITY);
            let mut t = run.0;
            while t <= run.1 {
                let elevation = topocentric(station, position(t).unwrap()).elevation_deg();
                if elevation > best.1 {
                    best = (t, elevation);
                }
                t += 1.0;
            }
            for step in -100..=100 {
                let t = (best.0 + f64::from(step) * 0.01).clamp(run.0, run.1);
                let elevation = topocentric(station, position(t).unwrap()).elevation_deg();
                run.2 = run.2.max(elevation);
            }
        }
        runs
    }

    fn compare(station: &StationLocation, options: &PassOptions<'_>) -> Vec<Pass> {
        let orbit = position(POLAR);
        let passes = predict_passes(&orbit, station, *options).unwrap();
        let reference = brute_force(&orbit, station, options);
        assert_eq!(passes.len(), reference.len(), "{passes:#?}\n{reference:?}");
        for (pass, (rise, set, top)) in passes.iter().zip(&reference) {
            // The true crossing lies within the second before the first positive sample (or after
            // the last one); a window edge is exact.
            assert!(
                pass.rise.unix <= rise + 0.06 && pass.rise.unix >= rise - 1.06,
                "rise {} vs {rise}",
                pass.rise.unix
            );
            assert!(
                pass.set.unix >= set - 0.06 && pass.set.unix <= set + 1.06,
                "set {} vs {set}",
                pass.set.unix
            );
            // The maximum is never under the sampled one; above it by less than 0.01 degree, or by
            // what the elevation changes in a second when the highest point is a masked end.
            let at_an_end = (pass.culmination.unix - pass.rise.unix).abs() < 0.1
                || (pass.culmination.unix - pass.set.unix).abs() < 0.1;
            let margin = if at_an_end { 0.1 } else { 0.01 };
            assert!(pass.max_elevation_deg() >= top - 0.005, "{pass:?} vs {top}");
            assert!(pass.max_elevation_deg() - top < margin, "{pass:?} vs {top}");
        }
        passes
    }

    #[test]
    fn passes_match_a_one_second_scan_over_two_days() {
        let passes = compare(&station(-23.5505, -46.6333), &options(48.0));
        // A polar orbit of 14.13 revolutions a day is seen a few times a day from any latitude.
        assert!(passes.len() >= 6, "{}", passes.len());
        for pass in &passes {
            assert!(pass.duration_s() > 0.0 && pass.duration_s() < 20.0 * 60.0);
            assert!(pass.rise.elevation_deg.abs() < 0.01 || pass.starts_before_window);
            assert!(pass.set.elevation_deg.abs() < 0.01 || pass.ends_after_window);
            assert_eq!(pass.path.len(), 25);
            assert_eq!(pass.path[0].unix, pass.rise.unix);
            assert_eq!(pass.path[24].unix, pass.set.unix);
        }
        // A polar orbit alternates northbound and southbound passes over a day.
        assert!(passes.iter().any(|p| p.direction == Direction::Northbound));
        assert!(passes.iter().any(|p| p.direction == Direction::Southbound));
    }

    #[test]
    fn a_minimum_elevation_keeps_the_higher_passes_and_moves_their_ends() {
        let site = station(51.4779, -0.0015);
        let all = compare(&site, &options(48.0));
        let mut high = options(48.0);
        high.min_elevation_deg = 20.0;
        let kept = compare(&site, &high);
        assert!(!kept.is_empty() && kept.len() < all.len());
        for pass in &kept {
            assert!(pass.max_elevation_deg() > 20.0);
            assert!((pass.rise.elevation_deg - 20.0).abs() < 0.01);
            assert!((pass.set.elevation_deg - 20.0).abs() < 0.01);
        }
    }

    #[test]
    fn a_horizon_mask_is_cleared_in_the_direction_of_the_satellite() {
        let site = station(-23.5505, -46.6333);
        // A hill to the east: 25 degrees from 45 to 135 degrees of azimuth, 2 elsewhere.
        let mask = HorizonMask::new([
            (0.0, 2.0),
            (40.0, 2.0),
            (45.0, 25.0),
            (135.0, 25.0),
            (140.0, 2.0),
        ]);
        let mut masked = options(48.0);
        masked.horizon = Some(&mask);
        let passes = compare(&site, &masked);
        assert!(!passes.is_empty());
        for pass in &passes {
            for end in [&pass.rise, &pass.set] {
                let threshold = mask.elevation_at(end.azimuth_deg.unwrap());
                assert!(
                    (end.elevation_deg - threshold).abs() < 0.05,
                    "{end:?} {threshold}"
                );
            }
        }
    }

    #[test]
    fn the_mask_is_interpolated_around_the_circle() {
        let mask = HorizonMask::new([(350.0, 10.0), (10.0, 20.0), (90.0, 0.0)]);
        assert!((mask.elevation_at(0.0) - 15.0).abs() < 1e-12);
        assert!((mask.elevation_at(355.0) - 12.5).abs() < 1e-12);
        assert!((mask.elevation_at(50.0) - 10.0).abs() < 1e-12);
        assert!((mask.elevation_at(220.0) - 5.0).abs() < 1e-12);
        assert!((mask.elevation_at(-10.0) - 10.0).abs() < 1e-12);
        assert_eq!(HorizonMask::new([(100.0, 7.0)]).elevation_at(300.0), 7.0);
        assert_eq!(HorizonMask::default().elevation_at(300.0), 0.0);
        assert!(HorizonMask::default().is_empty());
    }

    #[test]
    fn a_satellite_that_never_rises_has_no_pass() {
        let orbit = position(EQUATORIAL);
        let passes = predict_passes(&orbit, &station(70.0, 25.0), options(48.0)).unwrap();
        assert!(passes.is_empty());
        // The same orbit is seen from the equator.
        let seen = predict_passes(&orbit, &station(0.0, 25.0), options(48.0)).unwrap();
        assert!(!seen.is_empty());
    }

    #[test]
    fn a_pass_over_the_station_reaches_the_zenith() {
        // The station under the satellite one hour after the epoch.
        let under = Propagator::new(&elements(POLAR))
            .unwrap()
            .at(UNIX_EPOCH + Duration::from_hours(498_564 + 1))
            .unwrap()
            .geodetic;
        let site = station(under.latitude_deg, under.longitude_deg);
        let passes = compare(&site, &options(3.0));
        let top = passes
            .iter()
            .find(|p| (p.culmination.unix - (EPOCH + 3_600.0)).abs() < 60.0)
            .expect("the pass over the station");
        assert!(
            top.max_elevation_deg() > 89.0,
            "{}",
            top.max_elevation_deg()
        );
        // Through the zenith the azimuth turns by about 180 degrees.
        let (rise, set) = (top.rise.azimuth_deg.unwrap(), top.set.azimuth_deg.unwrap());
        let turn = normalize_degrees(set - rise);
        assert!((turn - 180.0).abs() < 5.0, "{rise} -> {set}");
    }

    #[test]
    fn the_window_cuts_a_pass_at_its_edges() {
        let site = station(-23.5505, -46.6333);
        let orbit = position(POLAR);
        let whole = predict_passes(&orbit, &site, options(24.0)).unwrap();
        let pass = &whole[1];
        let middle = pass.culmination.unix;
        let mut first_half = options(24.0);
        first_half.end_unix = middle;
        let cut = predict_passes(&orbit, &site, first_half).unwrap();
        let last = cut.last().unwrap();
        assert!(last.ends_after_window && !last.starts_before_window);
        assert_eq!(last.set.unix, middle);
        assert!((last.rise.unix - pass.rise.unix).abs() < 0.1);
        let mut second_half = options(24.0);
        second_half.start_unix = middle;
        let cut = predict_passes(&orbit, &site, second_half).unwrap();
        let first = &cut[0];
        assert!(first.starts_before_window && !first.ends_after_window);
        assert_eq!(first.rise.unix, middle);
        assert!((first.set.unix - pass.set.unix).abs() < 0.1);
        // An empty or reversed window has no pass.
        let mut empty = options(24.0);
        empty.end_unix = empty.start_unix;
        assert!(predict_passes(&orbit, &site, empty).unwrap().is_empty());
    }

    #[test]
    fn the_doppler_shift_falls_through_zero_at_the_culmination() {
        let site = station(-23.5505, -46.6333);
        let mut with_frequency = options(24.0);
        with_frequency.frequency_hz = Some(137.1e6);
        let passes = predict_passes(position(POLAR), &site, with_frequency).unwrap();
        let pass = passes
            .iter()
            .find(|p| p.max_elevation_deg() > 20.0 && !p.starts_before_window)
            .unwrap();
        let rise = pass.rise.doppler_hz.unwrap();
        let top = pass.culmination.doppler_hz.unwrap();
        let set = pass.set.doppler_hz.unwrap();
        // Approaching: higher frequency; receding: lower. A low orbit moves at about 7.4 km/s, so
        // the shift at 137.1 MHz stays under about 3.4 kHz.
        assert!(rise > 1_000.0 && rise < 3_500.0, "{rise}");
        assert!(set < -1_000.0 && set > -3_500.0, "{set}");
        assert!(top.abs() < 100.0, "{top}");
        assert!(pass.rise.range_rate_km_s < 0.0 && pass.set.range_rate_km_s > 0.0);
        // The path is in time order and its shift decreases.
        for pair in pass.path.windows(2) {
            assert!(pair[1].unix > pair[0].unix);
            assert!(pair[1].doppler_hz.unwrap() < pair[0].doppler_hz.unwrap() + 1.0);
        }
        // Without a frequency there is no shift.
        let plain = predict_passes(position(POLAR), &site, options(24.0)).unwrap();
        assert!(plain[0].rise.doppler_hz.is_none());
    }

    #[test]
    fn the_refraction_lengthens_a_pass() {
        let site = station(-23.5505, -46.6333);
        let orbit = position(POLAR);
        let plain = predict_passes(&orbit, &site, options(24.0)).unwrap();
        let mut refracted = options(24.0);
        refracted.refraction = true;
        let longer = predict_passes(&orbit, &site, refracted).unwrap();
        assert_eq!(plain.len(), longer.len());
        for (a, b) in plain
            .iter()
            .zip(&longer)
            .filter(|(a, _)| !a.starts_before_window && !a.ends_after_window)
        {
            assert!(b.rise.unix < a.rise.unix && b.set.unix > a.set.unix);
        }
    }
}
