// SPDX-License-Identifier: GPL-3.0-or-later

//! REST security (task 119), table-driven from the route registry: every route refuses an
//! undeclared method, every state-changing route refuses a request without an allowed `Origin`,
//! a body that is not JSON and a body over the limit; every answer carries the security headers
//! and never a CORS grant; the review sheet lists every route.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SystemStatus, api_routes, router};
use swr_core::{
    BuildInfo, BuildKind, OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides,
    StandardState,
};
use tower::ServiceExt;

const HOST: &str = "localhost:8790";
const ORIGIN: &str = "http://localhost:8790";
const FOREIGN: &str = "http://attacker.example";

/// Headers every answer carries (`docs/security/network-security.md#security-headers`).
const SECURITY_HEADERS: [&str; 8] = [
    "content-security-policy",
    "x-content-type-options",
    "referrer-policy",
    "x-frame-options",
    "cross-origin-opener-policy",
    "cross-origin-resource-policy",
    "permissions-policy",
    "x-request-id",
];

/// The interface files: one page.
struct Files;

impl AssetSource for Files {
    fn get(&self, name: &str) -> Option<Asset> {
        (name == "index.html").then(|| Asset {
            data: std::borrow::Cow::Borrowed(b"<!doctype html><title>SWR</title>"),
            content_type: "text/html".to_owned(),
        })
    }
}

/// Authentication not active: the checks under test run before, or without, a session.
fn app() -> Router {
    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(
                Some("Test OS".to_owned()),
                Some("1".to_owned()),
                "x86_64",
                None,
            ),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    );
    router(
        ApiContext::new(
            BuildInfo::new("0.1.0", 7, "abc1234", BuildKind::Local, Some("h00000")),
            platform,
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(Files),
            AccessPolicy::loopback(),
            swr_core::EventBus::new(),
        )
        // Every route in quick succession: the rate limiter (task 121) is tested in `rate_limit.rs`.
        .with_rate_limits(swr_api::RateLimits::disabled()),
    )
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Reply {
    fn code(&self) -> String {
        serde_json::from_str::<serde_json::Value>(&self.body)
            .ok()
            .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

async fn send(app: &Router, request: Request<Body>) -> Reply {
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap();
    Reply {
        status,
        headers,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

fn request(method: &Method, path: &str) -> axum::http::request::Builder {
    Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, HOST)
}

/// A request path for a registered path: every `{parameter}` becomes `x`.
fn concrete(path: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in path.chars() {
        match c {
            '{' => {
                inside = true;
                out.push('x');
            }
            '}' => inside = false,
            _ if !inside => out.push(c),
            _ => {}
        }
    }
    out
}

fn changes_state(method: &str) -> bool {
    matches!(method, "POST" | "PUT" | "DELETE")
}

#[test]
fn the_review_sheet_covers_every_route() {
    let sheet = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/security/rest-review.md"
    ))
    .unwrap();
    let routes = api_routes();
    let entries = routes.table().entries();
    for decl in entries {
        let row = format!(
            "| `{}` | `{}` | `{}` |",
            decl.method,
            decl.path,
            decl.access.name()
        );
        assert!(sheet.contains(&row), "missing from rest-review.md: {row}");
    }
    let rows = sheet
        .lines()
        .filter(|l| {
            ["| `GET`", "| `POST`", "| `PUT`", "| `DELETE`"]
                .iter()
                .any(|m| l.starts_with(m))
        })
        .count();
    assert_eq!(
        rows,
        entries.len(),
        "rest-review.md lists routes the router does not have"
    );
}

#[tokio::test]
async fn every_route_refuses_an_undeclared_method() {
    let app = app();
    let paths: BTreeSet<&str> = api_routes()
        .table()
        .entries()
        .iter()
        .map(|d| d.path)
        .collect();
    for path in paths {
        let reply = send(
            &app,
            request(&Method::PATCH, &concrete(path))
                .header(header::ORIGIN, ORIGIN)
                .body(Body::empty())
                .unwrap(),
        )
        .await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "PATCH {path}");
        assert_eq!(reply.code(), "api.method_not_allowed", "PATCH {path}");
        assert!(reply.headers.contains_key(header::ALLOW), "PATCH {path}");
    }
}

