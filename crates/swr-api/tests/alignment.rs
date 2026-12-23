// SPDX-License-Identifier: GPL-3.0-or-later

//! The antenna alignment resources (task 114): the signal combines the spectrum estimate and the
//! decoder metrics and labels each (a source with nothing says why, no value is filled in), the
//! polling interval follows the profile and the degradation level, and the log records what the
//! operator entered with the readings the server reads itself (a body that carries readings is
//! refused), validates every field in the standard error format, is bounded, and answers
//! `api.not_implemented` without its store.
//!
//! The `measuring` state of the spectrum needs a running tap; it is covered by the browser test of
//! the signal page against the simulated receiver.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    ALIGNMENT_ASSISTANT_PATH, ALIGNMENT_LOG_PATH, ALIGNMENT_SIGNAL_PATH, AccessPolicy, ApiContext,
    Asset, AssetSource, SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Monitor, MonitorSettings, Reading,
    SourceFailure, Value as MonitorValue,
};
use swr_storage::alignment::{self, MAX_ENTRIES, NewEntry};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// The decoder metrics of a running pipeline, as the plugin publishes them.
struct Decoder;

impl MeasurementSource for Decoder {
    fn id(&self) -> &'static str {
        "decoder"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new("pipeline.channel_error_rate_percent", "percent", false),
            MeasurementSpec::new("pipeline.signal_level_dbfs", "dBFS", false),
            MeasurementSpec::new("pipeline.frames_synchronized", "frames", true),
            MeasurementSpec::new("pipeline.sync_losses", "losses", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![
            Reading::estimate(
                "pipeline.channel_error_rate_percent",
                MonitorValue::Number(2.5),
            ),
            Reading::estimate("pipeline.signal_level_dbfs", MonitorValue::Number(-31.0)),
            Reading::measured("pipeline.frames_synchronized", MonitorValue::Integer(40)),
            Reading::measured("pipeline.sync_losses", MonitorValue::Integer(1)),
        ])
    }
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

fn monitor(with_decoder: bool) -> Monitor {
    let monitor = Monitor::new(MonitorSettings::from_profile(platform().profile()));
    if with_decoder {
        monitor.register(Box::new(Decoder)).unwrap();
        monitor.sample_group(IntervalGroup::Fast);
    }
    monitor
}

struct Fixture {
    app: Router,
    database: Database,
    _dir: tempfile::TempDir,
}

