// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the pipeline resources (task 074): list, detail, start, stop, restart, the
//! parameter changes, conflicts with the owner named, refused definitions and the empty case. The
//! instances are real (the engine catalog stages on a synthetic source); the times are replaced
//! in the shared samples.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, RecoveryServices, SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, IqBlock, OsFamily, OverflowPolicy, Platform,
    PlatformDescription, PlatformInfo, ProfileOverrides, StandardState, ThreadManager, bounded,
};
use swr_pipeline::{
    InstanceManager, InstanceSpec, Pipelines, StageRegistry, StageValues, validate,
};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor, NoActivity,
    ParameterValue, PipelineDescriptor, PlatformTarget, PortDescriptor, RegistryBuilder,
    StageDescriptor, Version,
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

fn context() -> ApiContext {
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

fn spec(name: &str, source: &str) -> InstanceSpec {
    InstanceSpec {
        name: name.to_owned(),
        plugin: "catalog".to_owned(),
        pipeline: "catalog-chain".to_owned(),
        source: source.to_owned(),
        satellite: Some("test-satellite".to_owned()),
        parameters: StageValues::new(),
        autostart: true,
    }
}

struct Saved(Arc<Mutex<Vec<String>>>);

fn manager() -> (InstanceManager, Saved) {
    let mut builder = RegistryBuilder::new(
        Box::new(|d| validate(d).map(|_| ()).map_err(|_| "invalid".to_owned())),
        PlatformTarget::current(),
    );
    let plugin =
        TestPlugin::new("catalog").with(|m| m.available_pipelines = Some(vec![definition()]));
    builder
        .register(&plugin)
        .unwrap_or_else(|e| panic!("{e:?}"));
    // The producer ends stay alive for the whole test: the queues never close.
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
    let saved = Arc::new(Mutex::new(Vec::new()));
    let sink = saved.clone();
    let manager = InstanceManager::new(
        Arc::new(builder.build(Arc::new(NoActivity))),
        StageRegistry::with_catalog(),
        platform().profile().clone(),
        pipelines,
        Arc::new(|device: &str| (device != "file:sn:offline").then_some(2_000_000.0)),
    )
    .with_persistence(Arc::new(move |name: &str, _values: &StageValues| {
        sink.lock().unwrap().push(name.to_owned());
        Ok(())
    }));
    manager.add(spec("main", "file:sn:one")).unwrap();
    manager.add(spec("rival", "file:sn:one")).unwrap();
    manager.add(spec("offline", "file:sn:offline")).unwrap();
    let mut broken = spec("broken", "file:sn:two");
    "absent".clone_into(&mut broken.plugin);
    manager.add(broken).unwrap();
    (manager, Saved(saved))
}

fn app() -> (Router, InstanceManager, Saved) {
    let (manager, saved) = manager();
    (
        router(context().with_pipelines(manager.clone())),
        manager,
        saved,
    )
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method != Method::GET {
        builder = builder.header(header::ORIGIN, "http://localhost:8787");
    }
    let request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    send(app, Method::GET, path, None).await
}

/// The times of the answer are replaced, so a sample is stable.
fn without_times(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| {
                    let v = if matches!(k.as_str(), "since" | "time") && v.is_string() {
                        json!("<time>")
                    } else {
                        without_times(v)
                    };
                    (k.clone(), v)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(without_times).collect()),
        other => other.clone(),
    }
}

fn check_sample(name: &str, actual: &Value) {
    let actual = without_times(actual);
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api")
        .join(name);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(&actual).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
    });
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(actual, expected, "sample {name} is out of date");
}

