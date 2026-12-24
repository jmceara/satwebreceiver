// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history resources (task 226): the stored names with the unit and the
//! provenance of the monitor (a name no longer published is `current: false`), the series with
//! server-side downsampling (never more than `maxPoints` points, a 30-day range included), an
//! unknown name with an empty series, `null` for a minute with no value, the validation of every
//! parameter in the standard error format, and `api.not_implemented` without the history.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, QUALITY_MEASUREMENTS_PATH, QUALITY_SERIES_PATH,
    SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Monitor, MonitorSettings, QualityMinute,
    QualityPoint, QualityStore, Reading, SourceFailure, Value as MonitorValue,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::quality::{MinuteAggregate, insert_minutes_blocking};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Published;

impl MeasurementSource for Published {
    fn id(&self) -> &'static str {
        "published"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new("reception.sample_loss", "samples", true),
            MeasurementSpec::new("pipeline.frames_decoded", "frames", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![
            Reading::measured("reception.sample_loss", MonitorValue::Integer(3)),
            Reading::estimate("pipeline.frames_decoded", MonitorValue::Integer(9)),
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

fn row(name: &'static str, minute: i64, value: f64, samples: u64) -> QualityMinute {
    QualityMinute {
        name,
        point: QualityPoint {
            minute,
            min: Some(value - 1.0),
            max: Some(value + 1.0),
            mean: Some(value),
            last: Some(value + 0.5),
            samples,
            unavailable: 0,
        },
    }
}

/// A row as task 226 wrote it in the database.
fn old_row(name: &str, minute: i64, value: f64) -> MinuteAggregate {
    MinuteAggregate {
        name: name.to_owned(),
        minute,
        min: Some(value),
        max: Some(value),
        mean: Some(value),
        last: Some(value),
        samples: 60,
        unavailable: 0,
    }
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn now_minute() -> i64 {
    i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            / 60,
    )
    .unwrap()
}

fn rfc3339(minute: i64) -> String {
    let time = time::OffsetDateTime::from_unix_timestamp(minute * 60).unwrap();
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    )
}

struct Fixture {
    app: Router,
    database: Database,
    store: QualityStore,
    now: i64,
    _dir: tempfile::TempDir,
}

fn fixture() -> Fixture {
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
    let monitor = Monitor::new(MonitorSettings::from_profile(platform().profile()));
    monitor.register(Box::new(Published)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    let store = QualityStore::new(dir.path().join("metrics"));
    let context = base_context()
        .with_monitor(monitor)
        .with_quality(database.clone(), store.clone());
    let now = now_minute();
    // Two hours of minutes of a published measurement, and the minutes of one no longer published.
    // The first half is on the disk, the rest in memory.
    for m in 0..120 {
        if m == 60 {
            store.flush().unwrap();
        }
        store.push(vec![row(
            "reception.sample_loss",
            now - 120 + m,
            f64::from(i32::try_from(m).unwrap()),
            60,
        )]);
    }
    store.push(vec![row("pipeline.old_measurement", now - 10, 5.0, 60)]);
    store.push(vec![QualityMinute {
        name: "pipeline.frames_decoded",
        point: QualityPoint {
            minute: now - 5,
            min: None,
            max: None,
            mean: None,
            last: None,
            samples: 0,
            unavailable: 60,
        },
    }]);
    Fixture {
        app: router(context),
        database,
        store,
        now,
        _dir: dir,
    }
}

#[tokio::test]
async fn the_measurements_list_the_stored_names_with_the_monitor_unit_and_provenance() {
    let f = fixture();
    let (status, body) = get(&f.app, QUALITY_MEASUREMENTS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], true);
    assert_eq!(body["keepDays"], 30);
    let list = body["measurements"].as_array().unwrap();
    let by = |name: &str| list.iter().find(|m| m["name"] == name).unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(by("reception.sample_loss")["unit"], "samples");
    assert_eq!(by("reception.sample_loss")["provenance"], "measured");
    assert_eq!(by("reception.sample_loss")["current"], true);
    assert_eq!(by("pipeline.frames_decoded")["provenance"], "estimate");
    // A name the monitor no longer publishes keeps its history and says so.
    let old = by("pipeline.old_measurement");
    assert_eq!(old["current"], false);
    assert_eq!(old["unit"], Value::Null);
    assert_eq!(old["provenance"], Value::Null);
    assert!(old["lastStoredAt"].as_str().unwrap().ends_with('Z'));
    // The list takes no parameter.
    let (status, body) = get(&f.app, &format!("{QUALITY_MEASUREMENTS_PATH}?x=1")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "quality.invalid_query");
    assert!(f.database.shutdown(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn a_series_is_returned_with_its_points_and_null_for_a_minute_without_a_value() {
    let f = fixture();
    let from = rfc3339(f.now - 120);
    let to = rfc3339(f.now);
    let path = format!(
        "{QUALITY_SERIES_PATH}?names=reception.sample_loss,pipeline.frames_decoded,nothing.here&from={from}&to={to}&maxPoints=720"
    );
    let (status, body) = get(&f.app, &path).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["bucketMinutes"], 1);
    let series = body["series"].as_array().unwrap();
    assert_eq!(series.len(), 3);
    assert_eq!(series[0]["name"], "reception.sample_loss");
    assert_eq!(series[0]["unit"], "samples");
    let points = series[0]["points"].as_array().unwrap();
    assert_eq!(points.len(), 120);
    // [minuteStart, min, mean, max, last, samples, unavailable]
    assert_eq!(
        points[0][0],
        format!("{}.000Z", rfc3339(f.now - 120).trim_end_matches('Z'))
    );
    assert_eq!(points[0][1], -1.0);
    assert_eq!(points[0][2], 0.0);
    assert_eq!(points[0][3], 1.0);
    assert_eq!(points[0][4], 0.5);
    assert_eq!(points[0][5], 60);
    assert_eq!(points[0][6], 0);
    // A minute whose samples were all unavailable has no value, never zero.
    let frames = series[1]["points"].as_array().unwrap();
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0][1], Value::Null);
    assert_eq!(frames[0][2], Value::Null);
    assert_eq!(frames[0][5], 0);
    assert_eq!(frames[0][6], 60);
    // A name nothing was stored for has an empty series and no unit.
    assert_eq!(series[2]["name"], "nothing.here");
    assert_eq!(series[2]["unit"], Value::Null);
    assert_eq!(series[2]["points"].as_array().unwrap().len(), 0);
    assert!(f.database.shutdown(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn the_rows_written_in_the_database_before_the_store_are_still_served() {
    let f = fixture();
    let mut old: Vec<_> = (0..30)
        .map(|m| old_row("reception.sample_loss", f.now - 150 + m, 7.0))
        .collect();
    old.push(old_row("pipeline.before", f.now - 140, 3.0));
    insert_minutes_blocking(&f.database, old).unwrap();
    let (_, body) = get(&f.app, QUALITY_MEASUREMENTS_PATH).await;
    let list = body["measurements"].as_array().unwrap();
    let found: Vec<_> = list.iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(
        found,
        [
            "pipeline.before",
            "pipeline.frames_decoded",
            "pipeline.old_measurement",
            "reception.sample_loss"
        ]
    );
    let (from, to) = (rfc3339(f.now - 150), rfc3339(f.now));
    for (max_points, expected) in [(720, 150), (15, 15), (10, 10)] {
        let (status, body) = get(
            &f.app,
            &format!(
                "{QUALITY_SERIES_PATH}?names=reception.sample_loss&from={from}&to={to}&maxPoints={max_points}"
            ),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let points = body["series"][0]["points"].as_array().unwrap();
        assert_eq!(points.len(), expected);
        assert_eq!(points[0][2], 7.0);
        let samples: u64 = points.iter().map(|p| p[5].as_u64().unwrap()).sum();
        assert_eq!(samples, 150 * 60);
        assert!(
            points
                .windows(2)
                .all(|w| w[0][0].as_str().unwrap() < w[1][0].as_str().unwrap())
        );
    }
    assert!(f.database.shutdown(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn a_long_range_is_downsampled_to_at_most_max_points() {
    let f = fixture();
    // The default range is the last hour: 60 minutes in 720 points are not aggregated.
    let (_, body) = get(
        &f.app,
        &format!("{QUALITY_SERIES_PATH}?names=reception.sample_loss"),
    )
    .await;
    assert_eq!(body["bucketMinutes"], 1);
    // Thirty days of minutes in at most 720, 100 and 10 points.
    let minutes = 30 * 24 * 60;
    for m in 0..minutes {
        f.store.push(vec![row(
            "pipeline.long",
            f.now - minutes + m,
            f64::from(i32::try_from(m % 10).unwrap()),
            60,
        )]);
        if m % 1_000 == 999 {
            f.store.flush().unwrap();
        }
    }
    let from = rfc3339(f.now - minutes);
    let to = rfc3339(f.now);
    for max_points in [10_usize, 100, 720, 2000] {
        let path = format!(
            "{QUALITY_SERIES_PATH}?names=pipeline.long&from={from}&to={to}&maxPoints={max_points}"
        );
        let (status, body) = get(&f.app, &path).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let points = body["series"][0]["points"].as_array().unwrap();
        assert!(!points.is_empty());
        assert!(
            points.len() <= max_points,
            "{} for {max_points}",
            points.len()
        );
        let bucket = usize::try_from(body["bucketMinutes"].as_u64().unwrap()).unwrap();
        assert_eq!(
            bucket,
            usize::try_from(minutes).unwrap().div_ceil(max_points)
        );
        let samples: u64 = points.iter().map(|p| p[5].as_u64().unwrap()).sum();
        assert_eq!(
            samples,
            60 * u64::try_from(minutes).unwrap(),
            "{max_points}"
        );
    }
    assert!(f.database.shutdown(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn the_parameters_are_validated_with_the_standard_error_format() {
    let f = fixture();
    let from = rfc3339(f.now - 60);
    let to = rfc3339(f.now);
    let too_long_from = rfc3339(f.now - 31 * 24 * 60);
    let thirteen = (0..13)
        .map(|n| format!("pipeline.n{n}"))
        .collect::<Vec<_>>()
        .join(",");
    for (query, field) in [
        (String::new(), "names"),
        ("names=".to_owned(), "names"),
        (format!("names={thirteen}"), "names"),
        ("names=Upper.Case".to_owned(), "names"),
        ("names=a,a".to_owned(), "names"),
        ("names=a&maxPoints=9".to_owned(), "maxPoints"),
        ("names=a&maxPoints=2001".to_owned(), "maxPoints"),
        ("names=a&maxPoints=abc".to_owned(), "maxPoints"),
        ("names=a&from=yesterday".to_owned(), "from"),
        (format!("names=a&from={to}&to={from}"), "to"),
        (format!("names=a&from={too_long_from}&to={to}"), "from"),
        ("names=a&interval=5".to_owned(), "query"),
        ("names=a&names=b".to_owned(), "query"),
    ] {
        let (status, body) = get(&f.app, &format!("{QUALITY_SERIES_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["code"], "quality.invalid_query", "{query}");
        let fields: Vec<&str> = body["error"]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["field"].as_str().unwrap())
            .collect();
        assert!(fields.contains(&field), "{query}: {fields:?}");
    }
    // The limits themselves are accepted.
    for query in [
        "names=a&maxPoints=10",
        "names=a&maxPoints=2000",
        "names=a,b,c,d,e,f,g,h,i,j,k,l",
    ] {
        let (status, body) = get(&f.app, &format!("{QUALITY_SERIES_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
    }
    assert!(f.database.shutdown(std::time::Duration::from_secs(5)));
}

#[tokio::test]
async fn without_the_history_the_resources_are_not_implemented() {
    let app = router(base_context());
    for path in [
        QUALITY_MEASUREMENTS_PATH.to_owned(),
        format!("{QUALITY_SERIES_PATH}?names=a"),
    ] {
        let (status, body) = get(&app, &path).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
}