#[tokio::test]
async fn every_state_changing_route_needs_an_allowed_origin() {
    let app = app();
    for decl in api_routes().table().entries() {
        if !changes_state(decl.method) {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let path = concrete(decl.path);
        for origin in [
            None,
            Some(FOREIGN),
            Some("null"),
            Some("https://localhost:8790"),
        ] {
            let mut builder =
                request(&method, &path).header(header::CONTENT_TYPE, "application/json");
            if let Some(origin) = origin {
                builder = builder.header(header::ORIGIN, origin);
            }
            let reply = send(&app, builder.body(Body::from("{}")).unwrap()).await;
            assert_eq!(
                reply.status,
                StatusCode::FORBIDDEN,
                "{} {} origin {origin:?}",
                decl.method,
                decl.path
            );
            assert_eq!(reply.code(), "api.origin_not_allowed");
        }
    }
}

#[tokio::test]
async fn every_state_changing_route_refuses_a_foreign_content_type_and_an_oversized_body() {
    let app = app();
    let limit = swr_api::DEFAULT_MAX_BODY_BYTES;
    for decl in api_routes().table().entries() {
        if !changes_state(decl.method) {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let path = concrete(decl.path);
        // The content types a cross-site form or a simple request can send.
        for content_type in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "multipart/form-data; boundary=x",
        ] {
            let reply = send(
                &app,
                request(&method, &path)
                    .header(header::ORIGIN, ORIGIN)
                    .header(header::CONTENT_TYPE, content_type)
                    .body(Body::from("{}"))
                    .unwrap(),
            )
            .await;
            assert_eq!(
                reply.status,
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "{} {} {content_type}",
                decl.method,
                decl.path
            );
        }
        // The backup uploads take a file of up to 512 MiB, never JSON: their own limit is tested in
        // `tests/backup.rs` (task 030, the documented exception to API-6).
        // The watermark logo upload takes a picture of up to 2 MiB, never JSON: its limit is tested in
        // `tests/watermark.rs` (task 396).
        if decl.path.starts_with("/api/v1/backups/upload/")
            || decl.path == "/api/v1/images/watermark/logo"
        {
            continue;
        }
        let reply = send(
            &app,
            request(&method, &path)
                .header(header::ORIGIN, ORIGIN)
                .header(header::CONTENT_TYPE, "application/json")
                // As a client sends it: the length is refused before the body is read.
                .header(header::CONTENT_LENGTH, limit + 1)
                .body(Body::from(vec![b' '; limit + 1]))
                .unwrap(),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{} {}",
            decl.method,
            decl.path
        );
        assert_eq!(reply.code(), "api.body_too_large");
    }
}

#[tokio::test]
async fn every_answer_carries_the_security_headers_and_no_cors_grant() {
    let app = app();
    let mut requests: Vec<(Method, String)> = api_routes()
        .table()
        .entries()
        .iter()
        .map(|d| {
            (
                Method::from_bytes(d.method.as_bytes()).unwrap(),
                concrete(d.path),
            )
        })
        .collect();
    // An unknown API path, an interface route and a missing file.
    requests.push((Method::GET, "/api/v1/nothing".to_owned()));
    requests.push((Method::GET, "/".to_owned()));
    requests.push((Method::GET, "/assets/missing.js".to_owned()));
    for (method, path) in requests {
        let mut builder = request(&method, &path)
            // A cross-origin read with credentials: the browser needs a CORS grant to expose it.
            .header(
                header::ORIGIN,
                if method == Method::GET {
                    FOREIGN
                } else {
                    ORIGIN
                },
            )
            .header(header::COOKIE, "swr_session=0000");
        if method != Method::GET {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
        }
        let body = if method == Method::GET {
            Body::empty()
        } else {
            Body::from("{}")
        };
        let reply = send(&app, builder.body(body).unwrap()).await;
        for name in SECURITY_HEADERS {
            assert!(
                reply.headers.contains_key(name),
                "{name} missing on {method} {path}"
            );
        }
        assert!(
            reply
                .headers
                .keys()
                .all(|k| !k.as_str().starts_with("access-control-")),
            "CORS header on {method} {path}"
        );
        if !reply.body.is_empty() {
            assert!(
                reply.headers.contains_key(header::CONTENT_TYPE),
                "no content type on {method} {path}"
            );
        }
        assert!(
            !path.starts_with("/api/") || reply.headers.contains_key(header::CACHE_CONTROL),
            "no Cache-Control on {method} {path}"
        );
        // Errors are the safe format only: no source text, no path of the server.
        if reply.status.is_client_error() || reply.status.is_server_error() {
            for leak in [
                "panicked",
                "/home/",
                "C:\\",
                "serde",
                "sql\x69te",
                "at line",
            ] {
                assert!(
                    !reply.body.contains(leak),
                    "{leak} in {method} {path}: {}",
                    reply.body
                );
            }
        }
    }
}

#[tokio::test]
async fn a_preflight_gets_no_grant() {
    let reply = send(
        &app(),
        request(&Method::OPTIONS, "/api/v1/config/validate")
            .header(header::ORIGIN, FOREIGN)
            .header("access-control-request-method", "POST")
            .body(Body::empty())
            .unwrap(),
    )
    .await;
    assert!(
        reply
            .headers
            .keys()
            .all(|k| !k.as_str().starts_with("access-control-"))
    );
    assert!(reply.status.is_client_error());
}

#[tokio::test]
async fn the_content_security_policy_has_no_unsafe_source() {
    let reply = send(
        &app(),
        request(&Method::GET, "/").body(Body::empty()).unwrap(),
    )
    .await;
    let csp = reply.headers["content-security-policy"]
        .to_str()
        .unwrap()
        .to_owned();
    for unsafe_source in ["'unsafe-inline'", "'unsafe-eval'", "*", "http:", "https:"] {
        assert!(!csp.contains(unsafe_source), "{unsafe_source} in {csp}");
    }
    for directive in [
        "default-src 'self'",
        "script-src 'self'",
        "object-src 'none'",
        "frame-ancestors 'none'",
        "base-uri 'none'",
    ] {
        assert!(csp.contains(directive), "{directive} missing in {csp}");
    }
}

#[tokio::test]
async fn a_long_query_string_is_refused() {
    let app = app();
    let long = format!(
        "/api/v1/system/info?filter={}",
        "a".repeat(swr_api::DEFAULT_MAX_QUERY_BYTES)
    );
    let reply = send(
        &app,
        request(&Method::GET, &long).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::URI_TOO_LONG);
    assert_eq!(reply.code(), "api.query_too_long");
    let short = format!("/api/v1/system/info?filter={}", "a".repeat(100));
    let reply = send(
        &app,
        request(&Method::GET, &short).body(Body::empty()).unwrap(),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
}

#[tokio::test]
async fn request_bodies_refuse_unknown_fields() {
    // Bodies whose type was tightened by the review: without services the handler answers 501
    // after the body is read, so a body refused with 400 proves the field rule.
    let app = app();
    for (method, path, body) in [
        (
            Method::POST,
            "/api/v1/config/validate",
            r#"{"section":"general","values":{},"extra":1}"#,
        ),
        (
            Method::POST,
            "/api/v1/system/restart",
            r#"{"confirm":true,"extra":1}"#,
        ),
        (
            Method::PUT,
            "/api/v1/satellites/selection/x",
            r#"{"profileId":"goes-19","extra":1}"#,
        ),
        (
            Method::POST,
            "/api/v1/storage/retention/policies/x/enable",
            r#"{"digest":"ab","extra":1}"#,
        ),
    ] {
        let reply = send(
            &app,
            request(&method, path)
                .header(header::ORIGIN, ORIGIN)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::BAD_REQUEST,
            "{path}: {}",
            reply.body
        );
        assert_eq!(reply.code(), "api.malformed_body", "{path}");
    }
}
