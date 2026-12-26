// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the public router: prefix and version, the system information fields and
//! types, the error format of every protocol error, request identifiers, the `Host` and `Origin`
//! checks, the security headers and the serving of the web interface.
//!
//! The response samples in `tests/data/api/` are verified here and read by the frontend client
//! tests, so both sides test the same contract. `SWR_UPDATE_SAMPLES=1` rewrites them.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, Clock, SystemStatus, router};
use swr_core::{
    Board, BuildInfo, BuildKind, OsFamily, Parameter, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, SimdFeatures, StandardState, StateReason, StorageClass,
};
use tower::ServiceExt;

/// Request identifier written in the error samples.
const SAMPLE_REQUEST_ID: &str = "01JC9W4M7Q2V8X1N3K5T6Y0ZAB";

struct FixedClock(Duration);

impl Clock for FixedClock {
    fn uptime(&self) -> Duration {
        self.0
    }
}

struct Files;

impl AssetSource for Files {
    fn get(&self, name: &str) -> Option<Asset> {
        let (content_type, data): (&str, &'static [u8]) = match name {
            "index.html" => ("text/html", b"<!doctype html><title>SWR</title>"),
            "assets/app-3f2a9c.js" => ("text/javascript", b"export {};"),
            "assets/app-3f2a9c.css" => ("text/css", b"body{}"),
            _ => return None,
        };
        Some(Asset {
            data: Cow::Borrowed(data),
            content_type: content_type.to_owned(),
        })
    }
}

fn started_at() -> std::time::SystemTime {
    // 2026-11-10T14:03:07.120Z
    UNIX_EPOCH + Duration::from_millis(1_794_319_387_120)
}

fn context(platform: Platform, state: StandardState) -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 137, "a1b2c3d", BuildKind::Local, Some("h3f9a2")),
        platform,
        SystemStatus::new(state, started_at()),
        started_at(),
        Arc::new(Files),
        AccessPolicy::loopback(),
        swr_core::EventBus::new(),
    )
    .with_clock(Arc::new(FixedClock(Duration::from_millis(3_725_900))))
}

fn pi_description() -> PlatformDescription {
    PlatformDescription::from_identification(
        PlatformInfo::new(
            Some("Debian GNU/Linux".to_owned()),
            Some("12".to_owned()),
            "aarch64",
            Some("Raspberry Pi 4 Model B Rev 1.4".to_owned()),
        ),
        OsFamily::Linux,
    )
    .with_board(Board::RaspberryPi4)
    .with_cores(Some(4), Some(4))
    .with_memory(Some(3_977_740_288))
    .with_simd(SimdFeatures {
        neon: true,
        ..SimdFeatures::default()
    })
    .with_storage(StorageClass::SdCard)
}

fn linux_pi() -> Platform {
    Platform::from_description(pi_description(), &ProfileOverrides::new())
}

/// A platform of which only the architecture is known.
fn unknown_platform(architecture: &'static str) -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, architecture, None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    )
}

fn app() -> Router {
    router(context(linux_pi(), StandardState::Running))
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|e| panic!("{e}: {}", self.body))
    }
}

async fn send(app: &Router, request: Request<Body>) -> Reply {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

fn request(method: Method, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
}

async fn get(app: &Router, path: &str) -> Reply {
    send(app, request(Method::GET, path).body(Body::empty()).unwrap()).await
}

fn verify_sample(name: &str, actual: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api")
        .join(name);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(actual).unwrap();
        text.push('\n');
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
    });
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(actual, &expected, "sample {name} is out of date");
}

/// The error body with the request identifier replaced by the one of the samples, after checking
/// that it is the identifier of the `X-Request-Id` header.
fn error_sample(reply: &Reply) -> Value {
    let mut value = reply.json();
    let id = value["error"]["requestId"].as_str().unwrap().to_owned();
    assert_eq!(id, reply.headers["x-request-id"].to_str().unwrap());
    value["error"]["requestId"] = Value::String(SAMPLE_REQUEST_ID.to_owned());
    value
}

