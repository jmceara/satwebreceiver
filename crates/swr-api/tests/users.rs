// SPDX-License-Identifier: GPL-3.0-or-later

//! First access and administration (task 173), through the router: the first administrator is
//! created from loopback without a code and from anywhere else only with the one-time setup code;
//! a forwarded request is not local; the user, role and session resources, the last-administrator
//! protection, the forced password change and the effect of a revocation on REST and on the
//! WebSocket handshake.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_PASSWORD_PATH, AUTH_SESSION_PATH, AUTH_SETUP_PATH, AUTH_SIGN_IN_PATH, AccessPolicy,
    ApiContext, Asset, AssetSource, SESSIONS_PATH, SystemStatus, USERS_PATH, router,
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
const LOOPBACK: &str = "127.0.0.1:50000";
const REMOTE: &str = "192.168.1.20:50000";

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

struct Call<'a> {
    method: Method,
    path: String,
    body: Option<Value>,
    cookie: Option<&'a str>,
    peer: Option<&'a str>,
    forwarded: bool,
}

fn call<'a>(method: Method, path: &str) -> Call<'a> {
    Call {
        method,
        path: path.to_owned(),
        body: None,
        cookie: None,
        peer: None,
        forwarded: false,
    }
}

impl<'a> Call<'a> {
    fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    fn cookie(mut self, cookie: &'a str) -> Self {
        self.cookie = Some(cookie);
        self
    }

    fn from(mut self, peer: &'a str) -> Self {
        self.peer = Some(peer);
        self
    }

    fn via_proxy(mut self) -> Self {
        self.forwarded = true;
        self
    }

    async fn send(self, app: &Router) -> Reply {
        let mut request = Request::builder()
            .method(self.method.clone())
            .uri(self.path.as_str())
            .header(header::HOST, "localhost:8790");
        if self.method != Method::GET || self.path == "/api/v1/ws" {
            request = request.header(header::ORIGIN, ORIGIN);
        }
        if let Some(cookie) = self.cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if self.forwarded {
            request = request.header("x-forwarded-for", "203.0.113.9");
        }
        let mut request = match self.body {
            Some(body) => request
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body.to_string())),
            None => request.body(Body::empty()),
        }
        .unwrap();
        if let Some(peer) = self.peer {
            let peer: SocketAddr = peer.parse().unwrap();
            request.extensions_mut().insert(ConnectInfo(peer));
        }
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
}

async fn sign_in(app: &Router, name: &str, password: &str) -> Reply {
    call(Method::POST, AUTH_SIGN_IN_PATH)
        .body(json!({"userName": name, "password": password}))
        .send(app)
        .await
}

async fn admin_cookie(f: &Fixture) -> String {
    let reply = sign_in(&f.app, "admin", PASSWORD).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    reply.session_cookie()
}

// ---- First access ----

#[tokio::test]
async fn the_session_answer_says_whether_a_code_is_needed() {
    let f = fixture(false).await;
    let local = call(Method::GET, AUTH_SESSION_PATH)
        .from(LOOPBACK)
        .send(&f.app)
        .await;
    assert_eq!(
        local.json()["setup"],
        json!({"open": true, "codeRequired": false})
    );
    let remote = call(Method::GET, AUTH_SESSION_PATH)
        .from(REMOTE)
        .send(&f.app)
        .await;
    assert_eq!(
        remote.json()["setup"],
        json!({"open": true, "codeRequired": true})
    );
    let proxied = call(Method::GET, AUTH_SESSION_PATH)
        .from(LOOPBACK)
        .via_proxy()
        .send(&f.app)
        .await;
    assert_eq!(
        proxied.json()["setup"],
        json!({"open": true, "codeRequired": true}),
        "a request a proxy on the same host forwarded is not local"
    );
    let ipv6 = call(Method::GET, AUTH_SESSION_PATH)
        .from("[::1]:50000")
        .send(&f.app)
        .await;
    assert_eq!(ipv6.json()["setup"]["codeRequired"], json!(false));
}

