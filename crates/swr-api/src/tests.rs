// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests that need routes the production router does not have (injected errors, body readers,
//! slow handlers) and the tests over a real loopback socket.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::Path;
use axum::http::{Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::Value;
use swr_core::{
    BuildInfo, BuildKind, ErrorClass, PlatformInfo, Service, ShutdownSignal, StandardState,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tower::ServiceExt;

use crate::assets::testing::MemoryAssets;
use crate::{
    ApiContext, ApiFailure, ApiLimits, ApiServer, JsonBody, SystemStatus, access, plan, router,
};

const HOST: &str = "localhost:8787";

fn network() -> swr_config::Network {
    let mut network = swr_config::Settings::default().network;
    network.port = 0;
    network
}

fn context_for(plan: &crate::ListenPlan) -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 7, "abc1234", BuildKind::Local, Some("h00000")),
        swr_core::Platform::from_description(
            swr_core::PlatformDescription::from_identification(
                PlatformInfo::new(
                    Some("Test OS".to_owned()),
                    Some("1".to_owned()),
                    "x86_64",
                    None,
                ),
                swr_core::OsFamily::Linux,
            ),
            &swr_core::ProfileOverrides::new(),
        ),
        SystemStatus::new(plan.initial_state(), UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(MemoryAssets::sample()),
        plan.access().clone(),
        swr_core::EventBus::new(),
    )
}

fn default_context() -> ApiContext {
    context_for(&plan(&network()).unwrap())
}

#[derive(serde::Deserialize)]
struct Echo {
    value: u32,
}

async fn echo(JsonBody(body): JsonBody<Echo>) -> Response {
    format!("{{\"value\":{}}}", body.value).into_response()
}

async fn fail_with_class(Path(class): Path<String>) -> Result<Response, ApiFailure> {
    let class = ErrorClass::ALL
        .into_iter()
        .find(|c| c.as_str() == class)
        .unwrap();
    Err(
        swr_core::Error::new("test", "test.failure", class, "Safe message.")
            .with_detail("password=hunter2 at /var/lib/secret.db")
            .with_source(std::io::Error::other("cause with /private/path"))
            .into(),
    )
}

async fn invalid() -> Result<Response, ApiFailure> {
    Err(swr_core::Error::new(
        "config",
        "config.invalid_value",
        ErrorClass::InvalidInput,
        "The sample rate is not supported by this device.",
    )
    .with_field(swr_core::FieldError {
        field: "sampleRateSps".to_owned(),
        code: "config.out_of_range",
        message: "The value must be between 225001 and 3200000.".to_owned(),
    })
    .into())
}

async fn slow() -> &'static str {
    tokio::time::sleep(Duration::from_millis(400)).await;
    "done"
}

fn routes() -> Router<ApiContext> {
    Router::new()
        .route("/api/v1/test/echo", post(echo))
        .route("/api/v1/test/fail/{class}", get(fail_with_class))
        .route("/api/v1/test/invalid", get(invalid))
        .route("/api/v1/test/slow", get(slow))
}

fn app(context: ApiContext) -> Router {
    router::build(context, routes())
}

async fn call(app: &Router, request: Request<Body>) -> (StatusCode, axum::http::HeaderMap, String) {
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (
        parts.status,
        parts.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

fn get_request(path: &str) -> Request<Body> {
    Request::get(path)
        .header(header::HOST, HOST)
        .body(Body::empty())
        .unwrap()
}

fn post_json(path: &str) -> axum::http::request::Builder {
    Request::post(path)
        .header(header::HOST, HOST)
        .header(header::ORIGIN, "http://localhost:8787")
        .header(header::CONTENT_TYPE, "application/json")
}

#[tokio::test]
async fn every_error_class_answers_with_its_status_and_the_error_body() {
    let app = app(default_context());
    let expected = [
        ("invalid_input", 400),
        ("not_authenticated", 401),
        ("not_permitted", 403),
        ("not_found", 404),
        ("conflict", 409),
        ("unsupported", 422),
        ("resource_limit_exceeded", 429),
        ("internal", 500),
        ("not_implemented", 501),
        ("temporarily_unavailable", 503),
    ];
    assert_eq!(expected.len(), ErrorClass::ALL.len());
    for (class, status) in expected {
        let (code, headers, body) =
            call(&app, get_request(&format!("/api/v1/test/fail/{class}"))).await;
        assert_eq!(code.as_u16(), status, "{class}");
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["error"]["code"], "test.failure", "{class}");
        assert_eq!(value["error"]["class"], class);
        assert_eq!(
            value["error"]["requestId"].as_str().unwrap(),
            headers["x-request-id"].to_str().unwrap()
        );
        assert_eq!(
            headers[header::CONTENT_TYPE],
            "application/json; charset=utf-8"
        );
    }
}

#[tokio::test]
async fn an_injected_internal_error_returns_the_generic_message_and_no_detail() {
    let app = app(default_context());
    let (code, _, body) = call(&app, get_request("/api/v1/test/fail/internal")).await;
    assert_eq!(code, StatusCode::INTERNAL_SERVER_ERROR);
    for leaked in [
        "hunter2",
        "secret.db",
        "private/path",
        "Safe message",
        "cause",
    ] {
        assert!(!body.contains(leaked), "{leaked} in {body}");
    }
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        value["error"]["message"],
        "An internal error occurred. Check the log with the request identifier."
    );
    assert!(value["error"].get("fields").is_none());
}

