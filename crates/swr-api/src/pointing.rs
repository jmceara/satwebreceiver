// SPDX-License-Identifier: GPL-3.0-or-later

//! The pointing resource (tasks 111 and 112): the angles from the registered station to a tracked
//! satellite, at an instant.
//!
//! `GET /api/v1/antenna/pointing?satellite=<id>&at=<UTC time>&source=auto|nominal|orbital`.
//! `satellite` defaults to the target of `antenna.pointing`, `at` to now, `source` to `auto`.
//!
//! **Where the satellite is.** `nominal`: a geostationary satellite on the equator at its
//! longitude (a built-in profile's verified value or the operator's). `orbital`: the position
//! SGP4 gives from the orbital elements stored by task 110, always returned with the epoch, the
//! age of the elements and the age flag. `auto` (the default) takes the orbital position when
//! elements are stored and the nominal one otherwise; a satellite in another orbit with no stored
//! elements has no position (`409 pointing.no_position`), nothing is invented.
//!
//! **What is returned.** The true azimuth (`null` and `defined: false` when the satellite is at the
//! zenith), the magnetic azimuth when the operator entered a declination (with its value and
//! source), and the slant range. The station location itself is never part of the answer.

use std::time::SystemTime;

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::ErrorClass;
use swr_satellite::{age_state, geostationary_ecef_km, magnetic_azimuth_deg, topocentric};
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::orbital;

use crate::orbital::{Tracked, percent_decode, propagate_stored, tracked_satellites};
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the pointing resource.
pub const POINTING_PATH: &str = "/api/v1/antenna/pointing";

fn failure(class: ErrorClass, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("pointing", code, class, message))
}

/// Where the satellite position comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceChoice {
    Auto,
    Nominal,
    Orbital,
}

#[derive(Debug, Default)]
struct Query {
    satellite: Option<String>,
    at: Option<SystemTime>,
    source: Option<SourceChoice>,
}

