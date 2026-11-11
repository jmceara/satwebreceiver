// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the monitoring resources and of the `monitor.snapshot` channel: the REST contract,
//! the shared samples, and a slow WebSocket client (coalescing, no growth).

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, ApiServer, Asset, AssetSource, SystemStatus, plan, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Monitor, MonitorSettings, Reading,
    SourceFailure, Value as MonitorValue,
};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{WebSocketStream, client_async};
use tower::ServiceExt;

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

fn context(monitor: Monitor) -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_monitor(monitor)
}

fn settings() -> MonitorSettings {
    MonitorSettings::from_profile(platform().profile())
}

/// A source with one value of each provenance, so the contract shows all of them.
struct Mixed;

impl MeasurementSource for Mixed {
    fn id(&self) -> &'static str {
        "mixed"
    }
    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }
    fn specs(&self) -> Vec<MeasurementSpec> {
        let spec = |name, unit, history| MeasurementSpec {
            name,
            unit,
            history,
        };
        vec![
            spec("general.uptime", "s", true),
            spec("general.os", "text", false),
            spec("general.hardware_model", "text", false),
            spec("memory.used_percent", "percent", true),
            spec("cpu.temperature_celsius", "celsius", true),
        ]
    }
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![
            Reading::measured("general.uptime", MonitorValue::Integer(3725)),
            Reading::measured(
                "general.os",
                MonitorValue::Text("Debian GNU/Linux 12".to_owned()),
            ),
            Reading::unavailable("general.hardware_model"),
            Reading::calculated("memory.used_percent", MonitorValue::Number(41.5)),
            Reading::estimate("cpu.temperature_celsius", MonitorValue::Number(52.0)),
        ])
    }
}

fn sampled_monitor() -> Monitor {
    let monitor = Monitor::new(settings());
    monitor.register(Box::new(Mixed)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    monitor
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

fn verify_sample(name: &str, actual: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api")
        .join(name);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(actual).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
    });
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(actual, &expected, "sample {name} is out of date");
}

const SAMPLE_TIME: &str = "2026-11-10T14:03:07.120Z";

/// The snapshot with the moments replaced by the fixed one of the samples (after checking that
/// they are RFC 3339 times) and the sequence by 1.
fn normalized_snapshot(mut value: Value) -> Value {
    value["time"] = json!(SAMPLE_TIME);
    for measurement in value["measurements"].as_array_mut().unwrap() {
        if !measurement["sampledAt"].is_null() {
            let text = measurement["sampledAt"].as_str().unwrap();
            assert!(text.ends_with('Z') && text.len() == 24, "{text}");
            measurement["sampledAt"] = json!(SAMPLE_TIME);
        }
    }
    value
}

#[tokio::test]
async fn the_snapshot_has_the_documented_fields_and_provenance() {
    let app = router(context(sampled_monitor()));
    let (status, body) = get(&app, "/api/v1/monitor/snapshot").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["sequence"], 1);
    assert_eq!(body["degradationLevel"], "normal");
    let list = body["measurements"].as_array().unwrap();
    assert_eq!(list.len(), 5);
    let by = |name: &str| list.iter().find(|m| m["name"] == name).unwrap();
    assert_eq!(by("general.uptime")["value"], 3725);
    assert_eq!(by("general.uptime")["provenance"], "measured");
    assert_eq!(by("general.os")["value"], "Debian GNU/Linux 12");
    assert!(by("general.hardware_model")["value"].is_null());
    assert_eq!(by("general.hardware_model")["provenance"], "unavailable");
    assert_eq!(by("memory.used_percent")["provenance"], "calculated");
    assert_eq!(by("cpu.temperature_celsius")["provenance"], "estimate");
    assert_eq!(by("cpu.temperature_celsius")["unit"], "celsius");
}

#[tokio::test]
async fn the_snapshot_matches_the_shared_sample() {
    let app = router(context(sampled_monitor()));
    let (_, body) = get(&app, "/api/v1/monitor/snapshot").await;
    verify_sample("monitor-snapshot.json", &normalized_snapshot(body));
}

#[tokio::test]
async fn a_monitor_with_no_sample_reports_every_value_unavailable() {
    let monitor = Monitor::new(settings());
    monitor.register(Box::new(Mixed)).unwrap();
    let app = router(context(monitor));
    let (_, body) = get(&app, "/api/v1/monitor/snapshot").await;
    for measurement in body["measurements"].as_array().unwrap() {
        assert!(measurement["value"].is_null());
        assert_eq!(measurement["provenance"], "unavailable");
        assert!(measurement["sampledAt"].is_null());
    }
}

