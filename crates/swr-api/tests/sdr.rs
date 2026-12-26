// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the SDR device resources (task 204): the device list, the capabilities, the
//! probe, the operator's rescan and the `sdr.devices` channel, over the simulated driver. The
//! simulated bench is shared by the tests of this file, so each test names its own units and
//! never counts the others'.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, ApiServer, Asset, AssetSource, ConfigServices, SdrServices,
    SystemStatus, plan, router,
};
use swr_config::{ConfigManager, SdrDevice, SdrReconnect, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState,
};
use swr_device::{
    AcquisitionSettings, ConnectionManager, ConnectionSettings, ConsumerClass, DeviceId,
    DeviceManager, DiscoverySettings, DriverSource, ManualClock, SubscriberSpec,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{self, InstalledUnit, Pacing, Profile, SimulatedUnit};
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

fn connections(max_connected: usize) -> ConnectionManager {
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    ConnectionManager::with_clock(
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
        Arc::new(ManualClock::new()),
    )
}

/// A simulated unit on the bench and its identifier; the serial is `SIM-<name>`.
fn unit(name: &str, profile: Profile) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(name, profile)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

fn config_with(ids: &[&str]) -> ConfigServices {
    let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let mut settings = Settings::default();
    for id in ids {
        settings.sdr.devices.insert(
            (*id).to_owned(),
            SdrDevice {
                connect_at_startup: false,
                reconnect: SdrReconnect::default(),
                settings: None,
                bias_tee: false,
                record_at_startup: false,
                remote_identity: None,
            },
        );
    }
    manager
        .apply(manager.snapshot().revision(), settings)
        .unwrap();
    ConfigServices::new(manager, None)
}

struct Rig {
    app: Router,
    connections: ConnectionManager,
}

fn rig_with(max_connected: usize, interval: Duration, configured: &[&str]) -> Rig {
    let connections = connections(max_connected);
    let services = SdrServices::new(connections.clone()).with_min_rescan_interval(interval);
    let context = base_context()
        .with_config(config_with(configured))
        .with_sdr(services);
    Rig {
        app: router(context),
        connections,
    }
}

fn rig() -> Rig {
    rig_with(1, Duration::ZERO, &[])
}

async fn call(app: &Router, method: Method, path: &str) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method == Method::POST {
        request = request
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, "application/json");
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (parts.status, serde_json::from_slice(&bytes).unwrap())
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    call(app, Method::GET, path).await
}

async fn post(app: &Router, path: &str) -> (StatusCode, Value) {
    call(app, Method::POST, path).await
}

fn device<'a>(list: &'a Value, id: &DeviceId) -> Option<&'a Value> {
    list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id.as_str())
}

/// Whether an accepted-values set (a list or ranges) holds something.
fn has_values(set: &Value) -> bool {
    let kind = if set["kind"] == "list" {
        "values"
    } else {
        "ranges"
    };
    set[kind].as_array().is_some_and(|items| !items.is_empty())
}

