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
    AUTH_PASSWORD_PATH, AUTH_SESSION_PATH, AUTH_SETUP_PATH, AUTH_SIGN_IN_PATH,
    AUTH_SIGN_OUT_EVERYWHERE_PATH, AUTH_SIGN_OUT_PATH, Access, AccessPolicy, ApiContext, Asset,
    AssetSource, SESSIONS_PATH, SystemStatus, api_routes, router,
};
use swr_auth::{Authenticator, EndCause, HashParams, Password, Permission, PermissionSet, Role};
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
    // Many requests in quick succession from one test client: the rate limiter and the sign-in
    // throttle (task 121) are tested in `rate_limit.rs`.
    .with_rate_limits(swr_api::RateLimits::disabled())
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
        json!({"user": {"name": "admin", "role": "admin", "mustChangePassword": false}, "permissions": all_permissions()})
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
        json!({
            "authenticationActive": true,
            "user": {"name": "admin", "role": "admin", "mustChangePassword": false},
            "permissions": all_permissions()
        })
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
    let stored = f.auth.list_sessions(None).await.unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(
        stored[0].ended,
        Some(EndCause::SignOut),
        "revoked in the store until the purge"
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
    let renewed = done.session_cookie();
    assert_ne!(renewed, cookie, "a new identifier after the change");
    assert!(done.cookie.as_deref().unwrap().contains("Max-Age="));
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
    // The session that changed it goes on under the new identifier; the old one is refused.
    let still = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, Some(&renewed)).await;
    assert_eq!(still.json()["user"]["name"], "admin");
    let old = send(
        &f.app,
        Method::GET,
        "/api/v1/system/platform",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    assert!(
        old.cookie
            .as_deref()
            .is_some_and(|c| c.contains("Max-Age=0")),
        "the stale cookie is cleared in the refusal"
    );
}

#[tokio::test]
async fn sign_out_everywhere_ends_every_session_of_the_user_only() {
    let f = fixture(true).await;
    f.auth
        .create_user("operator1", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let here = cookie_of(&f.app, "admin").await;
    let elsewhere = cookie_of(&f.app, "admin").await;
    let other_user = cookie_of(&f.app, "operator1").await;
    let anonymous = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_OUT_EVERYWHERE_PATH,
        Some(json!({})),
        None,
    )
    .await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let out = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_OUT_EVERYWHERE_PATH,
        Some(json!({})),
        Some(&here),
    )
    .await;
    assert_eq!(out.status, StatusCode::NO_CONTENT, "{}", out.text);
    assert!(out.cookie.unwrap().contains("Max-Age=0"));
    for cookie in [&here, &elsewhere] {
        let reply = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, Some(cookie)).await;
        assert_eq!(reply.json()["user"], Value::Null);
    }
    let reply = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        None,
        Some(&other_user),
    )
    .await;
    assert_eq!(reply.json()["user"]["name"], "operator1");
}

#[tokio::test]
async fn a_new_sign_in_ends_the_session_the_browser_still_held() {
    let f = fixture(true).await;
    let first = cookie_of(&f.app, "admin").await;
    let again = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        Some(json!({"userName": "admin", "password": PASSWORD})),
        Some(&first),
    )
    .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_ne!(
        again.session_cookie(),
        first,
        "never the pre-sign-in identifier"
    );
    let sessions = f.auth.list_sessions(None).await.unwrap();
    assert_eq!(
        sessions.iter().filter(|s| s.ended.is_none()).count(),
        1,
        "the previous session ended (renewed)"
    );
    assert!(sessions.iter().any(|s| s.ended == Some(EndCause::Renewed)));
}

