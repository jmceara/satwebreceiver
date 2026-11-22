// SPDX-License-Identifier: GPL-3.0-or-later

//! The pass prediction resource (task 208): when the tracked satellites rise over the registered
//! station, how high they climb and when they set, in a time window.
//!
//! `GET /api/v1/antenna/passes?satellite=<id>&from=<UTC time>&hours=<n>&minElevation=<deg>&frequencyHz=<hz>`.
//! `satellite` may be repeated (up to [`MAX_SATELLITES`]); without it every tracked satellite is
//! answered. `from` defaults to now, `hours` to `antenna.pointing.passWindowHours` (48),
//! `minElevation` to `antenna.pointing.passMinElevationDeg` (else the elevation mask). The horizon
//! mask and the refraction switch come from `antenna.pointing`. `frequencyHz` adds the Doppler
//! shift of that frequency to every point (exposed, never applied to a receiver).
//!
//! **What is returned.** Per satellite: a status (`predicted`; `alwaysVisible` or `neverVisible`
//! for a geostationary satellite, judged at the start of the window; `noElements` for a satellite
//! in another orbit with no stored elements; `failed` when the elements cannot be propagated), the
//! elements used with their age from now and the age flag, and the number of passes. The passes
//! of all satellites in rise order, at most [`MAX_PASSES`] (`truncated` says when more were
//! found), each with rise, culmination and set (time, azimuth, elevation, range, range rate and
//! Doppler shift), duration, direction of travel and a sampled sky path. Every value is an
//! estimate from orbital elements (`estimate: true`); the station location is never part of the
//! answer.
//!
//! **Where it runs.** The prediction is CPU work of a few milliseconds per satellite and day: it
//! runs on the blocking pool, never on the acquisition or DSP threads.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_config::{MAX_PASS_WINDOW_HOURS, MIN_PASS_WINDOW_HOURS, StationLocation};
use swr_core::ErrorClass;
use swr_satellite::{
    AgeState, ElementsFormat, HorizonMask, OrbitalElements, Pass, PassOptions, PassPoint,
    PropagationError, Propagator, age_state, geostationary_ecef_km, predict_passes, refraction_deg,
    topocentric,
};
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::orbital::{self, Stored};

use crate::orbital::{Tracked, percent_decode, tracked_satellites};
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the pass prediction resource.
pub const PASSES_PATH: &str = "/api/v1/antenna/passes";
/// Most satellites named in one request.
pub const MAX_SATELLITES: usize = 32;
/// Most passes in one answer.
pub const MAX_PASSES: usize = 300;
/// Points of the sky path of a pass.
pub const PATH_POINTS: usize = 25;
/// Highest frequency accepted for the Doppler shift, hertz (100 GHz).
const MAX_FREQUENCY_HZ: f64 = 1e11;
/// Farthest the window may reach from the epoch of the elements (as the position resource).
const MAX_OFFSET: Duration = Duration::from_hours(9600);

fn failure(class: ErrorClass, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("passes", code, class, message))
}

#[derive(Debug, Default)]
struct Query {
    satellites: Vec<String>,
    from: Option<SystemTime>,
    hours: Option<u64>,
    min_elevation: Option<f64>,
    frequency_hz: Option<f64>,
}