fn assert_error(reply: &Reply, status: u16, code: &str, class: &str) {
    assert_eq!(reply.status.as_u16(), status, "{}", reply.body);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/json; charset=utf-8"
    );
    let value = reply.json();
    assert_eq!(value["error"]["code"], code, "{}", reply.body);
    assert_eq!(value["error"]["class"], class);
    assert_ne!(value["error"]["message"].as_str().unwrap(), "");
    assert_eq!(value.as_object().unwrap().len(), 1);
    assert_eq!(
        value["error"]["requestId"].as_str().unwrap(),
        reply.headers["x-request-id"].to_str().unwrap()
    );
}

// --- System information ---------------------------------------------------------------------

#[tokio::test]
async fn system_info_has_the_documented_fields_and_types() {
    let reply = get(&app(), "/api/v1/system/info").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/json; charset=utf-8"
    );
    let info = reply.json();
    assert_eq!(info["name"], "SatWebReceiver");
    assert_eq!(info["version"], "0.1.0");
    assert_eq!(info["build"]["number"], 137);
    assert_eq!(info["build"]["revision"], "a1b2c3d");
    assert_eq!(info["build"]["kind"], "local");
    assert_eq!(info["state"]["state"], "Running");
    assert!(info["state"]["reason"].is_null());
    assert_eq!(info["state"]["since"], "2026-11-10T14:03:07.120Z");
    assert_eq!(info["startTime"], "2026-11-10T14:03:07.120Z");
    assert_eq!(info["uptimeSeconds"], 3725);
    assert_eq!(info["os"]["name"], "Debian GNU/Linux");
    assert_eq!(info["os"]["version"], "12");
    assert_eq!(info["architecture"], "aarch64");
    assert_eq!(info["hardwareModel"], "Raspberry Pi 4 Model B Rev 1.4");
    // Camel case, nothing else.
    let keys: Vec<&str> = info
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys.len(), 10, "{keys:?}");
    assert!(keys.iter().all(|k| !k.contains('_')));
}

#[tokio::test]
async fn system_info_matches_the_shared_sample() {
    let reply = get(&app(), "/api/v1/system/info").await;
    verify_sample("system-info.json", &reply.json());
}

#[tokio::test]
async fn values_that_cannot_be_determined_are_null_and_never_guessed() {
    let platform = unknown_platform("x86_64");
    let state = StandardState::Warning(StateReason::new(
        "network.remote_requires_authentication",
        "The configured listen address is not used until an administrator account exists; the server listens on the local address only.",
    ));
    let reply = get(&router(context(platform, state)), "/api/v1/system/info").await;
    let info = reply.json();
    assert!(info["os"]["name"].is_null());
    assert!(info["os"]["version"].is_null());
    assert!(info["hardwareModel"].is_null());
    assert_eq!(info["architecture"], "x86_64");
    assert_eq!(info["state"]["state"], "Warning");
    assert_eq!(
        info["state"]["reason"]["code"],
        "network.remote_requires_authentication"
    );
    verify_sample("system-info-absent-values.json", &info);
}

#[tokio::test]
async fn the_uptime_follows_the_clock() {
    let ctx = context(linux_pi(), StandardState::Running);
    let info = ctx.system_info();
    let value = serde_json::to_value(info).unwrap();
    assert_eq!(value["uptimeSeconds"], 3725);
}

#[tokio::test]
async fn head_is_served_for_a_get_endpoint_without_a_body() {
    let reply = send(
        &app(),
        request(Method::HEAD, "/api/v1/system/info")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body.len(), 0);
}

// --- Platform and performance profile (task 153) ------------------------------------------------

fn pi_with_overrides() -> Platform {
    let mut overrides = ProfileOverrides::new();
    overrides.set(Parameter::FftMaxSize, 4096).unwrap();
    overrides.set(Parameter::MergePipelineSegments, 1).unwrap();
    Platform::from_description(pi_description(), &overrides)
}

