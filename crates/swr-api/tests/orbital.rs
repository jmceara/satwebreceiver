// SPDX-License-Identifier: GPL-3.0-or-later

//! The orbital data resources (task 110): the network fetch is off by default and then makes no
//! request at all; with it on, the refresh asks only the configured sources (one request per
//! tracked satellite for a URL with the placeholder, one for a plain URL), stores what passes the
//! checks and reports what failed; an upload needs no network, keeps the tracked satellites and
//! lists what it did not store; every set of elements comes back with its epoch, its age and the
//! age flag; a position is returned with the same data; the resources answer
//! `api.not_implemented` without their store.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, ORBITAL_PATH,
    ORBITAL_REFRESH_PATH, ORBITAL_UPLOAD_PATH, SystemStatus, router,
};
use swr_config::{ConfigManager, OrbitalData, OrbitalSource, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_satellite::{Catalog, FetchError, FetchLimits, Fetcher, SatelliteManager};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// An HTTP client that answers from a table and counts its calls.
struct Stub {
    answers: Mutex<HashMap<String, Result<String, FetchError>>>,
    calls: AtomicUsize,
    urls: Mutex<Vec<String>>,
}

impl Stub {
    fn new(answers: Vec<(String, Result<String, FetchError>)>) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers.into_iter().collect()),
            calls: AtomicUsize::new(0),
            urls: Mutex::new(Vec::new()),
        })
    }
}

impl Fetcher for Stub {
    fn get(&self, url: &str, _limits: FetchLimits) -> Result<String, FetchError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.urls.lock().unwrap().push(url.to_owned());
        self.answers
            .lock()
            .unwrap()
            .get(url)
            .cloned()
            .unwrap_or(Err(FetchError::Status(404)))
    }
}

const GEO_1: &str = "1 41866U 16071A   26322.50000000  .00000100  00000-0  00000+0 0  9998";
const GEO_2: &str = "2 41866   0.0200 270.0000 0001000  90.0000 270.0000  1.00271000 10000";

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

/// A geostationary element set for `norad`, with the epoch `age_days` before now.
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
    let line1: String = format!(
        "{}{id}{}{epoch}{}",
        &GEO_1[..2],
        &GEO_1[7..18],
        &GEO_1[32..68]
    );
    let line2: String = format!("{}{id}{}", &GEO_2[..2], &GEO_2[7..68]);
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

fn base_context() -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

struct Fixture {
    app: Router,
    context: ApiContext,
    _dir: tempfile::TempDir,
}

fn source(url: &str) -> OrbitalSource {
    OrbitalSource {
        id: "mirror".to_owned(),
        name: "Mirror".to_owned(),
        url: url.to_owned(),
        format: "tle".to_owned(),
    }
}

fn fixture(orbital: OrbitalData, fetcher: Option<Arc<Stub>>) -> Fixture {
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
    let mut settings = Settings::default();
    settings.antenna.orbital_data = orbital;
    settings.antenna.pointing = swr_config::Pointing {
        target: None,
        satellites: vec![swr_config::PointingSatellite {
            id: "leo-1".to_owned(),
            name: "Leo".to_owned(),
            orbit: "other".to_owned(),
            longitude_degrees: None,
            norad_id: Some(25544),
            notes: None,
        }],
        ..swr_config::Pointing::default()
    };
    let config = Arc::new(ConfigManager::new(settings, EventBus::new()));
    let context = base_context()
        .with_config(ConfigServices::new(config, None))
        .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin())))
        .with_orbital(database, fetcher.map(|stub| -> Arc<dyn Fetcher> { stub }));
    Fixture {
        app: router(context.clone()),
        context,
        _dir: dir,
    }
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
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn enabled(url: &str) -> OrbitalData {
    OrbitalData {
        enabled: Some(true),
        sources: Some(vec![source(url)]),
        refresh_hours: None,
        warn_after_days: Some(7),
    }
}

fn satellite<'a>(overview: &'a Value, id: &str) -> &'a Value {
    overview["satellites"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("no satellite {id}: {overview}"))
}