#[tokio::test]
async fn safe_messages_of_other_classes_are_returned_unchanged_without_detail() {
    let app = app(default_context());
    let (_, _, body) = call(&app, get_request("/api/v1/test/fail/conflict")).await;
    assert!(body.contains("Safe message."));
    assert!(!body.contains("hunter2"));
    assert!(!body.contains("private/path"));
}

#[tokio::test]
async fn json_bodies_are_read_within_the_limit_and_parsed() {
    let app = app(default_context());
    let request = post_json("/api/v1/test/echo")
        .body(Body::from(r#"{"value": 41}"#))
        .unwrap();
    let (code, _, body) = call(&app, request).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body, r#"{"value":41}"#);
}

#[tokio::test]
async fn malformed_bodies_answer_400_in_the_error_format() {
    let app = app(default_context());
    for body in [
        "{not json",
        "",
        r#"{"value": "text"}"#,
        r#"{"other": 1}"#,
        "[1,2]",
        "\u{0}",
    ] {
        let request = post_json("/api/v1/test/echo")
            .body(Body::from(body))
            .unwrap();
        let (code, _, text) = call(&app, request).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{body:?}");
        let value: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["error"]["code"], "api.malformed_body", "{body:?}");
        // The parser's own message is never returned.
        assert!(!text.contains("expected"), "{text}");
        assert!(!text.contains("line 1"), "{text}");
    }
}

#[tokio::test]
async fn a_request_over_the_duration_limit_answers_408() {
    let context = default_context().with_limits(ApiLimits {
        request_timeout: Duration::from_millis(60),
        ..ApiLimits::default()
    });
    let app = app(context);
    let (code, headers, body) = call(&app, get_request("/api/v1/test/slow")).await;
    assert_eq!(code, StatusCode::REQUEST_TIMEOUT);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["error"]["code"], "api.request_timeout");
    assert!(headers.contains_key("x-request-id"));
    assert!(headers.contains_key("content-security-policy"));
}

