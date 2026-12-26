// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the metrics history resources (task 406): the REST contract, the downsampling, the
//! compare period, the errors and the permission of the routes.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SystemStatus, api_routes, router};
use swr_auth::Permission;
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, MetricsHistory, MetricsSettings, Monitor,
    MonitorSettings, Reading, SourceFailure, Value as MonitorValue,
};
use tower::ServiceExt;

const START: u64 = 20_000 * 86_400;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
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

struct Source;

impl MeasurementSource for Source {
    fn id(&self) -> &'static str {
        "metrics-test"
    }
    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }
    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new("memory.used_percent", "percent", true)
                .with_thresholds(80.0, 92.0),
            MeasurementSpec::new("pipeline.packets_lost", "packets", true).counter(),
            MeasurementSpec::new("general.os", "text", false),
        ]
    }
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![
            Reading::calculated("memory.used_percent", MonitorValue::Number(41.5)),
            Reading::measured("pipeline.packets_lost", MonitorValue::Integer(12)),
            Reading::measured("general.os", MonitorValue::Text("x".to_owned())),
        ])
    }
}

/// A history sampled every 5 seconds for ten minutes by a fake clock.
fn filled(dir: &std::path::Path) -> (MetricsHistory, Arc<AtomicU64>) {
    let clock = Arc::new(AtomicU64::new(START));
    let reader = Arc::clone(&clock);
    let history = MetricsHistory::new(
        dir.to_path_buf(),
        Arc::new(|| MetricsSettings::new(true, 5, 7)),
        Arc::new(move || reader.load(Ordering::SeqCst)),
    );
    let monitor = Monitor::new(MonitorSettings::from_profile(platform().profile()));
    monitor.register(Box::new(Source)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    for step in 0..=120 {
        let now = START + step * 5;
        clock.store(now, Ordering::SeqCst);
        history.tick(&monitor, now);
    }
    (history, clock)
}

fn app(history: Option<MetricsHistory>) -> axum::Router {
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    );
    router(match history {
        Some(history) => context.with_metrics(history),
        None => context,
    })
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (parts.status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test]
async fn without_the_store_the_resources_are_not_implemented() {
    let app = app(None);
    for path in [
        "/api/v1/metrics/series",
        "/api/v1/metrics/history?names=a&range=1h",
    ] {
        let (status, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented", "{path}");
    }
}

#[tokio::test]
async fn the_series_list_has_unit_kind_provenance_and_thresholds_and_no_texts() {
    let dir = tempfile::tempdir().unwrap();
    let (history, _) = filled(&dir.path().join("metrics"));
    let app = app(Some(history));
    let (status, body) = get(&app, "/api/v1/metrics/series").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], true);
    assert_eq!(body["keepDays"], 7);
    assert_eq!(body["flushMinutes"], 5);
    let list = body["series"].as_array().unwrap();
    let names: Vec<&str> = list.iter().map(|s| s["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["memory.used_percent", "pipeline.packets_lost"]);
    assert_eq!(list[0]["unit"], "percent");
    assert_eq!(list[0]["kind"], "gauge");
    assert_eq!(list[0]["provenance"], "calculated");
    assert_eq!(
        list[0]["thresholds"],
        json!({ "warning": 80.0, "error": 92.0 })
    );
    assert_eq!(list[1]["kind"], "counter");
    assert!(list[1]["thresholds"].is_null());
    assert_eq!(body["capacity"], 96);
    assert_eq!(body["bytesPerSeries"], 109_440);
    assert!(list.iter().all(|entry| entry["kept"] == true));
    assert_eq!(body["leftOut"], json!([]));
    let (status, body) = get(&app, "/api/v1/metrics/series?x=1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "metrics.invalid_query");
}

/// Task 425: a measurement the administrator did not choose is listed with its reason; the points
/// it has stay listed until they age out.
#[tokio::test]
async fn the_series_list_says_what_is_left_out_and_why() {
    let dir = tempfile::tempdir().unwrap();
    let chosen = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let reader = Arc::clone(&chosen);
    let history = MetricsHistory::new(
        dir.path().join("metrics"),
        Arc::new(move || {
            let choice = reader
                .load(Ordering::SeqCst)
                .then(|| vec!["memory.".to_owned()]);
            MetricsSettings::new(true, 5, 7).with_series(choice)
        }),
        Arc::new(|| START),
    );
    let monitor = Monitor::new(MonitorSettings::from_profile(platform().profile()));
    monitor.register(Box::new(Source)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    history.tick(&monitor, START);
    chosen.store(true, Ordering::SeqCst);
    history.tick(&monitor, START + 5);
    let (status, body) = get(&app(Some(history)), "/api/v1/metrics/series").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["leftOut"],
        json!([{ "name": "pipeline.packets_lost", "unit": "packets", "reason": "notSelected" }])
    );
    let kept: Vec<_> = body["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().unwrap(),
                entry["kept"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        kept,
        [
            ("memory.used_percent", true),
            ("pipeline.packets_lost", false)
        ]
    );
}

#[tokio::test]
async fn the_history_has_the_documented_shape() {
    let dir = tempfile::tempdir().unwrap();
    let (history, _) = filled(&dir.path().join("metrics"));
    let app = app(Some(history));
    let (status, body) = get(
        &app,
        "/api/v1/metrics/history?names=memory.used_percent,pipeline.packets_lost,nope&range=15m",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["tier"], "minute");
    assert_eq!(body["stepSeconds"], 60);
    assert!(body["from"].as_str().unwrap().ends_with('Z'));
    let series = body["series"].as_array().unwrap();
    assert_eq!(series.len(), 3);
    let memory = &series[0];
    assert_eq!(memory["name"], "memory.used_percent");
    assert_eq!(memory["unit"], "percent");
    assert_eq!(memory["kind"], "gauge");
    let points = memory["points"].as_array().unwrap();
    assert_eq!(points.len(), 15);
    // A point is [time, min, mean, max, last]; the minutes before the start are gaps.
    assert!(points[0][1].is_null());
    let filled_points: Vec<_> = points.iter().filter(|p| !p[1].is_null()).collect();
    assert!(filled_points.len() >= 9, "{}", filled_points.len());
    let first = filled_points[0];
    assert_eq!(first[1], 41.5);
    assert_eq!(first[2], 41.5);
    assert_eq!(first[3], 41.5);
    assert_eq!(first[4], 41.5);
    assert_eq!(memory["summary"]["mean"], 41.5);
    assert_eq!(memory["latest"]["value"], 41.5);
    assert!(memory["previous"].is_null());
    // A counter with a constant value has no change; an unknown name is empty with no kind.
    assert_eq!(series[1]["kind"], "counter");
    assert_eq!(series[1]["summary"]["change"], 0.0);
    assert_eq!(series[2]["kind"], Value::Null);
    assert_eq!(series[2]["points"], json!([]));
    // Every series of an answer has the same times.
    let times = |s: &Value| -> Vec<Value> {
        s["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p[0].clone())
            .collect()
    };
    assert_eq!(times(&series[0]), times(&series[1]));
}

#[tokio::test]
async fn max_points_joins_whole_steps_and_compare_adds_the_previous_period() {
    let dir = tempfile::tempdir().unwrap();
    let (history, _) = filled(&dir.path().join("metrics"));
    let app = app(Some(history));
    let (_, body) = get(
        &app,
        "/api/v1/metrics/history?names=memory.used_percent&range=1h&maxPoints=10&compare=previous",
    )
    .await;
    assert_eq!(body["stepSeconds"], 360);
    let series = &body["series"][0];
    assert!(series["points"].as_array().unwrap().len() <= 10);
    // The previous hour is empty: the run is ten minutes old.
    assert!(series["previous"].is_null());
    // A zoom on the last five minutes: the five minutes before it exist (fine tier, 5 s).
    let from = chrono_free_time(START + 300);
    let to = chrono_free_time(START + 600);
    let (status, body) = get(
        &app,
        &format!(
            "/api/v1/metrics/history?names=memory.used_percent&from={from}&to={to}&compare=previous"
        ),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["tier"], "fine");
    let series = &body["series"][0];
    assert!(!series["previous"].is_null());
    assert_eq!(
        series["previous"]["points"].as_array().unwrap().len(),
        series["points"].as_array().unwrap().len()
    );
}

#[tokio::test]
async fn a_bad_query_is_refused_with_every_problem_named() {
    let dir = tempfile::tempdir().unwrap();
    let (history, _) = filled(&dir.path().join("metrics"));
    let app = app(Some(history));
    let (status, body) = get(&app, "/api/v1/metrics/history?range=2h&maxPoints=3").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "metrics.invalid_query");
    let fields: Vec<&str> = body["error"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["field"].as_str().unwrap())
        .collect();
    assert!(fields.contains(&"range"), "{fields:?}");
    assert!(fields.contains(&"maxPoints"), "{fields:?}");
    assert!(fields.contains(&"names"), "{fields:?}");
}

#[test]
fn the_routes_need_the_monitor_permission() {
    let routes = api_routes();
    let found: Vec<_> = routes
        .table()
        .entries()
        .iter()
        .filter(|d| d.path.starts_with("/api/v1/metrics/"))
        .map(|d| (d.method, d.path, d.access.name()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "GET",
                "/api/v1/metrics/series",
                Permission::MonitorView.name()
            ),
            (
                "GET",
                "/api/v1/metrics/history",
                Permission::MonitorView.name()
            ),
        ]
    );
}

/// RFC 3339 UTC text of Unix seconds.
fn chrono_free_time(seconds: u64) -> String {
    let days = seconds / 86_400;
    let rest = seconds % 86_400;
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = i64::try_from(days).unwrap() + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}