#[tokio::test]
async fn platform_has_the_description_the_profile_and_the_degradation_contract() {
    let reply = get(
        &router(context(pi_with_overrides(), StandardState::Running)),
        "/api/v1/system/platform",
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "application/json; charset=utf-8"
    );
    let body = reply.json();
    let description = &body["description"];
    assert_eq!(description["os"]["family"], "linux");
    assert_eq!(description["architecture"], "aarch64");
    assert_eq!(description["board"], "raspberry_pi_4");
    assert_eq!(description["logicalCores"], 4);
    assert_eq!(description["totalMemoryBytes"], 3_977_740_288_u64);
    assert_eq!(description["simd"], serde_json::json!(["neon"]));
    assert_eq!(description["dataStorageClass"], "sd_card");

    let profile = &body["profile"];
    assert_eq!(profile["id"], "raspberry_pi_4");
    assert_eq!(profile["selectionReason"], "board");
    assert_eq!(profile["fallback"], false);
    let parameters = profile["parameters"].as_array().unwrap();
    assert_eq!(parameters.len(), Parameter::ALL.len());
    for (item, parameter) in parameters.iter().zip(Parameter::ALL) {
        assert_eq!(item["key"], parameter.key());
        assert_eq!(item["unit"], parameter.unit());
        assert_eq!(item["estimate"], true, "{}", parameter.key());
        if item["kind"] == "number" {
            let value = item["value"].as_u64().unwrap();
            assert!(value >= item["minimum"].as_u64().unwrap());
            assert!(value <= item["maximum"].as_u64().unwrap());
        } else {
            assert_eq!(item["kind"], "flag");
            assert!(item["value"].is_boolean() && item["minimum"].is_null());
        }
    }
    let fft = &parameters[Parameter::FftMaxSize as usize];
    assert_eq!(
        (&fft["value"], &fft["profileValue"], &fft["overridden"]),
        (&Value::from(4096), &Value::from(8192), &Value::Bool(true))
    );
    assert_eq!(
        profile["overrides"],
        serde_json::json!([
            {"key": "mergePipelineSegments", "value": true, "profileValue": false},
            {"key": "fftMaxSize", "value": 4096, "profileValue": 8192}
        ])
    );

    let degradation = &body["degradation"];
    assert_eq!(degradation["priorities"][0], "acquisition");
    assert_eq!(degradation["levels"].as_array().unwrap().len(), 4);
    for level in degradation["levels"].as_array().unwrap() {
        assert_eq!(
            level["treatments"][0],
            serde_json::json!({"priority": "acquisition", "treatment": "full"})
        );
        assert_eq!(
            level["treatments"][1],
            serde_json::json!({"priority": "reception_buffers", "treatment": "full"})
        );
    }
    assert_eq!(degradation["levels"][1]["fromLoadPercent"], 65);
    verify_sample("system-platform.json", &body);
}

#[tokio::test]
async fn an_unknown_platform_reports_nulls_and_the_fallback_profile() {
    let reply = get(
        &router(context(unknown_platform("aarch64"), StandardState::Running)),
        "/api/v1/system/platform",
    )
    .await;
    let body = reply.json();
    let description = &body["description"];
    assert_eq!(description["board"], "unknown");
    assert!(description["hardwareModel"].is_null());
    assert!(description["logicalCores"].is_null());
    assert!(description["physicalCores"].is_null());
    assert!(description["totalMemoryBytes"].is_null());
    assert_eq!(description["simd"], serde_json::json!([]));
    assert_eq!(description["dataStorageClass"], "unknown");
    assert_eq!(body["profile"]["id"], "raspberry_pi_3");
    assert_eq!(body["profile"]["selectionReason"], "unknown_arm64_board");
    assert_eq!(body["profile"]["fallback"], true);
    assert_eq!(body["profile"]["overrides"], serde_json::json!([]));
    verify_sample("system-platform-fallback.json", &body);
}

