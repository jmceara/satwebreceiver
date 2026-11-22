// SPDX-License-Identifier: GPL-3.0-or-later

//! The pass prediction resource (task 208): the passes of the tracked satellites over the
//! registered station in a window. The station must be registered; a satellite in another orbit is
//! predicted from its stored elements, labelled with their age; a geostationary satellite is always
//! or never visible; the minimum elevation, the horizon mask, the window and the Doppler frequency
//! are honoured; the station location is never part of the answer.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, ORBITAL_UPLOAD_PATH, PASSES_PATH,
    SystemStatus, router,
};
use swr_config::{
    ConfigManager, HorizonMaskPoint, Pointing, PointingSatellite, Real, Settings, Station,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_satellite::{Catalog, SatelliteManager};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::layout::parse_utc_timestamp;
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// A sun-synchronous low orbit like the NOAA polar satellites; the epoch is replaced.
const LEO_1: &str = "1 33591U 09005A   26320.50000000  .00000050  00000-0  50000-4 0  9997";
const LEO_2: &str = "2 33591  99.1900 330.0000 0013000 200.0000 160.0000 14.13000000 90008";

/// The station of the tests (Sao Paulo): its coordinates must never appear in an answer.
const LATITUDE: f64 = -23.5505;
const LONGITUDE: f64 = -46.6333;

fn checksum(body: &str) -> u32 {
    body.chars()
        .map(|c| match c {
            '0'..='9' => c.to_digit(10).unwrap(),
            '-' => 1,
            _ => 0,
        })
        .sum::<u32>()
        % 10
}

/// The low-orbit element set as `norad`, with the epoch `age_days` before now.
fn tle(norad: u64, age_days: f64) -> String {
    let moment = time::OffsetDateTime::now_utc() - time::Duration::seconds_f64(age_days * 86_400.0);
    let seconds = f64::from(moment.hour()) * 3_600.0
        + f64::from(moment.minute()) * 60.0
        + f64::from(moment.second());
    let fraction = (seconds / 86_400.0 * 1e8).floor();
    let epoch = format!(
        "{:02}{:03}.{:08}",
        moment.year() % 100,
        moment.ordinal(),
        fraction as u64
    );
    let id = format!("{norad:05}");
    let line1 = format!(
        "{}{id}{}{epoch}{}",
        &LEO_1[..2],
        &LEO_1[7..18],
        &LEO_1[32..68]
    );
    let line2 = format!("{}{id}{}", &LEO_2[..2], &LEO_2[7..68]);
    format!(
        "SAT {norad}\n{line1}{}\n{line2}{}\n",
        checksum(&line1),
        checksum(&line2)
    )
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

struct Fixture {
    app: Router,
    _dir: tempfile::TempDir,
}

fn station() -> Station {
    Station {
        latitude: Some(Real(LATITUDE)),
        longitude: Some(Real(LONGITUDE)),
        ..Station::default()
    }
}

fn operator(
    id: &str,
    orbit: &str,
    longitude: Option<f64>,
    norad: Option<u64>,
) -> PointingSatellite {
    PointingSatellite {
        id: id.to_owned(),
        name: id.to_owned(),
        orbit: orbit.to_owned(),
        longitude_degrees: longitude.map(Real),
        norad_id: norad,
        notes: None,
    }
}

fn satellites() -> Vec<PointingSatellite> {
    vec![
        operator("leo-1", "other", None, Some(33591)),
        operator("leo-old", "other", None, Some(33592)),
        operator("leo-none", "other", None, Some(33593)),
        operator("geo-near", "geostationary", Some(-50.0), None),
        operator("geo-far", "geostationary", Some(130.0), None),
    ]
}

fn fixture(settings: impl FnOnce(&mut Settings)) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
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
    .with_orbital(database, None);
    Fixture {
        app: router(context),
        _dir: dir,
    }
}

/// A station with the operator satellites and fresh and old elements stored.
async fn loaded(pointing: impl FnOnce(&mut Pointing)) -> Fixture {
    let f = fixture(|s| {
        s.antenna.station = station();
        s.antenna.pointing.satellites = satellites();
        pointing(&mut s.antenna.pointing);
    });
    let text = format!("{}{}", tle(33591, 0.5), tle(33592, 10.0));
    let (status, body) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": text })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    f
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787");
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 24)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(f: &Fixture, query: &str) -> Value {
    let (status, body) = send(&f.app, Method::GET, &format!("{PASSES_PATH}{query}"), None).await;
    assert_eq!(status, StatusCode::OK, "{query}: {body}");
    body
}

fn satellite<'a>(body: &'a Value, id: &str) -> &'a Value {
    body["satellites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap()
}