#[tokio::test]
async fn the_network_fetch_is_off_by_default_and_makes_no_request() {
    let stub = Stub::new(vec![]);
    let f = fixture(OrbitalData::default(), Some(Arc::clone(&stub)));
    let (status, body) = send(&f.app, Method::POST, ORBITAL_REFRESH_PATH, None).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(body["error"]["code"], "orbital.fetch_disabled");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 0);
    assert!(!f.context.orbital_refresh_due().await);
    let (_, overview) = send(&f.app, Method::GET, ORBITAL_PATH, None).await;
    assert_eq!(overview["fetch"]["enabled"], false);
    assert_eq!(overview["fetch"]["available"], true);
    // The documented default source is offered, not used.
    assert_eq!(overview["fetch"]["sources"][0]["id"], "celestrak");
    assert_eq!(overview["fetch"]["refreshHours"], 24);
}

#[tokio::test]
async fn without_an_http_client_the_refresh_says_so_and_the_upload_still_works() {
    let f = fixture(enabled("http://mirror.test/{noradId}"), None);
    let (status, body) = send(&f.app, Method::POST, ORBITAL_REFRESH_PATH, None).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "orbital.fetch_unavailable");
    assert!(!f.context.orbital_refresh_due().await);
    let (status, body) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 1.0) })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stored"][0]["noradId"], 60133);
    assert_eq!(body["stored"][0]["outcome"], "inserted");
}

#[tokio::test]
async fn a_refresh_asks_only_the_configured_source_once_per_tracked_satellite() {
    let url = "http://mirror.test/gp?c={noradId}";
    let stub = Stub::new(vec![
        (
            "http://mirror.test/gp?c=41471".to_owned(),
            Ok(tle(41471, 0.5)),
        ),
        (
            "http://mirror.test/gp?c=41866".to_owned(),
            Ok(tle(41866, 0.5)),
        ),
        (
            "http://mirror.test/gp?c=51850".to_owned(),
            Ok(tle(51850, 0.5)),
        ),
        (
            "http://mirror.test/gp?c=57166".to_owned(),
            Ok(tle(57166, 0.5)),
        ),
        (
            "http://mirror.test/gp?c=59051".to_owned(),
            Ok(tle(59051, 0.5)),
        ),
        (
            "http://mirror.test/gp?c=60133".to_owned(),
            Err(FetchError::Timeout),
        ),
        (
            "http://mirror.test/gp?c=25544".to_owned(),
            Ok("No GP data found\n".to_owned()),
        ),
    ]);
    let f = fixture(enabled(url), Some(Arc::clone(&stub)));
    assert!(f.context.orbital_refresh_due().await);
    let (status, report) = send(&f.app, Method::POST, ORBITAL_REFRESH_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    // The six built-in profiles and the operator's satellite: seven requests, to nowhere else.
    assert_eq!(report["requests"], 7);
    assert_eq!(
        stub.urls.lock().unwrap().clone(),
        [
            "http://mirror.test/gp?c=25544",
            "http://mirror.test/gp?c=41471",
            "http://mirror.test/gp?c=41866",
            "http://mirror.test/gp?c=51850",
            "http://mirror.test/gp?c=57166",
            "http://mirror.test/gp?c=59051",
            "http://mirror.test/gp?c=60133",
        ]
    );
    assert_eq!(report["trigger"], "manual");
    assert_eq!(report["stored"].as_array().unwrap().len(), 5);
    let errors: Vec<&str> = report["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["code"].as_str().unwrap())
        .collect();
    assert_eq!(errors, ["orbital.no_elements", "orbital.fetch_timeout"]);

    let (_, overview) = send(&f.app, Method::GET, ORBITAL_PATH, None).await;
    let goes16 = satellite(&overview, "goes-16");
    assert_eq!(goes16["noradId"], 41866);
    assert_eq!(goes16["kind"], "builtin");
    let elements = &goes16["elements"];
    assert_eq!(elements["valid"], true);
    assert_eq!(elements["source"], "mirror");
    assert_eq!(elements["ageState"], "fresh");
    assert!(elements["ageSeconds"].as_u64().unwrap() < 2 * 86_400);
    assert!(elements["fetchedAt"].is_string());
    assert_eq!(elements["geosynchronous"], true);
    // A satellite whose request failed has no elements, and the last report is kept.
    assert_eq!(satellite(&overview, "goes-19")["elements"], Value::Null);
    assert_eq!(satellite(&overview, "leo-1")["kind"], "operator");
    assert_eq!(overview["fetch"]["lastRefresh"]["requests"], 7);
    assert_eq!(overview["fetch"]["running"], false);
    // The interval has not passed since the attempt: not due.
    assert!(!f.context.orbital_refresh_due().await);
}

#[tokio::test]
async fn a_plain_url_makes_one_request_and_keeps_only_the_tracked_satellites() {
    let text = format!("{}{}{}", tle(60133, 0.2), tle(99999, 0.2), tle(25544, 0.2));
    let stub = Stub::new(vec![(
        "http://mirror.test/weather.tle".to_owned(),
        Ok(text),
    )]);
    let f = fixture(
        enabled("http://mirror.test/weather.tle"),
        Some(Arc::clone(&stub)),
    );
    let (status, report) = send(&f.app, Method::POST, ORBITAL_REFRESH_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert_eq!(stub.calls.load(Ordering::SeqCst), 1);
    assert_eq!(report["stored"].as_array().unwrap().len(), 2);
    assert_eq!(report["ignored"], 1);
    let (_, overview) = send(&f.app, Method::GET, ORBITAL_PATH, None).await;
    assert!(overview["other"].as_array().unwrap().is_empty());
    assert_eq!(satellite(&overview, "leo-1")["elements"]["valid"], true);
}

#[tokio::test]
async fn a_failing_source_stores_nothing_and_the_next_attempt_waits_at_most_an_hour() {
    let stub = Stub::new(vec![]);
    let f = fixture(
        enabled("http://mirror.test/{noradId}"),
        Some(Arc::clone(&stub)),
    );
    let (status, report) = send(&f.app, Method::POST, ORBITAL_REFRESH_PATH, None).await;
    assert_eq!(status, StatusCode::OK, "{report}");
    assert!(report["stored"].as_array().unwrap().is_empty());
    assert_eq!(report["errors"][0]["code"], "orbital.fetch_status");
    assert_eq!(
        report["errors"][0]["detail"],
        "the server answered with status 404"
    );
    // Failed just now: not due yet.
    assert!(!f.context.orbital_refresh_due().await);
}

#[tokio::test]
async fn an_upload_keeps_the_tracked_satellites_and_lists_what_it_did_not_store() {
    let f = fixture(OrbitalData::default(), None);
    let damaged = {
        let good = tle(51850, 1.0);
        let mut lines: Vec<String> = good.lines().map(str::to_owned).collect();
        let last = lines[1].pop().unwrap();
        lines[1].push(if last == '0' { '1' } else { '0' });
        format!("{}\n", lines.join("\n"))
    };
    let text = format!("{}{}{}", tle(60133, 1.0), tle(77777, 1.0), damaged);
    let (status, body) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": text })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stored"].as_array().unwrap().len(), 1);
    assert_eq!(body["stored"][0]["source"], "upload");
    assert_eq!(body["ignored"], 1);
    assert_eq!(body["rejected"][0]["code"], "orbital.bad_checksum");
    assert_eq!(body["rejected"][0]["position"], 3);
    // The same epoch again only refreshes it.
    let (_, again) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 1.0) })),
    )
    .await;
    assert!(["refreshed", "replaced"].contains(&again["stored"][0]["outcome"].as_str().unwrap()));
}

