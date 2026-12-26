// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote SDR sources in the API (task 283, ADR-034): the `remote` part of the device list and of
//! the status, the "test connection" action against the scriptable `rtl_tcp` test server (success,
//! each failure, the time limit, a source in use, the connection limit) and the configuration
//! write of `sdr.remoteSources` (validation by path, the refusal of a change that reaches an owned
//! source). Permissions: `every_route_enforces_its_declared_access` of `tests/auth.rs` covers the
//! new route; the viewer role lacks `config.change`. No network beyond loopback, no dongle.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SaveCheck, SdrServices,
    SystemStatus, router,
};
use swr_config::{ConfigManager, SdrRemoteSource, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_device::{
    AcquisitionSettings, ConnectionManager, ConnectionSettings, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, ManualClock, ReconnectPolicy, RemoteSource,
    StaticRemoteSources,
};
use swr_sdr_hal::DriverId;
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};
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

/// The greeting of an `rtl_tcp` server: `RTL0`, tuner type (5: R820T) and gain count.
fn greeting() -> Vec<u8> {
    let mut bytes = b"RTL0".to_vec();
    bytes.extend_from_slice(&5_u32.to_be_bytes());
    bytes.extend_from_slice(&29_u32.to_be_bytes());
    bytes
}

fn server() -> TestServer {
    TestServer::start(ServerScript {
        greeting: greeting(),
        rate: Some(400_000),
        chunk_bytes: 4096,
        ..ServerScript::default()
    })
    .unwrap()
}

/// The source `name` of the `rtl_tcp` protocol at a loopback port.
fn source(name: &str, port: u16) -> RemoteSource {
    let mut source = RemoteSource::new(name, DriverId::RtlTcp, "127.0.0.1", port);
    source.endpoint.connect_timeout = Duration::from_secs(2);
    source.policy = ReconnectPolicy {
        enabled: true,
        initial_interval: Duration::from_secs(2),
        max_interval: Duration::from_secs(8),
    };
    source
}

fn config_source(name: &str, port: u16) -> SdrRemoteSource {
    SdrRemoteSource::new(name, name, "rtltcp", "127.0.0.1", port)
}

struct Check(ConnectionManager);

impl SaveCheck for Check {
    fn check(&self, current: &Settings, candidate: &Settings) -> Result<(), swr_core::Error> {
        self.0
            .check_remote_sources(&current.sdr, &candidate.sdr)
            .map_err(swr_core::Error::from)
    }

    fn saved(&self) {}
}

struct Rig {
    app: Router,
    connections: ConnectionManager,
    clock: ManualClock,
}

fn rig(max_connected: usize, sources: Vec<RemoteSource>) -> Rig {
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    let mut settings = Settings::default();
    for source in &sources {
        settings
            .sdr
            .remote_sources
            .push(config_source(&source.source_id, source.endpoint.port));
    }
    devices.set_remote_sources(Arc::new(StaticRemoteSources::new(sources)));
    devices.scan_now();
    let clock = ManualClock::new();
    let connections = ConnectionManager::with_clock(
        devices,
        ConnectionSettings {
            max_connected,
            command_timeout: Duration::from_secs(5),
            open_timeout: Duration::from_secs(5),
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                read_timeout: Duration::from_millis(5),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
        Arc::new(clock.clone()),
    );
    let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    manager
        .apply(manager.snapshot().revision(), settings)
        .unwrap();
    let config =
        ConfigServices::new(manager, None).with_save_check(Arc::new(Check(connections.clone())));
    let context = base_context()
        .with_config(config)
        .with_sdr(SdrServices::new(connections.clone()));
    Rig {
        app: router(context),
        connections,
        clock,
    }
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    if_match: Option<&str>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method != Method::GET {
        request = request
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, "application/json");
    }
    if let Some(tag) = if_match {
        request = request.header(header::IF_MATCH, tag);
    }
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    let json = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (parts.status, json)
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    call(app, Method::GET, path, None, None).await
}

async fn post(app: &Router, path: &str) -> (StatusCode, Value) {
    call(app, Method::POST, path, None, None).await
}

fn id(name: &str) -> DeviceId {
    DeviceId::remote(DriverId::RtlTcp, name)
}

fn path(name: &str, tail: &str) -> String {
    format!("/api/v1/sdr/devices/rtltcp:net:{name}{tail}")
}

fn test_path(name: &str) -> String {
    format!("/api/v1/sdr/remote-sources/{name}/test")
}

#[tokio::test]
async fn the_list_says_where_a_source_is_without_opening_a_connection() {
    let server = server();
    let rig = rig(2, vec![source("shedtlswas", server.port())]);
    let (status, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    assert_eq!(status, StatusCode::OK);
    let entry = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "rtltcp:net:shedtlswas")
        .expect("the source is listed");
    let remote = &entry["remote"];
    assert_eq!(remote["sourceId"], "shedtlswas");
    assert_eq!(remote["protocol"], "rtltcp");
    assert_eq!(remote["host"], "127.0.0.1");
    assert_eq!(remote["port"], server.port());
    assert_eq!(remote["driverState"], "Available");
    assert_eq!(remote["unreachable"], Value::Null);
    assert_eq!(remote["server"], Value::Null);
    assert_eq!(remote["attempt"], 0);
    assert_eq!(remote["nextAttemptInMs"], Value::Null);
    // Listing never connects.
    assert_eq!(server.accepted(), 0);
    // A device that is not a remote source says nothing remote.
    assert!(
        list["devices"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["id"] != "rtltcp:net:shedtlswas")
            .all(|d| d["remote"].is_null())
    );
}

