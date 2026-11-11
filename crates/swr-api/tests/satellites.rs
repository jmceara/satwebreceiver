// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the satellite resources (task 165): list, detail and selection with the
//! `If-Match` conventions of the configuration, the shared samples, and the honest empty state.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SystemStatus, router};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState,
};
use swr_satellite::{Catalog, SatelliteManager};
use tower::ServiceExt;

/// The synthetic example profile of the satellite crate: invented data for tests.
const EXAMPLE: &str = include_str!("../../swr-satellite/tests/data/synthetic-example.json");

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

fn silent_profile() -> String {
    EXAMPLE
        .replace("example-geo-1", "silent-1")
        .replace(
            "Example Geostationary 1 (synthetic)",
            "Silent Example (synthetic)",
        )
        .replacen(
            "\"value\": \"transmitting\"",
            "\"value\": \"not-transmitting\"",
            1,
        )
}

fn config() -> Arc<ConfigManager> {
    Arc::new(ConfigManager::new(Settings::default(), EventBus::new()))
}

fn app_with(catalog: &Catalog, config: &Arc<ConfigManager>) -> Router {
    router(
        context()
            .with_config(ConfigServices::new(Arc::clone(config), None))
            .with_satellites(Arc::new(SatelliteManager::new(catalog.clone()))),
    )
}