async fn wait_state(app: &Router, name: &str, accepted: &[&str]) -> Value {
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    loop {
        let (_, body) = get(app, &format!("/api/v1/pipelines/{name}")).await;
        if accepted.contains(&body["state"]["name"].as_str().unwrap_or("")) {
            return body;
        }
        assert!(std::time::Instant::now() < deadline, "{body}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The registry with the same plugin as the manager's, for the plugin resources.
fn plugin_registry() -> swr_plugin::PluginRegistry {
    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), PlatformTarget::current());
    let plugin =
        TestPlugin::new("catalog").with(|m| m.available_pipelines = Some(vec![definition()]));
    builder
        .register(&plugin)
        .unwrap_or_else(|e| panic!("{e:?}"));
    builder.build(Arc::new(NoActivity))
}

#[tokio::test]
async fn the_plugin_detail_lists_the_parameters_each_stage_accepts() {
    let (manager, _saved) = manager();
    let app = router(
        context()
            .with_pipelines(manager)
            .with_plugins(Arc::new(plugin_registry())),
    );
    let (status, body) = get(&app, "/api/v1/plugins/catalog").await;
    assert_eq!(status, StatusCode::OK);
    let stages = body["metadata"]["availablePipelines"][0]["stages"]
        .as_array()
        .unwrap();
    let filter = stages.iter().find(|s| s["id"] == "filter").unwrap();
    let keys: Vec<_> = filter["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["key"].as_str().unwrap())
        .collect();
    assert!(!keys.is_empty(), "the low-pass stage has parameters");
    let first = &filter["parameters"][0];
    // The same descriptor the instance detail shows: kind, unit, default, description, live.
    for field in ["kind", "unit", "default", "descriptionKey", "live"] {
        assert!(first.get(field).is_some(), "{field}");
    }
    // A stage with no parameter has an empty list, not `null`.
    assert!(stages.iter().all(|s| s["parameters"].is_array()));
}

#[tokio::test]
async fn a_stage_kind_without_a_factory_has_no_known_parameters() {
    // The test plugin's own stage kinds (`test.convert`) have no factory in the application.
    let (manager, _saved) = manager();
    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), PlatformTarget::current());
    builder.register(&TestPlugin::new("alpha")).unwrap();
    let app = router(
        context()
            .with_pipelines(manager)
            .with_plugins(Arc::new(builder.build(Arc::new(NoActivity)))),
    );
    let (_, body) = get(&app, "/api/v1/plugins/alpha").await;
    let stage = &body["metadata"]["availablePipelines"][0]["stages"][0];
    assert_eq!(stage["parameters"], Value::Null);
}