#[tokio::test]
async fn the_test_reads_what_the_server_greets_with_and_leaves_nothing_open() {
    let server = server();
    let rig = rig(1, vec![source("shedttrwts", server.port())]);
    let (status, body) = post(&rig.app, &test_path("shedttrwts")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], true, "{body}");
    assert_eq!(body["sourceId"], "shedttrwts");
    assert_eq!(body["protocol"], "rtltcp");
    assert_eq!(body["host"], "127.0.0.1");
    assert!(body["elapsedMs"].is_u64());
    assert_eq!(body["reason"], Value::Null);
    let model = body["server"]["model"].as_str().unwrap();
    assert!(model.contains("R820T"), "{model}");
    assert_eq!(server.accepted(), 1);
    // The place the test held is free again and the source is not owned.
    assert!(rig.connections.connected().is_empty());
    assert!(server.wait_until(Duration::from_secs(5), |s| s.closed_by_client() == 1));
    let (_, again) = post(&rig.app, &test_path("shedttrwts")).await;
    assert_eq!(again["ok"], true, "{again}");
}

#[tokio::test]
async fn a_server_that_is_off_is_an_answer_with_the_reason_not_a_reconnection() {
    let mut off = server();
    off.stop();
    let rig = rig(1, vec![source("shedastioi", off.port())]);
    let (status, body) = post(&rig.app, &test_path("shedastioi")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], false);
    assert_eq!(body["server"], Value::Null);
    let code = body["reason"]["code"].as_str().unwrap();
    // A closed loopback port refuses at once on Linux and times out on Windows.
    assert!(
        ["sdr.connection_refused", "sdr.connection_timeout"].contains(&code),
        "{code}"
    );
    // Nothing is owned and nothing reconnects: a test is one attempt.
    assert!(rig.connections.connected().is_empty());
    rig.clock.advance(Duration::from_secs(60));
    assert!(rig.connections.connected().is_empty());
    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let entry = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "rtltcp:net:shedastioi")
        .unwrap();
    assert_eq!(entry["remote"]["attempt"], 0);
}

#[tokio::test]
async fn a_server_that_never_greets_is_given_up_within_the_time_of_the_source() {
    // Accepts and says nothing: a server busy with another client.
    let silent = TestServer::start(ServerScript {
        stream: false,
        ..ServerScript::default()
    })
    .unwrap();
    let mut slow = source("quietastngi", silent.port());
    slow.endpoint.connect_timeout = Duration::from_secs(1);
    let rig = rig(1, vec![slow]);
    let started = Instant::now();
    let (status, body) = post(&rig.app, &test_path("quietastngi")).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["ok"], false);
    assert_eq!(body["reason"]["code"], "sdr.device_busy");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn another_protocol_on_the_port_is_reported_not_echoed() {
    let wrong = TestServer::start(ServerScript {
        greeting: b"SSH-2.0-OpenSSH_9.6\r\n".to_vec(),
        ..ServerScript::default()
    })
    .unwrap();
    let rig = rig(1, vec![source("sshapotpi", wrong.port())]);
    let (_, body) = post(&rig.app, &test_path("sshapotpi")).await;
    assert_eq!(body["ok"], false);
    assert_eq!(body["reason"]["code"], "sdr.protocol_error");
    // The bytes the server sent never reach the answer.
    assert!(!body.to_string().contains("OpenSSH"));
}

#[tokio::test]
async fn an_unknown_source_a_source_in_use_and_a_full_limit_are_refused() {
    let server = server();
    let rig = rig(
        1,
        vec![
            source("shedausasi", server.port()),
            source("barnausasi", server.port()),
        ],
    );
    let (status, body) = post(&rig.app, &test_path("nowhere")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "device.not_listed");
    // Connected: the test would disturb it.
    let (status, _) = post(&rig.app, &path("shedausasi", "/connect")).await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = post(&rig.app, &test_path("shedausasi")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "device.already_connected");
    // The only place is taken: another source's test needs one.
    let (status, body) = post(&rig.app, &test_path("barnausasi")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "device.limit_reached");
    rig.connections.disconnect(&id("shedausasi")).unwrap();
}