fn fixture(with_decoder: bool) -> Fixture {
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
    let context = base_context()
        .with_monitor(monitor(with_decoder))
        .with_alignment(database.clone());
    Fixture {
        app: router(context),
        database,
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

#[tokio::test]
async fn the_signal_labels_each_source_and_fills_in_nothing() {
    let f = fixture(true);
    let (status, body) = send(&f.app, Method::GET, ALIGNMENT_SIGNAL_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    // No spectrum service in this context: the source says so, with no value.
    assert_eq!(body["spectrum"]["state"], "notImplemented");
    assert_eq!(body["spectrum"]["provenance"], "calculated");
    assert_eq!(body["spectrum"]["snrDb"], Value::Null);
    // The decoder metrics come from the monitor, each with the provenance the monitor gives it.
    assert_eq!(body["decoder"]["state"], "available");
    let rate = &body["decoder"]["channelErrorRatePercent"];
    assert_eq!(rate["value"], 2.5);
    assert_eq!(rate["provenance"], "estimate");
    assert_eq!(body["decoder"]["signalLevelDbfs"]["value"], -31.0);
    assert_eq!(body["decoder"]["framesSynchronized"]["value"], 40.0);
    assert_eq!(
        body["decoder"]["framesSynchronized"]["provenance"],
        "measured"
    );
    assert_eq!(body["decoder"]["syncLosses"]["value"], 1.0);
}

#[tokio::test]
async fn a_decoder_nobody_runs_is_unavailable_and_never_zero() {
    let f = fixture(false);
    let (status, body) = send(&f.app, Method::GET, ALIGNMENT_SIGNAL_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["decoder"]["state"], "unavailable");
    for name in [
        "channelErrorRatePercent",
        "signalLevelDbfs",
        "framesSynchronized",
        "syncLosses",
    ] {
        assert_eq!(body["decoder"][name]["value"], Value::Null, "{name}");
        assert_eq!(body["decoder"][name]["provenance"], Value::Null, "{name}");
    }
}

#[tokio::test]
async fn the_polling_interval_follows_the_profile_and_is_never_below_250_ms() {
    let f = fixture(false);
    let (_, body) = send(&f.app, Method::GET, ALIGNMENT_SIGNAL_PATH, None).await;
    let interval = body["minIntervalMs"].as_u64().unwrap();
    let profile = platform()
        .profile()
        .duration(swr_core::Parameter::InterfaceUpdateIntervalMs)
        .as_millis();
    assert!(interval >= 250);
    assert_eq!(u128::from(interval), (profile / 2).max(250));
    assert_eq!(body["degradation"], "normal");
}

#[tokio::test]
async fn the_signal_query_accepts_only_a_device() {
    let f = fixture(false);
    let (status, body) = send(
        &f.app,
        Method::GET,
        &format!("{ALIGNMENT_SIGNAL_PATH}?device=simulated%3Asn%3ADEMO"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Without a spectrum service the named device changes nothing, and is echoed back.
    assert_eq!(body["spectrum"]["device"], "simulated:sn:DEMO");
    for query in ["?other=1", "?device=", "?device=a&device=b"] {
        let (status, body) = send(
            &f.app,
            Method::GET,
            &format!("{ALIGNMENT_SIGNAL_PATH}{query}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert!(body["error"]["code"].is_string());
    }
}

#[tokio::test]
async fn an_entry_is_recorded_listed_newest_first_and_deleted() {
    let f = fixture(true);
    let (status, first) = send(
        &f.app,
        Method::POST,
        ALIGNMENT_LOG_PATH,
        Some(json!({"satellite": "goes-19", "azimuthDeg": 231.5, "elevationDeg": 41.0, "notes": "mast tightened"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(first["id"], 1);
    assert_eq!(first["azimuthDeg"], 231.5);
    assert_eq!(first["skewDeg"], Value::Null);
    // The readings are the ones the server read: the decoder estimates, no spectrum (none runs).
    assert_eq!(first["decoder"]["provenance"], "estimate");
    assert_eq!(first["decoder"]["channelErrorRatePercent"], 2.5);
    assert_eq!(first["spectrum"], Value::Null);

    let (_, second) = send(&f.app, Method::POST, ALIGNMENT_LOG_PATH, Some(json!({}))).await;
    assert_eq!(second["id"], 2);
    assert_eq!(second["azimuthDeg"], Value::Null);

    let (status, list) = send(&f.app, Method::GET, ALIGNMENT_LOG_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["limit"], MAX_ENTRIES);
    let ids: Vec<i64> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .collect();
    assert_eq!(ids, [2, 1]);

    let (status, _) = send(
        &f.app,
        Method::DELETE,
        &format!("{ALIGNMENT_LOG_PATH}/1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &f.app,
        Method::DELETE,
        &format!("{ALIGNMENT_LOG_PATH}/1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "alignment.entry_not_found");
    let (status, _) = send(
        &f.app,
        Method::DELETE,
        &format!("{ALIGNMENT_LOG_PATH}/abc"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_body_that_carries_readings_is_refused_and_the_fields_are_validated() {
    let f = fixture(false);
    // The client never supplies a reading: the server reads them.
    let (status, body) = send(
        &f.app,
        Method::POST,
        ALIGNMENT_LOG_PATH,
        Some(json!({"spectrum": {"snrDb": 30.0}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "api.malformed_body");

    let (status, body) = send(
        &f.app,
        Method::POST,
        ALIGNMENT_LOG_PATH,
        Some(json!({"azimuthDeg": 400.0, "elevationDeg": -91.0, "skewDeg": 181.0, "notes": "x".repeat(2_001), "device": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "alignment.invalid_entry");
    let fields: Vec<&str> = body["error"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["field"].as_str().unwrap())
        .collect();
    for expected in ["azimuthDeg", "elevationDeg", "skewDeg", "notes", "device"] {
        assert!(fields.contains(&expected), "{fields:?}");
    }
    // Nothing was stored.
    let (_, list) = send(&f.app, Method::GET, ALIGNMENT_LOG_PATH, None).await;
    assert!(list["entries"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn a_full_log_refuses_a_new_entry_until_one_is_deleted() {
    let f = fixture(false);
    for second in 0..u64::from(MAX_ENTRIES) {
        let entry = NewEntry {
            recorded_at: UNIX_EPOCH + std::time::Duration::from_secs(second),
            device: None,
            satellite: None,
            azimuth_deg: None,
            elevation_deg: None,
            skew_deg: None,
            notes: String::new(),
            spectrum: None,
            decoder: None,
            gain: None,
        };
        alignment::record(&f.database, entry).await.unwrap();
    }
    let (status, body) = send(&f.app, Method::POST, ALIGNMENT_LOG_PATH, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "alignment.log_full");
    let (status, _) = send(
        &f.app,
        Method::DELETE,
        &format!("{ALIGNMENT_LOG_PATH}/1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(&f.app, Method::POST, ALIGNMENT_LOG_PATH, Some(json!({}))).await;
    assert_eq!(status, StatusCode::CREATED);
}

#[tokio::test]
async fn the_log_is_not_implemented_without_its_store_but_the_signal_still_answers() {
    let app = router(base_context().with_monitor(monitor(false)));
    let (status, body) = send(&app, Method::GET, ALIGNMENT_LOG_PATH, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
    let (status, _) = send(&app, Method::POST, ALIGNMENT_LOG_PATH, Some(json!({}))).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    let (status, _) = send(&app, Method::GET, ALIGNMENT_SIGNAL_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    // The assistant state needs the store too.
    let (status, _) = send(&app, Method::GET, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn the_assistant_has_no_session_until_one_is_stored_and_resumes_it() {
    let f = fixture(false);
    let (status, body) = send(&f.app, Method::GET, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["session"], Value::Null);

    let (status, body) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({"step": 2, "satellite": "goes-19"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["session"]["step"], 2);
    assert_eq!(body["session"]["satellite"], "goes-19");
    assert_eq!(body["session"]["completedAt"], Value::Null);
    let started = body["session"]["startedAt"].clone();

    // Another browser reads the same state; a later step keeps the start of the session.
    let (_, body) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({"step": 5, "satellite": "goes-19"})),
    )
    .await;
    assert_eq!(body["session"]["startedAt"], started);
    let (_, body) = send(&f.app, Method::GET, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(body["session"]["step"], 5);
}

#[tokio::test]
async fn the_assistant_completes_clears_and_validates_the_step_and_the_satellite() {
    let f = fixture(false);
    let (_, body) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({"step": 8, "completed": true})),
    )
    .await;
    assert!(body["session"]["completedAt"].is_string());
    assert_eq!(body["session"]["satellite"], Value::Null);

    let (status, body) = send(&f.app, Method::DELETE, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["cleared"], true);
    let (_, body) = send(&f.app, Method::DELETE, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(body["cleared"], false);
    let (_, body) = send(&f.app, Method::GET, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(body["session"], Value::Null);

    for bad in [json!({"step": 0}), json!({"step": 9}), json!({"step": -1})] {
        let (status, body) = send(&f.app, Method::PUT, ALIGNMENT_ASSISTANT_PATH, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "alignment.invalid_assistant");
        assert_eq!(body["error"]["fields"][0]["field"], "step");
        assert_eq!(body["error"]["fields"][0]["code"], "alignment.out_of_range");
    }
    let (status, body) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({"step": 1, "satellite": ""})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["fields"][0]["field"], "satellite");
    // A field the server does not know, and a missing step, are malformed.
    let (status, _) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({"step": 1, "location": "x"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = send(
        &f.app,
        Method::PUT,
        ALIGNMENT_ASSISTANT_PATH,
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (_, body) = send(&f.app, Method::GET, ALIGNMENT_ASSISTANT_PATH, None).await;
    assert_eq!(
        body["session"],
        Value::Null,
        "a refused update writes nothing"
    );
}