fn parse_query(raw: Option<&str>) -> Result<Query, ApiFailure> {
    let invalid =
        |message: &str| failure(ErrorClass::InvalidInput, "passes.invalid_query", message);
    let mut query = Query::default();
    let Some(raw) = raw.filter(|q| !q.is_empty()) else {
        return Ok(query);
    };
    for pair in raw.split('&') {
        let (key, value) = pair
            .split_once('=')
            .ok_or_else(|| invalid("A query parameter has no value."))?;
        let value = percent_decode(value).ok_or_else(|| invalid("A query value is not valid."))?;
        match key {
            "satellite" if !value.is_empty() && value.len() <= 64 => {
                if query.satellites.len() == MAX_SATELLITES {
                    return Err(invalid("At most 32 satellites can be named."));
                }
                if !query.satellites.contains(&value) {
                    query.satellites.push(value);
                }
            }
            "from" if query.from.is_none() => {
                query.from = Some(parse_utc_timestamp(&value).ok_or_else(|| {
                    invalid("`from` must be a UTC time like 2026-11-19T12:00:00Z.")
                })?);
            }
            "hours" if query.hours.is_none() => {
                let hours = value
                    .parse::<u64>()
                    .ok()
                    .filter(|h| (MIN_PASS_WINDOW_HOURS..=MAX_PASS_WINDOW_HOURS).contains(h))
                    .ok_or_else(|| invalid("`hours` must be a whole number from 1 to 168."))?;
                query.hours = Some(hours);
            }
            "minElevation" if query.min_elevation.is_none() => {
                let degrees = value
                    .parse::<f64>()
                    .ok()
                    .filter(|d| (0.0..=90.0).contains(d))
                    .ok_or_else(|| invalid("`minElevation` must be a number from 0 to 90."))?;
                query.min_elevation = Some(degrees);
            }
            "frequencyHz" if query.frequency_hz.is_none() => {
                let hertz = value
                    .parse::<f64>()
                    .ok()
                    .filter(|f| f.is_finite() && *f > 0.0 && *f <= MAX_FREQUENCY_HZ)
                    .ok_or_else(|| {
                        invalid("`frequencyHz` must be a positive frequency up to 100 GHz.")
                    })?;
                query.frequency_hz = Some(hertz);
            }
            _ => return Err(invalid("The query has an unknown or repeated parameter.")),
        }
    }
    Ok(query)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElementsBody {
    norad_id: u64,
    epoch: String,
    /// Seconds from the epoch to now.
    age_seconds: u64,
    /// `fresh` or `warning` against `antenna.orbitalData.warnAfterDays`.
    age_state: &'static str,
    warn_after_days: u64,
    source: String,
    fetched_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody {
    id: String,
    name: String,
    kind: &'static str,
    orbit: &'static str,
    norad_id: Option<u64>,
    /// `predicted`, `alwaysVisible`, `neverVisible`, `noElements` or `failed`.
    status: &'static str,
    /// `nominal` or `orbital` for a satellite with a position; `null` otherwise.
    position_source: Option<&'static str>,
    elements: Option<ElementsBody>,
    pass_count: usize,
    /// The elevation at the start of the window, for a geostationary satellite.
    elevation_deg: Option<f64>,
    /// Codes: `passes.elements_old`.
    warnings: Vec<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PointBody {
    time: String,
    /// True azimuth, degrees; `null` at the zenith.
    azimuth_deg: Option<f64>,
    elevation_deg: f64,
    range_km: f64,
    /// Negative while the satellite approaches.
    range_rate_km_s: f64,
    /// Shift of `frequencyHz`, hertz; `null` without a frequency.
    doppler_hz: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PassBody {
    satellite_id: String,
    rise: PointBody,
    culmination: PointBody,
    set: PointBody,
    max_elevation_deg: f64,
    duration_seconds: f64,
    /// `northbound` (ascending) or `southbound` (descending), at the culmination.
    direction: &'static str,
    starts_before_window: bool,
    ends_after_window: bool,
    path: Vec<PointBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MaskPointBody {
    azimuth_deg: f64,
    elevation_deg: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PassesBody {
    /// Every time, angle and shift is an estimate from orbital elements.
    estimate: bool,
    from: String,
    to: String,
    hours: u64,
    min_elevation_deg: f64,
    horizon_mask: Vec<MaskPointBody>,
    refraction: bool,
    frequency_hz: Option<f64>,
    satellites: Vec<SatelliteBody>,
    passes: Vec<PassBody>,
    /// More than [`MAX_PASSES`] passes were found: the latest are left out.
    truncated: bool,
}

fn unix_of(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn time_of(unix: f64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs_f64(unix.max(0.0))
}

fn point_body(point: &PassPoint) -> PointBody {
    PointBody {
        time: format_time(time_of(point.unix)),
        azimuth_deg: point.azimuth_deg,
        elevation_deg: point.elevation_deg,
        range_km: point.range_km,
        range_rate_km_s: point.range_rate_km_s,
        doppler_hz: point.doppler_hz,
    }
}

fn pass_body(satellite_id: &str, pass: &Pass) -> PassBody {
    PassBody {
        satellite_id: satellite_id.to_owned(),
        rise: point_body(&pass.rise),
        culmination: point_body(&pass.culmination),
        set: point_body(&pass.set),
        max_elevation_deg: pass.max_elevation_deg(),
        duration_seconds: pass.duration_s(),
        direction: pass.direction.name(),
        starts_before_window: pass.starts_before_window,
        ends_after_window: pass.ends_after_window,
        path: pass.path.iter().map(point_body).collect(),
    }
}

/// What the prediction of one satellite needs, read before the blocking work.
struct Job {
    satellite: Tracked,
    stored: Option<Stored>,
}

/// The settings shared by every satellite of a request.
#[derive(Clone)]
struct Window {
    station: StationLocation,
    start: SystemTime,
    end: SystemTime,
    now: SystemTime,
    min_elevation: f64,
    mask: HorizonMask,
    refraction: bool,
    frequency_hz: Option<f64>,
    warn_days: u64,
}

impl Window {
    fn elevation_of(&self, ecef: [f64; 3]) -> f64 {
        let geometric = topocentric(&self.station, ecef).elevation_deg();
        if self.refraction {
            geometric + refraction_deg(geometric)
        } else {
            geometric
        }
    }

    /// Whether a satellite fixed in the sky at `ecef` clears the threshold in its direction.
    fn clears(&self, ecef: [f64; 3]) -> (bool, f64) {
        let local = topocentric(&self.station, ecef);
        let elevation = self.elevation_of(ecef);
        let mask = local
            .azimuth_deg()
            .map_or(0.0, |azimuth| self.mask.elevation_at(azimuth));
        (elevation >= self.min_elevation.max(mask), elevation)
    }
}

/// The answer for one satellite and its passes.
fn predict(job: Job, window: &Window) -> (SatelliteBody, Vec<Pass>) {
    let Job { satellite, stored } = job;
    let mut body = SatelliteBody {
        id: satellite.id.clone(),
        name: satellite.name.clone(),
        kind: satellite.kind,
        orbit: satellite.orbit,
        norad_id: satellite.norad_id,
        status: "noElements",
        position_source: None,
        elements: None,
        pass_count: 0,
        elevation_deg: None,
        warnings: Vec::new(),
    };
    let geostationary = |body: &mut SatelliteBody, ecef: [f64; 3]| {
        let (clears, elevation) = window.clears(ecef);
        body.status = if clears {
            "alwaysVisible"
        } else {
            "neverVisible"
        };
        body.elevation_deg = Some(elevation);
    };
    let Some(stored) = stored else {
        if let Some(longitude) = satellite.longitude_deg {
            body.position_source = Some("nominal");
            geostationary(&mut body, geostationary_ecef_km(longitude));
        }
        return (body, Vec::new());
    };
    let elements = ElementsFormat::parse(&stored.format)
        .and_then(|format| OrbitalElements::from_stored(format, &stored.data, window.now).ok());
    let Some(elements) = elements else {
        body.status = "failed";
        return (body, Vec::new());
    };
    let epoch = elements.epoch();
    let age = window.now.duration_since(epoch).unwrap_or_default();
    let state = age_state(age, window.warn_days);
    if state == AgeState::Warning {
        body.warnings.push("passes.elements_old");
    }
    body.position_source = Some("orbital");
    body.elements = Some(ElementsBody {
        norad_id: stored.norad_id,
        epoch: format_time(epoch),
        age_seconds: age.as_secs(),
        age_state: state.name(),
        warn_after_days: window.warn_days,
        source: stored.source.clone(),
        fetched_at: format_time(stored.fetched_at),
    });
    let distance = |time: SystemTime| {
        time.duration_since(epoch)
            .unwrap_or_else(|before| before.duration())
    };
    if distance(window.start) > MAX_OFFSET || distance(window.end) > MAX_OFFSET {
        body.status = "failed";
        return (body, Vec::new());
    }
    let Ok(propagator) = Propagator::new(&elements) else {
        body.status = "failed";
        return (body, Vec::new());
    };
    let position = |unix: f64| -> Result<[f64; 3], PropagationError> {
        propagator.at(time_of(unix)).map(|state| state.ecef_km)
    };
    if elements.is_geosynchronous() {
        match position(unix_of(window.start)) {
            Ok(ecef) => geostationary(&mut body, ecef),
            Err(_) => body.status = "failed",
        }
        return (body, Vec::new());
    }
    let options = PassOptions {
        start_unix: unix_of(window.start),
        end_unix: unix_of(window.end),
        min_elevation_deg: window.min_elevation,
        horizon: (!window.mask.is_empty()).then_some(&window.mask),
        refraction: window.refraction,
        path_points: PATH_POINTS,
        frequency_hz: window.frequency_hz,
    };
    match predict_passes(position, &window.station, options) {
        Ok(passes) => {
            body.status = "predicted";
            body.pass_count = passes.len();
            (body, passes)
        }
        Err(error) => {
            // The propagator's own text stays in the log (task 119): the answer is a status.
            swr_logging::network!(info, error = %error, "pass prediction failed");
            body.status = "failed";
            (body, Vec::new())
        }
    }
}

/// `GET /api/v1/antenna/passes`.
#[allow(clippy::too_many_lines)] // One linear sequence; splitting it would scatter the steps.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let query = parse_query(raw.as_deref())?;
    let manager = crate::config::manager(&context)?;
    let snapshot = manager.snapshot();
    let antenna = &snapshot.settings().antenna;
    let station = antenna.station_location().ok_or_else(|| {
        failure(
            ErrorClass::Conflict,
            "passes.station_not_registered",
            "Register the station first: the passes depend on where it is.",
        )
    })?;
    let tracked = tracked_satellites(&context);
    let chosen: Vec<Tracked> = if query.satellites.is_empty() {
        tracked
    } else {
        query
            .satellites
            .iter()
            .map(|id| {
                tracked
                    .iter()
                    .find(|t| &t.id == id)
                    .cloned()
                    .ok_or_else(|| {
                        failure(
                            ErrorClass::NotFound,
                            "passes.unknown_satellite",
                            "No built-in or operator satellite has that identifier.",
                        )
                    })
            })
            .collect::<Result<_, _>>()?
    };
    let now = SystemTime::now();
    let start = query.from.unwrap_or(now);
    let hours = query
        .hours
        .unwrap_or_else(|| antenna.pointing.pass_window());
    let pointing = &antenna.pointing;
    let window = Window {
        station,
        start,
        end: start + Duration::from_hours(hours),
        now,
        min_elevation: query
            .min_elevation
            .unwrap_or_else(|| pointing.pass_min_elevation()),
        mask: HorizonMask::new(
            pointing
                .horizon_mask
                .iter()
                .map(|point| (point.azimuth_deg.0, point.elevation_deg.0)),
        ),
        refraction: pointing.refraction_enabled(),
        frequency_hz: query.frequency_hz,
        warn_days: antenna.orbital_data.warn_days(),
    };

    let mut jobs = Vec::with_capacity(chosen.len());
    for satellite in chosen {
        let stored = match (satellite.norad_id, context.orbital()) {
            (Some(norad), Some(services)) => orbital::get(&services.database, norad)
                .await
                .map_err(database_failure)?,
            _ => None,
        };
        jobs.push(Job { satellite, stored });
    }
    let shared = window.clone();
    let results = tokio::task::spawn_blocking(move || {
        jobs.into_iter()
            .map(|job| {
                let id = job.satellite.id.clone();
                let (body, passes) = predict(job, &shared);
                (body, id, passes)
            })
            .collect::<Vec<_>>()
    })
    .await
    .map_err(|_| {
        failure(
            ErrorClass::Internal,
            "passes.prediction_failed",
            "The prediction could not be completed.",
        )
    })?;

    let mut satellites = Vec::with_capacity(results.len());
    let mut passes: Vec<(String, Pass)> = Vec::new();
    for (body, id, found) in results {
        satellites.push(body);
        passes.extend(found.into_iter().map(|pass| (id.clone(), pass)));
    }
    passes.sort_by(|a, b| a.1.rise.unix.total_cmp(&b.1.rise.unix));
    let truncated = passes.len() > MAX_PASSES;
    passes.truncate(MAX_PASSES);
    let body = PassesBody {
        estimate: true,
        from: format_time(window.start),
        to: format_time(window.end),
        hours,
        min_elevation_deg: window.min_elevation,
        horizon_mask: window
            .mask
            .points()
            .iter()
            .map(|(azimuth_deg, elevation_deg)| MaskPointBody {
                azimuth_deg: *azimuth_deg,
                elevation_deg: *elevation_deg,
            })
            .collect(),
        refraction: window.refraction,
        frequency_hz: window.frequency_hz,
        satellites,
        passes: passes
            .iter()
            .map(|(id, pass)| pass_body(id, pass))
            .collect(),
        truncated,
    };
    Ok(json_response(StatusCode::OK, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_query_is_read_and_bounded() {
        let query = parse_query(Some(
            "satellite=a&satellite=b&satellite=a&hours=24&minElevation=10.5",
        ))
        .unwrap();
        assert_eq!(query.satellites, ["a", "b"]);
        assert_eq!(query.hours, Some(24));
        assert_eq!(query.min_elevation, Some(10.5));
        let query =
            parse_query(Some("from=2026-11-19T12%3A00%3A00Z&frequencyHz=137100000")).unwrap();
        assert!(query.from.is_some());
        assert_eq!(query.frequency_hz, Some(137_100_000.0));
        for bad in [
            "hours=0",
            "hours=169",
            "hours=2.5",
            "minElevation=-1",
            "minElevation=91",
            "frequencyHz=0",
            "frequencyHz=1e12",
            "frequencyHz=NaN",
            "from=tomorrow",
            "hours=1&hours=2",
            "satellite=",
            "foo=1",
            "hours",
        ] {
            assert!(parse_query(Some(bad)).is_err(), "{bad}");
        }
        let many = (0..=MAX_SATELLITES)
            .map(|i| format!("satellite=s{i}"))
            .collect::<Vec<_>>()
            .join("&");
        assert!(parse_query(Some(&many)).is_err());
        assert!(parse_query(None).unwrap().satellites.is_empty());
    }
}
