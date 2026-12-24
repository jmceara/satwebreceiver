// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the configuration resources: read, schema, validate, save with `If-Match`,
//! stale revisions, persistence across a restart, secret masking and the restart capability.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, RestartControl, SaveCheck,
    SystemStatus, router,
};
use swr_config::{ConfigManager, Settings, Validator, open};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context(config: ConfigServices) -> ApiContext {
    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    );
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform,
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_config(config)
}

fn manager() -> Arc<ConfigManager> {
    Arc::new(ConfigManager::new(Settings::default(), EventBus::new()))
}

fn app(manager: &Arc<ConfigManager>, restart: Option<Arc<dyn RestartControl>>) -> Router {
    router(context(ConfigServices::new(Arc::clone(manager), restart)))
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    if_match: Option<&str>,
    body: Option<Value>,
) -> Reply {
    let mut builder = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method != Method::GET {
        builder = builder.header(header::ORIGIN, "http://localhost:8787");
    }
    if let Some(tag) = if_match {
        builder = builder.header(header::IF_MATCH, tag);
    }
    let request = match body {
        Some(value) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(value.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

async fn get(app: &Router, path: &str) -> Reply {
    send(app, Method::GET, path, None, None).await
}

fn tag(reply: &Reply) -> String {
    reply.headers[header::ETAG].to_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_configuration_is_read_with_its_revision_etag_and_pending_restart() {
    let app = app(&manager(), None);
    let reply = get(&app, "/api/v1/config").await;
    assert_eq!(reply.status, StatusCode::OK);
    let revision = reply.body["revision"].as_str().unwrap();
    assert_eq!(tag(&reply), format!("\"{revision}\""));
    assert_eq!(reply.body["restartPending"], json!([]));
    assert_eq!(reply.body["settings"]["interface"]["language"], "en");
    assert_eq!(reply.body["settings"]["network"]["port"], 8790);
    assert_eq!(reply.body["settings"]["schemaVersion"], 2);
}

#[tokio::test]
async fn the_schema_lists_the_fifteen_sections_and_every_field_with_its_metadata() {
    let app = app(&manager(), None);
    let reply = get(&app, "/api/v1/config/schema").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["sections"].as_array().unwrap().len(), 15);
    let host = reply.body["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["key"] == "database.host")
        .unwrap();
    assert_eq!(host["kind"]["type"], "text");
    assert_eq!(host["maxLength"], 253);
    let fields = reply.body["fields"].as_array().unwrap();
    let port = fields.iter().find(|f| f["key"] == "network.port").unwrap();
    assert_eq!(port["kind"]["type"], "integer");
    assert_eq!(port["minimum"], 1);
    assert_eq!(port["restartRequired"], true);
    let language = fields
        .iter()
        .find(|f| f["key"] == "interface.language")
        .unwrap();
    assert_eq!(language["restartRequired"], false);
    assert_eq!(language["kind"]["values"], json!(["en", "pt-BR"]));
    assert!(fields.iter().all(|f| f["secret"] == false));
}

#[tokio::test]
async fn the_schema_describes_the_items_of_every_list_and_map_option() {
    let app = app(&manager(), None);
    let reply = get(&app, "/api/v1/config/schema").await;
    assert_eq!(reply.body["metadataVersion"], 4);
    let fields = reply.body["fields"].as_array().unwrap();
    let by_key = |key: &str| fields.iter().find(|f| f["key"] == key).unwrap();
    for field in fields {
        let structured = [
            "networkList",
            "hostNameList",
            "profileOverrides",
            "satelliteSelection",
            "satelliteFrequencyOverrides",
            "sdrDevices",
            "sdrPlaybackFiles",
            "sdrRemoteSources",
            "pipelineInstances",
            "retentionPolicies",
            "enhancementRules",
            "qualityHistory",
            "metricsHistory",
            "alertRules",
            "alertNoise",
            "alertChannels",
            "publicGallery",
            "watermark",
            "station",
            "antennaUnit",
            "pointing",
            "orbitalData",
        ]
        .contains(&field["kind"]["type"].as_str().unwrap());
        assert_eq!(field["items"].is_object(), structured, "{}", field["key"]);
        assert!(field["items"].is_null() || field["items"]["value"]["kind"].is_string());
    }
    assert_eq!(
        by_key("network.allowedHosts")["items"],
        json!({"key": null, "value": {"kind": "hostName", "choices": null, "minimum": null, "maximum": null, "maxLength": 253, "unit": null}})
    );
    let overrides = &by_key("processing.profileOverrides")["items"];
    assert_eq!(overrides["key"]["choices"], "profileParameters");
    assert_eq!(overrides["value"]["kind"], "parameterValue");
    let selection = &by_key("satellites.selection")["items"];
    assert_eq!(selection["key"]["choices"], "satellitePipelines");
    assert_eq!(selection["value"]["choices"], "satelliteProfiles");
    let frequencies = &by_key("satellites.frequencyOverrides")["items"];
    assert_eq!(frequencies["key"]["kind"], "transmissionReference");
    assert_eq!(frequencies["key"]["choices"], "satelliteTransmissions");
    assert_eq!(
        frequencies["value"],
        json!({"kind": "frequency", "choices": null, "minimum": 1_000_000, "maximum": 40_000_000_000_i64, "maxLength": null, "unit": "Hz"})
    );
    assert_eq!(by_key("sdr.devices")["items"]["value"]["kind"], "entry");
    verify_sample("config-schema.json", &reply.body);
}

/// Compares a body with its sample in `tests/data/api` (read by the frontend tests); the
/// environment variable `SWR_UPDATE_SAMPLES` rewrites the sample first.
fn verify_sample(name: &str, actual: &Value) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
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

#[tokio::test]
async fn a_dry_run_reports_the_problems_by_field_and_changes_nothing() {
    let manager = manager();
    let app = app(&manager, None);
    let reply = send(
        &app,
        Method::POST,
        "/api/v1/config/validate",
        None,
        Some(json!({"section": "network", "values": {"port": 70000}})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["valid"], false);
    let issue = &reply.body["issues"][0];
    assert_eq!(issue["path"], "network.port");
    assert_eq!(issue["code"], "config.out_of_range");
    assert_eq!(issue["severity"], "error");
    assert_eq!(manager.snapshot().settings().network.port, 8790);

    let ok = send(
        &app,
        Method::POST,
        "/api/v1/config/validate",
        None,
        Some(json!({"section": "interface", "values": {"language": "pt-BR"}})),
    )
    .await;
    assert_eq!(ok.body["valid"], true);
    assert_eq!(ok.body["issues"], json!([]));
}

#[tokio::test]
async fn an_unknown_section_or_a_non_object_is_refused() {
    let app = app(&manager(), None);
    let reply = send(
        &app,
        Method::POST,
        "/api/v1/config/validate",
        None,
        Some(json!({"section": "nothing", "values": {}})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let reply = send(
        &app,
        Method::POST,
        "/api/v1/config/validate",
        None,
        Some(json!({"section": "network", "values": 3})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_section_is_saved_with_the_current_etag_and_the_new_one_is_returned() {
    let manager = manager();
    let app = app(&manager, None);
    let read = get(&app, "/api/v1/config").await;
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some(&tag(&read)),
        Some(json!({"language": "pt-BR"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["changedSections"], json!(["interface"]));
    // The language applies at once: nothing is pending.
    assert_eq!(reply.body["restartPending"], json!([]));
    assert_ne!(tag(&reply), tag(&read));
    let again = get(&app, "/api/v1/config").await;
    assert_eq!(again.body["settings"]["interface"]["language"], "pt-BR");
    assert_eq!(tag(&again), tag(&reply));
}

#[tokio::test]
async fn a_change_that_needs_a_restart_says_which_option() {
    let app = app(&manager(), None);
    let read = get(&app, "/api/v1/config").await;
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/network",
        Some(&tag(&read)),
        Some(json!({"port": 9001})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["restartPending"], json!(["network.port"]));
    let read = get(&app, "/api/v1/config").await;
    assert_eq!(read.body["restartPending"], json!(["network.port"]));
}

#[tokio::test]
async fn an_invalid_section_is_refused_with_field_messages_and_nothing_is_saved() {
    let manager = manager();
    let app = app(&manager, None);
    let read = get(&app, "/api/v1/config").await;
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/network",
        Some(&tag(&read)),
        Some(json!({"port": 0, "listenAddress": "not an address"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["error"]["code"], "config.validation_failed");
    let fields = reply.body["error"]["fields"].as_array().unwrap();
    let names: Vec<_> = fields
        .iter()
        .map(|f| f["field"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"network.port"), "{names:?}");
    assert!(names.contains(&"network.listenAddress"), "{names:?}");
    // The offending value is never echoed back.
    assert!(!reply.body.to_string().contains("not an address"));
    assert_eq!(manager.snapshot().settings().network.port, 8790);
    assert_eq!(tag(&get(&app, "/api/v1/config").await), tag(&read));
}

#[tokio::test]
async fn saving_without_if_match_is_428_and_with_a_stale_one_is_a_conflict() {
    let app = app(&manager(), None);
    let read = get(&app, "/api/v1/config").await;
    let missing = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        None,
        Some(json!({"language": "pt-BR"})),
    )
    .await;
    assert_eq!(missing.status, StatusCode::PRECONDITION_REQUIRED);
    assert_eq!(missing.body["error"]["code"], "api.precondition_required");

    // Another client saves first.
    let first = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some(&tag(&read)),
        Some(json!({"language": "pt-BR"})),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    let stale = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some(&tag(&read)),
        Some(json!({"language": "en"})),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(stale.body["error"]["code"], "config.stale_revision");
    let bad = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some("garbage"),
        Some(json!({"language": "en"})),
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_unchanged_section_keeps_the_revision() {
    let app = app(&manager(), None);
    let read = get(&app, "/api/v1/config").await;
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some(&tag(&read)),
        Some(json!({"language": "en"})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["changedSections"], json!([]));
    assert_eq!(tag(&reply), tag(&read));
}

#[tokio::test]
async fn a_saved_value_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("satwebreceiver.json");
    let validator = Validator::default();
    let opened = open(&file, dir.path(), &validator).unwrap();
    let manager = Arc::new(ConfigManager::with_store(
        opened.settings,
        EventBus::new(),
        validator,
        opened.store,
    ));
    let app = app(&manager, None);
    let read = get(&app, "/api/v1/config").await;
    let saved = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/interface",
        Some(&tag(&read)),
        Some(json!({"language": "pt-BR"})),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    drop(app);
    drop(manager);

    // A new process: the file is opened again.
    let validator = Validator::default();
    let reopened = open(&file, dir.path(), &validator).unwrap();
    assert_eq!(
        reopened.settings.interface.language,
        swr_config::InterfaceLanguage::PortugueseBrazil
    );
}

#[tokio::test]
async fn without_a_configuration_manager_the_resources_are_not_implemented() {
    let app = router(context(ConfigServices::default()));
    let reply = get(&app, "/api/v1/config").await;
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
}

#[test]
fn secret_fields_are_masked_by_the_read() {
    // No option of the schema is secret yet; the mechanism is exercised on a document.
    let mut descriptors = swr_config::fields();
    let language = descriptors
        .iter_mut()
        .find(|f| f.key == "interface.language")
        .unwrap();
    language.secret = true;
    let mut document = json!({"interface": {"language": "hunter2"}});
    swr_api::mask_secrets(&mut document, &descriptors);
    assert_eq!(document["interface"]["language"], json!({"set": true}));
    let mut empty = json!({"interface": {"language": ""}});
    swr_api::mask_secrets(&mut empty, &descriptors);
    assert_eq!(empty["interface"]["language"], json!({"set": false}));
    assert!(!document.to_string().contains("hunter2"));
}

struct Flag(AtomicBool);

impl RestartControl for Flag {
    fn request(&self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn the_restart_is_unsupported_without_a_service_manager() {
    let app = app(&manager(), None);
    let capability = get(&app, "/api/v1/system/restart").await;
    assert_eq!(capability.body["available"], false);
    let reply = send(
        &app,
        Method::POST,
        "/api/v1/system/restart",
        None,
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.body["error"]["code"], "api.restart_unsupported");
}

#[tokio::test]
async fn the_restart_needs_the_confirmation_and_then_asks_the_platform() {
    let flag = Arc::new(Flag(AtomicBool::new(false)));
    let control: Arc<dyn RestartControl> = flag.clone();
    let app = app(&manager(), Some(control));
    assert_eq!(
        get(&app, "/api/v1/system/restart").await.body["available"],
        true
    );
    let refused = send(
        &app,
        Method::POST,
        "/api/v1/system/restart",
        None,
        Some(json!({"confirm": false})),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert!(!flag.0.load(Ordering::SeqCst));
    let accepted = send(
        &app,
        Method::POST,
        "/api/v1/system/restart",
        None,
        Some(json!({"confirm": true})),
    )
    .await;
    assert_eq!(accepted.status, StatusCode::ACCEPTED);
    assert!(flag.0.load(Ordering::SeqCst));
}

/// A check that refuses every save that changes the scan interval, as the device manager refuses
/// a change reaching an owned remote source (task 280).
#[derive(Default)]
struct RefuseScanChange {
    saved: AtomicBool,
}

impl SaveCheck for RefuseScanChange {
    fn check(&self, current: &Settings, candidate: &Settings) -> Result<(), swr_core::Error> {
        if current.sdr.scan_interval_seconds == candidate.sdr.scan_interval_seconds {
            Ok(())
        } else {
            Err(swr_core::Error::new(
                "device",
                "device.remote_source_in_use",
                swr_core::ErrorClass::Conflict,
                "The remote source is connected.",
            ))
        }
    }

    fn saved(&self) {
        self.saved.store(true, Ordering::SeqCst);
    }
}

#[tokio::test]
async fn a_save_check_refuses_a_change_before_anything_is_applied() {
    let manager = manager();
    let check = Arc::new(RefuseScanChange::default());
    let app = router(context(
        ConfigServices::new(Arc::clone(&manager), None)
            .with_save_check(Arc::clone(&check) as Arc<dyn SaveCheck>),
    ));
    let read = get(&app, "/api/v1/config").await;
    let mut sdr = read.body["settings"]["sdr"].clone();
    sdr["scanIntervalSeconds"] = json!(9);
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(&tag(&read)),
        Some(sdr.clone()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CONFLICT, "{}", reply.body);
    assert_eq!(reply.body["error"]["code"], "device.remote_source_in_use");
    assert_eq!(
        get(&app, "/api/v1/config").await.body["settings"]["sdr"]["scanIntervalSeconds"],
        3
    );
    assert!(!check.saved.load(Ordering::SeqCst));
    // A change the check allows is saved, and the check hears of it.
    sdr["scanIntervalSeconds"] = json!(3);
    sdr["simulatedDevicesEnabled"] = json!(true);
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/sdr",
        Some(&tag(&read)),
        Some(sdr),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert!(check.saved.load(Ordering::SeqCst));
}