fn parse_query(raw: Option<&str>) -> Result<Query, ApiFailure> {
    let invalid =
        |message: &str| failure(ErrorClass::InvalidInput, "pointing.invalid_query", message);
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
            "satellite" if query.satellite.is_none() && !value.is_empty() && value.len() <= 64 => {
                query.satellite = Some(value);
            }
            "at" if query.at.is_none() => {
                query.at = Some(parse_utc_timestamp(&value).ok_or_else(|| {
                    invalid("`at` must be a UTC time like 2026-11-19T12:00:00Z.")
                })?);
            }
            "source" if query.source.is_none() => {
                query.source = Some(match value.as_str() {
                    "auto" => SourceChoice::Auto,
                    "nominal" => SourceChoice::Nominal,
                    "orbital" => SourceChoice::Orbital,
                    _ => return Err(invalid("`source` must be auto, nominal or orbital.")),
                });
            }
            _ => return Err(invalid("The query has an unknown or repeated parameter.")),
        }
    }
    Ok(query)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody {
    id: String,
    name: String,
    kind: &'static str,
    orbit: &'static str,
    norad_id: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElementsBody {
    norad_id: u64,
    epoch: String,
    /// Seconds from the epoch to the instant the angles are for.
    age_seconds: u64,
    /// `fresh` or `warning` against `antenna.orbitalData.warnAfterDays`.
    age_state: &'static str,
    warn_after_days: u64,
    source: String,
    fetched_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PositionBody {
    /// `nominal` or `orbital`.
    source: &'static str,
    /// The longitude the satellite was placed at, for the nominal position.
    nominal_longitude_deg: Option<f64>,
    /// The elements an orbital position comes from.
    elements: Option<ElementsBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AzimuthBody {
    /// `false` when the satellite is at the zenith: no direction is right.
    defined: bool,
    /// True azimuth, degrees from true north, clockwise.
    true_deg: Option<f64>,
    /// The reading of a magnetic compass: the true azimuth minus the declination; `null` without
    /// a declination.
    magnetic_deg: Option<f64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DeclinationBody {
    /// Degrees, east positive, as the operator entered it.
    deg: f64,
    /// Where the operator took it from; `operator input` when none was written.
    source: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PointingBody {
    satellite: SatelliteBody,
    time: String,
    position: PositionBody,
    azimuth: AzimuthBody,
    magnetic_declination: Option<DeclinationBody>,
    /// Straight-line distance from the station to the satellite, kilometers.
    range_km: f64,
    /// Codes of what the reader should know: `pointing.elements_old`.
    warnings: Vec<&'static str>,
}

/// `GET /api/v1/antenna/pointing`.
pub(crate) async fn current(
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
            "pointing.station_not_registered",
            "Register the station first: the angles depend on where it is.",
        )
    })?;
    let tracked = tracked_satellites(&context);
    let id = query
        .satellite
        .or_else(|| antenna.pointing.target.clone())
        .ok_or_else(|| {
            failure(
                ErrorClass::Conflict,
                "pointing.no_target",
                "No satellite was named and none is selected to point at.",
            )
        })?;
    let satellite: &Tracked = tracked.iter().find(|t| t.id == id).ok_or_else(|| {
        failure(
            ErrorClass::NotFound,
            "pointing.unknown_satellite",
            "No built-in or operator satellite has that identifier.",
        )
    })?;
    let now = SystemTime::now();
    let at = query.at.unwrap_or(now);
    let choice = query.source.unwrap_or(SourceChoice::Auto);
    let warn_days = antenna.orbital_data.warn_days();

    let stored = match (choice, satellite.norad_id, context.orbital()) {
        (SourceChoice::Nominal, _, _) => None,
        (_, Some(norad), Some(services)) => orbital::get(&services.database, norad)
            .await
            .map_err(database_failure)?,
        _ => None,
    };
    let mut warnings = Vec::new();
    let (ecef, position) = match (choice, stored) {
        (SourceChoice::Nominal | SourceChoice::Auto, None) => {
            let longitude = satellite.longitude_deg.ok_or_else(|| {
                failure(
                    ErrorClass::Conflict,
                    "pointing.no_position",
                    "This satellite has no nominal longitude and no orbital elements are stored: \
                     load them on the Orbit page.",
                )
            })?;
            (
                geostationary_ecef_km(longitude),
                PositionBody {
                    source: "nominal",
                    nominal_longitude_deg: Some(longitude),
                    elements: None,
                },
            )
        }
        (SourceChoice::Orbital, None) => {
            return Err(failure(
                ErrorClass::Conflict,
                "pointing.no_orbital_elements",
                "No orbital elements are stored for this satellite.",
            ));
        }
        (_, Some(stored)) => {
            let loaded = propagate_stored(stored, at, now)?;
            let state = age_state(loaded.distance, warn_days);
            if state == swr_satellite::AgeState::Warning {
                warnings.push("pointing.elements_old");
            }
            (
                loaded.state.ecef_km,
                PositionBody {
                    source: "orbital",
                    nominal_longitude_deg: None,
                    elements: Some(ElementsBody {
                        norad_id: loaded.stored.norad_id,
                        epoch: format_time(loaded.epoch),
                        age_seconds: loaded.distance.as_secs(),
                        age_state: state.name(),
                        warn_after_days: warn_days,
                        source: loaded.stored.source,
                        fetched_at: format_time(loaded.stored.fetched_at),
                    }),
                },
            )
        }
    };

    let look = topocentric(&station, ecef);
    let declination = antenna
        .pointing
        .magnetic_declination_deg
        .map(|value| value.0);
    let true_azimuth = look.azimuth_deg();
    let body = PointingBody {
        satellite: SatelliteBody {
            id: satellite.id.clone(),
            name: satellite.name.clone(),
            kind: satellite.kind,
            orbit: satellite.orbit,
            norad_id: satellite.norad_id,
        },
        time: format_time(at),
        position,
        azimuth: AzimuthBody {
            defined: true_azimuth.is_some(),
            true_deg: true_azimuth,
            magnetic_deg: true_azimuth
                .zip(declination)
                .map(|(azimuth, declination)| magnetic_azimuth_deg(azimuth, declination)),
        },
        magnetic_declination: declination.map(|deg| DeclinationBody {
            deg,
            source: antenna
                .pointing
                .magnetic_declination_source
                .clone()
                .unwrap_or_else(|| "operator input".to_owned()),
        }),
        range_km: look.range_km(),
        warnings,
    };
    Ok(json_response(StatusCode::OK, &body))
}
