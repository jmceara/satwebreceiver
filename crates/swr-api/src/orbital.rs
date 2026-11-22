// SPDX-License-Identifier: GPL-3.0-or-later

//! The orbital data resources (task 110): the orbital elements (TLE or OMM) kept for the
//! satellites the station knows, their age, the refresh from the configured sources, the upload of
//! a file and the position of a satellite at a time.
//!
//! **What is tracked.** The satellites with a NORAD catalog number: the built-in profiles
//! (task 109) and the operator's satellites of `antenna.pointing`. Elements of any other object
//! are never stored: a file or a source that carries more is read, and what is not tracked is
//! counted as ignored.
//!
//! **Network.** `POST /api/v1/antenna/orbital/refresh` (and the scheduled refresh of the
//! composition root, [`ApiContext::orbital_refresh_due`] and [`ApiContext::refresh_orbital_data`])
//! fetch only from the sources written in `antenna.orbitalData.sources`, only while
//! `antenna.orbitalData.enabled` is true (it is false by default: `403 orbital.fetch_disabled`,
//! no request made), through the [`Fetcher`] the composition root injected, with a timeout and a
//! size limit, at most [`MAX_REQUESTS`] requests per refresh with a pause between them. A request
//! never carries data about the station. The upload (`POST .../upload`) needs no network.
//!
//! **Age.** Every set of elements is returned with its epoch, its age in seconds from the epoch
//! (not from the fetch), the flag against `antenna.orbitalData.warnAfterDays` (`fresh` or
//! `warning`), its source and when it was fetched. A position is returned with the same age data
//! measured at the requested time.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_core::ErrorClass;
use swr_satellite::{
    ElementsFormat, FetchLimits, Fetcher, InputError, OrbitalElements, Propagator, RejectReason,
    age_state, epoch_age, parse_elements, source_requests,
};
use swr_storage::db::Database;
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::orbital::{self, StoreOutcome, Stored};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the overview.
pub const ORBITAL_PATH: &str = "/api/v1/antenna/orbital";
/// Path of the refresh action.
pub const ORBITAL_REFRESH_PATH: &str = "/api/v1/antenna/orbital/refresh";
/// Path of the upload action.
pub const ORBITAL_UPLOAD_PATH: &str = "/api/v1/antenna/orbital/upload";
/// Path of the elements of one satellite.
pub const ORBITAL_ELEMENTS_PATH: &str = "/api/v1/antenna/orbital/{noradId}";
/// Path of the position of one satellite.
pub const ORBITAL_POSITION_PATH: &str = "/api/v1/antenna/orbital/{noradId}/position";

/// Most requests one refresh makes, whatever the sources and the satellites.
pub const MAX_REQUESTS: usize = 40;
/// Pause between two requests of a refresh.
const REQUEST_PAUSE: Duration = Duration::from_millis(500);
/// How far from the epoch a position is calculated.
const MAX_OFFSET: Duration = Duration::from_hours(9600);
/// Most rejected entries a report lists.
const MAX_REPORTED_REJECTIONS: usize = 20;
/// Wait before the next scheduled attempt after a refresh that stored nothing and had errors.
const RETRY_AFTER_FAILURE: Duration = Duration::from_secs(3_600);