#[tokio::test]
async fn no_response_body_carries_the_session_identifier() {
    let f = fixture(true).await;
    let signed = sign_in(&f.app, "admin", PASSWORD).await;
    let cookie = signed.session_cookie();
    let token = cookie.split_once('=').unwrap().1.to_owned();
    let mut bodies = vec![signed.text.clone()];
    for path in [
        AUTH_SESSION_PATH,
        "/api/v1/system/platform",
        "/api/v1/config",
    ] {
        bodies.push(
            send(&f.app, Method::GET, path, None, Some(&cookie))
                .await
                .text,
        );
    }
    for body in bodies {
        assert!(!body.contains(&token), "{body}");
    }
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
        json!({
            "authenticationActive": false,
            "user": null,
            "permissions": all_permissions(),
            "setup": {"open": true, "codeRequired": true}
        })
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
        json!({"authenticationActive": false, "user": null, "permissions": all_permissions()})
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

fn all_permissions() -> Vec<&'static str> {
    PermissionSet::all().names()
}

/// The documented public allow-list (`docs/security/authorization.md#public-allow-list`).
const PUBLIC: &[(&str, &str)] = &[
    ("GET", "/api/v1/system/info"),
    ("GET", "/api/v1/system/certificate"),
    ("GET", "/api/v1/system/certificate/authority"),
    ("GET", AUTH_SESSION_PATH),
    ("GET", "/api/v1/preferences/ui"),
    ("POST", AUTH_SETUP_PATH),
    ("POST", AUTH_SIGN_IN_PATH),
    ("POST", AUTH_SIGN_OUT_PATH),
    // The public gallery (task 274, ADR-036).
    ("GET", "/api/v1/public/gallery"),
    ("GET", "/api/v1/public/gallery/latest"),
    ("GET", "/api/v1/public/gallery/products"),
    ("GET", "/api/v1/public/gallery/products/{id}"),
    ("GET", "/api/v1/public/gallery/products/{id}/thumbnail"),
    ("GET", "/api/v1/public/gallery/products/{id}/preview"),
    ("GET", "/api/v1/public/gallery/products/{id}/image"),
    ("GET", "/api/v1/public/gallery/products/{id}/tiles"),
    (
        "GET",
        "/api/v1/public/gallery/products/{id}/tiles/{z}/{x}/{y}",
    ),
    ("GET", "/api/v1/public/gallery/products/{id}/overlay"),
    ("GET", "/api/v1/public/gallery/products/{id}/pixel"),
    ("GET", "/api/v1/public/gallery/products/{id}/values"),
    ("GET", "/api/v1/public/gallery/products/{id}/download"),
    ("GET", "/api/v1/public/gallery/products/{id}/animation"),
    // The search (task 393).
    ("POST", "/api/v1/public/gallery/search"),
];

#[test]
fn the_public_routes_are_exactly_the_allow_list() {
    let routes = api_routes();
    let mut public: Vec<(&str, &str)> = routes
        .table()
        .entries()
        .iter()
        .filter(|d| matches!(d.access, Access::Public(reason) if !reason.is_empty()))
        .map(|d| (d.method, d.path))
        .collect();
    public.sort_unstable();
    let mut expected = PUBLIC.to_vec();
    expected.sort_unstable();
    assert_eq!(public, expected);
}

#[test]
fn the_documented_route_table_matches_the_router() {
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/security/authorization.md"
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
        assert!(doc.contains(&row), "missing from authorization.md: {row}");
    }
    let rows = doc
        .lines()
        .filter(|l| {
            l.starts_with("| `GET`")
                || l.starts_with("| `POST`")
                || l.starts_with("| `PUT`")
                || l.starts_with("| `DELETE`")
        })
        .count();
    assert_eq!(
        rows,
        entries.len(),
        "authorization.md lists routes the router does not have"
    );
}

/// A request path for a registered path: every `{parameter}` becomes `x`.
fn concrete(path: &str) -> String {
    let mut out = String::new();
    let mut in_param = false;
    for c in path.chars() {
        match c {
            '{' => {
                in_param = true;
                out.push('x');
            }
            '}' => in_param = false,
            _ if !in_param => out.push(c),
            _ => {}
        }
    }
    out
}

fn is_auth_refusal(reply: &Reply) -> bool {
    reply.status == StatusCode::UNAUTHORIZED || reply.text.contains("\"auth.forbidden\"")
}

