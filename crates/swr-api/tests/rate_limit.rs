// SPDX-License-Identifier: GPL-3.0-or-later

//! Request rate limiting and sign-in throttling (task 121), through the router: a flood is refused
//! with `429`, `Retry-After` and the safe error body; every route class has its own limit and an
//! undeclared API path counts as a state-changing request; addresses are independent and a
//! signed-in user is limited across addresses; sign-in is slowed per address and per user name
//! alike for known and unknown names, before any password check.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_SIGN_IN_PATH, AccessPolicy, ApiContext, Asset, AssetSource, ClassLimit, RateClass,
    RateLimits, SYSTEM_INFO_PATH, SYSTEM_PLATFORM_PATH, SystemStatus, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const HOST: &str = "localhost:8790";
const ORIGIN: &str = "http://localhost:8790";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

struct Files;

impl AssetSource for Files {
    fn get(&self, name: &str) -> Option<Asset> {
        (name == "index.html").then(|| Asset {
            data: b"<!doctype html>".as_slice().into(),
            content_type: "text/html; charset=utf-8".to_owned(),
        })
    }
}

fn context() -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        ),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(Files),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

/// Every class: `burst` at once, then one a minute (the tests never wait for a refill).
fn tight(burst: u32) -> RateLimits {
    RateLimits {
        enabled: true,
        classes: [ClassLimit {
            per_minute: 1,
            burst,
        }; 6],
        max_keys: 1_024,
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }

    fn code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }

    fn retry_after(&self) -> Option<u64> {
        self.headers
            .get(header::RETRY_AFTER)
            .map(|value| value.to_str().unwrap().parse().unwrap())
    }
}

