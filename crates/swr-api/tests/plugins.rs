// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the plugin resources (task 164): list, detail, unknown and malformed
//! identifiers, a refused plugin with its reasons, the empty registry, and the shared samples.
//! Only the test-only plugin of the conformance kit is registered.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::Value;
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SystemStatus, router};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{NoActivity, PipelineActivity, PlatformTarget, PluginRegistry, RegistryBuilder};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context() -> ApiContext {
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
}

struct Running(&'static str);

impl PipelineActivity for Running {
    fn is_running(&self, pipeline: &str) -> bool {
        pipeline == self.0
    }
}

/// A valid plugin, a running one, and one refused for a missing field.
fn registry(activity: Arc<dyn PipelineActivity>) -> PluginRegistry {
    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), Some(PlatformTarget::LinuxX86_64));
    let _ = builder.register(&TestPlugin::new("alpha"));
    let _ = builder.register(&TestPlugin::new("beta"));
    let _ = builder.register(&TestPlugin::new("broken").with(|m| m.output_formats = None));
    builder.build(activity)
}

fn app(registry: PluginRegistry) -> Router {
    router(context().with_plugins(Arc::new(registry)))
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .body(Body::empty())
        .unwrap();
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

/// Compares with (or, with `SWR_UPDATE_SAMPLES`, rewrites) a shared sample.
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
    assert_eq!(actual, &expected, "sample {name} is out of date");
}

#[tokio::test]
async fn the_list_shows_every_plugin_with_its_state_and_reasons() {
    let app = app(registry(Arc::new(Running("beta-chain"))));
    let (status, body) = get(&app, "/api/v1/plugins").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["contract"], "1.0");
    let plugins = body["plugins"].as_array().unwrap();
    assert_eq!(plugins.len(), 3);
    assert_eq!(plugins[0]["id"], "alpha");
    assert_eq!(plugins[0]["state"], "available");
    assert_eq!(plugins[0]["version"], "0.1.0");
    assert_eq!(plugins[0]["protocol"], "test-protocol");
    assert_eq!(plugins[1]["state"], "running");
    assert_eq!(plugins[2]["id"], "broken");
    assert_eq!(plugins[2]["state"], "error");
    assert_eq!(plugins[2]["protocol"], Value::Null);
    assert_eq!(plugins[2]["reasons"][0]["code"], "plugin.missing_field");
    assert_eq!(plugins[2]["reasons"][0]["field"], "outputFormats");
    check_sample("plugins-list.json", &body);
}

#[tokio::test]
async fn the_detail_has_the_thirteen_fields() {
    let app = app(registry(Arc::new(NoActivity)));
    let (status, body) = get(&app, "/api/v1/plugins/alpha").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "available");
    let metadata = body["metadata"].as_object().unwrap();
    for field in swr_plugin::Field::ALL {
        assert!(metadata.contains_key(field.key()), "{field}");
    }
    assert_eq!(metadata.len(), 13);
    assert_eq!(
        body["metadata"]["availablePipelines"][0]["id"],
        "alpha-chain"
    );
    assert_eq!(
        body["metadata"]["configurationParameters"][0]["kind"]["type"],
        "float"
    );
    assert_eq!(
        body["metadata"]["availablePipelines"][0]["links"][0]["capacityClass"],
        "processing"
    );
    check_sample("plugin-detail.json", &body);
}

#[tokio::test]
async fn a_refused_plugin_has_reasons_and_no_metadata() {
    let app = app(registry(Arc::new(NoActivity)));
    let (status, body) = get(&app, "/api/v1/plugins/broken").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "error");
    assert_eq!(body["metadata"], Value::Null);
    assert!(
        body["reasons"][0]["message"]
            .as_str()
            .unwrap()
            .contains("outputFormats")
    );
}

#[tokio::test]
async fn unknown_and_malformed_identifiers_are_refused() {
    let app = app(registry(Arc::new(NoActivity)));
    let (status, body) = get(&app, "/api/v1/plugins/delta").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "plugin.unknown_plugin");
    let (status, body) = get(&app, "/api/v1/plugins/Not%20An%20Id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "plugin.invalid_identifier");
}

#[tokio::test]
async fn the_empty_registry_is_an_empty_list() {
    let app = app(PluginRegistry::empty());
    let (status, body) = get(&app, "/api/v1/plugins").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["plugins"], Value::Array(Vec::new()));
    let (status, _) = get(&app, "/api/v1/plugins/alpha").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn without_a_registry_the_resources_are_not_implemented() {
    let app = router(context());
    let (status, body) = get(&app, "/api/v1/plugins").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}