fn tuning() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(250_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: swr_core::SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

// ---- without the services ---------------------------------------------------------------------

#[tokio::test]
async fn without_the_services_every_resource_answers_not_implemented() {
    let app = router(base_context());
    for (method, path) in [
        (Method::GET, "/api/v1/sdr/devices"),
        (Method::POST, "/api/v1/sdr/devices/rescan"),
        (
            Method::GET,
            "/api/v1/sdr/devices/simulated:sn:A/capabilities",
        ),
        (Method::POST, "/api/v1/sdr/devices/simulated:sn:A/probe"),
    ] {
        let (status, body) = call(&app, method, path).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented", "{path}");
    }
}

// ---- the list ---------------------------------------------------------------------------------

#[tokio::test]
async fn a_detected_device_is_listed_free_with_a_masked_serial() {
    let rig = rig();
    let (_unit, id) = unit("api-list-1234567", Profile::Full);
    let (status, _) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
    assert_eq!(status, StatusCode::OK);

    let (status, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    assert_eq!(status, StatusCode::OK);
    let entry = device(&list, &id).expect("the unit is listed");
    assert_eq!(entry["driver"], "simulated");
    assert_eq!(entry["simulated"], true);
    assert_eq!(entry["detected"], true);
    assert_eq!(entry["configured"], false);
    assert_eq!(entry["availability"]["state"], "free");
    assert_eq!(entry["availability"]["lifecycle"], "detected");
    assert_eq!(entry["availability"]["owner"], Value::Null);
    assert_eq!(entry["firmware"], Value::Null);
    assert_eq!(entry["capabilities"], "unknown");
    // At most the last four characters of the serial, never its start.
    assert_eq!(entry["serial"], "****************4567");
    assert!(list["scanIntervalSeconds"].as_u64().unwrap() >= 1);
    assert!(list["lastScan"].is_string());
    let drivers = list["drivers"].as_array().unwrap();
    assert!(drivers.iter().any(|d| d["id"] == "simulated"));
}

#[tokio::test]
async fn a_configured_device_that_is_not_detected_is_listed_as_disconnected() {
    let absent = "airspy:sn:A74068C82F6B6D5F";
    let (_unit, present) = unit("api-configured", Profile::Full);
    let rig = rig_with(1, Duration::ZERO, &[absent, present.as_str()]);
    rig.connections.devices().scan_now();

    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let missing = list["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == absent)
        .expect("the configured device is listed");
    assert_eq!(missing["detected"], false);
    assert_eq!(missing["configured"], true);
    assert_eq!(missing["driver"], "airspy");
    assert_eq!(missing["availability"]["state"], "disconnected");
    assert_eq!(missing["manufacturer"], Value::Null);
    assert_eq!(missing["serial"], "************6D5F");
    // A detected device that has an entry says so.
    assert_eq!(device(&list, &present).unwrap()["configured"], true);
}

#[tokio::test]
async fn an_owned_device_is_listed_with_its_state() {
    let rig = rig();
    let (_unit, id) = unit("api-owned", Profile::Full);
    rig.connections.devices().scan_now();
    rig.connections.connect(&id).unwrap();

    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let entry = device(&list, &id).unwrap();
    assert_eq!(entry["availability"]["state"], "owned");
    assert_eq!(entry["availability"]["lifecycle"], "connected");
    assert_eq!(entry["availability"]["standardState"], "Stopped");
    assert_eq!(entry["capabilities"], "live");
    rig.connections.disconnect(&id).unwrap();
    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    assert_eq!(device(&list, &id).unwrap()["availability"]["state"], "free");
    assert_eq!(device(&list, &id).unwrap()["capabilities"], "lastKnown");
}

#[tokio::test]
async fn a_device_whose_open_failed_is_listed_with_the_reason() {
    let rig = rig();
    let (installed, id) = unit("api-busy", Profile::Full);
    rig.connections.devices().scan_now();
    installed.faults().set_busy_on_open(true);
    assert!(rig.connections.connect(&id).is_err());

    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let entry = device(&list, &id).unwrap();
    assert_eq!(entry["availability"]["state"], "error");
    assert_eq!(entry["availability"]["lifecycle"], "failed");
    assert_eq!(entry["availability"]["standardState"], "Error");
    assert_eq!(entry["availability"]["reason"]["code"], "sdr.device_busy");
}

// ---- capabilities and probe -------------------------------------------------------------------

#[tokio::test]
async fn capabilities_are_unknown_until_they_are_read_and_nothing_is_guessed() {
    let rig = rig();
    let (_unit, id) = unit("api-caps-unknown", Profile::Full);
    rig.connections.devices().scan_now();
    let path = format!("/api/v1/sdr/devices/{id}/capabilities");

    let (status, body) = get(&rig.app, &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["device"], id.as_str());
    assert_eq!(body["source"], "unknown");
    assert_eq!(body["capabilities"], Value::Null);
    assert_eq!(body["observedAt"], Value::Null);
    // A read never opens the device.
    assert_eq!(rig.connections.connected().len(), 0);
    assert!(rig.connections.cached_capabilities(&id).is_none());
}

#[tokio::test]
async fn a_probe_reads_the_capabilities_of_each_simulated_profile() {
    let rig = rig();
    let (_full, full) = unit("api-probe-full", Profile::Full);
    let (_minimal, minimal) = unit("api-probe-minimal", Profile::Minimal);
    rig.connections.devices().scan_now();

    let (status, probed) = post(&rig.app, &format!("/api/v1/sdr/devices/{full}/probe")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(probed["source"], "probed");
    let caps = &probed["capabilities"];
    assert!(caps["revision"].as_u64().unwrap() >= 1);
    assert_eq!(caps["biasTee"]["supported"], true);
    assert!(caps["biasTee"]["readback"].is_boolean());
    assert!(has_values(&caps["frequencies"]));
    assert!(has_values(&caps["sampleRates"]));
    assert!(caps["formats"][0]["format"].is_string());
    assert!(caps["gain"]["stages"].is_array());
    assert!(caps["streamingChanges"]["frequency"].is_boolean());
    assert!(rig.connections.connected().is_empty(), "released");

    let (_, minimal_probed) = post(&rig.app, &format!("/api/v1/sdr/devices/{minimal}/probe")).await;
    assert_eq!(
        minimal_probed["capabilities"]["biasTee"]["supported"],
        false
    );
    assert_eq!(
        minimal_probed["capabilities"]["biasTee"]["readback"],
        Value::Null
    );
    assert_ne!(probed["capabilities"], minimal_probed["capabilities"]);

    // What was probed is what the capability resource says afterwards, labeled as the last known.
    let (_, known) = get(
        &rig.app,
        &format!("/api/v1/sdr/devices/{full}/capabilities"),
    )
    .await;
    assert_eq!(known["source"], "lastKnown");
    assert_eq!(known["capabilities"], probed["capabilities"]);
    assert!(known["observedAt"].is_string());
}

#[tokio::test]
async fn an_open_device_reports_its_capabilities_live_and_is_never_probed() {
    let rig = rig();
    let (_unit, id) = unit("api-caps-live", Profile::Full);
    rig.connections.devices().scan_now();
    rig.connections.connect(&id).unwrap();

    let (_, live) = get(&rig.app, &format!("/api/v1/sdr/devices/{id}/capabilities")).await;
    assert_eq!(live["source"], "live");
    assert!(live["capabilities"].is_object());
    // The probe of an owned device answers from the open device and leaves it connected.
    let (status, body) = post(&rig.app, &format!("/api/v1/sdr/devices/{id}/probe")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["source"], "live");
    assert_eq!(rig.connections.connected(), vec![id.clone()]);
    rig.connections.disconnect(&id).unwrap();
}

#[tokio::test]
async fn capabilities_of_an_unknown_device_are_not_found() {
    let rig = rig();
    for path in [
        "/api/v1/sdr/devices/simulated:sn:never-seen/capabilities",
        "/api/v1/sdr/devices/not-an-identifier/capabilities",
    ] {
        let (status, body) = get(&rig.app, path).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body["error"]["code"], "device.not_listed", "{path}");
    }
    let (status, body) = post(
        &rig.app,
        "/api/v1/sdr/devices/simulated:sn:never-seen/probe",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "device.not_listed");
}

#[tokio::test]
async fn the_capabilities_of_a_configured_device_that_is_absent_are_the_last_known() {
    let (installed, id) = unit("api-caps-absent", Profile::Full);
    let rig = rig_with(1, Duration::ZERO, &[id.as_str()]);
    rig.connections.devices().scan_now();
    post(&rig.app, &format!("/api/v1/sdr/devices/{id}/probe")).await;
    simulated::uninstall(installed.descriptor());
    rig.connections.devices().scan_now();

    let (_, list) = get(&rig.app, "/api/v1/sdr/devices").await;
    let entry = device(&list, &id).unwrap();
    assert_eq!(entry["availability"]["state"], "disconnected");
    assert_eq!(entry["capabilities"], "lastKnown");
    let (status, caps) = get(&rig.app, &format!("/api/v1/sdr/devices/{id}/capabilities")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(caps["source"], "lastKnown");
    assert!(caps["capabilities"].is_object());
}

#[tokio::test]
async fn a_probe_with_no_place_free_is_refused_with_the_device_error() {
    let rig = rig();
    let (_a, first) = unit("api-limit-a", Profile::Full);
    let (_b, second) = unit("api-limit-b", Profile::Full);
    rig.connections.devices().scan_now();
    rig.connections.connect(&first).unwrap();
    let (status, body) = post(&rig.app, &format!("/api/v1/sdr/devices/{second}/probe")).await;
    assert!(status.is_client_error(), "{status}");
    assert_eq!(body["error"]["code"], "device.limit_reached");
    rig.connections.disconnect(&first).unwrap();
}

// ---- rescan -----------------------------------------------------------------------------------

#[tokio::test]
async fn a_rescan_finds_a_connected_device_and_forgets_a_removed_one() {
    let rig = rig();
    let id = DeviceId::parse("simulated:sn:SIM-api-rescan-hotplug").unwrap();
    let (_, before) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
    assert!(device(&before, &id).is_none());

    let installed =
        simulated::install(SimulatedUnit::new("api-rescan-hotplug", Profile::Full)).unwrap();
    let (status, after) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
    assert_eq!(status, StatusCode::OK);
    assert!(device(&after, &id).is_some(), "found without a restart");
    assert!(after["scan"]["added"].as_u64().unwrap() >= 1);
    assert!(after["scan"]["postponedDrivers"].is_array());
    assert!(after["revision"].as_u64().unwrap() > before["revision"].as_u64().unwrap());

    simulated::uninstall(installed.descriptor());
    let (_, gone) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
    assert!(device(&gone, &id).is_none());
    assert!(gone["scan"]["removed"].as_u64().unwrap() >= 1);
}

#[tokio::test]
async fn a_second_rescan_within_the_interval_is_refused_with_the_wait() {
    let rig = rig_with(1, Duration::from_secs(60), &[]);
    let (first, _) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
    assert_eq!(first, StatusCode::OK);
    let response = rig
        .app
        .clone()
        .oneshot(
            Request::post("/api/v1/sdr/devices/rescan")
                .header(header::HOST, "localhost:8787")
                .header(header::ORIGIN, "http://localhost:8787")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    let wait: u64 = response.headers()[header::RETRY_AFTER]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait));
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["error"]["code"], "api.rescan_rate_limited");
    // The list stays readable: only the rescan is limited.
    let (status, _) = get(&rig.app, "/api/v1/sdr/devices").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn concurrent_rescans_run_one_at_a_time() {
    let rig = rig_with(1, Duration::ZERO, &[]);
    let mut calls = Vec::new();
    for _ in 0..8 {
        let app = rig.app.clone();
        calls.push(tokio::spawn(async move {
            post(&app, "/api/v1/sdr/devices/rescan").await
        }));
    }
    let mut accepted = 0;
    for call in calls {
        let (status, body) = call.await.unwrap();
        match status {
            StatusCode::OK => accepted += 1,
            StatusCode::CONFLICT => {
                assert_eq!(body["error"]["code"], "api.rescan_in_progress");
            }
            other => panic!("unexpected {other}: {body}"),
        }
    }
    assert!(accepted >= 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rescan_during_reception_loses_no_samples() {
    let rig = rig();
    let (_unit, id) = unit("api-rescan-load", Profile::Minimal);
    rig.connections.devices().scan_now();
    rig.connections.connect(&id).unwrap();
    rig.connections.configure(&id, &tuning()).unwrap();
    let mut receiver = rig
        .connections
        .subscribe(
            &id,
            &SubscriberSpec::new("test", ConsumerClass::Processing, 256),
        )
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let reader = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut blocks = 0_u64;
            while !stop.load(Ordering::Acquire) {
                if receiver.pop_timeout(Duration::from_millis(50)).is_ok() {
                    blocks += 1;
                }
            }
            blocks
        })
    };
    rig.connections.start_stream(&id).unwrap();
    let blocks_so_far = || rig.connections.acquisition(&id).unwrap().stream.blocks;
    let deadline = Instant::now() + Duration::from_secs(240);
    while blocks_so_far() < 5 {
        assert!(Instant::now() < deadline, "the stream did not start");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let before = blocks_so_far();

    for _ in 0..10 {
        let (status, list) = post(&rig.app, "/api/v1/sdr/devices/rescan").await;
        assert_eq!(status, StatusCode::OK);
        let entry = device(&list, &id).unwrap();
        assert_eq!(entry["availability"]["state"], "owned");
        assert_eq!(entry["availability"]["lifecycle"], "streaming");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let deadline = Instant::now() + Duration::from_secs(240);
    while blocks_so_far() < before + 5 {
        assert!(
            Instant::now() < deadline,
            "the stream stalled during the rescans"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let status = rig.connections.acquisition(&id).unwrap();
    assert_eq!(
        status.stream.total_lost(),
        0,
        "samples were lost during the rescans: {:?}",
        status.stream
    );
    assert_eq!(status.stream.discontinuities, 0);
    stop.store(true, Ordering::Release);
    reader.join().unwrap();
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- the channel ------------------------------------------------------------------------------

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
        let message = tokio::time::timeout(Duration::from_secs(20), ws.next())
            .await
            .expect("timed out waiting for a message")
            .unwrap()
            .unwrap();
        if let Message::Text(text) = message {
            return serde_json::from_str(text.as_str()).unwrap();
        }
    }
}

/// The next `sdr.devices` message for which `want` holds.
async fn next_matching(ws: &mut Ws, want: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..50 {
        let message = next_json(ws).await;
        if message["channel"] == "sdr.devices" && want(&message["data"]) {
            return message["data"].clone();
        }
    }
    panic!("no matching sdr.devices message");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_channel_publishes_plugged_and_removed_devices() {
    let connections = connections(1);
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()));
    let mut network = swr_config::Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(plan(&network), context);
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();

    let mut ws = connect(addr).await;
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "d", "channel": "sdr.devices"}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "subscribed");
    // The list as it is, on subscription.
    let first = next_matching(&mut ws, |_| true).await;
    assert_eq!(first["event"], "devicesChanged");
    assert!(first["devices"].is_array());

    // A device is plugged in.
    let id = DeviceId::parse("simulated:sn:SIM-api-channel-hotplug").unwrap();
    let installed =
        simulated::install(SimulatedUnit::new("api-channel-hotplug", Profile::Full)).unwrap();
    let scanning = connections.clone();
    tokio::task::spawn_blocking(move || scanning.devices().scan_now())
        .await
        .unwrap();
    let plugged = next_matching(&mut ws, |data| {
        data["detected"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|d| d == id.as_str()))
    })
    .await;
    assert_eq!(plugged["event"], "devicesChanged");
    assert!(device(&plugged, &id).is_some());

    // And removed.
    simulated::uninstall(installed.descriptor());
    let scanning = connections.clone();
    tokio::task::spawn_blocking(move || scanning.devices().scan_now())
        .await
        .unwrap();
    let removed = next_matching(&mut ws, |data| {
        data["removed"]
            .as_array()
            .is_some_and(|ids| ids.iter().any(|d| d == id.as_str()))
    })
    .await;
    assert!(device(&removed, &id).is_none());

    shutdown.trigger();
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_channel_follows_the_state_of_a_device() {
    let connections = connections(1);
    let (_unit, id) = unit("api-channel-state", Profile::Full);
    connections.devices().scan_now();
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()));
    let mut network = swr_config::Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(plan(&network), context);
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let mut ws = connect(server.local_addr().unwrap()).await;
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "d", "channel": "sdr.devices"}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "subscribed");

    let opening = connections.clone();
    let opened = id.clone();
    tokio::task::spawn_blocking(move || opening.connect(&opened))
        .await
        .unwrap()
        .unwrap();
    let owned = next_matching(&mut ws, |data| {
        device(data, &id).is_some_and(|d| d["availability"]["state"] == "owned")
    })
    .await;
    assert_eq!(
        device(&owned, &id).unwrap()["availability"]["lifecycle"],
        "connected"
    );

    let closing = connections.clone();
    let closed = id.clone();
    tokio::task::spawn_blocking(move || closing.disconnect(&closed))
        .await
        .unwrap()
        .unwrap();
    next_matching(&mut ws, |data| {
        device(data, &id).is_some_and(|d| d["availability"]["state"] == "free")
    })
    .await;

    shutdown.trigger();
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