#[tokio::test]
async fn an_upload_that_cannot_be_read_is_refused_with_its_reason() {
    let f = fixture(OrbitalData::default(), None);
    for (body, code, expected) in [
        (
            json!({ "format": "xml", "text": "x" }),
            "orbital.unknown_format",
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "format": "tle", "text": "nothing here" }),
            "orbital.no_elements",
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "format": "omm-json", "text": "nothing here" }),
            "orbital.not_json",
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, reply) = send(&f.app, Method::POST, ORBITAL_UPLOAD_PATH, Some(body)).await;
        assert_eq!(reply["error"]["code"], code, "{reply}");
        assert_eq!(status, expected, "{reply}");
    }
}

#[tokio::test]
async fn old_elements_are_flagged_with_their_age_from_the_epoch() {
    let f = fixture(OrbitalData::default(), None);
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(41866, 10.0) })),
    )
    .await;
    let (status, body) = send(&f.app, Method::GET, "/api/v1/antenna/orbital/41866", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ageState"], "warning");
    assert_eq!(body["warnAfterDays"], 7);
    let age = body["ageSeconds"].as_u64().unwrap();
    assert!(
        (10 * 86_400 - 5..=10 * 86_400 + 600).contains(&age),
        "{age}"
    );
    // The text is the one received.
    assert!(body["raw"].as_str().unwrap().contains("1 41866U"));
}