#[tokio::test]
async fn the_body_limit_can_be_lowered() {
    let context = default_context().with_limits(ApiLimits {
        max_body_bytes: 10,
        ..ApiLimits::default()
    });
    let app = app(context);
    let request = post_json("/api/v1/test/echo")
        .body(Body::from(r#"{"value": 1234567}"#))
        .unwrap();
    let (code, _, _) = call(&app, request).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
}

// --- Real loopback socket -------------------------------------------------------------------

struct Reply {
    status: u16,
    headers: String,
    body: String,
}

/// One request over a fresh connection; `Connection: close` ends the read.
async fn http(addr: std::net::SocketAddr, request: &str) -> std::io::Result<Reply> {
    let mut stream = TcpStream::connect(addr).await?;
    stream.write_all(request.as_bytes()).await?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await?;
    let text = String::from_utf8_lossy(&raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let status = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| std::io::Error::other(format!("no status in {head:?}")))?;
    Ok(Reply {
        status,
        headers: head.to_owned(),
        body: body.to_owned(),
    })
}

fn get_text(path: &str, host: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
}

fn started(
    network: &swr_config::Network,
    extra: bool,
) -> (ApiServer, std::net::SocketAddr, ShutdownSignal) {
    let plan = plan(network).unwrap();
    let context = context_for(&plan);
    let mut server = ApiServer::new(plan, context);
    if extra {
        server = server.with_routes(routes());
    }
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();
    (server, addr, shutdown)
}

async fn stop(mut server: ApiServer) {
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_the_system_information_over_a_real_socket_and_stops() {
    let (server, addr, _) = started(&network(), false);
    assert!(addr.ip().is_loopback());
    assert_ne!(addr.port(), 0);

    let reply = http(addr, &get_text("/api/v1/system/info", &addr.to_string()))
        .await
        .unwrap();
    assert_eq!(reply.status, 200, "{}", reply.headers);
    let info: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(info["name"], "SatWebReceiver");
    assert_eq!(info["state"]["state"], "Running");
    assert_eq!(info["os"]["name"], "Test OS");
    assert!(info["hardwareModel"].is_null());
    assert!(reply.headers.to_lowercase().contains("x-request-id"));

    let page = http(addr, &get_text("/", &addr.to_string())).await.unwrap();
    assert_eq!(page.status, 200);
    assert!(page.body.contains("entry"));

    stop(server).await;
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_host_header_is_refused_over_the_socket() {
    let (server, addr, _) = started(&network(), false);
    let reply = http(addr, &get_text("/api/v1/system/info", "attacker.example"))
        .await
        .unwrap();
    assert_eq!(reply.status, 421);
    let value: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(value["error"]["code"], "api.host_not_allowed");
    stop(server).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_in_flight_finishes_before_the_server_stops() {
    let (server, addr, shutdown) = started(&network(), true);
    let host = addr.to_string();
    let request =
        tokio::spawn(async move { http(addr, &get_text("/api/v1/test/slow", &host)).await });
    tokio::time::sleep(Duration::from_millis(100)).await;

    let stopped = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&stopped);
    let stopping = tokio::task::spawn_blocking(move || {
        let mut server = server;
        server.stop();
        flag.store(true, Ordering::SeqCst);
    });
    // Stopping waits for the request: it cannot be done before the handler's 400 ms.
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(
        !stopped.load(Ordering::SeqCst),
        "stopped with a request in flight"
    );

    let reply = request.await.unwrap().unwrap();
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, "done");
    stopping.await.unwrap();
    assert!(stopped.load(Ordering::SeqCst));
    assert!(shutdown.is_triggered());
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_port_in_use_fails_the_start_with_a_clear_message() {
    let (first, addr, _) = started(&network(), false);
    let mut busy = network();
    busy.port = addr.port();
    let plan = plan(&busy).unwrap();
    let context = context_for(&plan);
    let mut second = ApiServer::new(plan, context);
    let error = second.start(ShutdownSignal::new()).unwrap_err();
    assert!(error.message().contains("already in use"), "{error}");
    assert!(error.message().contains(&addr.port().to_string()));
    assert!(second.local_addr().is_none());
    stop(first).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn with_the_opt_in_only_allowed_client_networks_are_served() {
    // Allowed: loopback is in the list.
    let mut allowed = network();
    allowed.allow_unauthenticated_remote = true;
    let (server, addr, _) = started(&allowed, false);
    let reply = http(addr, &get_text("/api/v1/system/info", &addr.to_string()))
        .await
        .unwrap();
    assert_eq!(reply.status, 200);
    let info: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(info["state"]["state"], "Warning");
    assert_eq!(
        info["state"]["reason"]["code"],
        "network.unauthenticated_remote"
    );
    stop(server).await;

    // Not allowed: the loopback client is outside the list; the connection is closed unanswered.
    let mut denied = network();
    denied.allow_unauthenticated_remote = true;
    denied.allowed_client_networks = vec!["10.0.0.0/8".parse().unwrap()];
    let (server, addr, _) = started(&denied, false);
    let outcome = http(addr, &get_text("/api/v1/system/info", &addr.to_string())).await;
    match outcome {
        Err(_) => {}
        Ok(reply) => panic!(
            "a client outside the allowed networks was served: {}",
            reply.status
        ),
    }
    stop(server).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_twice_and_stopping_without_starting_are_harmless() {
    let plan = plan(&network()).unwrap();
    let context = context_for(&plan);
    let mut server = ApiServer::new(plan, context);
    server.stop();
    server.start(ShutdownSignal::new()).unwrap();
    let again = server.start(ShutdownSignal::new());
    assert!(again.is_err());
    stop(server).await;
}

#[test]
fn start_outside_the_runtime_fails_instead_of_panicking() {
    let plan = plan(&network()).unwrap();
    let context = context_for(&plan);
    let mut server = ApiServer::new(plan, context);
    let error = server.start(ShutdownSignal::new()).unwrap_err();
    assert!(error.message().contains("runtime"));
}

#[test]
fn the_initial_state_comes_from_the_plan() {
    let closed = plan(&network()).unwrap();
    assert_eq!(closed.initial_state(), StandardState::Running);
    let mut open = network();
    open.allow_unauthenticated_remote = true;
    assert_eq!(plan(&open).unwrap().initial_state().name(), "Warning");
    assert_eq!(
        access::UNAUTHENTICATED_REMOTE_REASON,
        "network.unauthenticated_remote"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_chunked_body_over_the_limit_is_cut_at_the_limit() {
    let (server, addr, _) = started(&network(), true);
    let chunk = " ".repeat(8192);
    let mut request = format!(
        "POST /api/v1/test/echo HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         Content-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n"
    );
    for _ in 0..9 {
        write!(request, "{:x}\r\n{chunk}\r\n", chunk.len()).unwrap();
    }
    request.push_str("0\r\n\r\n");
    let reply = http(addr, &request).await.unwrap();
    assert_eq!(reply.status, 413, "{}", reply.headers);
    let value: Value = serde_json::from_str(&reply.body).unwrap();
    assert_eq!(value["error"]["code"], "api.body_too_large");
    stop(server).await;
}

#[tokio::test]
async fn input_validation_errors_list_the_fields_and_match_the_shared_sample() {
    let app = app(default_context());
    let (code, headers, body) = call(&app, get_request("/api/v1/test/invalid")).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    let mut value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["error"]["fields"][0]["field"], "sampleRateSps");
    assert_eq!(value["error"]["fields"][0]["code"], "config.out_of_range");
    assert_eq!(
        value["error"]["requestId"].as_str().unwrap(),
        headers["x-request-id"].to_str().unwrap()
    );
    value["error"]["requestId"] = Value::String("01JC9W4M7Q2V8X1N3K5T6Y0ZAB".to_owned());

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api/error-invalid-input.json");
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(&value).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
    }
    let expected: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(value, expected);
}