#[tokio::test]
async fn the_history_lists_the_points_oldest_first() {
    let monitor = sampled_monitor();
    monitor.sample_group(IntervalGroup::Fast);
    let app = router(context(monitor));
    let (status, body) = get(&app, "/api/v1/monitor/history/memory.used_percent").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["name"], "memory.used_percent");
    assert_eq!(body["unit"], "percent");
    assert!(body["capacity"].as_u64().unwrap() >= 30);
    let points = body["points"].as_array().unwrap();
    assert_eq!(points.len(), 2);
    assert_eq!(points[0]["value"], 41.5);
    let times: Vec<_> = points.iter().map(|p| p["time"].as_str().unwrap()).collect();
    assert!(times[0] <= times[1]);

    let mut sample = body.clone();
    for point in sample["points"].as_array_mut().unwrap() {
        point["time"] = json!(SAMPLE_TIME);
    }
    verify_sample("monitor-history.json", &sample);
}

#[tokio::test]
async fn a_measurement_without_history_has_an_empty_one() {
    let app = router(context(sampled_monitor()));
    let (status, body) = get(&app, "/api/v1/monitor/history/general.os").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["capacity"], 0);
    assert_eq!(body["points"], json!([]));
}

#[tokio::test]
async fn an_unknown_measurement_answers_404_in_the_error_format() {
    let app = router(context(sampled_monitor()));
    let (status, body) = get(&app, "/api/v1/monitor/history/nothing.here").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "monitor.unknown_measurement");
    assert_eq!(body["error"]["class"], "not_found");
}

#[tokio::test]
async fn the_monitor_resources_answer_get_only() {
    let app = router(context(sampled_monitor()));
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/monitor/snapshot")
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

// --- WebSocket --------------------------------------------------------------------------------

/// A source whose value changes at every sample.
struct Ticking(Arc<AtomicU64>);

impl MeasurementSource for Ticking {
    fn id(&self) -> &'static str {
        "ticking"
    }
    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }
    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![MeasurementSpec {
            name: "test.ticks",
            unit: "count",
            history: true,
        }]
    }
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(vec![Reading::measured(
            "test.ticks",
            MonitorValue::Integer(n),
        )])
    }
}

type Ws = WebSocketStream<TcpStream>;

async fn connect(addr: std::net::SocketAddr) -> Ws {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "http://localhost".parse().unwrap());
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request, stream).await.unwrap().0
}

async fn next_json(ws: &mut Ws) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(10), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

#[tokio::test]
async fn a_slow_client_gets_coalesced_snapshots_and_the_newest_value() {
    let ticks = Arc::new(AtomicU64::new(0));
    let monitor = Monitor::new(settings());
    monitor
        .register(Box::new(Ticking(Arc::clone(&ticks))))
        .unwrap();
    let context = context(monitor.clone());
    let mut network = swr_config::Settings::default().network;
    network.port = 0;
    let mut server = ApiServer::new(plan(&network).unwrap(), context.clone());
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();

    let mut ws = connect(addr).await;
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "m", "channel": "monitor.snapshot"}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "subscribed");
    // The snapshot on subscription.
    let first = next_json(&mut ws).await;
    assert_eq!(first["type"], "event");
    assert_eq!(first["channel"], "monitor.snapshot");

    // 200 samples in a burst while the client does not read.
    for _ in 0..200 {
        let sampling = monitor.clone();
        tokio::task::spawn_blocking(move || sampling.sample_group(IntervalGroup::Fast))
            .await
            .unwrap();
    }
    tokio::time::sleep(Duration::from_millis(800)).await;

    // The client reads now: far fewer messages than samples, the last one is the newest.
    let mut received = 0_u32;
    let mut last = Value::Null;
    while let Ok(Some(Ok(Message::Text(text)))) =
        tokio::time::timeout(Duration::from_millis(500), ws.next()).await
    {
        last = serde_json::from_str(text.as_str()).unwrap();
        received += 1;
    }
    assert!(received >= 1, "no snapshot arrived");
    assert!(received < 20, "{received} snapshots for 200 samples");
    let measurements = last["data"]["measurements"].as_array().unwrap();
    assert_eq!(measurements[0]["value"], 200);
    assert_eq!(last["data"]["sequence"], 200);

    shutdown.trigger();
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}