#[tokio::test]
async fn the_platform_endpoint_answers_get_only() {
    let reply = send(
        &app(),
        request(Method::POST, "/api/v1/system/platform")
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{}"))
            .unwrap(),
    )
    .await;
    assert_error(&reply, 405, "api.method_not_allowed", "invalid_input");
}

// --- Prefix, versioning and protocol errors ---------------------------------------------------

#[tokio::test]
async fn unknown_api_paths_answer_404_in_the_error_format() {
    let app = app();
    for path in [
        "/api",
        "/api/",
        "/api/v1",
        "/api/v1/",
        "/api/v1/nothing",
        "/api/v1/system/info/",
        "/api/v2/system/info",
        "/api/system/info",
        "/api/V1/system/info",
        "/api/v1/../v1/system/info/x",
    ] {
        let reply = get(&app, path).await;
        assert_error(&reply, 404, "api.not_found", "not_found");
        assert!(
            !reply.body.contains("<html"),
            "{path} fell through to the interface"
        );
    }
    verify_sample(
        "error-not-found.json",
        &error_sample(&get(&app, "/api/v1/nothing").await),
    );
}

#[tokio::test]
async fn a_wrong_method_answers_405_with_the_allowed_methods() {
    let app = app();
    let mut post = request(Method::POST, "/api/v1/system/info");
    post = post
        .header(header::ORIGIN, "http://localhost:8787")
        .header(header::CONTENT_LENGTH, "0");
    let reply = send(&app, post.body(Body::empty()).unwrap()).await;
    assert_error(&reply, 405, "api.method_not_allowed", "invalid_input");
    let allow = reply.headers[header::ALLOW].to_str().unwrap();
    assert!(allow.contains("GET"), "{allow}");
    verify_sample("error-method-not-allowed.json", &error_sample(&reply));
}

#[tokio::test]
async fn an_unsupported_media_type_answers_415() {
    let app = app();
    for content_type in [
        "text/plain",
        "application/x-www-form-urlencoded",
        "application/json; charset=latin1",
    ] {
        let request = request(Method::POST, "/api/v1/system/info")
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from("{}"))
            .unwrap();
        let reply = send(&app, request).await;
        assert_error(&reply, 415, "api.unsupported_media_type", "invalid_input");
    }
    // A body with no content type at all.
    let request = request(Method::PUT, "/api/v1/system/info")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::from("{}"))
        .unwrap();
    assert_error(
        &send(&app, request).await,
        415,
        "api.unsupported_media_type",
        "invalid_input",
    );
}

#[tokio::test]
async fn a_declared_body_over_the_limit_answers_413_without_being_read() {
    let app = app();
    let request = request(Method::POST, "/api/v1/system/info")
        .header(header::ORIGIN, "http://localhost:8787")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, "65537")
        .body(Body::empty())
        .unwrap();
    let reply = send(&app, request).await;
    assert_error(&reply, 413, "api.body_too_large", "resource_limit_exceeded");
    verify_sample("error-body-too-large.json", &error_sample(&reply));
}

#[tokio::test]
async fn a_malformed_content_length_is_refused_in_the_error_format() {
    let request = request(Method::POST, "/api/v1/system/info")
        .header(header::ORIGIN, "http://localhost:8787")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, "12abc")
        .body(Body::empty())
        .unwrap();
    assert_error(
        &send(&app(), request).await,
        400,
        "api.malformed_body",
        "invalid_input",
    );
}

#[tokio::test]
async fn oversized_headers_answer_431() {
    let request = request(Method::GET, "/api/v1/system/info")
        .header("x-padding", "a".repeat(17_000))
        .body(Body::empty())
        .unwrap();
    let reply = send(&app(), request).await;
    assert_error(
        &reply,
        431,
        "api.headers_too_large",
        "resource_limit_exceeded",
    );
}