fn example_catalog() -> Catalog {
    let silent = silent_profile();
    Catalog::from_sources([
        ("example.json", EXAMPLE),
        ("silent.json", silent.as_str()),
        ("broken.json", "{}"),
    ])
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

fn etag(reply: &Reply) -> String {
    reply.headers[header::ETAG].to_str().unwrap().to_owned()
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

/// The revision replaced by a fixed one, which depends on the process.
fn without_revision(mut value: Value) -> Value {
    value["revision"] = json!("r-1");
    value
}

#[tokio::test]
async fn the_list_has_profiles_selection_suggestion_problems_and_the_revision_tag() {
    let app = app_with(&example_catalog(), &config());
    let reply = get(&app, "/api/v1/satellites").await;
    assert_eq!(reply.status, StatusCode::OK);
    let revision = reply.body["revision"].as_str().unwrap();
    assert_eq!(etag(&reply), format!("\"{revision}\""));
    let profiles = reply.body["profiles"].as_array().unwrap();
    assert_eq!(profiles.len(), 2);
    assert_eq!(profiles[0]["profile"]["id"], "example-geo-1");
    assert_eq!(profiles[0]["profile"]["synthetic"], true);
    assert_eq!(profiles[0]["suggested"], true);
    assert_eq!(profiles[1]["suggested"], false);
    assert_eq!(reply.body["suggestion"], "example-geo-1");
    assert_eq!(reply.body["selections"][0]["pipelineId"], "default");
    assert_eq!(reply.body["selections"][0]["source"], "suggested");
    assert_eq!(reply.body["skipped"][0]["origin"], "broken.json");
    check_sample("satellites-list.json", &without_revision(reply.body));
}

#[tokio::test]
async fn the_detail_shows_sources_dates_and_effective_frequencies() {
    let app = app_with(&example_catalog(), &config());
    let reply = get(&app, "/api/v1/satellites/example-geo-1").await;
    assert_eq!(reply.status, StatusCode::OK);
    let transmission = &reply.body["profile"]["transmissions"][0];
    assert_eq!(transmission["frequencyHz"]["verifiedOn"], "2026-01-15");
    assert!(
        transmission["frequencyHz"]["source"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(reply.body["effectiveTransmissions"][0]["overridden"], false);
    check_sample("satellite-detail.json", &reply.body);

    let missing = get(&app, "/api/v1/satellites/nope").await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.body["error"]["code"], "satellite.unknown_profile");
}

#[tokio::test]
async fn selecting_saves_through_the_configuration_with_the_revision() {
    let config = config();
    let app = app_with(&example_catalog(), &config);
    let list = get(&app, "/api/v1/satellites").await;
    let tag = etag(&list);
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/default",
        Some(&tag),
        Some(json!({ "profileId": "example-geo-1" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
    assert_eq!(reply.body["selection"]["source"], "configured");
    assert_eq!(reply.body["selection"]["profileId"], "example-geo-1");
    assert_eq!(reply.body["notTransmitting"], false);
    assert_ne!(etag(&reply), tag);
    // The configuration document holds it: the same path as any other section save.
    let stored = get(&app, "/api/v1/config").await;
    assert_eq!(
        stored.body["settings"]["satellites"]["selection"],
        json!({ "default": "example-geo-1" })
    );
    assert_eq!(config.snapshot().settings().satellites.selection.len(), 1);
    let after = get(&app, "/api/v1/satellites").await;
    assert_eq!(after.body["selections"][0]["source"], "configured");
    assert_eq!(after.body["profiles"][0]["selectedBy"], json!(["default"]));
    check_sample("satellite-selected.json", &without_revision(reply.body));
}

#[tokio::test]
async fn selecting_a_silent_satellite_is_allowed_and_says_so() {
    let app = app_with(&example_catalog(), &config());
    let tag = etag(&get(&app, "/api/v1/satellites").await);
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/default",
        Some(&tag),
        Some(json!({ "profileId": "silent-1" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["notTransmitting"], true);
    assert_eq!(reply.body["status"], "not-transmitting");
}

#[tokio::test]
async fn a_selection_without_or_with_a_stale_revision_changes_nothing() {
    let config = config();
    let app = app_with(&example_catalog(), &config);
    let body = json!({ "profileId": "example-geo-1" });
    let missing = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/default",
        None,
        Some(body.clone()),
    )
    .await;
    assert_eq!(missing.status, StatusCode::PRECONDITION_REQUIRED);
    let tag = etag(&get(&app, "/api/v1/satellites").await);
    // Another change makes the revision stale.
    let first = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/default",
        Some(&tag),
        Some(body.clone()),
    )
    .await;
    assert_eq!(first.status, StatusCode::OK);
    let stale = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/other",
        Some(&tag),
        Some(body),
    )
    .await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert!(
        !config
            .snapshot()
            .settings()
            .satellites
            .selection
            .contains_key("other")
    );
}

#[tokio::test]
async fn unknown_profiles_and_malformed_requests_are_refused() {
    let app = app_with(&example_catalog(), &config());
    let tag = etag(&get(&app, "/api/v1/satellites").await);
    let path = "/api/v1/satellites/selection/default";
    let unknown = send(
        &app,
        Method::PUT,
        path,
        Some(&tag),
        Some(json!({ "profileId": "nope" })),
    )
    .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
    assert_eq!(unknown.body["error"]["code"], "satellite.unknown_profile");
    let bad_pipeline = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/Bad%20Pipeline",
        Some(&tag),
        Some(json!({ "profileId": "example-geo-1" })),
    )
    .await;
    assert_eq!(bad_pipeline.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        bad_pipeline.body["error"]["code"],
        "satellite.invalid_identifier"
    );
    let malformed = send(&app, Method::PUT, path, Some(&tag), Some(json!({ "x": 1 }))).await;
    assert_eq!(malformed.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn overrides_in_the_configuration_are_reported_as_overrides() {
    let config = config();
    let app = app_with(&example_catalog(), &config);
    let tag = etag(&get(&app, "/api/v1/config").await);
    let saved = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/satellites",
        Some(&tag),
        Some(json!({
            "selection": {},
            "frequencyOverrides": {
                "example-geo-1/main": 1_700_123_000_u64,
                "ghost/main": 1_700_123_000_u64
            }
        })),
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.body);
    let detail = get(&app, "/api/v1/satellites/example-geo-1").await;
    let main = &detail.body["effectiveTransmissions"][0];
    assert_eq!(main["overridden"], true);
    assert_eq!(main["frequencyHz"], 1_700_123_000_u64);
    assert_eq!(main["profileFrequencyHz"], 1_700_000_000_u64);
    // The verified value is untouched.
    assert_eq!(
        detail.body["profile"]["transmissions"][0]["frequencyHz"]["value"],
        1_700_000_000_u64
    );
    let list = get(&app, "/api/v1/satellites").await;
    assert_eq!(
        list.body["ignoredOverrides"],
        json!([{ "key": "ghost/main", "reason": "unknown_profile" }])
    );
    // An override outside the limits is refused by the configuration gate.
    let tag = etag(&get(&app, "/api/v1/config").await);
    let refused = send(
        &app,
        Method::PUT,
        "/api/v1/config/sections/satellites",
        Some(&tag),
        Some(json!({ "selection": {}, "frequencyOverrides": { "example-geo-1/main": 5 } })),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_empty_catalog_is_listed_honestly_and_nothing_can_be_selected() {
    let app = app_with(&Catalog::empty(), &config());
    let list = get(&app, "/api/v1/satellites").await;
    assert_eq!(list.status, StatusCode::OK);
    assert_eq!(list.body["profiles"], json!([]));
    assert_eq!(list.body["suggestion"], Value::Null);
    assert_eq!(list.body["selections"][0]["source"], "none");
    let tag = etag(&list);
    let reply = send(
        &app,
        Method::PUT,
        "/api/v1/satellites/selection/default",
        Some(&tag),
        Some(json!({ "profileId": "example-geo-1" })),
    )
    .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn without_the_services_the_resources_are_not_implemented() {
    let app = router(context());
    let reply = get(&app, "/api/v1/satellites").await;
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
}