#[tokio::test]
async fn without_a_manager_the_resources_are_not_implemented() {
    let app = router(context());
    for path in ["/api/v1/pipelines", "/api/v1/pipelines/x"] {
        let (status, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
}

#[tokio::test]
async fn the_list_and_the_detail_show_the_state_the_stages_and_the_reasons() {
    let (app, _, _) = app();
    let (status, body) = get(&app, "/api/v1/pipelines").await;
    assert_eq!(status, StatusCode::OK);
    let names: Vec<_> = body["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["broken", "main", "offline", "rival"]);
    let main = &body["instances"][1];
    assert_eq!(main["state"]["name"], "Available");
    assert_eq!(main["autostart"], true);
    assert_eq!(main["satellite"], "test-satellite");
    assert_eq!(main["lastError"], Value::Null);
    let broken = &body["instances"][0];
    assert_eq!(broken["state"]["name"], "Error");
    assert_eq!(broken["lastError"]["code"], "pipeline.instance_invalid");
    check_sample("pipelines-list.json", &body);

    let (status, detail) = get(&app, "/api/v1/pipelines/main").await;
    assert_eq!(status, StatusCode::OK);
    let stages = detail["stages"].as_array().unwrap();
    assert_eq!(stages.len(), 3);
    let filter = &stages[2];
    assert_eq!(filter["id"], "filter");
    assert_eq!(
        filter["name"],
        Value::Null,
        "the stage's own name is known once built"
    );
    let passband = filter["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "passband_hz")
        .unwrap();
    assert_eq!(passband["kind"]["type"], "float");
    assert_eq!(passband["live"], false);
    assert!(passband["value"].is_number());
    check_sample("pipeline-detail.json", &detail);

    let (status, body) = get(&app, "/api/v1/pipelines/absent").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "pipeline.unknown_instance");
    let long = "x".repeat(200);
    let (status, _) = get(&app, &format!("/api/v1/pipelines/{long}")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn start_stop_and_restart_move_the_instance_and_a_taken_source_names_its_owner() {
    let (app, _, _) = app();
    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/main/start", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(matches!(
        body["state"]["name"].as_str().unwrap(),
        "Initializing" | "Running"
    ));
    assert!(body["stages"][0]["name"].is_string());

    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/rival/start", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "pipeline.source_in_use");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("`main`")
    );
    let (_, rival) = get(&app, "/api/v1/pipelines/rival").await;
    assert_eq!(rival["state"]["name"], "Error");
    assert_eq!(rival["lastError"]["code"], "pipeline.source_in_use");

    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/main/stop", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"]["name"], "Stopped");
    assert_ne!(body["history"].as_array().unwrap().len(), 0);
    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/main/stop", None).await;
    assert_eq!(
        status,
        StatusCode::OK,
        "stopping what is stopped is a success"
    );

    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/rival/restart", None).await;
    assert_eq!(status, StatusCode::OK);
    wait_state(&app, "rival", &["Initializing", "Running"]).await;
    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/rival/stop", None).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_source_that_is_not_ready_and_a_refused_definition_leave_the_instance_in_error() {
    let (app, _, _) = app();
    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/offline/start", None).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "pipeline.source_not_ready");
    let (_, offline) = get(&app, "/api/v1/pipelines/offline").await;
    assert_eq!(offline["state"]["name"], "Error");
    assert_eq!(offline["lastError"]["code"], "pipeline.source_not_ready");

    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/broken/start", None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "pipeline.instance_invalid");

    let (status, body) = send(&app, Method::POST, "/api/v1/pipelines/absent/start", None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "pipeline.unknown_instance");
}

