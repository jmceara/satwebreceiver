// SPDX-License-Identifier: GPL-3.0-or-later

//! The World Magnetic Model of the station (owner review 2026-11-21): its state, the update an
//! operator asks for (through a fake client: the tests never reach the network), the kept file
//! read again at the next start, and the declination the pointing takes from it when the
//! configuration has none, named as a model.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, MAGNETIC_MODEL_FILE,
    MAGNETIC_MODEL_PATH, MAGNETIC_MODEL_UPDATE_PATH, POINTING_PATH, SystemStatus, router,
};
use swr_config::{ConfigManager, Real, Settings, Station};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_satellite::{Catalog, FetchError, FetchLimits, Fetcher, SatelliteManager, WMM_SOURCE_URL};
use tower::ServiceExt;

/// A tilted dipole valid from 2025.0: on the equator the declination is atan2(-h11 cos λ, 30000).
const MODEL: &str = "    2025.0            TEST-WMM     01/01/2025\n\
    \x20 1  0  -30000.0       0.0        0.0        0.0\n\
    \x20 1  1       0.0    5000.0        0.0        0.0\n\
    999999999999999999999999999999999999999999999999\n";

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// Answers the archive it holds and records the addresses asked.
struct FakeFetcher {
    answer: Result<Vec<u8>, FetchError>,
    asked: Mutex<Vec<String>>,
}

impl Fetcher for FakeFetcher {
    fn get(&self, _url: &str, _limits: FetchLimits) -> Result<String, FetchError> {
        Err(FetchError::NotText)
    }

    fn get_bytes(&self, url: &str, _limits: FetchLimits) -> Result<Vec<u8>, FetchError> {
        self.asked.lock().unwrap().push(url.to_owned());
        self.answer.clone()
    }
}

/// A zip archive holding `content` stored under `name`.
fn zip(name: &str, content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len()).unwrap();
    let name_len = u16::try_from(name.len()).unwrap();
    let mut out = Vec::new();
    out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 10, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(content);
    let directory = u32::try_from(out.len()).unwrap();
    out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 10, 0, 10, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&[0; 8]);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&name_len.to_le_bytes());
    out.extend_from_slice(&[0; 12]);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(name.as_bytes());
    let length = u32::try_from(out.len()).unwrap() - directory;
    out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&directory.to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    out
}

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    )
}

fn app(
    directory: &std::path::Path,
    fetcher: Option<Arc<FakeFetcher>>,
    settings: impl FnOnce(&mut Settings),
) -> Router {
    let mut value = Settings::default();
    settings(&mut value);
    let config = Arc::new(ConfigManager::new(value, EventBus::new()));
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_config(ConfigServices::new(config, None))
    .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin())))
    .with_magnetic(
        directory.to_path_buf(),
        fetcher.map(|f| f as Arc<dyn Fetcher>),
    );
    router(context)
}

async fn send(app: &Router, method: Method, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn equator(s: &mut Settings) {
    s.antenna.station = Station {
        latitude: Some(Real(0.0)),
        longitude: Some(Real(-60.0)),
        ..Station::default()
    };
}

#[tokio::test]
async fn an_update_downloads_checks_and_keeps_the_model() {
    let dir = tempfile::tempdir().unwrap();
    let fetcher = Arc::new(FakeFetcher {
        answer: Ok(zip("WMM2025COF/WMM.COF", MODEL.as_bytes())),
        asked: Mutex::new(Vec::new()),
    });
    let station = app(dir.path(), Some(Arc::clone(&fetcher)), equator);
    let (status, body) = send(&station, Method::GET, MAGNETIC_MODEL_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "missing");
    assert_eq!(body["canUpdate"], true);
    assert_eq!(body["source"], WMM_SOURCE_URL);

    let (status, body) = send(&station, Method::POST, MAGNETIC_MODEL_UPDATE_PATH).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["state"], "available");
    assert_eq!(body["name"], "TEST-WMM");
    assert_eq!(body["epoch"], 2025.0);
    assert_eq!(body["validUntil"], 2030.0);
    assert!(body["updatedAt"].is_string());
    assert_eq!(
        *fetcher.asked.lock().unwrap(),
        vec![WMM_SOURCE_URL.to_owned()]
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join(MAGNETIC_MODEL_FILE)).unwrap(),
        MODEL
    );

    // The next start reads the kept file.
    let again = app_without_client(dir.path());
    let (_, body) = send(&again, Method::GET, MAGNETIC_MODEL_PATH).await;
    assert_eq!(body["state"], "available");
    assert_eq!(body["canUpdate"], false);
}

fn app_without_client(directory: &std::path::Path) -> Router {
    app(directory, None, equator)
}

#[tokio::test]
async fn the_pointing_takes_the_declination_of_the_model_when_none_is_configured() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(MAGNETIC_MODEL_FILE), MODEL).unwrap();
    let station = app(dir.path(), None, equator);
    let (status, body) = send(
        &station,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // At longitude -60 on the equator: east = -h11 cos(-60°) = -2500, north = 30000.
    let expected = (-2500.0_f64).atan2(30000.0).to_degrees();
    let declination = body["magneticDeclination"]["deg"].as_f64().unwrap();
    assert!(
        (declination - expected).abs() < 1e-6,
        "{declination} instead of {expected}"
    );
    assert_eq!(body["magneticDeclination"]["source"], "TEST-WMM (model)");
    let true_deg = body["azimuth"]["trueDeg"].as_f64().unwrap();
    let magnetic = body["azimuth"]["magneticDeg"].as_f64().unwrap();
    assert!(((true_deg - expected).rem_euclid(360.0) - magnetic).abs() < 1e-6);

    // The operator's value wins over the model.
    let configured = app(dir.path(), None, |s| {
        equator(s);
        s.antenna.pointing.magnetic_declination_deg = Some(Real(-21.5));
    });
    let (_, body) = send(
        &configured,
        Method::GET,
        &format!("{POINTING_PATH}?satellite=goes-19"),
    )
    .await;
    assert_eq!(body["magneticDeclination"]["deg"], -21.5);
    assert_eq!(body["magneticDeclination"]["source"], "operator input");
}

#[tokio::test]
async fn a_bad_download_keeps_the_previous_model_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(MAGNETIC_MODEL_FILE), MODEL).unwrap();
    for (answer, code) in [
        (
            Err(FetchError::Timeout),
            "pointing.magnetic_download_failed",
        ),
        (
            Ok(b"not a zip".to_vec()),
            "pointing.magnetic_archive_invalid",
        ),
        (
            Ok(zip("WMM.COF", b"garbage\n")),
            "pointing.magnetic_model_invalid",
        ),
    ] {
        let fetcher = Arc::new(FakeFetcher {
            answer,
            asked: Mutex::new(Vec::new()),
        });
        let station = app(dir.path(), Some(fetcher), equator);
        let (status, body) = send(&station, Method::POST, MAGNETIC_MODEL_UPDATE_PATH).await;
        assert_ne!(status, StatusCode::OK);
        assert_eq!(body["error"]["code"], code, "{body}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(MAGNETIC_MODEL_FILE)).unwrap(),
            MODEL
        );
        let (_, body) = send(&station, Method::GET, MAGNETIC_MODEL_PATH).await;
        assert_eq!(body["state"], "available");
    }
    // Without a client the update says so.
    let offline = app(dir.path(), None, equator);
    let (status, body) = send(&offline, Method::POST, MAGNETIC_MODEL_UPDATE_PATH).await;
    assert_ne!(status, StatusCode::OK);
    assert_eq!(
        body["error"]["code"],
        "pointing.magnetic_update_unavailable"
    );
}
