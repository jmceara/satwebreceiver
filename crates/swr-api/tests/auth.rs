// SPDX-License-Identifier: GPL-3.0-or-later

//! The authentication resources (task 116), through the router: sign-in failures say the same
//! with the same status whoever the user is, over-long input is refused by validation, the
//! cookie has the documented attributes, sign-out ends the session on the server, the password
//! change needs the current password, the session check applies only while authentication is
//! active, and no password or token appears in any answer.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_PASSWORD_PATH, AUTH_SESSION_PATH, AUTH_SIGN_IN_PATH, AUTH_SIGN_OUT_PATH, AccessPolicy,
    ApiContext, Asset, AssetSource, SystemStatus, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const ORIGIN: &str = "http://localhost:8790";

/// Small parameters keep the tests fast; the rules are those of the real ones.
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn base_context() -> ApiContext {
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
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

struct Fixture {
    app: Router,
    auth: Authenticator,
    database: Database,
    threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

async fn fixture(with_admin: bool) -> Fixture {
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
    if with_admin {
        auth.create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
            .await
            .unwrap();
        let viewer = auth
            .create_user("viewer1", Role::Viewer, Password::new(PASSWORD.into()))
            .await
            .unwrap();
        auth.set_enabled(viewer.id, false).await.unwrap();
    }
    auth.refresh().await.unwrap();
    Fixture {
        app: router(base_context().with_auth(auth.clone())),
        auth,
        database,
        threads,
        _dir: dir,
    }
}

struct Reply {
    status: StatusCode,
    cookie: Option<String>,
    text: String,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_str(&self.text).unwrap()
    }

    /// The `name=value` part of the cookie set by the answer.
    fn session_cookie(&self) -> String {
        self.cookie
            .as_deref()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> Reply {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8790");
    // Browsers send it on state-changing requests and on the WebSocket handshake.
    if method != Method::GET || path == "/api/v1/ws" {
        request = request.header(header::ORIGIN, ORIGIN);
    }
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let request = match body {
        Some(body) => request
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_owned());
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    Reply {
        status,
        cookie,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    }
}

async fn sign_in(app: &Router, name: &str, password: &str) -> Reply {
    send(
        app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        Some(json!({"userName": name, "password": password})),
        None,
    )
    .await
}

#[tokio::test]
async fn sign_in_sets_an_http_only_strict_cookie_and_returns_the_user() {
    let f = fixture(true).await;
    let reply = sign_in(&f.app, "Admin", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(
        reply.json(),
        json!({"user": {"name": "admin", "role": "admin"}})
    );
    let cookie = reply.cookie.clone().unwrap();
    assert!(cookie.starts_with("swr_session="));
    for attribute in ["; Path=/", "; HttpOnly", "; SameSite=Strict"] {
        assert!(cookie.contains(attribute), "{cookie}");
    }
    assert!(
        !cookie.contains("Secure"),
        "plain HTTP: no Secure attribute"
    );
    let token = reply
        .session_cookie()
        .trim_start_matches("swr_session=")
        .to_owned();
    assert_eq!(token.len(), 64);
    assert!(!reply.text.contains(&token), "the token is never in a body");
    assert!(!reply.text.contains(PASSWORD));

    let session = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        None,
        Some(&reply.session_cookie()),
    )
    .await;
    assert_eq!(
        session.json(),
        json!({"authenticationActive": true, "user": {"name": "admin", "role": "admin"}})
    );
}

#[tokio::test]
async fn every_sign_in_failure_has_the_same_status_code_and_message() {
    let f = fixture(true).await;
    let replies = [
        sign_in(&f.app, "admin", "not the password at all").await,
        sign_in(&f.app, "nobody", PASSWORD).await,
        sign_in(&f.app, "viewer1", PASSWORD).await,
    ];
    let error = |r: &Reply| {
        let mut body = r.json();
        body["error"].as_object_mut().unwrap().remove("requestId");
        body
    };
    for reply in &replies {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        assert!(reply.cookie.is_none());
        assert_eq!(error(reply), error(&replies[0]));
    }
    assert_eq!(replies[0].json()["error"]["code"], "auth.sign_in_failed");
    assert_eq!(replies[0].json()["error"]["class"], "not_authenticated");
    assert!(!replies[1].text.contains("nobody"));
}

#[tokio::test]
async fn empty_or_over_long_input_is_refused_by_validation() {
    let f = fixture(true).await;
    let cases = [
        (
            json!({"userName": "", "password": PASSWORD}),
            "userName",
            "auth.required",
        ),
        (
            json!({"userName": "a".repeat(65), "password": PASSWORD}),
            "userName",
            "auth.too_long",
        ),
        (
            json!({"userName": "admin", "password": ""}),
            "password",
            "auth.required",
        ),
        (
            json!({"userName": "admin", "password": "p".repeat(129)}),
            "password",
            "auth.too_long",
        ),
    ];
    for (body, field, code) in cases {
        let reply = send(&f.app, Method::POST, AUTH_SIGN_IN_PATH, Some(body), None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        let error = &reply.json()["error"];
        assert_eq!(error["code"], "auth.invalid_request");
        assert_eq!(error["fields"][0]["field"], field);
        assert_eq!(error["fields"][0]["code"], code);
    }
    // Unknown fields and a password that is not text are malformed bodies.
    for body in [
        json!({"userName": "admin", "password": PASSWORD, "remember": true}),
        json!({"userName": "admin", "password": 5}),
        json!({"userName": "admin"}),
    ] {
        let reply = send(&f.app, Method::POST, AUTH_SIGN_IN_PATH, Some(body), None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(reply.json()["error"]["code"], "api.malformed_body");
    }
}

#[tokio::test]
async fn sign_out_ends_the_session_on_the_server_and_clears_the_cookie() {
    let f = fixture(true).await;
    let cookie = sign_in(&f.app, "admin", PASSWORD).await.session_cookie();
    let config = send(
        &f.app,
        Method::GET,
        "/api/v1/system/platform",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(config.status, StatusCode::OK);

    let out = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_OUT_PATH,
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    let cleared = out.cookie.unwrap();
    assert!(
        cleared.starts_with("swr_session=;") && cleared.contains("Max-Age=0"),
        "{cleared}"
    );

    // The old cookie no longer authenticates anything.
    let after = send(
        &f.app,
        Method::GET,
        "/api/v1/system/platform",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
    assert_eq!(after.json()["error"]["code"], "auth.not_authenticated");
    let session = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, Some(&cookie)).await;
    assert_eq!(session.json()["user"], Value::Null);
    assert!(
        session.cookie.unwrap().contains("Max-Age=0"),
        "an unknown cookie is cleared"
    );
    assert_eq!(
        swr_storage::credentials::count_sessions(&f.database)
            .await
            .unwrap(),
        0
    );
    // Signing out again, or without a cookie, is harmless.
    assert_eq!(
        send(&f.app, Method::POST, AUTH_SIGN_OUT_PATH, None, None)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn the_password_change_needs_the_current_password() {
    let f = fixture(true).await;
    let cookie = sign_in(&f.app, "admin", PASSWORD).await.session_cookie();
    let change = |current: &str, new: &str| json!({"currentPassword": current, "newPassword": new});
    let wrong = send(
        &f.app,
        Method::PUT,
        AUTH_PASSWORD_PATH,
        Some(change("nope nope nope", "another long password")),
        Some(&cookie),
    )
    .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        wrong.json()["error"]["code"],
        "auth.current_password_incorrect"
    );
    assert_eq!(
        wrong.json()["error"]["fields"][0]["field"],
        "currentPassword"
    );
    let weak = send(
        &f.app,
        Method::PUT,
        AUTH_PASSWORD_PATH,
        Some(change(PASSWORD, "short")),
        Some(&cookie),
    )
    .await;
    assert_eq!(weak.status, StatusCode::BAD_REQUEST);
    assert_eq!(weak.json()["error"]["code"], "auth.password_policy");
    assert_eq!(
        weak.json()["error"]["fields"][0]["code"],
        "auth.password_too_short"
    );
    let anonymous = send(
        &f.app,
        Method::PUT,
        AUTH_PASSWORD_PATH,
        Some(change(PASSWORD, "another long password")),
        None,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);

    let done = send(
        &f.app,
        Method::PUT,
        AUTH_PASSWORD_PATH,
        Some(change(PASSWORD, "another long password")),
        Some(&cookie),
    )
    .await;
    assert_eq!(done.status, StatusCode::NO_CONTENT, "{}", done.text);
    assert_eq!(
        sign_in(&f.app, "admin", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        sign_in(&f.app, "admin", "another long password")
            .await
            .status,
        StatusCode::OK
    );
    // The session that changed it stays.
    let still = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, Some(&cookie)).await;
    assert_eq!(still.json()["user"]["name"], "admin");
}

#[tokio::test]
async fn while_authentication_is_active_every_other_request_needs_a_session() {
    let f = fixture(true).await;
    for (method, path) in [
        (Method::GET, "/api/v1/system/platform"),
        (Method::GET, "/api/v1/config"),
        (Method::GET, "/api/v1/ws"),
        (Method::POST, "/api/v1/sdr/devices/rescan"),
        (Method::GET, "/api/v1/no/such/path"),
    ] {
        let reply = send(&f.app, method.clone(), path, None, None).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{method} {path}");
        assert_eq!(reply.json()["error"]["code"], "auth.not_authenticated");
        let forged = send(
            &f.app,
            method.clone(),
            path,
            None,
            Some(&format!("swr_session={}", "a".repeat(64))),
        )
        .await;
        assert_eq!(forged.status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
    // Public: the session state, the system information and the interface files.
    assert_eq!(
        send(&f.app, Method::GET, AUTH_SESSION_PATH, None, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        send(&f.app, Method::GET, "/api/v1/system/info", None, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_ne!(
        send(&f.app, Method::GET, "/dashboard", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert!(f.auth.is_active());
}

#[tokio::test]
async fn without_an_administrator_nothing_is_checked() {
    let f = fixture(false).await;
    let session = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, None).await;
    assert_eq!(
        session.json(),
        json!({"authenticationActive": false, "user": null})
    );
    assert_eq!(
        send(&f.app, Method::GET, "/api/v1/system/platform", None, None)
            .await
            .status,
        StatusCode::OK
    );
    // No account exists, so no sign-in succeeds; there is no default credential.
    for (name, password) in [
        ("admin", "admin"),
        ("admin", PASSWORD),
        ("root", "password1234"),
    ] {
        assert_eq!(
            sign_in(&f.app, name, password).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn without_the_service_the_resources_say_not_implemented() {
    let app = router(base_context());
    let session = send(&app, Method::GET, AUTH_SESSION_PATH, None, None).await;
    assert_eq!(
        session.json(),
        json!({"authenticationActive": false, "user": null})
    );
    let reply = sign_in(&app, "admin", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn sign_in_requires_an_allowed_origin() {
    let f = fixture(true).await;
    let request = Request::builder()
        .method(Method::POST)
        .uri(AUTH_SIGN_IN_PATH)
        .header(header::HOST, "localhost:8790")
        .header(header::ORIGIN, "http://evil.example")
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from(
            json!({"userName": "admin", "password": PASSWORD}).to_string(),
        ))
        .unwrap();
    let response = f.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