#[tokio::test]
async fn setup_from_loopback_creates_the_administrator_and_signs_it_in() {
    let f = fixture(false).await;
    let reply = call(Method::POST, AUTH_SETUP_PATH)
        .body(json!({"userName": "owner", "password": PASSWORD}))
        .from(LOOPBACK)
        .send(&f.app)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.json()["user"]["role"], json!("admin"));
    let cookie = reply.session_cookie();
    assert!(cookie.starts_with("swr_session="));
    assert!(f.auth.is_active());
    let session = call(Method::GET, AUTH_SESSION_PATH)
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(session.json()["authenticationActive"], json!(true));
    assert_eq!(session.json()["user"]["name"], json!("owner"));
    assert!(session.json().get("setup").is_none(), "closed once active");
    // The flow is over.
    let again = call(Method::POST, AUTH_SETUP_PATH)
        .body(json!({"userName": "second", "password": PASSWORD}))
        .from(LOOPBACK)
        .send(&f.app)
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    assert_eq!(again.json()["error"]["code"], json!("auth.setup_closed"));
}

#[tokio::test]
async fn setup_from_elsewhere_is_refused_without_the_code() {
    let f = fixture(false).await;
    let code = f.auth.issue_setup_code().unwrap().unwrap();
    let body = |code: Option<&str>| {
        let mut body = json!({"userName": "owner", "password": PASSWORD});
        if let Some(code) = code {
            body["setupCode"] = json!(code);
        }
        body
    };
    for (peer, proxied, setup_code) in [
        (REMOTE, false, None),
        (REMOTE, false, Some("AAAAA-AAAAA-AAAAA-AAAAA-AAAAA")),
        (LOOPBACK, true, None),
    ] {
        let mut request = call(Method::POST, AUTH_SETUP_PATH)
            .body(body(setup_code))
            .from(peer);
        if proxied {
            request = request.via_proxy();
        }
        let reply = request.send(&f.app).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text);
        assert_eq!(
            reply.json()["error"]["code"],
            json!("auth.setup_code_invalid")
        );
        assert!(reply.cookie.is_none());
    }
    assert!(!f.auth.is_active());
    // Without a connection address (not a socket) a request is never local.
    let nowhere = call(Method::POST, AUTH_SETUP_PATH)
        .body(body(None))
        .send(&f.app)
        .await;
    assert_eq!(nowhere.status, StatusCode::FORBIDDEN);
    // The right code works once.
    let reply = call(Method::POST, AUTH_SETUP_PATH)
        .body(body(Some(&code.expose().to_lowercase())))
        .from(REMOTE)
        .send(&f.app)
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert!(!reply.text.contains(code.expose()));
    assert!(f.auth.is_active());
    let reused = call(Method::POST, AUTH_SETUP_PATH)
        .body(body(Some(code.expose())))
        .from(REMOTE)
        .send(&f.app)
        .await;
    assert_eq!(reused.status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn setup_checks_the_password_policy_without_using_the_code_up() {
    let f = fixture(false).await;
    let code = f.auth.issue_setup_code().unwrap().unwrap();
    let weak = call(Method::POST, AUTH_SETUP_PATH)
        .body(json!({"userName": "owner", "password": "short", "setupCode": code.expose()}))
        .from(REMOTE)
        .send(&f.app)
        .await;
    assert_eq!(weak.status, StatusCode::BAD_REQUEST);
    assert_eq!(weak.json()["error"]["code"], json!("auth.password_policy"));
    let ok = call(Method::POST, AUTH_SETUP_PATH)
        .body(json!({"userName": "owner", "password": PASSWORD, "setupCode": code.expose()}))
        .from(REMOTE)
        .send(&f.app)
        .await;
    assert_eq!(ok.status, StatusCode::OK);
}

#[tokio::test]
async fn the_administration_resources_wait_for_the_first_administrator() {
    let f = fixture(false).await;
    for (method, path) in [
        (Method::GET, USERS_PATH),
        (Method::GET, SESSIONS_PATH),
        (Method::POST, USERS_PATH),
    ] {
        let reply = call(method, path)
            .body(json!({"userName": "evil", "role": "admin", "password": PASSWORD}))
            .from(REMOTE)
            .send(&f.app)
            .await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{path}");
        assert_eq!(reply.json()["error"]["code"], json!("auth.setup_required"));
    }
    assert!(
        !f.auth.is_active(),
        "no administrator was made around the setup code"
    );
}

// ---- Users ----

#[tokio::test]
async fn an_administrator_creates_lists_changes_and_removes_users() {
    let f = fixture(true).await;
    let cookie = admin_cookie(&f).await;
    let created = call(Method::POST, USERS_PATH)
        .body(json!({"userName": "viewer1", "role": "viewer", "password": PASSWORD}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{}", created.text);
    let user = created.json();
    assert_eq!(user["role"], json!("viewer"));
    assert_eq!(user["mustChangePassword"], json!(true), "the default");
    assert!(!created.text.contains(PASSWORD));
    assert!(!created.text.to_lowercase().contains("hash"));
    let id = user["id"].as_i64().unwrap();

    let duplicate = call(Method::POST, USERS_PATH)
        .body(json!({"userName": "VIEWER1", "role": "viewer", "password": PASSWORD}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(duplicate.status, StatusCode::CONFLICT);
    let bad_role = call(Method::POST, USERS_PATH)
        .body(json!({"userName": "other1", "role": "root", "password": PASSWORD}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(bad_role.status, StatusCode::BAD_REQUEST);
    let bad_name = call(Method::POST, USERS_PATH)
        .body(json!({"userName": "a b", "role": "viewer", "password": PASSWORD}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(
        bad_name.json()["error"]["code"],
        json!("auth.invalid_user_name")
    );

    let listed = call(Method::GET, USERS_PATH)
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(
        listed.json()["roles"],
        json!(["viewer", "operator", "admin"])
    );
    assert_eq!(listed.json()["users"].as_array().unwrap().len(), 2);

    let role = call(Method::PUT, &format!("/api/v1/users/{id}/role"))
        .body(json!({"role": "operator"}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(role.status, StatusCode::NO_CONTENT);
    let disabled = call(Method::PUT, &format!("/api/v1/users/{id}/enabled"))
        .body(json!({"enabled": false}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT);
    assert_eq!(
        sign_in(&f.app, "viewer1", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED,
        "disabled"
    );
    let removed = call(Method::DELETE, &format!("/api/v1/users/{id}"))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let gone = call(Method::DELETE, &format!("/api/v1/users/{id}"))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
    let unknown = call(Method::DELETE, "/api/v1/users/not-a-number")
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_last_administrator_cannot_be_disabled_demoted_or_removed() {
    let f = fixture(true).await;
    let cookie = admin_cookie(&f).await;
    let listed = call(Method::GET, USERS_PATH)
        .cookie(&cookie)
        .send(&f.app)
        .await;
    let id = listed.json()["users"][0]["id"].as_i64().unwrap();
    for (method, path, body) in [
        (
            Method::PUT,
            format!("/api/v1/users/{id}/enabled"),
            Some(json!({"enabled": false})),
        ),
        (
            Method::PUT,
            format!("/api/v1/users/{id}/role"),
            Some(json!({"role": "viewer"})),
        ),
        (Method::DELETE, format!("/api/v1/users/{id}"), None),
    ] {
        let mut request = call(method, &path).cookie(&cookie);
        if let Some(body) = body {
            request = request.body(body);
        }
        let reply = request.send(&f.app).await;
        assert_eq!(reply.status, StatusCode::CONFLICT, "{path}");
        assert_eq!(
            reply.json()["error"]["code"],
            json!("auth.last_administrator")
        );
    }
    // With a second administrator the first can go.
    f.auth
        .create_user("admin2", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let removed = call(Method::DELETE, &format!("/api/v1/users/{id}"))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let after = call(Method::GET, USERS_PATH)
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(
        after.status,
        StatusCode::UNAUTHORIZED,
        "the removed user's own session ended"
    );
}

#[tokio::test]
async fn operators_and_viewers_cannot_use_the_administration_resources() {
    let f = fixture(true).await;
    for (name, role) in [("operator1", Role::Operator), ("viewer1", Role::Viewer)] {
        f.auth
            .create_user(name, role, Password::new(PASSWORD.into()))
            .await
            .unwrap();
        let cookie = sign_in(&f.app, name, PASSWORD).await.session_cookie();
        for (method, path) in [
            (Method::GET, USERS_PATH.to_owned()),
            (Method::GET, SESSIONS_PATH.to_owned()),
            (Method::POST, USERS_PATH.to_owned()),
            (Method::DELETE, SESSIONS_PATH.to_owned()),
            (Method::DELETE, "/api/v1/users/1".to_owned()),
        ] {
            let reply = call(method, &path)
                .body(json!({}))
                .cookie(&cookie)
                .send(&f.app)
                .await;
            assert_eq!(reply.status, StatusCode::FORBIDDEN, "{name} {path}");
        }
    }
}

// ---- Password reset ----

#[tokio::test]
async fn a_reset_forces_the_user_to_choose_a_new_password() {
    let f = fixture(true).await;
    let admin = admin_cookie(&f).await;
    let user = f
        .auth
        .create_user("worker1", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let before = sign_in(&f.app, "worker1", PASSWORD).await.session_cookie();
    let temporary = "temporary password 1";
    let reset = call(Method::PUT, &format!("/api/v1/users/{}/password", user.id))
        .body(json!({"password": temporary}))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(reset.status, StatusCode::NO_CONTENT, "{}", reset.text);
    // The session the user had ended.
    let old = call(Method::GET, "/api/v1/system/platform")
        .cookie(&before)
        .send(&f.app)
        .await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        sign_in(&f.app, "worker1", PASSWORD).await.status,
        StatusCode::UNAUTHORIZED
    );

    let signed = sign_in(&f.app, "worker1", temporary).await;
    assert_eq!(signed.status, StatusCode::OK);
    assert_eq!(signed.json()["user"]["mustChangePassword"], json!(true));
    let cookie = signed.session_cookie();
    // Everything but the change and the sign-out is refused.
    let refused = call(Method::GET, "/api/v1/system/platform")
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(
        refused.json()["error"]["code"],
        json!("auth.password_change_required")
    );
    assert_eq!(
        call(Method::GET, "/api/v1/ws")
            .cookie(&cookie)
            .send(&f.app)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let session = call(Method::GET, AUTH_SESSION_PATH)
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(session.json()["user"]["mustChangePassword"], json!(true));
    let chosen = "my own new password";
    let changed = call(Method::PUT, AUTH_PASSWORD_PATH)
        .body(json!({"currentPassword": temporary, "newPassword": chosen}))
        .cookie(&cookie)
        .send(&f.app)
        .await;
    assert_eq!(changed.status, StatusCode::NO_CONTENT, "{}", changed.text);
    let fresh = changed.session_cookie();
    let allowed = call(Method::GET, "/api/v1/system/platform")
        .cookie(&fresh)
        .send(&f.app)
        .await;
    assert_eq!(allowed.status, StatusCode::OK);
    let weak = call(Method::PUT, &format!("/api/v1/users/{}/password", user.id))
        .body(json!({"password": "short"}))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(weak.status, StatusCode::BAD_REQUEST);
}

// ---- Sessions ----

#[tokio::test]
async fn the_session_list_shows_device_address_and_last_use_and_never_a_token() {
    let f = fixture(true).await;
    let admin = admin_cookie(&f).await;
    let other = sign_in(&f.app, "admin", PASSWORD).await.session_cookie();
    let listed = call(Method::GET, SESSIONS_PATH)
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(listed.status, StatusCode::OK);
    let sessions = listed.json()["sessions"].as_array().unwrap().clone();
    assert_eq!(sessions.len(), 2);
    assert_eq!(
        sessions
            .iter()
            .filter(|s| s["current"] == json!(true))
            .count(),
        1
    );
    let first = &sessions[0];
    for key in [
        "id",
        "userId",
        "userName",
        "createdAt",
        "lastUsedAt",
        "expiresAt",
        "clientAddress",
        "userAgent",
        "current",
    ] {
        assert!(first.get(key).is_some(), "{key}");
    }
    assert_eq!(first["userName"], json!("admin"));
    for cookie in [&admin, &other] {
        let token = cookie.split_once('=').unwrap().1;
        assert!(!listed.text.contains(token), "no token in the list");
    }
}

#[tokio::test]
async fn revoking_a_session_is_effective_at_once_on_rest_and_on_the_websocket_handshake() {
    let f = fixture(true).await;
    f.auth
        .create_user("worker1", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let admin = admin_cookie(&f).await;
    let worker = sign_in(&f.app, "worker1", PASSWORD).await.session_cookie();
    let platform = || call(Method::GET, "/api/v1/system/platform");
    assert_eq!(
        platform().cookie(&worker).send(&f.app).await.status,
        StatusCode::OK
    );

    let listed = call(Method::GET, SESSIONS_PATH)
        .cookie(&admin)
        .send(&f.app)
        .await;
    let id = listed.json()["sessions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["userName"] == json!("worker1"))
        .unwrap()["id"]
        .as_i64()
        .unwrap();
    let events = f.auth.session_events().subscribe(8);
    let revoked = call(Method::DELETE, &format!("{SESSIONS_PATH}/{id}"))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    let delivery = events.try_recv().expect("the session-ended event");
    assert_eq!(delivery.event.session_id, id);
    assert_eq!(delivery.event.cause.name(), "revoked");

    assert_eq!(
        platform().cookie(&worker).send(&f.app).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(Method::GET, "/api/v1/ws")
            .cookie(&worker)
            .send(&f.app)
            .await
            .status,
        StatusCode::UNAUTHORIZED,
        "the WebSocket handshake needs a live session"
    );
    let again = call(Method::DELETE, &format!("{SESSIONS_PATH}/{id}"))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
    let listed = call(Method::GET, SESSIONS_PATH)
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(
        listed.json()["sessions"].as_array().unwrap().len(),
        1,
        "ended ones are not listed"
    );
}

#[tokio::test]
async fn an_administrator_revokes_every_session_of_a_user_or_every_other_session() {
    let f = fixture(true).await;
    let user = f
        .auth
        .create_user("worker1", Role::Viewer, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let admin = admin_cookie(&f).await;
    let second_admin = sign_in(&f.app, "admin", PASSWORD).await.session_cookie();
    let one = sign_in(&f.app, "worker1", PASSWORD).await.session_cookie();
    let two = sign_in(&f.app, "worker1", PASSWORD).await.session_cookie();
    let platform = |cookie: &str| {
        let cookie = cookie.to_owned();
        let app = f.app.clone();
        async move {
            call(Method::GET, "/api/v1/system/platform")
                .cookie(&cookie)
                .send(&app)
                .await
                .status
        }
    };
    let by_user = call(
        Method::DELETE,
        &format!("/api/v1/users/{}/sessions", user.id),
    )
    .cookie(&admin)
    .send(&f.app)
    .await;
    assert_eq!(by_user.status, StatusCode::OK);
    assert_eq!(by_user.json()["revoked"], json!(2));
    assert_eq!(platform(&one).await, StatusCode::UNAUTHORIZED);
    assert_eq!(platform(&two).await, StatusCode::UNAUTHORIZED);
    assert_eq!(platform(&admin).await, StatusCode::OK);

    let others = call(Method::DELETE, SESSIONS_PATH)
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(others.status, StatusCode::OK);
    assert_eq!(others.json()["revoked"], json!(1));
    assert_eq!(platform(&second_admin).await, StatusCode::UNAUTHORIZED);
    assert_eq!(
        platform(&admin).await,
        StatusCode::OK,
        "the caller's own session stays"
    );
}

#[tokio::test]
async fn changing_a_role_or_disabling_ends_the_sessions_of_the_user() {
    let f = fixture(true).await;
    let user = f
        .auth
        .create_user("worker1", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let admin = admin_cookie(&f).await;
    let worker = sign_in(&f.app, "worker1", PASSWORD).await.session_cookie();
    let demoted = call(Method::PUT, &format!("/api/v1/users/{}/role", user.id))
        .body(json!({"role": "viewer"}))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(demoted.status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(Method::GET, "/api/v1/system/platform")
            .cookie(&worker)
            .send(&f.app)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let again = sign_in(&f.app, "worker1", PASSWORD).await;
    assert_eq!(again.status, StatusCode::OK);
    let disabled = call(Method::PUT, &format!("/api/v1/users/{}/enabled", user.id))
        .body(json!({"enabled": false}))
        .cookie(&admin)
        .send(&f.app)
        .await;
    assert_eq!(disabled.status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(Method::GET, "/api/v1/system/platform")
            .cookie(&again.session_cookie())
            .send(&f.app)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
}
