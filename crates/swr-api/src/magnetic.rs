// SPDX-License-Identifier: GPL-3.0-or-later

//! The World Magnetic Model of the station (owner review 2026-11-21): the coefficient file kept in
//! `<data>/magnetic/WMM.COF`, its state, and the update an operator asks for. The pointing uses it
//! for the magnetic declination when the configuration has none
//! (`docs/modules/swr-api.md#magnetic-model`).
//!
//! The update downloads the archive NOAA/NCEI publishes ([`WMM_SOURCE_URL`]) through the HTTP
//! client the composition root injected, only when asked, with a deadline and a size limit; the
//! file is checked (it must read as a model) before it replaces the kept one, written to a
//! temporary name and renamed.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::ErrorClass;
use swr_satellite::{
    FetchLimits, Fetcher, MAX_ARCHIVE_BYTES, WMM_SOURCE_URL, WmmModel, decimal_year, extract_cof,
};

use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the state of the magnetic model.
pub const MAGNETIC_MODEL_PATH: &str = "/api/v1/antenna/magnetic-model";
/// Path of the update of the magnetic model.
pub const MAGNETIC_MODEL_UPDATE_PATH: &str = "/api/v1/antenna/magnetic-model/update";
/// Name of the kept coefficient file.
pub const MAGNETIC_MODEL_FILE: &str = "WMM.COF";
/// Longest an update may take.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(60);

fn failure(class: ErrorClass, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("pointing", code, class, message))
}

/// A model in use and when its file was written.
#[derive(Debug, Clone)]
struct Loaded {
    model: Arc<WmmModel>,
    updated_at: Option<SystemTime>,
}

/// The magnetic model of the station.
pub struct MagneticServices {
    directory: PathBuf,
    fetcher: Option<Arc<dyn Fetcher>>,
    loaded: RwLock<Option<Loaded>>,
    updating: AtomicBool,
}

impl std::fmt::Debug for MagneticServices {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MagneticServices")
            .field("directory", &self.directory)
            .finish_non_exhaustive()
    }
}

impl MagneticServices {
    /// The model kept in `directory`, read now when there is one, and the client of the update.
    /// A file that does not read as a model is ignored and logged: the station runs without one.
    #[must_use]
    pub fn open(directory: PathBuf, fetcher: Option<Arc<dyn Fetcher>>) -> Self {
        let path = directory.join(MAGNETIC_MODEL_FILE);
        let loaded = match std::fs::read_to_string(&path) {
            Ok(text) => match WmmModel::parse(&text) {
                Ok(model) => Some(Loaded {
                    model: Arc::new(model),
                    updated_at: std::fs::metadata(&path).and_then(|m| m.modified()).ok(),
                }),
                Err(error) => {
                    swr_logging::satellite!(
                        warn,
                        code = error.code(),
                        "the kept magnetic model is not valid and is not used"
                    );
                    None
                }
            },
            Err(_) => None,
        };
        Self {
            directory,
            fetcher,
            loaded: RwLock::new(loaded),
            updating: AtomicBool::new(false),
        }
    }

