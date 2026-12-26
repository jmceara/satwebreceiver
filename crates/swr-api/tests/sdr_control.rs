// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the SDR control resources (task 159): the detail and the status of a device,
//! connect, disconnect and the change of settings with their refusals (unsupported, out of range,
//! not connected, owned by a pipeline, timeout), and the `sdr.status` channel, over the simulated
//! driver. The simulated bench is shared by the tests of this file, so each test names its own
//! units.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::{Arc, Mutex};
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
    BuildInfo, BuildKind, EventBus, IqBlock, OsFamily, OverflowPolicy, Platform,
    PlatformDescription, PlatformInfo, ProfileOverrides, Service, ShutdownSignal, StandardState,
    ThreadManager, bounded,
};
use swr_device::{
    AcquisitionSettings, ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass,
    DeviceId, DeviceManager, DiscoverySettings, DriverSource, SubscriberSpec,
};
use swr_pipeline::{
    InstanceManager, InstanceSpec, Pipelines, StageRegistry, StageValues, State as PipelineState,
    validate,
};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor, NoActivity,
    PipelineDescriptor, PlatformTarget, PortDescriptor, RegistryBuilder, StageDescriptor, Version,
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

fn connections_with(max_connected: usize, open_timeout: Duration) -> ConnectionManager {
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    ConnectionManager::new(
        devices,
        ConnectionSettings {
            max_connected,
            command_timeout: Duration::from_secs(5),
            open_timeout,
            status_interval: Duration::from_millis(100),
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                read_timeout: Duration::from_millis(5),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
    )
}

fn connections() -> ConnectionManager {
    connections_with(4, Duration::from_secs(5))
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

fn rig_over(connections: ConnectionManager, configured: &[&str]) -> Rig {
    let context = base_context()
        .with_config(config_with(configured))
        .with_sdr(SdrServices::new(connections.clone()));
    Rig {
        app: router(context),
        connections,
    }
}

fn rig() -> Rig {
    rig_over(connections(), &[])
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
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
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (
        parts.status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn url(id: &DeviceId, tail: &str) -> String {
    format!("/api/v1/sdr/devices/{id}{tail}")
}

async fn get(rig: &Rig, id: &DeviceId, tail: &str) -> (StatusCode, Value) {
    send(&rig.app, Method::GET, &url(id, tail), None).await
}

async fn post(rig: &Rig, id: &DeviceId, tail: &str) -> (StatusCode, Value) {
    send(&rig.app, Method::POST, &url(id, tail), None).await
}

async fn put(rig: &Rig, id: &DeviceId, body: Value) -> (StatusCode, Value) {
    send(&rig.app, Method::PUT, &url(id, "/settings"), Some(body)).await
}

/// Detects the unit and connects it through the API.
async fn connected(rig: &Rig, id: &DeviceId) -> Value {
    let connections = rig.connections.clone();
    tokio::task::spawn_blocking(move || connections.devices().scan_now())
        .await
        .unwrap();
    let (status, body) = post(rig, id, "/connect").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body
}

/// The fields of an error body, as `(field, code)`.
fn fields(body: &Value) -> Vec<(String, String)> {
    body["error"]["fields"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|f| {
                    (
                        f["field"].as_str().unwrap().to_owned(),
                        f["code"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The first configuration of a Minimal unit: 137.1 MHz, 250 kS/s, 20 dB on the tuner.
fn minimal_start() -> Value {
    json!({
        "frequencyHz": 137_100_000,
        "sampleRateSps": 250_000,
        "gain": {"stages": [{"stage": "tuner", "db": 20.0}]},
    })
}

/// The first configuration of a Full unit.
fn full_start() -> Value {
    json!({
        "frequencyHz": 137_100_000,
        "sampleRateSps": 2_000_000,
        "gain": {"overallDb": 20.0},
    })
}

// ---- without the services ---------------------------------------------------------------------

#[tokio::test]
async fn without_the_services_every_resource_answers_not_implemented() {
    let app = router(base_context());
    let id = "simulated:sn:SIM-ctl-none";
    for (method, tail, body) in [
        (Method::GET, "", None),
        (Method::GET, "/status", None),
        (Method::POST, "/connect", None),
        (Method::POST, "/disconnect", None),
        (Method::PUT, "/settings", Some(json!({"frequencyHz": 1}))),
    ] {
        let (status, body) = send(
            &app,
            method.clone(),
            &format!("/api/v1/sdr/devices/{id}{tail}"),
            body,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{method} {tail}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
}

// ---- the detail and the status ----------------------------------------------------------------

#[tokio::test]
async fn the_detail_of_a_free_device_has_its_list_entry_and_an_unknown_status() {
    let rig = rig();
    let (_unit, id) = unit("ctl-detail", Profile::Full);
    rig.connections.devices().scan_now();

    let (status, body) = get(&rig, &id, "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device"]["id"], id.as_str());
    assert_eq!(body["device"]["availability"]["state"], "free");
    assert_eq!(body["device"]["detected"], true);
    // The status of a device nobody owns: what is known, and `null` for the rest.
    let state = &body["status"];
    assert_eq!(state["device"], id.as_str());
    assert_eq!(state["state"]["lifecycle"], "detected");
    assert_eq!(state["settings"], Value::Null);
    assert_eq!(state["stream"], Value::Null);
    assert_eq!(state["sampleLoss"], Value::Null);
    assert_eq!(state["temperature"]["supported"], Value::Null);
    assert_eq!(state["temperature"]["valueC"], Value::Null);
    assert_eq!(state["biasTee"]["support"], "unknown");
    assert_eq!(state["biasTee"]["enabled"], Value::Null);
    assert_eq!(state["biasTee"]["storedChoice"], false);
    assert_eq!(state["reconnectAttempts"], 0);

    // The status resource is the same status.
    let (status, alone) = get(&rig, &id, "/status").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(alone, body["status"]);
}

#[tokio::test]
async fn a_configured_device_that_is_not_detected_has_a_detail_and_no_state() {
    let absent = "airspy:sn:CTL0000000000001";
    let rig = rig_over(connections(), &[absent]);
    let id = DeviceId::parse(absent).unwrap();
    let (status, body) = get(&rig, &id, "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device"]["availability"]["state"], "disconnected");
    assert_eq!(body["device"]["detected"], false);
    assert_eq!(body["status"]["state"]["lifecycle"], Value::Null);
    // It cannot be connected: it is not detected.
    let (status, body) = post(&rig, &id, "/connect").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "device.not_listed");
}

#[tokio::test]
async fn an_unknown_or_malformed_identifier_is_not_found_on_every_resource() {
    let rig = rig();
    for path in [
        "/api/v1/sdr/devices/nonsense",
        "/api/v1/sdr/devices/simulated:sn:SIM-ctl-nobody",
        "/api/v1/sdr/devices/nonsense/status",
        "/api/v1/sdr/devices/simulated:sn:SIM-ctl-nobody/status",
    ] {
        let (status, body) = send(&rig.app, Method::GET, path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(body["error"]["code"], "device.not_listed", "{path}");
    }
    for tail in ["/connect", "/disconnect"] {
        let (status, body) = send(
            &rig.app,
            Method::POST,
            &format!("/api/v1/sdr/devices/simulated:sn:SIM-ctl-nobody{tail}"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{tail}");
        assert_eq!(body["error"]["code"], "device.not_listed", "{tail}");
    }
    let (status, body) = send(
        &rig.app,
        Method::PUT,
        "/api/v1/sdr/devices/simulated:sn:SIM-ctl-nobody/settings",
        Some(json!({"frequencyHz": 100_000_000})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "device.not_listed");
}

// ---- connect and disconnect -------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn connect_and_disconnect_move_the_device_through_its_states() {
    let rig = rig();
    let (_unit, id) = unit("ctl-connect", Profile::Full);
    let body = connected(&rig, &id).await;
    assert_eq!(body["device"]["availability"]["state"], "owned");
    assert_eq!(body["device"]["availability"]["lifecycle"], "connected");
    assert_eq!(body["device"]["capabilities"], "live");
    assert_eq!(body["status"]["state"]["lifecycle"], "connected");
    assert_eq!(body["status"]["biasTee"]["support"], "supported");
    assert_eq!(body["status"]["biasTee"]["enabled"], false);
    assert_eq!(body["status"]["biasTee"]["provenance"], "read_back");

    // A second connect is refused, the device stays as it is.
    let (status, body) = post(&rig, &id, "/connect").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "device.already_connected");
    assert_eq!(
        rig.connections.state(&id).unwrap().lifecycle,
        swr_device::Lifecycle::Connected
    );

    let (status, body) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device"]["availability"]["state"], "free");
    assert_eq!(body["status"]["state"]["lifecycle"], "detected");
    assert_eq!(body["status"]["settings"], Value::Null);
    // Disconnecting what nobody owns succeeds.
    let (status, _) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK);
    // And it can be connected again.
    let (status, _) = post(&rig, &id, "/connect").await;
    assert_eq!(status, StatusCode::OK);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_refusals_are_the_devices_own() {
    let connections = connections_with(1, Duration::from_secs(5));
    let rig = rig_over(connections, &[]);
    let (first, first_id) = unit("ctl-limit-a", Profile::Minimal);
    let (_second, second_id) = unit("ctl-limit-b", Profile::Minimal);
    let (busy, busy_id) = unit("ctl-busy", Profile::Minimal);
    rig.connections.devices().scan_now();

    // The unit is open elsewhere.
    busy.faults().set_busy_on_open(true);
    let (status, body) = post(&rig, &busy_id, "/connect").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "sdr.device_busy");
    let (_, detail) = get(&rig, &busy_id, "").await;
    assert_eq!(detail["device"]["availability"]["state"], "error");
    assert_eq!(
        detail["device"]["availability"]["reason"]["code"],
        "sdr.device_busy"
    );
    // The error is cleared by disconnecting, which forgets the failed device.
    busy.faults().clear();
    let (status, _) = post(&rig, &busy_id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK);

    // One place only: the first connects, the second is refused naming the limit.
    let (status, _) = post(&rig, &first_id, "/connect").await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = post(&rig, &second_id, "/connect").await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "device.limit_reached");
    drop(first);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_does_not_open_in_time_is_reported_as_not_responding() {
    let connections = connections_with(2, Duration::from_millis(300));
    let rig = rig_over(connections, &[]);
    let (slow, id) = unit("ctl-slow-open", Profile::Minimal);
    rig.connections.devices().scan_now();
    slow.faults().set_open_delay(Duration::from_secs(2));
    let started = Instant::now();
    let (status, body) = post(&rig, &id, "/connect").await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
    assert_eq!(body["error"]["code"], "device.not_responding");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the answer does not wait for the device: {:?}",
        started.elapsed()
    );
    // The late open completes: the device is where its worker really is.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, detail) = get(&rig, &id, "").await;
        if detail["status"]["state"]["lifecycle"] == "connected" {
            break;
        }
        assert!(Instant::now() < deadline, "{detail}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- the settings -----------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_is_not_connected_refuses_a_change() {
    let rig = rig();
    let (_unit, id) = unit("ctl-not-connected", Profile::Full);
    rig.connections.devices().scan_now();
    let (status, body) = put(&rig, &id, json!({"frequencyHz": 100_000_000})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "device.not_connected");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_never_configured_needs_the_fields_that_configure_it() {
    let rig = rig();
    let (_unit, id) = unit("ctl-first", Profile::Minimal);
    connected(&rig, &id).await;

    let (status, body) = put(&rig, &id, json!({"frequencyHz": 137_100_000})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "api.field_required");
    let missing: Vec<String> = fields(&body).into_iter().map(|(f, _)| f).collect();
    assert_eq!(missing, ["sampleRateSps", "gain"]);

    let (status, body) = put(&rig, &id, minimal_start()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let settings = &body["status"]["settings"];
    assert_eq!(settings["frequencyHz"], 137_100_000);
    assert_eq!(settings["sampleRateSps"], 250_000);
    assert_eq!(settings["bandwidthHz"], Value::Null);
    assert_eq!(
        settings["gain"],
        json!({"stages": [{"stage": "tuner", "db": 20.0, "index": null}]})
    );
    assert_eq!(settings["agc"], json!({"mode": null}));
    assert_eq!(settings["biasTee"], false);
    assert_eq!(settings["format"], "cu8");
    // The status resource reads the same settings.
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"], *settings);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_first_configuration_with_an_invalid_value_is_refused_whole() {
    let rig = rig();
    let (_unit, id) = unit("ctl-first-bad", Profile::Minimal);
    connected(&rig, &id).await;
    let mut request = minimal_start();
    request["sampleRateSps"] = json!(300_000);
    let (status, body) = put(&rig, &id, request).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "sdr.out_of_range");
    let listed = fields(&body);
    assert_eq!(listed[0].0, "sampleRateSps");
    let message = body["error"]["fields"][0]["message"].as_str().unwrap();
    assert!(message.contains("250000 S/s"), "{message}");
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"], Value::Null, "nothing was applied");
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_partial_change_keeps_the_other_settings() {
    let rig = rig();
    let (_unit, id) = unit("ctl-partial", Profile::Minimal);
    connected(&rig, &id).await;
    let (status, _) = put(&rig, &id, minimal_start()).await;
    assert_eq!(status, StatusCode::OK);

    let (status, body) = put(&rig, &id, json!({"frequencyHz": 137_620_000})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let settings = &body["status"]["settings"];
    assert_eq!(settings["frequencyHz"], 137_620_000);
    assert_eq!(settings["sampleRateSps"], 250_000);
    assert_eq!(settings["gain"]["stages"][0]["db"], 20.0);

    let (status, body) = put(
        &rig,
        &id,
        json!({"gain": {"stages": [{"stage": "tuner", "db": 30.0}]}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["gain"]["stages"][0]["db"], 30.0);
    assert_eq!(body["status"]["settings"]["frequencyHz"], 137_620_000);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_value_the_device_does_not_accept_is_refused_with_what_it_accepts() {
    let rig = rig();
    let (_unit, id) = unit("ctl-range", Profile::Minimal);
    connected(&rig, &id).await;
    put(&rig, &id, minimal_start()).await;

    // Out of range: the field, the code of the device and its accepted values.
    let (status, body) = put(&rig, &id, json!({"frequencyHz": 5_000_000})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "sdr.out_of_range");
    assert_eq!(
        fields(&body),
        [("frequencyHz".to_owned(), "sdr.out_of_range".to_owned())]
    );
    let message = body["error"]["fields"][0]["message"].as_str().unwrap();
    assert!(
        message.contains("24000000 Hz to 1700000000 Hz"),
        "{message}"
    );

    // A gain that is not on the discrete list of the stage.
    let (status, body) = put(
        &rig,
        &id,
        json!({"gain": {"stages": [{"stage": "tuner", "db": 15.0}]}}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(fields(&body)[0].0, "gain");
    assert!(
        body["error"]["fields"][0]["message"]
            .as_str()
            .unwrap()
            .contains("0 dB, 10 dB, 20 dB")
    );

    // Features the unit does not have are `unsupported`, each with its own field.
    for (change, field) in [
        (json!({"bandwidthHz": 100_000}), "bandwidthHz"),
        (json!({"bandwidthHz": null}), "bandwidthHz"),
        (json!({"agc": {"mode": "auto"}}), "agc"),
        (json!({"biasTee": true}), "biasTee"),
        (json!({"biasTee": false}), "biasTee"),
        (json!({"gain": {"overallDb": 10.0}}), "gain"),
        (json!({"gain": {"preset": "linearity", "index": 1}}), "gain"),
    ] {
        let (status, body) = put(&rig, &id, change.clone()).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{change}: {body}");
        assert_eq!(body["error"]["class"], "unsupported", "{change}");
        assert_eq!(fields(&body)[0].0, field, "{change}");
    }
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_change_with_several_refusals_lists_each_and_applies_nothing() {
    let rig = rig();
    let (_unit, id) = unit("ctl-several", Profile::Minimal);
    connected(&rig, &id).await;
    put(&rig, &id, minimal_start()).await;

    // The frequency is fine, the sample rate and the Bias-T are not: nothing is applied.
    let (status, body) = put(
        &rig,
        &id,
        json!({"frequencyHz": 145_800_000, "sampleRateSps": 300_000, "biasTee": true}),
    )
    .await;
    assert!(status.is_client_error(), "{body}");
    let listed: Vec<String> = fields(&body).into_iter().map(|(f, _)| f).collect();
    assert_eq!(listed, ["sampleRateSps", "biasTee"]);
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"]["frequencyHz"], 137_100_000);
    assert_eq!(status["settings"]["sampleRateSps"], 250_000);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_malformed_request_is_refused_before_the_device_is_asked() {
    let rig = rig();
    let (_unit, id) = unit("ctl-malformed", Profile::Minimal);
    connected(&rig, &id).await;
    for body in [
        json!({}),
        json!({"frequencyHz": -5}),
        json!({"frequencyHz": "high"}),
        json!({"gain": {}}),
        json!({"gain": {"overallDb": 1.0, "preset": "x", "index": 1}}),
        json!({"agc": {"mode": 3}}),
        json!({"unknown": true}),
    ] {
        let (status, answer) = put(&rig, &id, body.clone()).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(answer["error"]["code"], "api.malformed_body", "{body}");
    }
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn every_setting_of_a_full_device_is_commanded_and_read_back() {
    let rig = rig();
    let (_unit, id) = unit("ctl-full", Profile::Full);
    connected(&rig, &id).await;
    let (status, body) = put(&rig, &id, full_start()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["format"], "cf32");

    // Bandwidth: a value, then the driver's choice again.
    let (status, body) = put(&rig, &id, json!({"bandwidthHz": 1_000_000})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["bandwidthHz"], 1_000_000);
    let (status, body) = put(&rig, &id, json!({"bandwidthHz": null})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    // The settings show the bandwidth the driver chose (0.8 of the rate for the simulated unit).
    assert_eq!(body["status"]["settings"]["bandwidthHz"], 1_600_000);

    // The three forms of the gain.
    let (_, body) = put(&rig, &id, json!({"gain": {"overallDb": 33.5}})).await;
    assert_eq!(body["status"]["settings"]["gain"]["overallDb"], 33.5);
    let (status, body) = put(
        &rig,
        &id,
        json!({"gain": {"stages": [{"stage": "lna", "db": 12.0}, {"stage": "vga", "index": 4}]}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let stages = &body["status"]["settings"]["gain"]["stages"];
    assert_eq!(stages[0]["stage"], "lna");
    assert_eq!(stages[0]["db"], 12.0);
    assert_eq!(stages[1]["stage"], "vga");
    assert_eq!(stages[1]["index"], 4);
    let (status, body) = put(
        &rig,
        &id,
        json!({"gain": {"preset": "linearity", "index": 5}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["status"]["settings"]["gain"],
        json!({"preset": "linearity", "index": 5})
    );

    // AGC.
    let (_, body) = put(&rig, &id, json!({"agc": {"mode": "auto"}})).await;
    assert_eq!(body["status"]["settings"]["agc"], json!({"mode": "auto"}));
    let (status, body) = put(&rig, &id, json!({"agc": {"mode": "other"}})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]["fields"][0]["message"]
            .as_str()
            .unwrap()
            .contains("auto")
    );
    let (_, body) = put(&rig, &id, json!({"agc": {"mode": null}})).await;
    assert_eq!(body["status"]["settings"]["agc"], json!({"mode": null}));

    // Bias-T: the choice is stored and the state says where it comes from.
    let (status, body) = put(&rig, &id, json!({"biasTee": true})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["biasTee"]["enabled"], true);
    assert_eq!(body["status"]["biasTee"]["provenance"], "read_back");
    assert_eq!(body["status"]["biasTee"]["storedChoice"], true);
    let (_, body) = put(&rig, &id, json!({"biasTee": false})).await;
    assert_eq!(body["status"]["biasTee"]["enabled"], false);
    assert_eq!(body["status"]["biasTee"]["storedChoice"], false);

    // Several settings in one change.
    let (status, body) = put(
        &rig,
        &id,
        json!({"frequencyHz": 137_620_000, "sampleRateSps": 4_000_000, "bandwidthHz": 2_000_000,
               "gain": {"overallDb": 10.0}, "agc": {"mode": "auto"}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let settings = &body["status"]["settings"];
    assert_eq!(settings["frequencyHz"], 137_620_000);
    assert_eq!(settings["sampleRateSps"], 4_000_000);
    assert_eq!(settings["bandwidthHz"], 2_000_000);
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn while_streaming_only_what_the_unit_allows_changes_and_the_stream_is_marked() {
    let rig = rig();
    let (_unit, id) = unit("ctl-streaming", Profile::Full);
    connected(&rig, &id).await;
    put(&rig, &id, full_start()).await;
    let connections = rig.connections.clone();
    let streaming = id.clone();
    tokio::task::spawn_blocking(move || connections.start_stream(&streaming).unwrap())
        .await
        .unwrap();

    let (_, body) = get(&rig, &id, "").await;
    assert_eq!(body["status"]["state"]["lifecycle"], "streaming");
    // Wait for the first block, so that the change below is a retune of a stream that runs.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, status) = get(&rig, &id, "/status").await;
        if status["stream"]["samples"].as_u64().unwrap_or(0) > 0 {
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The frequency and the gain change while the stream runs.
    let (status, body) = put(&rig, &id, json!({"frequencyHz": 137_900_000})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, _) = put(&rig, &id, json!({"gain": {"overallDb": 25.0}})).await;
    assert_eq!(status, StatusCode::OK);
    // The sample rate does not: refused with the reason, and nothing changed.
    let (status, body) = put(&rig, &id, json!({"sampleRateSps": 4_000_000})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "sdr.invalid_state");
    assert_eq!(fields(&body)[0].0, "sampleRateSps");
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"]["sampleRateSps"], 2_000_000);
    assert_eq!(status["settings"]["frequencyHz"], 137_900_000);

    // The status counts what the stream did, with the retune of the frequency change.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, status) = get(&rig, &id, "/status").await;
        if status["stream"]["samples"].as_u64().unwrap_or(0) > 0
            && status["stream"]["retunes"].as_u64().unwrap_or(0) >= 1
            && status["sampleLoss"].is_array()
            && status["temperature"]["valueC"].is_number()
        {
            assert_eq!(status["temperature"]["supported"], true);
            assert_eq!(status["stream"]["samplesLost"], 0);
            assert!(status["stream"]["blocks"].as_u64().unwrap() > 0);
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_unit_without_a_sensor_says_so_and_loss_the_driver_counts_is_reported() {
    let rig = rig();
    let (unit, id) = unit("ctl-sensor", Profile::Minimal);
    connected(&rig, &id).await;
    put(&rig, &id, minimal_start()).await;
    let connections = rig.connections.clone();
    let streaming = id.clone();
    tokio::task::spawn_blocking(move || connections.start_stream(&streaming).unwrap())
        .await
        .unwrap();
    unit.faults().lose_samples(5_000);

    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, status) = get(&rig, &id, "/status").await;
        let lost = status["stream"]["samplesLost"].as_u64().unwrap_or(0);
        if lost > 0 && status["sampleLoss"].is_array() {
            assert_eq!(status["temperature"]["supported"], false);
            assert_eq!(status["temperature"]["valueC"], Value::Null);
            assert_eq!(status["biasTee"]["support"], "unsupported");
            assert_eq!(status["biasTee"]["enabled"], Value::Null);
            let counters = status["sampleLoss"].as_array().unwrap();
            assert!(counters.iter().all(|c| c["origin"].is_string()));
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- the owner --------------------------------------------------------------------------------

/// A catalog chain without a sink: convert, shift, low-pass.
fn definition() -> PipelineDescriptor {
    let stage = |id: &str, kind: &str, input, last: bool| StageDescriptor {
        id: id.to_owned(),
        kind: kind.to_owned(),
        inputs: vec![PortDescriptor::new("in", input)],
        outputs: if last {
            Vec::new()
        } else {
            vec![PortDescriptor::new("out", DataKind::Complex)]
        },
    };
    let link = |from: Endpoint, to: &str| {
        LinkDescriptor::new(
            from,
            Endpoint::stage(to, "in"),
            LinkCapacity::Class(CapacityClass::Decode),
        )
    };
    PipelineDescriptor {
        id: "catalog-chain".to_owned(),
        name: "Catalog chain".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", "engine.convert", DataKind::Iq, false),
            stage("shift", "engine.frequency_shift", DataKind::Complex, false),
            stage("filter", "engine.lowpass", DataKind::Complex, true),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            link(Endpoint::stage("convert", "out"), "shift"),
            link(Endpoint::stage("shift", "out"), "filter"),
        ],
    }
}

/// A pipeline manager with one instance reading `source`, over a synthetic source: the pipeline
/// is real, the receiver behind it is not, so the test sets the ownership without a reception.
fn pipelines_reading(source: &str) -> InstanceManager {
    let keep: Arc<Mutex<Vec<swr_core::Sender<IqBlock>>>> = Arc::default();
    let pipelines = Pipelines::new(
        ThreadManager::new(),
        Arc::new(move |_device: &str| {
            let keep = keep.clone();
            Box::new(move || {
                let (sender, receiver) = bounded(8, OverflowPolicy::DropNewest).unwrap();
                keep.lock().unwrap().push(sender);
                Ok(receiver)
            })
        }),
    );
    pipelines_over(source, pipelines)
}

/// A pipeline manager with one instance that receives from the device itself: a processing
/// subscription of the acquisition and the stream started, as the application binds a source.
fn pipelines_receiving(connections: &ConnectionManager, source: &str) -> InstanceManager {
    let connections = connections.clone();
    let pipelines = Pipelines::new(
        ThreadManager::new(),
        Arc::new(move |device: &str| {
            let connections = connections.clone();
            let device = device.to_owned();
            Box::new(move || {
                let id = DeviceId::parse(&device).unwrap();
                let receiver = connections
                    .subscribe(
                        &id,
                        &SubscriberSpec::new("pipeline", ConsumerClass::Processing, 64),
                    )
                    .map_err(|e| Box::new(swr_core::Error::from(e)))?;
                match connections.start_stream(&id) {
                    Ok(()) | Err(ConnectionError::StreamBusy) => {}
                    Err(error) => return Err(Box::new(swr_core::Error::from(error))),
                }
                Ok(receiver)
            })
        }),
    );
    pipelines_over(source, pipelines)
}

fn pipelines_over(source: &str, pipelines: Pipelines) -> InstanceManager {
    let mut builder = RegistryBuilder::new(
        Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
        PlatformTarget::current(),
    );
    let plugin =
        TestPlugin::new("catalog").with(|m| m.available_pipelines = Some(vec![definition()]));
    builder
        .register(&plugin)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let manager = InstanceManager::new(
        Arc::new(builder.build(Arc::new(NoActivity))),
        StageRegistry::with_catalog(),
        platform().profile().clone(),
        pipelines,
        Arc::new(|_device: &str| Some(2_000_000.0)),
    );
    manager
        .add(InstanceSpec {
            name: "main".to_owned(),
            plugin: "catalog".to_owned(),
            pipeline: "catalog-chain".to_owned(),
            source: source.to_owned(),
            satellite: Some("test-satellite".to_owned()),
            parameters: StageValues::new(),
            autostart: false,
        })
        .unwrap();
    manager
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_a_running_pipeline_reads_keeps_its_tuning_and_the_refusal_names_it() {
    let connections = connections();
    let (_unit, id) = unit("ctl-owned", Profile::Full);
    let pipelines = pipelines_reading(id.as_str());
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()))
        .with_pipelines(pipelines.clone());
    let rig = Rig {
        app: router(context),
        connections,
    };
    // Connected and tuned by the operator, then a pipeline starts on it.
    connected(&rig, &id).await;
    let (status, _) = put(&rig, &id, full_start()).await;
    assert_eq!(status, StatusCode::OK);
    let started = pipelines.clone();
    tokio::task::spawn_blocking(move || started.start("main").unwrap())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, detail) = get(&rig, &id, "").await;
        if detail["device"]["availability"]["owner"]["pipeline"] == "main" {
            break;
        }
        assert!(Instant::now() < deadline, "{detail}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    // The interface is told which settings may change under the pipeline (ADR-029).
    let (_, detail) = get(&rig, &id, "").await;
    assert_eq!(
        detail["device"]["availability"]["owner"]["liveSettings"],
        json!(["gain", "agc", "biasTee"])
    );

    // What the pipeline was built for is refused, with the owner and each refused field; a live
    // field in the same request does not make it pass, and nothing of it is applied.
    for (request, refused) in [
        (json!({"frequencyHz": 145_800_000}), vec!["frequencyHz"]),
        (json!({"sampleRateSps": 1_000_000}), vec!["sampleRateSps"]),
        (json!({"bandwidthHz": null}), vec!["bandwidthHz"]),
        (
            json!({"gain": {"overallDb": 5.0}, "frequencyHz": 145_800_000}),
            vec!["frequencyHz"],
        ),
        (
            json!({"biasTee": true, "sampleRateSps": 1_000_000, "bandwidthHz": 1_000_000}),
            vec!["sampleRateSps", "bandwidthHz"],
        ),
    ] {
        let (status, body) = put(&rig, &id, request.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{request}: {body}");
        assert_eq!(body["error"]["code"], "api.device_owned_by_pipeline");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("`main`"),
            "{body}"
        );
        let named: Vec<String> = fields(&body).into_iter().map(|(field, _)| field).collect();
        assert_eq!(named, refused, "{request}: {body}");
    }
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"]["gain"]["overallDb"], 20.0);
    assert_eq!(status["biasTee"]["enabled"], false);
    let (status, body) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "api.device_owned_by_pipeline");
    // Nothing changed, and the device is still open.
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"]["frequencyHz"], 137_100_000);
    assert_eq!(status["state"]["lifecycle"], "connected");
    // Reading is never refused.
    let (status, _) = get(&rig, &id, "/capabilities").await;
    assert_eq!(status, StatusCode::OK);

    // Once the pipeline stops, the device answers its operator again.
    let stopped = pipelines.clone();
    tokio::task::spawn_blocking(move || stopped.stop("main").unwrap())
        .await
        .unwrap();
    let (status, body) = put(&rig, &id, json!({"frequencyHz": 145_800_000})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["frequencyHz"], 145_800_000);
    let (status, _) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK);
    rig.connections.shutdown(Duration::from_secs(10));
}

/// A rig whose pipeline instance `main` receives from `id` itself, started and receiving: the
/// device streams, the pipeline holds it and a first block has arrived.
async fn receiving_rig(
    name: &str,
    profile: Profile,
    start: Value,
) -> (Rig, InstalledUnit, DeviceId, InstanceManager) {
    let connections = connections();
    let (unit, id) = unit(name, profile);
    let pipelines = pipelines_receiving(&connections, id.as_str());
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()))
        .with_pipelines(pipelines.clone());
    let rig = Rig {
        app: router(context),
        connections,
    };
    connected(&rig, &id).await;
    let (status, body) = put(&rig, &id, start).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let started = pipelines.clone();
    tokio::task::spawn_blocking(move || started.start("main").unwrap())
        .await
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, detail) = get(&rig, &id, "").await;
        let running = matches!(
            pipelines.view("main").unwrap().state,
            PipelineState::Running | PipelineState::Warning(_)
        );
        if running
            && detail["device"]["availability"]["owner"]["pipeline"] == "main"
            && detail["status"]["state"]["lifecycle"] == "streaming"
            && detail["status"]["stream"]["samples"].as_u64().unwrap_or(0) > 0
        {
            break;
        }
        assert!(Instant::now() < deadline, "{detail}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    (rig, unit, id, pipelines)
}

/// The instance is receiving and has not stopped, failed or restarted since `since`: every
/// transition of the pipeline after it is between `Running` and `Warning` (a warning such as
/// dropped input of a slow debug build is not a restart).
fn still_receiving(pipelines: &InstanceManager, since: std::time::SystemTime) {
    let view = pipelines.view("main").unwrap();
    let receiving =
        |state: &PipelineState| matches!(state, PipelineState::Running | PipelineState::Warning(_));
    assert!(receiving(&view.state), "{:?}", view.state);
    for transition in view
        .history
        .iter()
        .filter(|t| t.stage.is_none() && t.time >= since)
    {
        assert!(
            receiving(&transition.previous) && receiving(&transition.next),
            "the instance left the reception: {transition:?}"
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn under_a_receiving_pipeline_the_gain_the_agc_and_the_bias_tee_change_live() {
    let (rig, _unit, id, pipelines) = receiving_rig("ctl-live", Profile::Full, full_start()).await;
    let before = std::time::SystemTime::now();
    let (_, status) = get(&rig, &id, "/status").await;
    let blocks_before = status["stream"]["blocks"].as_u64().unwrap();

    // The gain: accepted, applied and read back.
    let (status, body) = put(&rig, &id, json!({"gain": {"overallDb": 30.0}})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["gain"]["overallDb"], 30.0);

    // The AGC on: the gain is no longer offered and a gain alone is refused with the reason.
    let (status, body) = put(&rig, &id, json!({"agc": {"mode": "auto"}})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["agc"], json!({"mode": "auto"}));
    assert_eq!(
        body["device"]["availability"]["owner"]["liveSettings"],
        json!(["agc", "biasTee"])
    );
    let (status, body) = put(&rig, &id, json!({"gain": {"overallDb": 10.0}})).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "api.device_owned_by_pipeline");
    assert_eq!(
        fields(&body),
        [("gain".to_owned(), "api.device_owned_by_pipeline".to_owned())]
    );
    assert!(
        body["error"]["fields"][0]["message"]
            .as_str()
            .unwrap()
            .contains("AGC")
    );
    // The AGC off and a gain in one request.
    let (status, body) = put(
        &rig,
        &id,
        json!({"agc": {"mode": null}, "gain": {"overallDb": 10.0}}),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["settings"]["agc"], json!({"mode": null}));
    assert_eq!(body["status"]["settings"]["gain"]["overallDb"], 10.0);

    // The Bias-T, under its policy: switched, read back, the choice stored, and off again.
    let (status, body) = put(&rig, &id, json!({"biasTee": true})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["biasTee"]["enabled"], true);
    assert_eq!(body["status"]["biasTee"]["storedChoice"], true);
    let (status, body) = put(&rig, &id, json!({"biasTee": false})).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["biasTee"]["enabled"], false);

    // The tuning did not change, the stream kept running with nothing lost, and the instance
    // was neither stopped nor restarted.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, status) = get(&rig, &id, "/status").await;
        if status["stream"]["blocks"].as_u64().unwrap() > blocks_before + 10 {
            assert_eq!(status["state"]["lifecycle"], "streaming");
            assert_eq!(status["settings"]["frequencyHz"], 137_100_000);
            assert_eq!(status["settings"]["sampleRateSps"], 2_000_000);
            let stream = &status["stream"];
            assert_eq!(stream["samplesLost"], 0, "{stream}");
            assert_eq!(stream["discontinuities"], 0, "{stream}");
            assert_eq!(stream["interruptions"], 0, "{stream}");
            assert_eq!(stream["retunes"], 0, "{stream}");
            break;
        }
        assert!(Instant::now() < deadline, "{status}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    still_receiving(&pipelines, before);
    let stopped = pipelines.clone();
    tokio::task::spawn_blocking(move || stopped.stop("main").unwrap())
        .await
        .unwrap();
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn under_a_receiving_pipeline_a_unit_that_cannot_change_while_streaming_is_refused() {
    let (rig, _unit, id, pipelines) =
        receiving_rig("ctl-live-min", Profile::Minimal, minimal_start()).await;
    let before = std::time::SystemTime::now();
    let (_, detail) = get(&rig, &id, "").await;
    assert_eq!(
        detail["device"]["availability"]["owner"]["liveSettings"],
        json!([])
    );
    // The gain stage does not change while streaming on this unit; it has no AGC and no Bias-T.
    for (request, field, reason) in [
        (
            json!({"gain": {"stages": [{"stage": "tuner", "db": 30.0}]}}),
            "gain",
            "while it streams",
        ),
        (json!({"agc": {"mode": "auto"}}), "agc", "no AGC"),
        (json!({"biasTee": true}), "biasTee", "no Bias-T"),
    ] {
        let (status, body) = put(&rig, &id, request.clone()).await;
        assert_eq!(status, StatusCode::CONFLICT, "{request}: {body}");
        assert_eq!(body["error"]["code"], "api.device_owned_by_pipeline");
        assert_eq!(body["error"]["fields"][0]["field"], field);
        let message = body["error"]["fields"][0]["message"].as_str().unwrap();
        assert!(
            message.contains(reason) && message.contains("`main`"),
            "{message}"
        );
    }
    let (_, status) = get(&rig, &id, "/status").await;
    assert_eq!(status["settings"]["gain"]["stages"][0]["db"], 20.0);
    still_receiving(&pipelines, before);
    let stopped = pipelines.clone();
    tokio::task::spawn_blocking(move || stopped.stop("main").unwrap())
        .await
        .unwrap();
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- the channel ------------------------------------------------------------------------------

type Ws = WebSocketStream<TcpStream>;

async fn connect_ws(addr: std::net::SocketAddr) -> Ws {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "http://localhost".parse().unwrap());
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request, stream).await.unwrap().0
}

async fn next_json(ws: &mut Ws, wait: Duration) -> Option<Value> {
    loop {
        let message = tokio::time::timeout(wait, ws.next())
            .await
            .ok()?
            .unwrap()
            .unwrap();
        if let Message::Text(text) = message {
            return Some(serde_json::from_str(text.as_str()).unwrap());
        }
    }
}

/// The next `sdr.status` data for which `want` holds.
async fn next_status(ws: &mut Ws, want: impl Fn(&Value) -> bool) -> Value {
    for _ in 0..200 {
        let message = next_json(ws, Duration::from_secs(20))
            .await
            .expect("timed out waiting for a message");
        if message["channel"] == "sdr.status" && want(&message["data"]) {
            return message["data"].clone();
        }
    }
    panic!("no matching sdr.status message");
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)] // one scenario, each step commented
async fn the_status_channel_follows_the_owned_devices_at_a_bounded_rate() {
    let connections = connections();
    let (_unit, id) = unit("ctl-channel", Profile::Full);
    connections.devices().scan_now();
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()));
    let mut network = Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(plan(&network), context.clone());
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();
    let app = router(context.clone());
    let rig = Rig {
        app,
        connections: connections.clone(),
    };

    let mut ws = connect_ws(addr).await;
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "s", "channel": "sdr.status"}).to_string(),
    ))
    .await
    .unwrap();
    let subscribed = next_json(&mut ws, Duration::from_secs(20)).await.unwrap();
    assert_eq!(subscribed["type"], "subscribed");
    // The status as it is on subscription: nothing owned by this test's device yet.
    let first = next_status(&mut ws, |_| true).await;
    assert_eq!(first["event"], "statusChanged");
    assert!(
        first["devices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["device"] != id.as_str())
    );

    // Connecting through the API shows the device in the next message.
    connected(&rig, &id).await;
    let owned = next_status(&mut ws, |data| {
        data["devices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["device"] == id.as_str())
    })
    .await;
    let entry = owned["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["device"] == id.as_str())
        .unwrap();
    assert_eq!(entry["state"]["lifecycle"], "connected");

    // A configured and streaming device reports its counters, and the rate is bounded: the
    // device reports every 100 ms, the channel at most once per interface update interval.
    let (status, _) = put(&rig, &id, full_start()).await;
    assert_eq!(status, StatusCode::OK);
    let streaming = connections.clone();
    let streaming_id = id.clone();
    tokio::task::spawn_blocking(move || streaming.start_stream(&streaming_id).unwrap())
        .await
        .unwrap();
    let busy =
        next_status(&mut ws, |data| {
            data["devices"].as_array().unwrap().iter().any(|d| {
                d["device"] == id.as_str() && d["stream"]["samples"].as_u64().unwrap_or(0) > 0
            })
        })
        .await;
    assert_ne!(busy["devices"].as_array().unwrap().len(), 0);
    let started = Instant::now();
    let mut count = 0_u32;
    while started.elapsed() < Duration::from_secs(2) {
        if next_json(&mut ws, Duration::from_millis(500))
            .await
            .is_some()
        {
            count += 1;
        }
    }
    let interval_ms = platform()
        .profile()
        .duration(swr_core::Parameter::InterfaceUpdateIntervalMs)
        .as_millis();
    let ceiling = 2_000 / interval_ms + 2;
    assert!(count >= 1, "the channel went quiet");
    assert!(
        u128::from(count) <= ceiling,
        "{count} messages in 2 s over a {interval_ms} ms interval"
    );

    // Releasing the device takes it off the channel.
    let (status, _) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK);
    next_status(&mut ws, |data| {
        data["devices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["device"] != id.as_str())
    })
    .await;

    shutdown.trigger();
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
    connections.shutdown(Duration::from_secs(10));
}

// ---- the gain kept with an alignment entry (task 260) ------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn an_alignment_entry_keeps_the_gain_the_device_reports_as_applied() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = swr_storage::db::Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        swr_storage::db::DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let connections = connections();
    let context = base_context()
        .with_config(config_with(&[]))
        .with_sdr(SdrServices::new(connections.clone()))
        .with_alignment(database.clone());
    let rig = Rig {
        app: router(context),
        connections: connections.clone(),
    };
    let (_unit, id) = unit("ctl-align-gain", Profile::Full);
    let record = |device: Option<&str>| {
        let body = device.map_or_else(|| json!({}), |d| json!({ "device": d }));
        send(
            &rig.app,
            Method::POST,
            "/api/v1/antenna/alignment/log",
            Some(body),
        )
    };

    // Detected but not open: no gain is known, none is filled in.
    tokio::task::spawn_blocking({
        let connections = connections.clone();
        move || connections.devices().scan_now()
    })
    .await
    .unwrap();
    let (status, body) = record(Some(id.as_str())).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["gain"], Value::Null);

    // Open and configured: the gain the device reports, in the form of the status.
    connected(&rig, &id).await;
    let (status, body) = put(&rig, &id, full_start()).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (_, body) = put(&rig, &id, json!({"gain": {"overallDb": 33.5}})).await;
    let applied = body["status"]["settings"]["gain"].clone();
    assert_eq!(applied, json!({"overallDb": 33.5}));
    let (status, body) = record(Some(id.as_str())).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["gain"], applied);
    let (_, body) = put(
        &rig,
        &id,
        json!({"gain": {"preset": "linearity", "index": 5}}),
    )
    .await;
    assert_eq!(body["status"]["settings"]["gain"]["index"], 5);
    let (_, body) = record(Some(id.as_str())).await;
    assert_eq!(body["gain"], json!({"preset": "linearity", "index": 5}));

    // Without a device the entry has no gain; the list gives back what was stored.
    let (_, body) = record(None).await;
    assert_eq!(body["gain"], Value::Null);
    let (_, list) = send(&rig.app, Method::GET, "/api/v1/antenna/alignment/log", None).await;
    let gains: Vec<Value> = list["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["gain"].clone())
        .collect();
    assert_eq!(
        gains,
        [
            Value::Null,
            json!({"preset": "linearity", "index": 5}),
            json!({"overallDb": 33.5}),
            Value::Null
        ]
    );

    let (status, _) = post(&rig, &id, "/disconnect").await;
    assert_eq!(status, StatusCode::OK);
    connections.shutdown(Duration::from_secs(10));
    assert!(database.shutdown(Duration::from_secs(5)));
}