async fn cookie_of(app: &Router, name: &str) -> String {
    let reply = sign_in(app, name, PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{name}");
    reply.session_cookie()
}

#[tokio::test]
async fn every_route_enforces_its_declared_access() {
    let f = fixture(true).await;
    for (name, role) in [("viewer2", Role::Viewer), ("operator1", Role::Operator)] {
        f.auth
            .create_user(name, role, Password::new(PASSWORD.into()))
            .await
            .unwrap();
    }
    let subjects = [
        ("viewer2", Role::Viewer, cookie_of(&f.app, "viewer2").await),
        (
            "operator1",
            Role::Operator,
            cookie_of(&f.app, "operator1").await,
        ),
        ("admin", Role::Admin, cookie_of(&f.app, "admin").await),
    ];
    let routes = api_routes();
    for decl in routes.table().entries() {
        // Signing out, or revoking every other session, would end the sessions the next routes
        // use (`tests/users.rs` covers the latter).
        if decl.path == AUTH_SIGN_OUT_PATH
            || decl.path == AUTH_SIGN_OUT_EVERYWHERE_PATH
            || (decl.path == SESSIONS_PATH && decl.method == "DELETE")
        {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let path = concrete(decl.path);
        let body = (method != Method::GET && method != Method::DELETE).then(|| json!({}));
        let anonymous = send(&f.app, method.clone(), &path, body.clone(), None).await;
        if let Access::Public(_) = decl.access {
            assert!(!is_auth_refusal(&anonymous) || decl.path == AUTH_SIGN_IN_PATH);
        } else {
            assert_eq!(
                anonymous.status,
                StatusCode::UNAUTHORIZED,
                "{} {}",
                decl.method,
                decl.path
            );
            assert!(anonymous.text.contains("auth.not_authenticated"));
        }
        for (name, role, cookie) in &subjects {
            let reply = send(&f.app, method.clone(), &path, body.clone(), Some(cookie)).await;
            let allowed = match decl.access {
                Access::Public(_) | Access::Authenticated => true,
                Access::Permission(permission) => role.permissions().contains(permission),
            };
            if allowed {
                assert!(
                    reply.status != StatusCode::UNAUTHORIZED
                        && !reply.text.contains("auth.forbidden"),
                    "{name} refused on {} {}: {}",
                    decl.method,
                    decl.path,
                    reply.text
                );
            } else {
                assert_eq!(
                    reply.status,
                    StatusCode::FORBIDDEN,
                    "{name} {} {}",
                    decl.method,
                    decl.path
                );
                assert!(reply.text.contains("auth.forbidden"));
            }
        }
    }
}

#[tokio::test]
async fn unknown_api_paths_need_a_session_before_saying_not_found() {
    let f = fixture(true).await;
    let anonymous = send(&f.app, Method::GET, "/api/v1/nothing/here", None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let cookie = cookie_of(&f.app, "admin").await;
    let signed = send(
        &f.app,
        Method::GET,
        "/api/v1/nothing/here",
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(signed.status, StatusCode::NOT_FOUND);
    // A method the route does not have: the same rule.
    let anonymous = send(&f.app, Method::DELETE, "/api/v1/config", None, None).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_session_answer_carries_the_permissions_of_the_role() {
    let f = fixture(true).await;
    f.auth
        .create_user("viewer2", Role::Viewer, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let anonymous = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, None).await;
    assert_eq!(anonymous.json()["permissions"], json!([]));
    let cookie = cookie_of(&f.app, "viewer2").await;
    let session = send(&f.app, Method::GET, AUTH_SESSION_PATH, None, Some(&cookie)).await;
    let names: Vec<&str> = Role::Viewer.permissions().names();
    assert_eq!(session.json()["permissions"], json!(names));
    assert!(!names.contains(&Permission::ConfigChange.name()));
}

#[tokio::test]
async fn the_websocket_handshake_needs_a_session() {
    let f = fixture(true).await;
    let reply = send(&f.app, Method::GET, "/api/v1/ws", None, None).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}