#[tokio::test]
async fn every_response_has_a_distinct_request_id_header() {
    let app = app();
    let mut ids = std::collections::HashSet::new();
    for path in [
        "/api/v1/system/info",
        "/api/v1/nothing",
        "/",
        "/dashboard",
        "/missing.js",
    ] {
        let reply = get(&app, path).await;
        let id = reply.headers["x-request-id"].to_str().unwrap().to_owned();
        assert_eq!(id.len(), 26, "{path}");
        assert!(ids.insert(id), "{path}");
    }
}

// --- Host and Origin ----------------------------------------------------------------------------

#[tokio::test]
async fn a_foreign_or_missing_host_answers_421_before_routing() {
    let app = app();
    for host in [
        "attacker.example",
        "attacker.example:8787",
        "192.168.1.5:8787",
        "localhost.evil.test",
    ] {
        let request = Request::get("/api/v1/system/info")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        let reply = send(&app, request).await;
        assert_error(&reply, 421, "api.host_not_allowed", "invalid_input");
    }
    // Also for paths that do not exist and for the interface.
    for path in ["/api/v1/nothing", "/", "/dashboard"] {
        let request = Request::get(path)
            .header(header::HOST, "attacker.example")
            .body(Body::empty())
            .unwrap();
        assert_eq!(
            send(&app, request).await.status,
            StatusCode::MISDIRECTED_REQUEST,
            "{path}"
        );
    }
    let no_host = Request::get("/api/v1/system/info")
        .body(Body::empty())
        .unwrap();
    assert_error(
        &send(&app, no_host).await,
        421,
        "api.host_not_allowed",
        "invalid_input",
    );
    let request = request_with_two_hosts();
    assert_error(
        &send(&app, request).await,
        421,
        "api.host_not_allowed",
        "invalid_input",
    );
}

fn request_with_two_hosts() -> Request<Body> {
    Request::get("/api/v1/system/info")
        .header(header::HOST, "localhost")
        .header(header::HOST, "attacker.example")
        .body(Body::empty())
        .unwrap()
}