/// What a refresh found, kept for the overview.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RefreshReport {
    /// `manual` (the refresh action) or `scheduled`.
    trigger: &'static str,
    started_at: String,
    finished_at: String,
    requests: usize,
    stored: Vec<StoredItem>,
    ignored: usize,
    errors: Vec<RequestError>,
    rejected: Vec<RejectedItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct StoredItem {
    norad_id: u64,
    source: String,
    /// `inserted`, `replaced`, `refreshed` (same epoch), `keptNewer` (the stored epoch is newer) or
    /// `full` (the table is full).
    outcome: &'static str,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RequestError {
    source: String,
    norad_id: Option<u64>,
    code: &'static str,
    detail: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct RejectedItem {
    position: usize,
    label: Option<String>,
    code: &'static str,
    detail: String,
}

#[derive(Debug)]
struct Progress {
    /// The last report.
    last: Option<RefreshReport>,
    /// When the last attempt ended (a restart starts from the newest fetch in the store).
    last_attempt: Option<SystemTime>,
    /// Whether the last attempt stored something or had nothing to do.
    last_failed: bool,
}

/// The store, the injected HTTP client and the state of the refresh, for the resources.
#[derive(Clone)]
pub(crate) struct OrbitalServices {
    pub(crate) database: Database,
    pub(crate) fetcher: Option<Arc<dyn Fetcher>>,
    progress: Arc<Mutex<Progress>>,
    running: Arc<AtomicBool>,
}

impl OrbitalServices {
    pub(crate) fn new(database: Database, fetcher: Option<Arc<dyn Fetcher>>) -> Self {
        Self {
            database,
            fetcher,
            progress: Arc::new(Mutex::new(Progress {
                last: None,
                last_attempt: None,
                last_failed: false,
            })),
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    fn progress(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Releases the running flag when the refresh ends, whatever way.
struct RunGuard(Arc<AtomicBool>);

impl Drop for RunGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn services(context: &ApiContext) -> Result<&OrbitalServices, ApiFailure> {
    context
        .orbital()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(class: ErrorClass, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("orbital", code, class, message))
}

fn parse_norad(text: &str) -> Result<u64, ApiFailure> {
    text.parse::<u64>()
        .ok()
        .filter(|id| (1..=999_999_999).contains(id))
        .ok_or_else(|| {
            failure(
                ErrorClass::NotFound,
                "orbital.not_found",
                "There are no orbital elements for that catalog number.",
            )
        })
}

// ---- what is tracked -------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct Tracked {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) kind: &'static str,
    pub(crate) orbit: &'static str,
    pub(crate) norad_id: Option<u64>,
    /// Nominal longitude of a geostationary satellite, degrees east: the verified value of a
    /// built-in profile or the operator's.
    pub(crate) longitude_deg: Option<f64>,
    /// The polarizations of the transmissions of a built-in profile (`horizontal`, `vertical`,
    /// `rightHandCircular`, `leftHandCircular`); empty when the profile is the operator's, which
    /// does not state one.
    pub(crate) polarizations: Vec<&'static str>,
}

pub(crate) fn tracked_satellites(context: &ApiContext) -> Vec<Tracked> {
    let mut tracked = Vec::new();
    if let Some(satellites) = context.satellites() {
        for profile in satellites.catalog().profiles() {
            tracked.push(Tracked {
                id: profile.id.clone(),
                name: profile.name.clone(),
                kind: "builtin",
                orbit: match profile.orbit {
                    swr_satellite::Orbit::Geostationary { .. } => "geostationary",
                    swr_satellite::Orbit::Other { .. } => "other",
                },
                norad_id: profile.norad_id.as_ref().map(|n| u64::from(n.value)),
                polarizations: profile
                    .transmissions
                    .iter()
                    .map(|t| match t.polarization {
                        swr_satellite::Polarization::Horizontal => "horizontal",
                        swr_satellite::Polarization::Vertical => "vertical",
                        swr_satellite::Polarization::RightHandCircular => "rightHandCircular",
                        swr_satellite::Polarization::LeftHandCircular => "leftHandCircular",
                    })
                    .collect(),
                longitude_deg: match &profile.orbit {
                    swr_satellite::Orbit::Geostationary { longitude_degrees } => {
                        Some(longitude_degrees.value)
                    }
                    swr_satellite::Orbit::Other { .. } => None,
                },
            });
        }
    }
    if let Ok(manager) = crate::config::manager(context) {
        let snapshot = manager.snapshot();
        for satellite in &snapshot.settings().antenna.pointing.satellites {
            if tracked.iter().any(|t| t.id == satellite.id) {
                continue;
            }
            tracked.push(Tracked {
                id: satellite.id.clone(),
                name: satellite.name.clone(),
                kind: "operator",
                orbit: if satellite.orbit == "geostationary" {
                    "geostationary"
                } else {
                    "other"
                },
                norad_id: satellite.norad_id,
                longitude_deg: satellite.longitude_degrees.map(|longitude| longitude.0),
                polarizations: Vec::new(),
            });
        }
    }
    tracked
}

fn tracked_norads(tracked: &[Tracked]) -> Vec<u64> {
    let mut ids: Vec<u64> = tracked.iter().filter_map(|t| t.norad_id).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn settings_of(context: &ApiContext) -> swr_config::OrbitalData {
    crate::config::manager(context)
        .map(|manager| manager.snapshot().settings().antenna.orbital_data.clone())
        .unwrap_or_default()
}

// ---- bodies ----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ElementsBody {
    norad_id: u64,
    name: Option<String>,
    /// `true` when the stored text still passes the checks; otherwise `problem` says why and the
    /// values below are absent.
    valid: bool,
    problem: Option<&'static str>,
    epoch: Option<String>,
    /// Seconds from the epoch to now (0 when the epoch is not in the past).
    age_seconds: Option<u64>,
    /// `fresh` or `warning`, against `warnAfterDays`.
    age_state: Option<&'static str>,
    warn_after_days: u64,
    format: String,
    /// Identifier of the source, or `upload`.
    source: String,
    fetched_at: String,
    fetched_age_seconds: u64,
    geosynchronous: Option<bool>,
    inclination_deg: Option<f64>,
    eccentricity: Option<f64>,
    mean_motion_rev_per_day: Option<f64>,
    /// The text as stored.
    raw: String,
}

fn elements_body(stored: &Stored, warn_days: u64, now: SystemTime) -> ElementsBody {
    let parsed = ElementsFormat::parse(&stored.format)
        .ok_or(RejectReason::Malformed("unknown format".to_owned()))
        .and_then(|format| OrbitalElements::from_stored(format, &stored.data, now));
    let (valid, problem, details) = match &parsed {
        Ok(elements) => (true, None, Some(elements)),
        Err(reason) => (false, Some(reason.code()), None),
    };
    let age = details.map(|e| epoch_age(e.epoch(), now));
    ElementsBody {
        norad_id: stored.norad_id,
        name: stored.name.clone(),
        valid,
        problem,
        epoch: details.map(|e| format_time(e.epoch())),
        age_seconds: age.map(|a| a.as_secs()),
        age_state: age.map(|a| age_state(a, warn_days).name()),
        warn_after_days: warn_days,
        format: stored.format.clone(),
        source: stored.source.clone(),
        fetched_at: format_time(stored.fetched_at),
        fetched_age_seconds: epoch_age(stored.fetched_at, now).as_secs(),
        geosynchronous: details.map(OrbitalElements::is_geosynchronous),
        inclination_deg: details.map(OrbitalElements::inclination_deg),
        eccentricity: details.map(OrbitalElements::eccentricity),
        mean_motion_rev_per_day: details.map(OrbitalElements::mean_motion_rev_per_day),
        raw: stored.data.clone(),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody {
    id: String,
    name: String,
    /// `builtin` or `operator`.
    kind: &'static str,
    /// `geostationary` or `other`.
    orbit: &'static str,
    norad_id: Option<u64>,
    elements: Option<ElementsBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourceBody {
    id: String,
    name: String,
    url: String,
    format: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FetchBody {
    /// The `enabled` option: the operator allows the network fetch.
    enabled: bool,
    /// Whether this build has an HTTP client for it.
    available: bool,
    refresh_hours: u64,
    warn_after_days: u64,
    sources: Vec<SourceBody>,
    running: bool,
    last_refresh: Option<RefreshReport>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OverviewBody {
    fetch: FetchBody,
    satellites: Vec<SatelliteBody>,
    /// Stored sets of satellites that are no longer tracked (the catalog number is not in any
    /// profile or operator satellite).
    other: Vec<ElementsBody>,
}

/// `GET /api/v1/antenna/orbital`: the fetch settings and state, and for every tracked satellite
/// its elements with their age.
pub(crate) async fn overview(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let settings = settings_of(&context);
    let stored = orbital::list(&services.database)
        .await
        .map_err(database_failure)?;
    let now = SystemTime::now();
    let warn = settings.warn_days();
    let tracked = tracked_satellites(&context);
    let satellites = tracked
        .iter()
        .map(|t| SatelliteBody {
            id: t.id.clone(),
            name: t.name.clone(),
            kind: t.kind,
            orbit: t.orbit,
            norad_id: t.norad_id,
            elements: t
                .norad_id
                .and_then(|id| stored.iter().find(|s| s.norad_id == id))
                .map(|s| elements_body(s, warn, now)),
        })
        .collect();
    let known = tracked_norads(&tracked);
    let other = stored
        .iter()
        .filter(|s| !known.contains(&s.norad_id))
        .map(|s| elements_body(s, warn, now))
        .collect();
    let (last_refresh, running) = {
        let progress = services.progress();
        (
            progress.last.clone(),
            services.running.load(Ordering::Acquire),
        )
    };
    let body = OverviewBody {
        fetch: FetchBody {
            enabled: settings.fetch_enabled(),
            available: services.fetcher.is_some(),
            refresh_hours: settings.refresh_interval_hours(),
            warn_after_days: warn,
            sources: settings
                .effective_sources()
                .into_iter()
                .map(|s| SourceBody {
                    id: s.id,
                    name: s.name,
                    url: s.url,
                    format: s.format,
                })
                .collect(),
            running,
            last_refresh,
        },
        satellites,
        other,
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// `GET /api/v1/antenna/orbital/{noradId}`: the stored elements; `404 orbital.not_found`.
pub(crate) async fn elements(
    State(context): State<ApiContext>,
    Path(norad): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_norad(&norad)?;
    let stored = orbital::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)?;
    let warn = settings_of(&context).warn_days();
    Ok(json_response(
        StatusCode::OK,
        &elements_body(&stored, warn, SystemTime::now()),
    ))
}

fn not_found() -> ApiFailure {
    failure(
        ErrorClass::NotFound,
        "orbital.not_found",
        "There are no orbital elements for that catalog number.",
    )
}

/// `DELETE /api/v1/antenna/orbital/{noradId}`: removes the stored elements; `404`.
pub(crate) async fn remove(
    State(context): State<ApiContext>,
    Path(norad): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_norad(&norad)?;
    if orbital::delete(&services.database, id)
        .await
        .map_err(database_failure)?
    {
        Ok(json_response(
            StatusCode::OK,
            &serde_json::json!({ "noradId": id }),
        ))
    } else {
        Err(not_found())
    }
}

// ---- position --------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_field_names)] // The JSON names of the API contract.
struct Vector3 {
    x_km: f64,
    y_km: f64,
    z_km: f64,
}

impl From<[f64; 3]> for Vector3 {
    fn from(v: [f64; 3]) -> Self {
        Self {
            x_km: v[0],
            y_km: v[1],
            z_km: v[2],
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PositionBody {
    norad_id: u64,
    name: Option<String>,
    /// The instant the position is for.
    time: String,
    /// The epoch of the elements the position comes from, always shown with it.
    epoch: String,
    /// Seconds from the epoch to `time` (negative before it).
    offset_seconds: f64,
    /// `fresh` or `warning`: the distance from the epoch against `warnAfterDays`.
    age_state: &'static str,
    warn_after_days: u64,
    source: String,
    fetched_at: String,
    /// TEME inertial frame.
    eci: Vector3,
    eci_velocity_km_s: Vector3,
    /// Earth-fixed frame (WGS84, UT1 taken as UTC, no polar motion).
    ecef: Vector3,
    latitude_deg: f64,
    longitude_deg: f64,
    altitude_km: f64,
}

/// Decodes the percent escapes of a query value (`%3A` for the colons of a time, which a browser
/// writes that way); `None` for a malformed escape or bytes that are not UTF-8. `+` stays a plus.
pub(crate) fn percent_decode(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let pair = bytes.get(index + 1..index + 3)?;
            let text = std::str::from_utf8(pair).ok()?;
            out.push(u8::from_str_radix(text, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn query_at(raw: Option<&str>) -> Result<Option<SystemTime>, ApiFailure> {
    let invalid = || {
        failure(
            ErrorClass::InvalidInput,
            "orbital.invalid_time",
            "`at` must be a UTC time like 2026-11-19T12:00:00Z.",
        )
    };
    let Some(raw) = raw.filter(|q| !q.is_empty()) else {
        return Ok(None);
    };
    let mut at = None;
    for pair in raw.split('&') {
        match pair.split_once('=') {
            Some(("at", value)) => {
                let value = percent_decode(value).ok_or_else(invalid)?;
                at = Some(parse_utc_timestamp(&value).ok_or_else(invalid)?);
            }
            _ => return Err(invalid()),
        }
    }
    Ok(at)
}

/// Stored elements, read again, with the state they give at one instant.
pub(crate) struct Loaded {
    pub(crate) stored: Stored,
    pub(crate) epoch: SystemTime,
    /// How far the instant is from the epoch.
    pub(crate) distance: Duration,
    pub(crate) state: swr_satellite::State,
}

/// Reads the stored text again (it must still pass the checks against `now`) and propagates it to
/// `at`; refuses an instant more than [`MAX_OFFSET`] from the epoch.
pub(crate) fn propagate_stored(
    stored: Stored,
    at: SystemTime,
    now: SystemTime,
) -> Result<Loaded, ApiFailure> {
    let unreadable = |reason: RejectReason| {
        failure(
            ErrorClass::Conflict,
            "orbital.elements_unreadable",
            &format!("The stored elements cannot be used: {}.", reason.detail()),
        )
    };
    let format = ElementsFormat::parse(&stored.format)
        .ok_or_else(|| unreadable(RejectReason::Malformed("unknown format".to_owned())))?;
    let elements = OrbitalElements::from_stored(format, &stored.data, now).map_err(unreadable)?;
    let epoch = elements.epoch();
    let distance = at
        .duration_since(epoch)
        .unwrap_or_else(|before| before.duration());
    if distance > MAX_OFFSET {
        return Err(failure(
            ErrorClass::InvalidInput,
            "orbital.time_out_of_range",
            "The time is more than 400 days from the epoch of the elements.",
        ));
    }
    // The propagator's own text stays in the log (task 119): the answer is a fixed message.
    let propagation = |error: swr_satellite::PropagationError| {
        swr_logging::network!(info, error = %error, "orbital propagation failed");
        failure(
            ErrorClass::Conflict,
            "orbital.propagation_failed",
            "The position cannot be calculated from the stored orbital elements at that time.",
        )
    };
    let state = Propagator::new(&elements)
        .map_err(propagation)?
        .at(at)
        .map_err(propagation)?;
    Ok(Loaded {
        stored,
        epoch,
        distance,
        state,
    })
}

/// `GET /api/v1/antenna/orbital/{noradId}/position?at=<UTC time>`: the position at `at` (now when
/// absent), with the epoch, the offset from it and the age flag.
pub(crate) async fn position(
    State(context): State<ApiContext>,
    Path(norad): Path<String>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_norad(&norad)?;
    let at = query_at(query.as_deref())?.unwrap_or_else(SystemTime::now);
    let stored = orbital::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)?;
    let now = SystemTime::now();
    let loaded = propagate_stored(stored, at, now)?;
    let Loaded {
        stored,
        epoch,
        distance,
        state,
    } = loaded;
    let warn = settings_of(&context).warn_days();
    let offset = at.duration_since(epoch).map_or_else(
        |before| -before.duration().as_secs_f64(),
        |after| after.as_secs_f64(),
    );
    let body = PositionBody {
        norad_id: id,
        name: stored.name,
        time: format_time(at),
        epoch: format_time(epoch),
        offset_seconds: offset,
        age_state: age_state(distance, warn).name(),
        warn_after_days: warn,
        source: stored.source,
        fetched_at: format_time(stored.fetched_at),
        eci: state.eci_km.into(),
        eci_velocity_km_s: state.eci_velocity_km_s.into(),
        ecef: state.ecef_km.into(),
        latitude_deg: state.geodetic.latitude_deg,
        longitude_deg: state.geodetic.longitude_deg,
        altitude_km: state.geodetic.altitude_km,
    };
    Ok(json_response(StatusCode::OK, &body))
}

// ---- upload ----------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct UploadRequest {
    /// `tle` or `omm-json`.
    format: String,
    /// The text of the file.
    text: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UploadBody {
    stored: Vec<StoredItem>,
    /// Entries read but not tracked (no profile or operator satellite has that catalog number).
    ignored: usize,
    rejected: Vec<RejectedItem>,
}

fn input_failure(error: &InputError) -> ApiFailure {
    let (class, message) = match error {
        InputError::TooLarge => (ErrorClass::ResourceLimitExceeded, "The file is too large."),
        InputError::TooMany => (
            ErrorClass::ResourceLimitExceeded,
            "The file holds too many entries.",
        ),
        InputError::NotJson => (
            ErrorClass::InvalidInput,
            "The text is not an OMM JSON object or list.",
        ),
        InputError::NoElements => (
            ErrorClass::InvalidInput,
            "The text holds no orbital elements.",
        ),
    };
    failure(class, error.code(), message)
}

fn outcome_name(outcome: StoreOutcome) -> &'static str {
    match outcome {
        StoreOutcome::Inserted => "inserted",
        StoreOutcome::Replaced => "replaced",
        StoreOutcome::Refreshed => "refreshed",
        StoreOutcome::KeptNewer => "keptNewer",
        StoreOutcome::Full => "full",
    }
}

fn rejected_items(report: &swr_satellite::ParseReport) -> Vec<RejectedItem> {
    report
        .rejected
        .iter()
        .take(MAX_REPORTED_REJECTIONS)
        .map(|r| RejectedItem {
            position: r.position,
            label: r.label.clone(),
            code: r.reason.code(),
            detail: r.reason.detail(),
        })
        .collect()
}

/// Stores the accepted entries that are tracked; returns what was stored and how many were not
/// tracked.
async fn store_accepted(
    database: &Database,
    report: &swr_satellite::ParseReport,
    norads: &[u64],
    source: &str,
    now: SystemTime,
) -> Result<(Vec<StoredItem>, usize), swr_storage::db::DbError> {
    let mut stored = Vec::new();
    let mut ignored = 0;
    for entry in &report.accepted {
        let id = entry.elements.norad_id();
        if !norads.contains(&id) {
            ignored += 1;
            continue;
        }
        let outcome = orbital::store(
            database,
            Stored {
                norad_id: id,
                name: entry.elements.name().map(str::to_owned),
                epoch: entry.elements.epoch(),
                format: entry.elements.format().name().to_owned(),
                data: entry.raw.clone(),
                source: source.to_owned(),
                fetched_at: now,
            },
        )
        .await?;
        stored.push(StoredItem {
            norad_id: id,
            source: source.to_owned(),
            outcome: outcome_name(outcome),
        });
    }
    Ok((stored, ignored))
}

/// `POST /api/v1/antenna/orbital/upload` with `{"format": "tle" | "omm-json", "text": "..."}`: reads
/// a file the operator sends, validates every entry and stores the tracked ones with the source
/// `upload`. Needs no network. One bad entry never hides the good ones: they are listed as
/// `rejected`; a text with no readable entry at all is `422`.
pub(crate) async fn upload(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<UploadRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let format = ElementsFormat::parse(&request.format).ok_or_else(|| {
        failure(
            ErrorClass::InvalidInput,
            "orbital.unknown_format",
            "`format` must be `tle` or `omm-json`.",
        )
    })?;
    let now = SystemTime::now();
    let report = parse_elements(format, &request.text, now).map_err(|e| input_failure(&e))?;
    let norads = tracked_norads(&tracked_satellites(&context));
    let (stored, ignored) = store_accepted(&services.database, &report, &norads, "upload", now)
        .await
        .map_err(database_failure)?;
    let body = UploadBody {
        stored,
        ignored,
        rejected: rejected_items(&report),
    };
    Ok(json_response(StatusCode::OK, &body))
}

// ---- refresh ---------------------------------------------------------------------------------

/// `POST /api/v1/antenna/orbital/refresh`: fetches the tracked satellites from the configured
/// sources now. `403 orbital.fetch_disabled` while the option is off (nothing is requested),
/// `422 orbital.fetch_unavailable` when this build has no HTTP client, `409 orbital.refresh_running` while one is running.
pub(crate) async fn refresh(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let report = context.refresh_orbital_data("manual").await?;
    Ok(json_response(StatusCode::OK, &report))
}

impl ApiContext {
    /// Whether the scheduled refresh should run now: the fetch is allowed and available, none is
    /// running, and the refresh interval has passed since the last attempt (since the newest fetch
    /// in the store after a restart; at once when nothing was ever fetched). After an attempt that
    /// stored nothing and failed, the next one waits at most an hour.
    pub async fn orbital_refresh_due(&self) -> bool {
        let Some(services) = self.orbital() else {
            return false;
        };
        let settings = settings_of(self);
        if !settings.fetch_enabled()
            || services.fetcher.is_none()
            || services.running.load(Ordering::Acquire)
        {
            return false;
        }
        let now = SystemTime::now();
        let interval = Duration::from_secs(settings.refresh_interval_hours() * 3_600);
        let (attempt, failed) = {
            let progress = services.progress();
            (progress.last_attempt, progress.last_failed)
        };
        let last = match attempt {
            Some(time) => Some(time),
            None => orbital::list(&services.database)
                .await
                .ok()
                .and_then(|sets| sets.iter().map(|s| s.fetched_at).max()),
        };
        let wait = if failed {
            interval.min(RETRY_AFTER_FAILURE)
        } else {
            interval
        };
        last.is_none_or(|time| epoch_age(time, now) >= wait)
    }

    /// Fetches the tracked satellites from the configured sources and stores what passes the
    /// checks; `trigger` is `manual` or `scheduled`. The report is kept for the overview.
    ///
    /// # Errors
    ///
    /// The refusal (disabled, no client, already running) or a database failure.
    pub async fn refresh_orbital_data(
        &self,
        trigger: &'static str,
    ) -> Result<serde_json::Value, ApiFailure> {
        let report = self.refresh_inner(trigger).await?;
        serde_json::to_value(&report).map_err(|_| ApiFailure::api(ApiError::MalformedBody))
    }

    #[allow(clippy::too_many_lines)] // One linear sequence; splitting it would scatter the steps.
    async fn refresh_inner(&self, trigger: &'static str) -> Result<RefreshReport, ApiFailure> {
        let services = services(self)?.clone();
        let settings = settings_of(self);
        if !settings.fetch_enabled() {
            return Err(failure(
                ErrorClass::NotPermitted,
                "orbital.fetch_disabled",
                "Fetching orbital data from the network is turned off.",
            ));
        }
        let Some(fetcher) = services.fetcher.clone() else {
            return Err(failure(
                ErrorClass::Unsupported,
                "orbital.fetch_unavailable",
                "This build has no HTTP client for orbital data.",
            ));
        };
        if services
            .running
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(failure(
                ErrorClass::Conflict,
                "orbital.refresh_running",
                "A refresh is already running.",
            ));
        }
        let _guard = RunGuard(Arc::clone(&services.running));
        let started = SystemTime::now();
        let norads = tracked_norads(&tracked_satellites(self));
        let mut report = RefreshReport {
            trigger,
            started_at: format_time(started),
            finished_at: String::new(),
            requests: 0,
            stored: Vec::new(),
            ignored: 0,
            errors: Vec::new(),
            rejected: Vec::new(),
        };
        let limits = FetchLimits::default();
        'sources: for source in settings.effective_sources() {
            let Some(format) = ElementsFormat::parse(&source.format) else {
                continue;
            };
            for request in source_requests(&source, &norads) {
                if report.requests >= MAX_REQUESTS {
                    break 'sources;
                }
                if report.requests > 0 {
                    tokio::time::sleep(REQUEST_PAUSE).await;
                }
                report.requests += 1;
                let client = Arc::clone(&fetcher);
                let url = request.url.clone();
                let answer = tokio::task::spawn_blocking(move || client.get(&url, limits))
                    .await
                    .unwrap_or_else(|_| {
                        Err(swr_satellite::FetchError::Network(
                            "the request task failed".to_owned(),
                        ))
                    });
                let text = match answer {
                    Ok(text) => text,
                    Err(error) => {
                        report.errors.push(RequestError {
                            source: source.id.clone(),
                            norad_id: request.norad_id,
                            code: error.code(),
                            detail: error.detail(),
                        });
                        continue;
                    }
                };
                let now = SystemTime::now();
                match parse_elements(format, &text, now) {
                    Ok(parsed) => {
                        let (stored, ignored) =
                            store_accepted(&services.database, &parsed, &norads, &source.id, now)
                                .await
                                .map_err(database_failure)?;
                        report.stored.extend(stored);
                        report.ignored += ignored;
                        let room = MAX_REPORTED_REJECTIONS.saturating_sub(report.rejected.len());
                        report
                            .rejected
                            .extend(rejected_items(&parsed).into_iter().take(room));
                    }
                    Err(error) => report.errors.push(RequestError {
                        source: source.id.clone(),
                        norad_id: request.norad_id,
                        code: error.code(),
                        detail: format!("the answer holds no usable elements ({})", error.code()),
                    }),
                }
            }
        }
        let finished = SystemTime::now();
        report.finished_at = format_time(finished);
        let failed = report.stored.is_empty() && !report.errors.is_empty();
        {
            let mut progress = services.progress();
            progress.last = Some(report.clone());
            progress.last_attempt = Some(finished);
            progress.last_failed = failed;
        }
        Ok(report)
    }
}