async fn send(
    app: &Router,
    from: &str,
    method: Method,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Reply {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, HOST);
    // Browsers send it on state-changing requests and on the WebSocket handshake.
    if method != Method::GET || path == "/api/v1/ws" {
        request = request.header(header::ORIGIN, ORIGIN);
    }
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let mut request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let peer: SocketAddr = format!("{from}:50000").parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Reply {
        status,
        headers,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn get(app: &Router, from: &str, path: &str) -> Reply {
    send(app, from, Method::GET, path, None, None).await
}

#[tokio::test]
async fn a_flood_is_refused_with_the_standard_error_and_the_retry_interval() {
    let app = router(context().with_rate_limits(tight(3)));
    for _ in 0..3 {
        assert_eq!(
            get(&app, "192.0.2.1", SYSTEM_INFO_PATH).await.status,
            StatusCode::OK
        );
    }
    let refused = get(&app, "192.0.2.1", SYSTEM_INFO_PATH).await;
    assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(refused.code(), "api.rate_limited");
    let error = &refused.json()["error"];
    assert_eq!(error["class"], "resource_limit_exceeded");
    assert!(error["requestId"].is_string());
    assert_eq!(
        error["message"],
        "Too many requests; wait a moment before trying again."
    );
    let retry = refused.retry_after().expect("Retry-After");
    assert!((1..=60).contains(&retry), "{retry}");
    // The security headers of every answer are there too.
    assert!(refused.headers.contains_key("x-request-id"));
    assert!(refused.headers.contains_key("content-security-policy"));
    // Another address is not affected.
    assert_eq!(
        get(&app, "192.0.2.2", SYSTEM_INFO_PATH).await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn every_class_has_its_own_limit_and_an_undeclared_path_counts_as_a_change() {
    let app = router(context().with_rate_limits(tight(1)));
    let from = "198.51.100.7";
    // Read.
    assert_eq!(
        get(&app, from, SYSTEM_INFO_PATH).await.status,
        StatusCode::OK
    );
    assert_eq!(
        get(&app, from, SYSTEM_INFO_PATH).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Files of the interface: their own class.
    assert_eq!(get(&app, from, "/").await.status, StatusCode::OK);
    let file = get(&app, from, "/").await;
    assert_eq!(file.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(file.retry_after().is_some());
    // Heavy (log export): its own class, whatever the answer.
    assert_ne!(
        get(&app, from, "/api/v1/logs/export").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        get(&app, from, "/api/v1/logs/export").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // Authentication: its own class.
    let sign_in = |name: &'static str| {
        let app = app.clone();
        async move {
            send(
                &app,
                from,
                Method::POST,
                AUTH_SIGN_IN_PATH,
                Some(json!({"userName": name, "password": "x"})),
                None,
            )
            .await
        }
    };
    assert_ne!(sign_in("a").await.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(sign_in("a").await.code(), "api.rate_limited");
    // An undeclared API path counts as a state-changing request: once a change was made, it is
    // refused too, before the authorization layer.
    assert_ne!(
        send(
            &app,
            from,
            Method::POST,
            "/api/v1/sdr/devices/rescan",
            None,
            None
        )
        .await
        .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    let unknown = get(&app, from, "/api/v1/no-such-resource").await;
    assert_eq!(unknown.status, StatusCode::TOO_MANY_REQUESTS);
    // The WebSocket upgrade: its own class.
    assert_ne!(
        get(&app, from, "/api/v1/ws").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        get(&app, from, "/api/v1/ws").await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[test]
fn every_heavy_and_authentication_route_is_declared_as_such() {
    let routes = swr_api::api_routes();
    let class = |method: &str, path: &str| {
        routes
            .table()
            .entries()
            .iter()
            .find(|decl| decl.method == method && decl.path == path)
            .unwrap_or_else(|| panic!("{method} {path} is declared"))
            .class
    };
    for (method, path) in [
        ("GET", swr_api::LOGS_EXPORT_PATH),
        ("GET", swr_api::LOGS_BUNDLE_PATH),
        ("POST", swr_api::PRODUCTS_REINDEX_PATH),
        ("GET", swr_api::PRODUCT_DOWNLOAD_PATH),
        ("GET", swr_api::PRODUCT_VERSION_DOWNLOAD_PATH),
        ("POST", swr_api::ANIMATION_EXPORTS_PATH),
        ("POST", swr_api::ANIMATION_COMPOSITIONS_PATH),
        ("GET", "/api/v1/storage/retention/policies/{id}/preview"),
        ("POST", "/api/v1/storage/retention/policies/{id}/run"),
    ] {
        assert_eq!(class(method, path), RateClass::Heavy, "{method} {path}");
    }
    for (method, path) in [
        ("POST", swr_api::AUTH_SIGN_IN_PATH),
        ("POST", swr_api::AUTH_SETUP_PATH),
        ("PUT", swr_api::AUTH_PASSWORD_PATH),
        ("POST", swr_api::AUTH_SIGN_OUT_PATH),
    ] {
        assert_eq!(class(method, path), RateClass::Auth, "{method} {path}");
    }
    assert_eq!(class("GET", "/api/v1/ws"), RateClass::WebSocket);
    assert_eq!(class("GET", SYSTEM_INFO_PATH), RateClass::Read);
    // Every other route has the class of its method.
    for decl in routes.table().entries() {
        if !matches!(
            decl.class,
            RateClass::Heavy | RateClass::Auth | RateClass::WebSocket
        ) {
            assert_eq!(
                decl.class,
                RateClass::for_method(decl.method),
                "{} {}",
                decl.method,
                decl.path
            );
        }
    }
}

#[tokio::test]
async fn a_disabled_limiter_admits_a_flood() {
    let app = router(context().with_rate_limits(RateLimits {
        enabled: false,
        ..tight(1)
    }));
    for _ in 0..50 {
        assert_eq!(
            get(&app, "192.0.2.1", SYSTEM_INFO_PATH).await.status,
            StatusCode::OK
        );
    }
}

struct Station {
    app: Router,
    auth: Authenticator,
    database: Database,
    threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

async fn station(limits: RateLimits) -> Station {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_credentials(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions {
            read_connections: 1,
            ..DatabaseOptions::default()
        },
        &threads,
        EventBus::new(),
    );
    let auth = Authenticator::start(database.clone(), FAST, &threads).unwrap();
    auth.create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    auth.refresh().await.unwrap();
    Station {
        app: router(context().with_rate_limits(limits).with_auth(auth.clone())),
        auth,
        database,
        threads,
        _dir: dir,
    }
}

async fn sign_in(app: &Router, from: &str, name: &str, password: &str) -> Reply {
    send(
        app,
        from,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        Some(json!({"userName": name, "password": password})),
        None,
    )
    .await
}

/// The error body without its request identifier.
fn without_id(reply: &Reply) -> Value {
    let mut body = reply.json();
    body["error"]["requestId"] = Value::Null;
    body
}

#[tokio::test(flavor = "multi_thread")]
async fn known_and_unknown_names_are_throttled_alike_before_the_password_check() {
    let station = station(RateLimits::disabled()).await;
    let app = &station.app;
    let mut refusals = Vec::new();
    for name in ["admin", "nobody"] {
        // Five failures from five addresses: no address reaches its threshold, the name does.
        for n in 1..=5 {
            let failed = sign_in(app, &format!("192.0.2.{n}"), name, "wrong password").await;
            assert_eq!(failed.status, StatusCode::UNAUTHORIZED, "{name} {n}");
        }
        let refused = sign_in(app, "203.0.113.9", name, "wrong password").await;
        assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS, "{name}");
        assert_eq!(refused.code(), "api.sign_in_throttled");
        assert_eq!(refused.retry_after(), Some(1));
        refusals.push(without_id(&refused));
    }
    assert_eq!(
        refusals[0], refusals[1],
        "the same answer whether the account exists or not"
    );
    // Even the right password is refused while the wait lasts: it is not checked.
    let right = sign_in(app, "203.0.113.10", "admin", PASSWORD).await;
    assert_eq!(right.status, StatusCode::TOO_MANY_REQUESTS);
    tokio::time::sleep(Duration::from_millis(1_100)).await;
    let after = sign_in(app, "203.0.113.10", "admin", PASSWORD).await;
    assert_eq!(after.status, StatusCode::OK, "{}", after.text);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_address_is_reported_once_as_a_lockout_and_each_failure_as_such() {
    let station = station(RateLimits::disabled()).await;
    let app = &station.app;
    let events = station.auth.security_events().subscribe(32);
    for n in 0..5 {
        let name = format!("guess{n}");
        sign_in(app, "192.0.2.60", &name, "wrong password").await;
    }
    for _ in 0..3 {
        let refused = sign_in(app, "192.0.2.60", "admin", PASSWORD).await;
        assert_eq!(refused.code(), "api.sign_in_throttled");
    }
    let seen: Vec<swr_auth::SecurityEvent> =
        std::iter::from_fn(|| events.try_recv().map(|d| d.event)).collect();
    let failed = seen
        .iter()
        .filter(|e| matches!(e, swr_auth::SecurityEvent::SignInFailed { .. }))
        .count();
    let lockouts: Vec<_> = seen
        .iter()
        .filter(|e| matches!(e, swr_auth::SecurityEvent::Lockout { .. }))
        .collect();
    assert_eq!(failed, 5);
    assert_eq!(lockouts.len(), 1, "one per address and minute: {seen:?}");
    assert!(!format!("{seen:?}").contains("wrong password"));
}

#[tokio::test(flavor = "multi_thread")]
async fn failures_from_one_address_slow_every_name_from_it() {
    let station = station(RateLimits::disabled()).await;
    let app = &station.app;
    for n in 0..5 {
        let name = format!("guess{n}");
        assert_eq!(
            sign_in(app, "192.0.2.50", &name, "wrong password")
                .await
                .status,
            StatusCode::UNAUTHORIZED
        );
    }
    let refused = sign_in(app, "192.0.2.50", "admin", PASSWORD).await;
    assert_eq!(refused.code(), "api.sign_in_throttled");
    // The account itself is not slowed from another address.
    assert_eq!(
        sign_in(app, "192.0.2.51", "admin", PASSWORD).await.status,
        StatusCode::OK
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_in_user_is_limited_across_addresses() {
    let mut limits = tight(100);
    limits.classes[1] = ClassLimit {
        per_minute: 1,
        burst: 2,
    };
    let station = station(limits).await;
    let app = &station.app;
    let signed = sign_in(app, "192.0.2.1", "admin", PASSWORD).await;
    assert_eq!(signed.status, StatusCode::OK);
    let cookie = signed
        .headers
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let read = |from: &'static str| {
        let cookie = cookie.clone();
        async move {
            send(
                app,
                from,
                Method::GET,
                SYSTEM_PLATFORM_PATH,
                None,
                Some(&cookie),
            )
            .await
        }
    };
    assert_eq!(read("192.0.2.1").await.status, StatusCode::OK);
    assert_eq!(read("192.0.2.2").await.status, StatusCode::OK);
    // Each address has used one of its two, but the user has used both.
    let third = read("192.0.2.3").await;
    assert_eq!(third.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(third.code(), "api.rate_limited");
}