#[tokio::test]
async fn the_loopback_names_are_accepted_as_host() {
    let app = app();
    for host in [
        "localhost",
        "localhost:8787",
        "127.0.0.1:8787",
        "[::1]:8787",
    ] {
        let request = Request::get("/api/v1/system/info")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        assert_eq!(send(&app, request).await.status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn state_changing_methods_need_an_allowed_origin() {
    let app = app();
    for method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
        for origin in [
            None,
            Some("http://attacker.example"),
            Some("null"),
            Some("https://localhost:8787"),
        ] {
            let mut builder = request(method.clone(), "/api/v1/system/info");
            if let Some(origin) = origin {
                builder = builder.header(header::ORIGIN, origin);
            }
            let reply = send(&app, builder.body(Body::empty()).unwrap()).await;
            assert_error(&reply, 403, "api.origin_not_allowed", "not_permitted");
        }
    }
    // Safe methods do not need an Origin; an allowed Origin passes the check (then 405).
    let ok = request(Method::DELETE, "/api/v1/system/info")
        .header(header::ORIGIN, "http://127.0.0.1:5173")
        .body(Body::empty())
        .unwrap();
    assert_eq!(send(&app, ok).await.status, StatusCode::METHOD_NOT_ALLOWED);
    verify_sample(
        "error-origin-not-allowed.json",
        &error_sample(
            &send(
                &app,
                request(Method::POST, "/api/v1/system/info")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await,
        ),
    );
}

// --- Security headers ----------------------------------------------------------------------------

const SECURITY_HEADERS: [&str; 7] = [
    "content-security-policy",
    "x-content-type-options",
    "referrer-policy",
    "x-frame-options",
    "cross-origin-opener-policy",
    "cross-origin-resource-policy",
    "permissions-policy",
];

#[tokio::test]
async fn security_headers_are_on_every_kind_of_response() {
    let app = app();
    let refused = Request::get("/api/v1/system/info")
        .header(header::HOST, "attacker.example")
        .body(Body::empty())
        .unwrap();
    let mut replies = vec![
        get(&app, "/api/v1/system/info").await,
        get(&app, "/api/v1/nothing").await,
        get(&app, "/").await,
        get(&app, "/dashboard").await,
        get(&app, "/assets/app-3f2a9c.js").await,
        get(&app, "/assets/missing.js").await,
        get(&app, "/../etc/passwd").await,
    ];
    replies.push(send(&app, refused).await);
    for reply in &replies {
        for name in SECURITY_HEADERS {
            assert!(
                reply.headers.contains_key(name),
                "{name} missing on {}",
                reply.status
            );
        }
        assert!(
            reply
                .headers
                .keys()
                .all(|k| !k.as_str().starts_with("access-control-")),
            "CORS header sent"
        );
        assert!(!reply.headers.contains_key("strict-transport-security"));
    }
    let policy = replies[0].headers["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(policy.starts_with("default-src 'self'; script-src 'self'; style-src 'self';"));
    assert!(policy.contains("frame-ancestors 'none'"));
    assert_eq!(replies[0].headers["x-frame-options"], "DENY");
    assert_eq!(replies[0].headers["referrer-policy"], "no-referrer");
    assert_eq!(replies[0].headers["x-content-type-options"], "nosniff");
}

#[tokio::test]
async fn api_responses_are_not_cacheable() {
    let app = app();
    for path in ["/api/v1/system/info", "/api/v1/nothing"] {
        assert_eq!(
            get(&app, path).await.headers[header::CACHE_CONTROL],
            "no-store",
            "{path}"
        );
    }
}

// --- The web interface ---------------------------------------------------------------------------

#[tokio::test]
async fn the_root_serves_the_entry_page_uncached() {
    let reply = get(&app(), "/").await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.headers[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert_eq!(reply.headers[header::CACHE_CONTROL], "no-cache");
    assert!(reply.body.contains("<title>SWR</title>"));
}

#[tokio::test]
async fn hashed_assets_have_their_content_type_and_a_long_cache() {
    let app = app();
    let script = get(&app, "/assets/app-3f2a9c.js").await;
    assert_eq!(
        script.headers[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        script.headers[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    let style = get(&app, "/assets/app-3f2a9c.css").await;
    assert_eq!(
        style.headers[header::CONTENT_TYPE],
        "text/css; charset=utf-8"
    );
}

#[tokio::test]
async fn client_routes_load_the_entry_page_and_api_paths_do_not() {
    let app = app();
    for path in ["/dashboard", "/receiver/devices", "/settings/network"] {
        let reply = get(&app, path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.body.contains("<title>SWR</title>"), "{path}");
    }
    let api = get(&app, "/api/v1/dashboard").await;
    assert_eq!(api.status, StatusCode::NOT_FOUND);
    assert!(!api.body.contains("<title>"));
    assert_eq!(
        get(&app, "/assets/missing.js").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn traversal_attempts_are_rejected_plain_and_encoded() {
    let app = app();
    for path in [
        "/../Cargo.toml",
        "/assets/../../Cargo.toml",
        "/%2e%2e/Cargo.toml",
        "/%2E%2E%2FCargo.toml",
        "/..%2fCargo.toml",
        "/assets/%2e%2e/%2e%2e/Cargo.toml",
        "/..%5cCargo.toml",
        "/%00",
    ] {
        let reply = get(&app, path).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{path}");
        assert!(!reply.body.contains("[package]"), "{path}");
    }
}

#[tokio::test]
async fn other_methods_on_the_interface_are_refused() {
    let request = request(Method::POST, "/")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let reply = send(&app(), request).await;
    assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(reply.headers[header::ALLOW], "GET, HEAD");
}