// ---- the shared samples -----------------------------------------------------------------------

/// Compares a body with its sample in `tests/data/api/`, which the frontend tests read too, so
/// both sides test the same contract. `SWR_UPDATE_SAMPLES=1` rewrites it.
fn check_sample(name: &str, actual: &Value) {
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
    assert_eq!(*actual, expected, "sample {name} is out of date");
}

#[tokio::test]
async fn the_shared_samples_match_the_contract() {
    let absent = "airspy:sn:A74068C82F6B6D5F";
    let (_full, probed) = unit("sample-probed", Profile::Full);
    let (_minimal, owned) = unit("sample-owned", Profile::Minimal);
    let rig = rig_with(1, Duration::ZERO, &[absent, probed.as_str()]);
    rig.connections.devices().scan_now();
    let (_, capabilities) = post(&rig.app, &format!("/api/v1/sdr/devices/{probed}/probe")).await;
    rig.connections.connect(&owned).unwrap();

    let (_, mut list) = get(&rig.app, "/api/v1/sdr/devices").await;
    // The bench is shared with the other tests of this file and the drivers depend on the build:
    // the sample keeps the devices of this test and the simulated driver, and fixes the values
    // that move with the others.
    let mine = [probed.as_str(), owned.as_str(), absent];
    list["devices"]
        .as_array_mut()
        .unwrap()
        .retain(|d| mine.contains(&d["id"].as_str().unwrap()));
    list["drivers"]
        .as_array_mut()
        .unwrap()
        .retain(|d| d["id"] == "simulated");
    list["drivers"][0]["devices"] = json!(2);
    list["revision"] = json!(1);
    list["lastScan"] = json!("2026-11-14T12:00:00.000Z");
    let mut capabilities = capabilities;
    capabilities["observedAt"] = json!("2026-11-14T12:00:00.000Z");
    check_sample("sdr-devices.json", &list);
    check_sample("sdr-capabilities.json", &capabilities);
    rig.connections.disconnect(&owned).unwrap();
}