#[tokio::test]
async fn parameter_changes_are_checked_saved_and_limited_while_running() {
    let (app, _, saved) = app();
    let path = "/api/v1/pipelines/main/parameters";
    let change = |stage: &str, key: &str, value: Value| json!({ "changes": [{ "stage": stage, "key": key, "value": value }] });

    // A whole number is accepted for a real parameter.
    let (status, body) = send(
        &app,
        Method::PUT,
        path,
        Some(change("filter", "passband_hz", json!(40000))),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let filter = &body["stages"][2];
    let passband = filter["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["key"] == "passband_hz")
        .unwrap();
    assert_eq!(passband["value"], 40000.0);
    assert_eq!(saved.0.lock().unwrap().as_slice(), ["main"]);

    for (stage, key, value, code, expected) in [
        (
            "ghost",
            "x",
            json!(1),
            "pipeline.unknown_stage",
            StatusCode::NOT_FOUND,
        ),
        (
            "filter",
            "nothing",
            json!(true),
            "pipeline.unknown_parameter",
            StatusCode::BAD_REQUEST,
        ),
        (
            "filter",
            "passband_hz",
            json!(-1.0),
            "pipeline.parameter_range",
            StatusCode::BAD_REQUEST,
        ),
    ] {
        let (status, body) = send(&app, Method::PUT, path, Some(change(stage, key, value))).await;
        assert_eq!(status, expected, "{code}");
        assert_eq!(body["error"]["code"], code);
    }
    assert_eq!(
        saved.0.lock().unwrap().len(),
        1,
        "a refused change saves nothing"
    );

    for bad in [
        json!({ "changes": [] }),
        json!({ "changes": [{ "stage": "filter", "key": "k", "value": [1] }] }),
        json!({ "changes": [{ "stage": "filter", "key": "k", "value": 1, "extra": true }] }),
        json!({ "values": {} }),
    ] {
        let (status, body) = send(&app, Method::PUT, path, Some(bad)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"]["code"], "api.malformed_body");
    }
    let (status, body) = send(
        &app,
        Method::PUT,
        "/api/v1/pipelines/absent/parameters",
        Some(change("a", "b", json!(1))),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "pipeline.unknown_instance");

    // Running: a live parameter changes, a restart-only one is a conflict.
    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/main/start", None).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = send(
        &app,
        Method::PUT,
        path,
        Some(change("shift", "shift_hz", json!(1500.0))),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body) = send(
        &app,
        Method::PUT,
        path,
        Some(change("filter", "passband_hz", json!(30000.0))),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "pipeline.restart_required");
    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/main/stop", None).await;
    assert_eq!(status, StatusCode::OK);
    let _ = ParameterValue::Bool(true);
}

#[tokio::test]
async fn the_start_and_the_stop_of_the_operator_record_the_intended_state_and_a_refusal_records_nothing()
 {
    use swr_core::recovery::IntendedState;
    use swr_storage::db::{Database, DatabaseOptions};

    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let (manager, _) = manager();
    let app = router(
        context()
            .with_pipelines(manager)
            .with_recovery(RecoveryServices::new(Some(database.clone()))),
    );
    let recorded = |database: &Database| {
        let database = database.clone();
        async move {
            tokio::task::spawn_blocking(move || {
                swr_storage::recovery::states_blocking(&database)
                    .unwrap()
                    .into_iter()
                    .map(|s| (s.participant, s.subject, s.intended))
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap()
        }
    };
    assert!(recorded(&database).await.is_empty());

    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/main/start", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        recorded(&database).await,
        [(
            "pipelines".to_owned(),
            "main".to_owned(),
            IntendedState::Running
        )]
    );
    // A refused start is not an intent the operator achieved.
    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/rival/start", None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(recorded(&database).await.len(), 1);

    let (status, _) = send(&app, Method::POST, "/api/v1/pipelines/main/stop", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        recorded(&database).await,
        [(
            "pipelines".to_owned(),
            "main".to_owned(),
            IntendedState::Stopped
        )]
    );
    assert!(database.shutdown(Duration::from_secs(5)));
}

/// A chain source with one fixed chain for `main`.
struct FixedChain;

impl swr_api::ChainSource for FixedChain {
    fn chains(&self) -> Vec<swr_api::InstanceChain> {
        use swr_pipeline::{Chain, ChainStage, ChainStageId, ChainState};
        vec![swr_api::InstanceChain {
            instance: "main".to_owned(),
            chain: Chain {
                pipeline: "test-pipeline".to_owned(),
                run: None,
                running: false,
                stages: vec![ChainStage {
                    stage: ChainStageId::Storage,
                    state: ChainState::NotImplemented,
                    unit: "products",
                    input: None,
                    output: None,
                    out_derived: false,
                    lost: None,
                    dropped: None,
                    pending: None,
                    produced: None,
                    events: Vec::new(),
                }],
            },
        }]
    }
}

#[tokio::test]
async fn the_chain_resource_answers_per_instance_and_never_invents_a_number() {
    // Without a manager, and without a chain source: not implemented.
    let (status, body) = get(&router(context()), "/api/v1/pipelines/main/chain").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
    let (app, manager, _) = app();
    let (status, _) = get(&app, "/api/v1/pipelines/main/chain").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);

    let app = router(
        context()
            .with_pipelines(manager)
            .with_chain(Arc::new(FixedChain)),
    );
    let (status, body) = get(&app, "/api/v1/pipelines/main/chain").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["instance"], "main");
    assert_eq!(body["run"], Value::Null);
    let stage = &body["stages"][0];
    assert_eq!(stage["stage"], "storage");
    assert_eq!(stage["state"], "notImplemented");
    for field in ["in", "out", "lost", "dropped", "pending", "produced"] {
        assert_eq!(stage[field], Value::Null, "{field}");
    }
    // An instance without a chain layout, and an unknown one.
    let (status, _) = get(&app, "/api/v1/pipelines/offline/chain").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    let (status, body) = get(&app, "/api/v1/pipelines/nobody/chain").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "pipeline.unknown_instance");
}