fn time_of(text: &Value) -> SystemTime {
    parse_utc_timestamp(text.as_str().unwrap()).unwrap()
}

#[tokio::test]
async fn the_station_must_be_registered_and_the_query_valid() {
    let f = fixture(|_| {});
    let (status, body) = send(&f.app, Method::GET, PASSES_PATH, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "passes.station_not_registered");

    let f = fixture(|s| s.antenna.station = station());
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{PASSES_PATH}?satellite=nope"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    assert_eq!(body["error"]["code"], "passes.unknown_satellite");
    for query in [
        "?hours=0",
        "?hours=500",
        "?minElevation=x",
        "?from=soon",
        "?x=1",
    ] {
        let (status, body) =
            send(&f.app, Method::GET, &format!("{PASSES_PATH}{query}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["code"], "passes.invalid_query", "{query}");
    }
}

#[tokio::test]
async fn passes_are_predicted_from_the_stored_elements_with_their_age() {
    let f = loaded(|_| {}).await;
    let body = get(&f, "").await;
    assert_eq!(body["estimate"], true);
    assert_eq!(body["hours"], 48);
    assert_eq!(body["minElevationDeg"], 0.0);
    assert_eq!(body["truncated"], false);
    assert!(body["frequencyHz"].is_null());
    let span = time_of(&body["to"])
        .duration_since(time_of(&body["from"]))
        .unwrap();
    assert_eq!(span.as_secs(), 48 * 3_600);

    let leo = satellite(&body, "leo-1");
    assert_eq!(leo["status"], "predicted");
    assert_eq!(leo["positionSource"], "orbital");
    assert_eq!(leo["elements"]["noradId"], 33591);
    assert_eq!(leo["elements"]["ageState"], "fresh");
    assert_eq!(leo["elements"]["source"], "upload");
    assert!(leo["warnings"].as_array().unwrap().is_empty());
    let count = leo["passCount"].as_u64().unwrap();
    assert!(count >= 6, "{count}");

    // Old elements are still used and say so.
    let old = satellite(&body, "leo-old");
    assert_eq!(old["status"], "predicted");
    assert_eq!(old["elements"]["ageState"], "warning");
    assert_eq!(old["warnings"], json!(["passes.elements_old"]));

    // No elements: nothing is invented.
    let none = satellite(&body, "leo-none");
    assert_eq!(none["status"], "noElements");
    assert!(none["elements"].is_null());
    assert_eq!(none["passCount"], 0);

    // Geostationary satellites do not pass: they are always or never in view.
    assert_eq!(satellite(&body, "geo-near")["status"], "alwaysVisible");
    assert_eq!(satellite(&body, "geo-near")["positionSource"], "nominal");
    assert_eq!(satellite(&body, "geo-far")["status"], "neverVisible");
    assert!(
        satellite(&body, "geo-far")["elevationDeg"]
            .as_f64()
            .unwrap()
            < 0.0
    );

    let passes = body["passes"].as_array().unwrap();
    let mine = passes
        .iter()
        .filter(|p| p["satelliteId"] == "leo-1")
        .count() as u64;
    assert_eq!(mine, count);
    for pair in passes.windows(2) {
        assert!(time_of(&pair[0]["rise"]["time"]) <= time_of(&pair[1]["rise"]["time"]));
    }
    for pass in passes {
        let rise = time_of(&pass["rise"]["time"]);
        let top = time_of(&pass["culmination"]["time"]);
        let set = time_of(&pass["set"]["time"]);
        assert!(rise <= top && top <= set, "{pass}");
        let max = pass["maxElevationDeg"].as_f64().unwrap();
        assert!(max > 0.0 && max <= 90.0);
        assert_eq!(pass["path"].as_array().unwrap().len(), 25);
        assert!(matches!(
            pass["direction"].as_str().unwrap(),
            "northbound" | "southbound"
        ));
        assert!(pass["rise"]["dopplerHz"].is_null());
        assert!(pass["durationSeconds"].as_f64().unwrap() > 0.0);
    }
    // The station location is never part of the answer.
    let text = body.to_string();
    for key in ["\"latitude", "\"longitude", "\"station", "\"altitude"] {
        assert!(!text.to_lowercase().contains(key), "{key}");
    }
}

#[tokio::test]
async fn the_window_the_minimum_elevation_and_the_frequency_are_honoured() {
    let f = loaded(|_| {}).await;
    let all = get(&f, "?satellite=leo-1").await;
    assert_eq!(all["satellites"].as_array().unwrap().len(), 1);
    let high = get(&f, "?satellite=leo-1&minElevation=30").await;
    assert_eq!(high["minElevationDeg"], 30.0);
    let kept = high["passes"].as_array().unwrap();
    assert!(kept.len() < all["passes"].as_array().unwrap().len());
    for pass in kept {
        assert!(pass["maxElevationDeg"].as_f64().unwrap() > 30.0);
        if pass["startsBeforeWindow"] == false {
            assert!((pass["rise"]["elevationDeg"].as_f64().unwrap() - 30.0).abs() < 0.05);
        }
    }

    let short = get(
        &f,
        "?satellite=leo-1&hours=6&from=2026-11-20T00%3A00%3A00Z&frequencyHz=137100000",
    )
    .await;
    assert_eq!(short["from"], "2026-11-20T00:00:00.000Z");
    assert_eq!(short["to"], "2026-11-20T06:00:00.000Z");
    assert_eq!(short["frequencyHz"], 137_100_000.0);
    for pass in short["passes"].as_array().unwrap() {
        assert!(time_of(&pass["set"]["time"]) <= time_of(&short["to"]));
        let rise = pass["rise"]["dopplerHz"].as_f64().unwrap();
        let set = pass["set"]["dopplerHz"].as_f64().unwrap();
        assert!(rise.abs() < 3_500.0 && set.abs() < 3_500.0);
        if pass["startsBeforeWindow"] == false && pass["endsAfterWindow"] == false {
            assert!(rise > 0.0 && set < 0.0, "{pass}");
        }
    }
}

#[tokio::test]
async fn the_configured_window_minimum_and_horizon_mask_are_used() {
    let f = loaded(|p| {
        p.pass_window_hours = Some(24);
        p.pass_min_elevation_deg = Some(Real(5.0));
        // A wall 40 degrees high all around except to the west.
        p.horizon_mask = [
            (0.0, 40.0),
            (200.0, 40.0),
            (210.0, 0.0),
            (330.0, 0.0),
            (340.0, 40.0),
        ]
        .into_iter()
        .map(|(a, e)| HorizonMaskPoint {
            azimuth_deg: Real(a),
            elevation_deg: Real(e),
        })
        .collect();
    })
    .await;
    let body = get(&f, "?satellite=leo-1").await;
    assert_eq!(body["hours"], 24);
    assert_eq!(body["minElevationDeg"], 5.0);
    assert_eq!(body["horizonMask"].as_array().unwrap().len(), 5);
    assert_eq!(
        body["horizonMask"][1],
        json!({ "azimuthDeg": 200.0, "elevationDeg": 40.0 })
    );
    for pass in body["passes"].as_array().unwrap() {
        for end in ["rise", "set"] {
            if pass[if end == "rise" {
                "startsBeforeWindow"
            } else {
                "endsAfterWindow"
            }] == true
            {
                continue;
            }
            let azimuth = pass[end]["azimuthDeg"].as_f64().unwrap();
            let elevation = pass[end]["elevationDeg"].as_f64().unwrap();
            // Inside the open sector the 5 degree minimum applies; elsewhere the wall.
            if (215.0..325.0).contains(&azimuth) {
                assert!((elevation - 5.0).abs() < 0.05, "{pass}");
            } else {
                assert!(elevation > 5.0 - 0.05, "{pass}");
            }
        }
    }
}