#[tokio::test]
async fn a_source_that_is_waited_for_shows_the_attempt_the_reason_and_the_time_to_the_next() {
    let mut off = server();
    off.stop();
    let rig = rig(1, vec![source("shedastiwf", off.port())]);
    // The operator's Connect to a host that is off: owned, waiting, with the cause.
    let (status, body) = post(&rig.app, &path("shedastiwf", "/connect")).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["code"], "device.reconnecting");
    let (_, status_body) = get(&rig.app, &path("shedastiwf", "/status")).await;
    assert_eq!(status_body["state"]["lifecycle"], "reconnecting");
    assert_eq!(status_body["state"]["standardState"], "Warning");
    let code = status_body["state"]["reason"]["code"].as_str().unwrap();
    assert!(
        ["sdr.connection_refused", "sdr.connection_timeout"].contains(&code),
        "{code}"
    );
    assert_eq!(status_body["readOnly"], false);
    assert_eq!(status_body["remote"]["nextAttemptInMs"], 2000);
    assert_eq!(status_body["remote"]["receivedBytesPerSecond"], Value::Null);
    rig.clock.advance(Duration::from_millis(500));
    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let entry = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == "rtltcp:net:shedastiwf")
        .unwrap();
    assert_eq!(entry["remote"]["nextAttemptInMs"], 1500);
    assert_eq!(entry["availability"]["lifecycle"], "reconnecting");
    rig.connections.disconnect(&id("shedastiwf")).unwrap();
    let (_, after) = get(&rig.app, &path("shedastiwf", "/status")).await;
    assert_eq!(after["remote"]["nextAttemptInMs"], Value::Null);
}

#[tokio::test]
async fn a_connected_source_reports_the_bytes_it_receives() {
    let server = server();
    let rig = rig(1, vec![source("shedacsrtb", server.port())]);
    let (status, _) = post(&rig.app, &path("shedacsrtb", "/connect")).await;
    assert_eq!(status, StatusCode::OK);
    // A first configuration starts the stream and its throughput measurement.
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        &path("shedacsrtb", "/settings"),
        Some(json!({
            "frequencyHz": 137_100_000,
            "sampleRateSps": 1_024_000,
            "gain": { "overallDb": 19.7 }
        })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    rig.connections.start_stream(&id("shedacsrtb")).unwrap();
    // The throughput is measured between two status snapshots, which follow the manager's clock.
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut bytes = Value::Null;
    // The first reading can be 0.0 (a snapshot taken before the first block arrived); wait for a
    // positive one and show the last value if the deadline passes.
    while !bytes.as_f64().is_some_and(|b| b > 0.0) && Instant::now() < deadline {
        rig.clock.advance(Duration::from_secs(1));
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (_, status_body) = get(&rig.app, &path("shedacsrtb", "/status")).await;
        assert_eq!(status_body["remote"]["nextAttemptInMs"], Value::Null);
        bytes = status_body["remote"]["receivedBytesPerSecond"].clone();
        if bytes.as_f64().is_some_and(|b| b > 0.0) {
            // 8-bit I/Q: two bytes a sample, so the figure is twice the samples a second.
            let samples = status_body["stream"]["throughputSps"].as_f64().unwrap();
            assert!(
                (bytes.as_f64().unwrap() - samples * 2.0).abs() < 1.0,
                "{status_body}"
            );
        }
    }
    assert!(
        bytes.as_f64().is_some_and(|b| b > 0.0),
        "no positive reading before the deadline; last value {bytes}"
    );
    rig.connections.disconnect(&id("shedacsrtb")).unwrap();
}

async fn sdr_section(app: &Router) -> (String, Value) {
    let (_, config) = get(app, "/api/v1/config").await;
    (
        config["revision"].to_string().trim_matches('"').to_owned(),
        config["settings"]["sdr"].clone(),
    )
}

#[tokio::test]
async fn the_configuration_write_validates_by_path_and_keeps_an_owned_source() {
    let server = server();
    let rig = rig(1, vec![source("shedtcwvbp", server.port())]);
    let (revision, mut sdr) = sdr_section(&rig.app).await;
    let tag = format!("\"{revision}\"");
    // A host that is not a name or an address: refused with the path of the field.
    sdr["remoteSources"][0]["host"] = json!("http://pi.local/");
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(sdr.clone()),
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "config.validation_failed");
    let fields = body["error"]["fields"].to_string();
    assert!(fields.contains("sdr.remoteSources"), "{fields}");
    assert!(fields.contains("host"), "{fields}");
    // The same document with a good host: a source nobody owns changes at once.
    sdr["remoteSources"][0]["host"] = json!("127.0.0.1");
    sdr["remoteSources"][0]["name"] = json!("Shed receiver");
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(sdr.clone()),
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // Owned: removal and an endpoint change are refused, a name change is not.
    let (status, _) = post(&rig.app, &path("shedtcwvbp", "/connect")).await;
    assert_eq!(status, StatusCode::OK);
    let (revision, mut sdr) = sdr_section(&rig.app).await;
    let tag = format!("\"{revision}\"");
    let mut removed = sdr.clone();
    removed["remoteSources"] = json!([]);
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(removed),
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "device.remote_source_in_use");
    sdr["remoteSources"][0]["port"] = json!(server.port().wrapping_add(1).max(1024));
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(sdr.clone()),
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "device.remote_source_in_use");
    sdr["remoteSources"][0]["port"] = json!(server.port());
    sdr["remoteSources"][0]["name"] = json!("Renamed while connected");
    let (status, body) = call(
        &rig.app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(sdr),
        Some(&tag),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    rig.connections.disconnect(&id("shedtcwvbp")).unwrap();
}