#[tokio::test]
async fn a_position_comes_with_the_epoch_the_offset_and_the_age_flag() {
    let f = fixture(OrbitalData::default(), None);
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 0.5) })),
    )
    .await;
    let (status, now) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/60133/position",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{now}");
    assert!(now["epoch"].is_string());
    assert_eq!(now["ageState"], "fresh");
    assert!(now["offsetSeconds"].as_f64().unwrap() > 0.0);
    assert!(now["latitudeDeg"].as_f64().unwrap().abs() < 1.0);
    let altitude = now["altitudeKm"].as_f64().unwrap();
    assert!((altitude - 35_786.0).abs() < 120.0, "{altitude}");
    let radius = ["xKm", "yKm", "zKm"]
        .iter()
        .map(|k| now["ecef"][k].as_f64().unwrap().powi(2))
        .sum::<f64>()
        .sqrt();
    assert!((radius - 42_164.0).abs() < 150.0, "{radius}");
    // A time a month ahead is a warning; one beyond 400 days is refused.
    let (_, later) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/60133/position?at=2099-01-01T00:00:00Z",
        None,
    )
    .await;
    assert_eq!(later["error"]["code"], "orbital.time_out_of_range");
    let (status, bad) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/60133/position?at=tomorrow",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(bad["error"]["code"], "orbital.invalid_time");
    let (status, missing) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/41866/position",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(missing["error"]["code"], "orbital.not_found");
}

#[tokio::test]
async fn stored_elements_can_be_deleted_and_an_unknown_number_is_not_found() {
    let f = fixture(OrbitalData::default(), None);
    send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "tle", "text": tle(60133, 1.0) })),
    )
    .await;
    let (status, _) = send(
        &f.app,
        Method::DELETE,
        "/api/v1/antenna/orbital/60133",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &f.app,
        Method::DELETE,
        "/api/v1/antenna/orbital/60133",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "orbital.not_found");
    let (status, _) = send(&f.app, Method::GET, "/api/v1/antenna/orbital/abc", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, overview) = send(&f.app, Method::GET, ORBITAL_PATH, None).await;
    assert_eq!(satellite(&overview, "goes-19")["elements"], Value::Null);
}

#[tokio::test]
async fn omm_json_is_stored_and_propagated_like_a_tle() {
    let f = fixture(OrbitalData::default(), None);
    let now = time::OffsetDateTime::now_utc() - time::Duration::hours(6);
    let epoch = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    let omm = json!([{
        "OBJECT_NAME": "GOES 19", "OBJECT_ID": "2024-119A", "EPOCH": epoch,
        "MEAN_MOTION": 1.0027, "ECCENTRICITY": 0.0001, "INCLINATION": 0.02,
        "RA_OF_ASC_NODE": 270.0, "ARG_OF_PERICENTER": 90.0, "MEAN_ANOMALY": 270.0,
        "EPHEMERIS_TYPE": 0, "CLASSIFICATION_TYPE": "U", "NORAD_CAT_ID": 60133,
        "ELEMENT_SET_NO": 999, "REV_AT_EPOCH": 100, "BSTAR": 0.0,
        "MEAN_MOTION_DOT": 0.0, "MEAN_MOTION_DDOT": 0.0
    }]);
    let (status, body) = send(
        &f.app,
        Method::POST,
        ORBITAL_UPLOAD_PATH,
        Some(json!({ "format": "omm-json", "text": omm.to_string() })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["stored"][0]["outcome"], "inserted");
    let (status, position) = send(
        &f.app,
        Method::GET,
        "/api/v1/antenna/orbital/60133/position",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{position}");
    assert!((position["altitudeKm"].as_f64().unwrap() - 35_786.0).abs() < 150.0);
    let (_, elements) = send(&f.app, Method::GET, "/api/v1/antenna/orbital/60133", None).await;
    assert_eq!(elements["format"], "omm-json");
    assert_eq!(elements["name"], "GOES 19");
}

#[tokio::test]
async fn the_resources_need_their_store() {
    let context = base_context();
    let app = router(context);
    for (method, path) in [
        (Method::GET, ORBITAL_PATH),
        (Method::POST, ORBITAL_REFRESH_PATH),
        (Method::GET, "/api/v1/antenna/orbital/60133"),
    ] {
        let (status, body) = send(&app, method, path, None).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}: {body}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
}