    fn current(&self) -> Option<Loaded> {
        self.loaded
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The model in use, if any.
    #[must_use]
    pub fn model(&self) -> Option<Arc<WmmModel>> {
        self.current().map(|loaded| loaded.model)
    }
}

/// The declination the pointing uses when the configuration has none: the model's at the station
/// and `time`, with the text of its source. `None` without a model or outside its validity.
pub(crate) fn model_declination(
    context: &ApiContext,
    latitude_deg: f64,
    longitude_deg: f64,
    height_m: f64,
    time: SystemTime,
) -> Option<(f64, String)> {
    let model = context.magnetic()?.model()?;
    let deg = model.declination_deg(
        latitude_deg,
        longitude_deg,
        height_m / 1000.0,
        decimal_year(time),
    )?;
    Some((deg, format!("{} (model)", model.name())))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ModelBody {
    /// `available` (in use), `expired` (kept, past its validity: not used) or `missing`.
    state: &'static str,
    name: Option<String>,
    /// Decimal years.
    epoch: Option<f64>,
    valid_until: Option<f64>,
    release: Option<String>,
    /// When the kept file was written.
    updated_at: Option<String>,
    /// Where an update downloads from.
    source: &'static str,
    /// Whether this build can download (it has an HTTP client).
    can_update: bool,
}

fn body(services: &MagneticServices) -> ModelBody {
    let loaded = services.current();
    let now = decimal_year(SystemTime::now());
    let state = match &loaded {
        None => "missing",
        Some(l) if l.model.covers(now) => "available",
        Some(_) => "expired",
    };
    ModelBody {
        state,
        name: loaded.as_ref().map(|l| l.model.name().to_owned()),
        epoch: loaded.as_ref().map(|l| l.model.epoch()),
        valid_until: loaded.as_ref().map(|l| l.model.valid_until()),
        release: loaded.as_ref().map(|l| l.model.release().to_owned()),
        updated_at: loaded.as_ref().and_then(|l| l.updated_at).map(format_time),
        source: WMM_SOURCE_URL,
        can_update: services.fetcher.is_some(),
    }
}

fn services(context: &ApiContext) -> Result<&MagneticServices, ApiFailure> {
    context.magnetic().ok_or_else(|| {
        failure(
            ErrorClass::NotImplemented,
            "pointing.magnetic_model_unavailable",
            "The magnetic model is not available in this configuration.",
        )
    })
}

/// `GET /api/v1/antenna/magnetic-model`.
pub(crate) async fn get(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    Ok(json_response(StatusCode::OK, &body(services(&context)?)))
}

struct Running<'a>(&'a AtomicBool);

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// `POST /api/v1/antenna/magnetic-model/update`: downloads the archive, takes the coefficient file
/// out, checks it and keeps it.
pub(crate) async fn update(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let Some(fetcher) = services.fetcher.clone() else {
        return Err(failure(
            ErrorClass::Unsupported,
            "pointing.magnetic_update_unavailable",
            "This build has no HTTP client to download the magnetic model.",
        ));
    };
    if services
        .updating
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return Err(failure(
            ErrorClass::Conflict,
            "pointing.magnetic_update_running",
            "An update of the magnetic model is already running.",
        ));
    }
    let _running = Running(&services.updating);
    let limits = FetchLimits {
        max_bytes: MAX_ARCHIVE_BYTES,
        timeout: UPDATE_TIMEOUT,
    };
    let archive = tokio::task::spawn_blocking(move || fetcher.get_bytes(WMM_SOURCE_URL, limits))
        .await
        .unwrap_or_else(|_| {
            Err(swr_satellite::FetchError::Network(
                "the request task failed".to_owned(),
            ))
        })
        .map_err(|error| {
            swr_logging::network!(
                warn,
                code = error.code(),
                detail = error.detail().as_str(),
                "the magnetic model download failed"
            );
            failure(
                ErrorClass::TemporarilyUnavailable,
                "pointing.magnetic_download_failed",
                &format!(
                    "The magnetic model could not be downloaded: {}.",
                    error.detail()
                ),
            )
        })?;
    let text = extract_cof(&archive)
        .map_err(|error| failure(ErrorClass::InvalidInput, error.code(), &error.to_string()))?;
    let model = WmmModel::parse(&text)
        .map_err(|error| failure(ErrorClass::InvalidInput, error.code(), &error.to_string()))?;
    let directory = services.directory.clone();
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        swr_core::permissions::create_data_dirs(&directory)?;
        let temporary = directory.join(format!("{MAGNETIC_MODEL_FILE}.part"));
        std::fs::write(&temporary, text.as_bytes())?;
        std::fs::rename(&temporary, directory.join(MAGNETIC_MODEL_FILE))
    })
    .await
    .map_err(|_| std::io::Error::other("the write task failed"))
    .and_then(|result| result);
    if written.is_err() {
        return Err(failure(
            ErrorClass::Internal,
            "pointing.magnetic_model_not_saved",
            "The magnetic model could not be saved in the data directory.",
        ));
    }
    swr_logging::satellite!(
        info,
        name = model.name(),
        epoch = model.epoch(),
        "magnetic model updated"
    );
    *services
        .loaded
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Loaded {
        model: Arc::new(model),
        updated_at: Some(SystemTime::now()),
    });
    Ok(json_response(StatusCode::OK, &body(services)))
}
