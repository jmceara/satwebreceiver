// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the SDR device resources over a real receiver (task 204,
//! docs/modules/swr-api.md#sdr-devices). Run on the machine the unit is plugged into, with the
//! driver of the unit enabled:
//!
//! ```text
//! cargo test -p swr-api --features swr-sdr-hal/driver-airspy --test hw_sdr_devices -- --ignored hw_ --nocapture
//! cargo test -p swr-api --features swr-sdr-hal/driver-rtlsdr --test hw_sdr_devices -- --ignored hw_ --nocapture
//! ```
//!
//! The control resources (task 159) have their own test below: it connects the unit, configures it
//! and retunes it while it streams, and never switches the Bias-T.
//!
//! `SWR_HW_DEVICE` selects the unit by serial. The test lists the detected devices, reads the
//! capabilities of the unit by a probe, rescans and checks the device is free afterwards and
//! `live` once connected; the capabilities are printed for the record in
//! `docs/hardware/airspy.md` and `docs/hardware/rtl-sdr.md`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SdrServices, SystemStatus, router};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_device::{
    ConnectionManager, ConnectionSettings, DeviceManager, DiscoverySettings, DriverSource,
};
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

async fn call(app: &Router, method: Method, path: &str) -> (StatusCode, Value) {
    send(app, method, path, None).await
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
    (parts.status, serde_json::from_slice(&bytes).unwrap())
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "hardware: a real SDR receiver plugged in, its driver enabled"]
#[allow(clippy::too_many_lines)] // one sequence on one unit, read top to bottom
async fn hw_the_resources_list_probe_and_rescan_a_real_receiver() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    let services = SdrServices::new(connections.clone()).with_min_rescan_interval(Duration::ZERO);
    let app = router(
        ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform(),
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_sdr(services),
    );

    // The device appears after a rescan, with no restart.
    let (status, listed) = call(&app, Method::POST, "/api/v1/sdr/devices/rescan").await;
    assert_eq!(status, StatusCode::OK);
    let entry = listed["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| {
            d["simulated"] == false
                && wanted
                    .as_deref()
                    .is_none_or(|serial| d["id"].as_str().unwrap().ends_with(serial))
        })
        .cloned()
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial");
    let id = entry["id"].as_str().unwrap().to_owned();
    println!("device: {}", serde_json::to_string_pretty(&entry).unwrap());
    assert_eq!(entry["detected"], true);
    assert_eq!(entry["availability"]["state"], "free");
    assert!(
        entry["serial"]
            .as_str()
            .is_none_or(|s| s.contains('*') || s.len() <= 1)
    );

    // Capabilities unknown until read, then probed: the device is released afterwards.
    let (_, before) = call(
        &app,
        Method::GET,
        &format!("/api/v1/sdr/devices/{id}/capabilities"),
    )
    .await;
    println!("before the probe: source {}", before["source"]);
    let (status, probed) = call(
        &app,
        Method::POST,
        &format!("/api/v1/sdr/devices/{id}/probe"),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{probed}");
    assert_eq!(probed["source"], "probed");
    println!(
        "capabilities: {}",
        serde_json::to_string_pretty(&probed["capabilities"]).unwrap()
    );
    let caps = &probed["capabilities"];
    assert!(caps["revision"].as_u64().unwrap() >= 1);
    assert!(caps["frequencies"].is_object());
    assert!(caps["sampleRates"].is_object());
    assert!(caps["formats"].as_array().is_some_and(|f| !f.is_empty()));
    assert!(
        connections.connected().is_empty(),
        "the probe released the device"
    );
    let (_, again) = call(&app, Method::POST, "/api/v1/sdr/devices/rescan").await;
    let after = again["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id.as_str())
        .unwrap();
    assert_eq!(after["availability"]["state"], "free");
    assert_eq!(after["capabilities"], "lastKnown");

    // Once connected the same resource is live and the list says owned.
    let device_id = swr_device::DeviceId::parse(&id).unwrap();
    let opening = connections.clone();
    let opened = device_id.clone();
    tokio::task::spawn_blocking(move || opening.connect(&opened))
        .await
        .unwrap()
        .unwrap();
    let (_, live) = call(
        &app,
        Method::GET,
        &format!("/api/v1/sdr/devices/{id}/capabilities"),
    )
    .await;
    assert_eq!(live["source"], "live");
    assert_eq!(
        live["capabilities"], probed["capabilities"],
        "a probe reads what a connection reads"
    );
    let (_, owned) = call(&app, Method::GET, "/api/v1/sdr/devices").await;
    let owned = owned["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| d["id"] == id.as_str())
        .unwrap();
    assert_eq!(owned["availability"]["state"], "owned");
    let closing = connections.clone();
    tokio::task::spawn_blocking(move || {
        closing.disconnect(&device_id).unwrap();
        closing.shutdown(Duration::from_secs(10));
    })
    .await
    .unwrap();
}

/// The lowest overall gain of the capabilities, or of their first stage, in the form of the
/// settings request.
fn lowest_gain(caps: &Value) -> Value {
    fn lowest(set: &Value) -> f64 {
        if set["kind"] == "list" {
            set["values"][0].as_f64().unwrap()
        } else {
            set["ranges"][0]["min"].as_f64().unwrap()
        }
    }
    if caps["gain"]["overall"].is_object() {
        return json!({"overallDb": lowest(&caps["gain"]["overall"])});
    }
    let stage = &caps["gain"]["stages"][0];
    assert_eq!(
        stage["scale"]["kind"], "decibels",
        "a stage with a decibel scale"
    );
    json!({"stages": [{"stage": stage["name"], "db": lowest(&stage["scale"]["values"])}]})
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "hardware: a real SDR receiver plugged in, its driver enabled"]
#[allow(clippy::too_many_lines)] // one sequence on one unit, read top to bottom
async fn hw_the_control_resources_connect_configure_and_retune_a_real_receiver() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    let connections = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    let services = SdrServices::new(connections.clone()).with_min_rescan_interval(Duration::ZERO);
    let app = router(
        ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform(),
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_sdr(services),
    );
    let (_, listed) = call(&app, Method::POST, "/api/v1/sdr/devices/rescan").await;
    let id = listed["devices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|d| {
            d["simulated"] == false
                && wanted
                    .as_deref()
                    .is_none_or(|serial| d["id"].as_str().unwrap().ends_with(serial))
        })
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial")["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let device = format!("/api/v1/sdr/devices/{id}");

    // Connect through the API: the unit is owned, its capabilities are live.
    let (status, detail) = send(&app, Method::POST, &format!("{device}/connect"), None).await;
    assert_eq!(status, StatusCode::OK, "{detail}");
    assert_eq!(detail["device"]["availability"]["state"], "owned");
    println!(
        "status after connect: {}",
        serde_json::to_string_pretty(&detail["status"]).unwrap()
    );
    let (_, live) = call(&app, Method::GET, &format!("{device}/capabilities")).await;
    let caps = live["capabilities"].clone();

    // A first configuration: 137.1 MHz, a sample rate of the driver at or above 1 MS/s when it
    // has one, the lowest gain. The Bias-T is never touched here.
    let rate = {
        let set = &caps["sampleRates"];
        if set["kind"] == "list" {
            set["values"][0].as_u64().unwrap()
        } else {
            let ranges = set["ranges"].as_array().unwrap();
            ranges
                .iter()
                .map(|r| r["min"].as_u64().unwrap())
                .find(|min| *min >= 1_000_000)
                .unwrap_or_else(|| ranges[0]["min"].as_u64().unwrap())
        }
    };
    let (status, configured) = send(
        &app,
        Method::PUT,
        &format!("{device}/settings"),
        Some(json!({
            "frequencyHz": 137_100_000,
            "sampleRateSps": rate,
            "gain": lowest_gain(&caps),
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{configured}");
    println!(
        "settings applied: {}",
        serde_json::to_string_pretty(&configured["status"]["settings"]).unwrap()
    );
    assert_eq!(configured["status"]["settings"]["frequencyHz"], 137_100_000);
    assert_eq!(configured["status"]["biasTee"]["enabled"], false);

    // A value outside what the unit accepts is refused with the field and what it accepts.
    let (status, refused) = send(
        &app,
        Method::PUT,
        &format!("{device}/settings"),
        Some(json!({"frequencyHz": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{refused}");
    assert_eq!(refused["error"]["code"], "sdr.out_of_range");
    println!("refusal: {}", refused["error"]["fields"][0]["message"]);

    // Stream, retune while it runs, and read the status the unit reports.
    let streaming = connections.clone();
    let streamed = swr_device::DeviceId::parse(&id).unwrap();
    tokio::task::spawn_blocking(move || streaming.start_stream(&streamed).unwrap())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let (status, retuned) = send(
        &app,
        Method::PUT,
        &format!("{device}/settings"),
        Some(json!({"frequencyHz": 137_620_000})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{retuned}");
    assert_eq!(retuned["status"]["settings"]["frequencyHz"], 137_620_000);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (_, status) = call(&app, Method::GET, &format!("{device}/status")).await;
    println!(
        "status while streaming: {}",
        serde_json::to_string_pretty(&status).unwrap()
    );
    assert_eq!(status["state"]["lifecycle"], "streaming");
    assert!(status["stream"]["samples"].as_u64().unwrap() > 0);
    assert_eq!(status["stream"]["retunes"], 1);

    let (status, released) = send(&app, Method::POST, &format!("{device}/disconnect"), None).await;
    assert_eq!(status, StatusCode::OK, "{released}");
    assert_eq!(released["device"]["availability"]["state"], "free");
    let closing = connections.clone();
    tokio::task::spawn_blocking(move || closing.shutdown(Duration::from_secs(10)))
        .await
        .unwrap();
}
