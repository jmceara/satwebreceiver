// SPDX-License-Identifier: GPL-3.0-or-later

//! Bearer authentication of the external API, its limits and its audit (task 362, ADR-041
//! decisions 5 and 7). Until the routes of task 364 exist the tests declare their own under
//! `/api/external/`. The existing suites `rest_security`, `auth` and `websocket_security` cover
//! the browser sessions, which these checks leave as they were.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::fmt::Write as _;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::{ConnectInfo, Extension};
use axum::http::{HeaderMap, Request, StatusCode, header};
use serde_json::Value;
use swr_auth::{
    ApiPrincipal, AuthOptions, Authenticator, ClientInfo, Clock, HashParams, NewToken, Password,
    Role, Scope, TokenEvent,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

use crate::assets::testing::MemoryAssets;
use crate::authorization::{Access, Routes, TokenAccess};
use crate::external::Deprecation;
use crate::rate_limit::{ClassLimit, RateClass, RateLimits};
use crate::{AccessPolicy, ApiContext, SystemStatus, TokenLimits};

const HOST: &str = "localhost:8790";
const PASSWORD: &str = "correct horse battery";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

const STATUS: &str = "/api/external/v1/test/status";
const ANY: &str = "/api/external/v1/test/any";
const DOWNLOAD: &str = "/api/external/v1/test/download";
const INTERNAL: &str = "/api/v1/test/me";
const DEPRECATED: &str = "/api/external/v1/test/deprecated";
const DEPRECATION: Deprecation = Deprecation {
    since: 1_767_225_600,
    sunset: Some(1_798_761_600),
    link: Some("/docs/api/migration"),
};

/// Wall and monotonic clocks moved by the test.
struct ManualClock(Mutex<(SystemTime, Instant)>);

impl ManualClock {
    fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new((
            UNIX_EPOCH + Duration::from_secs(2_000_000_000),
            Instant::now(),
        ))))
    }

    fn advance(&self, by: Duration) {
        let mut state = self.0.lock().unwrap();
        state.0 += by;
        state.1 += by;
    }
}

impl Clock for ManualClock {
    fn wall(&self) -> SystemTime {
        self.0.lock().unwrap().0
    }

    fn monotonic(&self) -> Instant {
        self.0.lock().unwrap().1
    }
}

async fn who(Extension(principal): Extension<ApiPrincipal>) -> String {
    format!("token {} of {}", principal.token_id, principal.user_id)
}

async fn ok() -> &'static str {
    "ok"
}

fn routes() -> Routes {
    Routes::new()
        .get_external(STATUS, Scope::StatusRead, who)
        .get_external(ANY, TokenAccess::Any, who)
        .get_external(DOWNLOAD, Scope::ProductsDownload, who)
        .class(RateClass::Heavy)
        .get_external(DEPRECATED, Scope::StatusRead, who)
        .deprecated(DEPRECATION)
        .get(INTERNAL, Access::Authenticated, ok)
}

struct Station {
    auth: Authenticator,
    database: Database,
    threads: ThreadManager,
    clock: Arc<ManualClock>,
    admin: i64,
    viewer: i64,
    _dir: tempfile::TempDir,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

async fn station() -> Station {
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
    let clock = ManualClock::new();
    let auth = Authenticator::start_with_options(
        database.clone(),
        AuthOptions {
            clock: clock.clone(),
            ..AuthOptions::new(FAST)
        },
        &threads,
    )
    .unwrap();
    let admin = auth
        .create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap()
        .id;
    let viewer = auth
        .create_user("viewer1", Role::Viewer, Password::new(PASSWORD.into()))
        .await
        .unwrap()
        .id;
    auth.refresh().await.unwrap();
    Station {
        auth,
        database,
        threads,
        clock,
        admin,
        viewer,
        _dir: dir,
    }
}

impl Station {
    fn context(&self) -> ApiContext {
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
            Arc::new(MemoryAssets::sample()),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_auth(self.auth.clone())
    }

    /// The default app: the address and token limits are out of the way.
    fn open_app(&self) -> Router {
        build_app(self.context().with_rate_limits(RateLimits::disabled()))
    }

    async fn token(&self, owner: i64, scopes: &[&str]) -> (i64, String) {
        let created = self
            .auth
            .create_api_token(
                owner,
                Password::new(PASSWORD.into()),
                NewToken {
                    name: "test".to_owned(),
                    scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
                    expires_in_days: None,
                },
            )
            .await
            .unwrap();
        (created.info.id, created.token.expose().to_owned())
    }

    async fn session_cookie(&self) -> String {
        let signed = self
            .auth
            .sign_in(
                "admin",
                Password::new(PASSWORD.into()),
                &ClientInfo::new("192.0.2.9", None),
            )
            .await
            .unwrap();
        format!("swr_session={}", signed.token.expose())
    }
}

fn build_app(context: ApiContext) -> Router {
    crate::router::build(context, routes())
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Reply {
    fn code(&self) -> String {
        serde_json::from_str::<Value>(&self.text)
            .ok()
            .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
            .unwrap_or_default()
    }

    fn challenge(&self) -> Option<&str> {
        self.headers
            .get(header::WWW_AUTHENTICATE)
            .and_then(|v| v.to_str().ok())
    }
}

/// One request from `from`, with the headers given.
async fn send(app: &Router, from: &str, path: &str, headers: &[(&str, &str)]) -> Reply {
    let mut request = Request::get(path).header(header::HOST, HOST);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut request = request.body(Body::empty()).unwrap();
    let peer: SocketAddr = format!("{from}:50000").parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        text: String::from_utf8(bytes.to_vec()).unwrap(),
    }
}

async fn bearer(app: &Router, path: &str, token: &str) -> Reply {
    send(
        app,
        "192.0.2.1",
        path,
        &[("authorization", &format!("Bearer {token}"))],
    )
    .await
}

#[tokio::test]
async fn a_valid_token_opens_a_declared_route_and_reaches_the_handler() {
    let s = station().await;
    let app = s.open_app();
    let (id, token) = s.token(s.admin, &["status:read"]).await;
    let reply = bearer(&app, STATUS, &token).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.text, format!("token {id} of {}", s.admin));
    // The scheme is case-insensitive; a route that asks for any token accepts this one.
    let reply = send(
        &app,
        "192.0.2.1",
        ANY,
        &[("authorization", &format!("bEaReR {token}"))],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    // No CORS header ever, not even with an Origin, which a GET does not need.
    let reply = send(
        &app,
        "192.0.2.1",
        STATUS,
        &[
            ("authorization", &format!("Bearer {token}")),
            ("origin", "https://elsewhere.example"),
        ],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(
        !reply
            .headers
            .keys()
            .any(|name| name.as_str().starts_with("access-control-"))
    );
}

#[tokio::test]
async fn a_missing_credential_is_not_authenticated_and_a_bad_one_is_invalid() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    let missing = send(&app, "192.0.2.1", STATUS, &[]).await;
    assert_eq!(missing.status, StatusCode::UNAUTHORIZED);
    assert_eq!(missing.code(), "auth.not_authenticated");
    assert_eq!(missing.challenge(), Some("Bearer"));
    // Another scheme is not ours: a proxy may use the header.
    let basic = send(
        &app,
        "192.0.2.1",
        STATUS,
        &[("authorization", "Basic dXNlcjpwdw==")],
    )
    .await;
    assert_eq!(basic.code(), "auth.not_authenticated");

    let digits = token.strip_prefix("swrt_").unwrap();
    let unknown = format!("swrt_{}", "0".repeat(64));
    let upper = format!("swrt_{}", digits.to_uppercase());
    let short = &token[..token.len() - 1];
    let long = format!("{token}0");
    let bad: Vec<(&str, Vec<(&str, String)>)> = vec![
        (
            "unknown",
            vec![("authorization", format!("Bearer {unknown}"))],
        ),
        (
            "uppercase digits",
            vec![("authorization", format!("Bearer {upper}"))],
        ),
        (
            "too short",
            vec![("authorization", format!("Bearer {short}"))],
        ),
        (
            "too long",
            vec![("authorization", format!("Bearer {long}"))],
        ),
        (
            "no scheme space",
            vec![("authorization", "Bearer".to_owned())],
        ),
        ("empty", vec![("authorization", "Bearer  ".to_owned())]),
        (
            "two values",
            vec![("authorization", format!("Bearer {token} x"))],
        ),
        (
            "twice in one request",
            vec![
                ("authorization", format!("Bearer {token}")),
                ("authorization", format!("Bearer {token}")),
            ],
        ),
    ];
    for (what, headers) in bad {
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        let reply = send(&app, "192.0.2.1", STATUS, &headers).await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{what}");
        assert_eq!(reply.code(), "auth.token_invalid", "{what}");
        assert_eq!(reply.challenge(), Some("Bearer"), "{what}");
    }
    // The same text whatever the reason, so a caller learns nothing about which.
    let a = bearer(&app, STATUS, &unknown).await;
    let b = send(
        &app,
        "192.0.2.1",
        STATUS,
        &[("authorization", "Bearer nonsense")],
    )
    .await;
    let message =
        |r: &Reply| serde_json::from_str::<Value>(&r.text).unwrap()["error"]["message"].clone();
    assert_eq!(message(&a), message(&b));
}

#[tokio::test]
async fn a_token_in_the_address_is_refused_even_beside_a_header() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    for path in [
        format!("{STATUS}?access_token={token}"),
        format!("{STATUS}?x={}", token.replace('_', "%5F")),
    ] {
        let reply = send(&app, "192.0.2.1", &path, &[]).await;
        assert_eq!(reply.code(), "auth.token_invalid", "{path}");
        let with_header = bearer(&app, &path, &token).await;
        assert_eq!(with_header.code(), "auth.token_invalid", "{path}");
    }
    assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
}

#[tokio::test]
async fn an_expired_or_revoked_token_is_invalid_like_any_other() {
    let s = station().await;
    let app = s.open_app();
    let (_, expiring) = s.token(s.admin, &["status:read"]).await;
    let (revoked_id, revoked) = s.token(s.admin, &["status:read"]).await;
    assert_eq!(bearer(&app, STATUS, &revoked).await.status, StatusCode::OK);
    s.auth.revoke_api_token(revoked_id).await.unwrap();
    let reply = bearer(&app, STATUS, &revoked).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.code(), "auth.token_invalid");
    assert_eq!(bearer(&app, STATUS, &expiring).await.status, StatusCode::OK);
    s.clock.advance(Duration::from_hours(91 * 24));
    let reply = bearer(&app, STATUS, &expiring).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(reply.code(), "auth.token_invalid");
}

#[tokio::test]
async fn the_session_cookie_is_ignored_on_the_external_api() {
    let s = station().await;
    let app = s.open_app();
    let cookie = s.session_cookie().await;
    // A valid session alone opens nothing there.
    let alone = send(&app, "192.0.2.1", STATUS, &[("cookie", &cookie)]).await;
    assert_eq!(alone.status, StatusCode::UNAUTHORIZED);
    assert_eq!(alone.code(), "auth.not_authenticated");
    assert!(alone.headers.get(header::SET_COOKIE).is_none());
    // Beside a token it neither adds to it nor replaces it.
    let (id, token) = s.token(s.admin, &["status:read"]).await;
    let both = send(
        &app,
        "192.0.2.1",
        STATUS,
        &[
            ("cookie", &cookie),
            ("authorization", &format!("Bearer {token}")),
        ],
    )
    .await;
    assert_eq!(both.status, StatusCode::OK);
    assert_eq!(both.text, format!("token {id} of {}", s.admin));
    // A stale cookie is not cleared either.
    let stale = send(
        &app,
        "192.0.2.1",
        STATUS,
        &[
            ("cookie", "swr_session=0000"),
            ("authorization", &format!("Bearer {token}")),
        ],
    )
    .await;
    assert!(stale.headers.get(header::SET_COOKIE).is_none());
}

#[tokio::test]
async fn a_token_is_refused_on_every_route_that_does_not_declare_it() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    let cookie = s.session_cookie().await;
    let header_value = format!("Bearer {token}");
    let lower = format!("bearer {token}");
    let unknown = format!("Bearer swrt_{}", "1".repeat(64));
    let truncated = "Bearer swrt_abc".to_owned();
    // A session route, a public one, an unknown path, the administration, the WebSocket.
    for path in [
        INTERNAL,
        "/api/v1/system/info",
        "/api/v1/users",
        "/api/v1/config",
        "/api/v1/nowhere",
        "/api/v1/auth/session",
        "/api/v1/ws",
    ] {
        for value in [&header_value, &lower, &unknown, &truncated] {
            for cookie_header in [None, Some(cookie.as_str())] {
                let mut headers = vec![("authorization", value.as_str())];
                if let Some(cookie) = cookie_header {
                    headers.push(("cookie", cookie));
                }
                // The handshake of the WebSocket needs the Origin of a page, token or not.
                let origin = format!("http://{HOST}");
                if path == "/api/v1/ws" {
                    headers.push(("origin", origin.as_str()));
                }
                let reply = send(&app, "192.0.2.1", path, &headers).await;
                assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path} {value}");
                assert_eq!(reply.code(), "auth.token_not_accepted", "{path}");
            }
        }
    }
    // Any other Authorization value is ignored, as before.
    let other = send(
        &app,
        "192.0.2.1",
        INTERNAL,
        &[("authorization", "Bearer abc")],
    )
    .await;
    assert_eq!(other.status, StatusCode::UNAUTHORIZED);
    assert_eq!(other.code(), "auth.not_authenticated");
    let session = send(
        &app,
        "192.0.2.1",
        INTERNAL,
        &[("authorization", "Basic dXNlcjpwdw=="), ("cookie", &cookie)],
    )
    .await;
    assert_eq!(session.status, StatusCode::OK);
    // A path under the prefix that nothing declares answers 404 to a valid token only.
    let missing = bearer(&app, "/api/external/v1/test/none", &token).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let anonymous = send(&app, "192.0.2.1", "/api/external/v1/test/none", &[]).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn the_scope_and_the_present_role_of_the_owner_decide() {
    let s = station().await;
    let app = s.open_app();
    let (_, narrow) = s.token(s.admin, &["status:read"]).await;
    let denied = bearer(&app, DOWNLOAD, &narrow).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    assert_eq!(denied.code(), "auth.scope_missing");
    assert!(denied.text.contains("products:download"), "{}", denied.text);
    // Any valid token opens a route that asks for none in particular.
    assert_eq!(bearer(&app, ANY, &narrow).await.status, StatusCode::OK);
    // The scope is there, but the role of the owner lacks its permission.
    let (_, viewer) = s
        .token(s.viewer, &["products:download", "status:read"])
        .await;
    let denied = bearer(&app, DOWNLOAD, &viewer).await;
    assert_eq!(denied.code(), "auth.scope_missing");
    assert_eq!(bearer(&app, STATUS, &viewer).await.status, StatusCode::OK);
    // Promoted, it opens at once: permissions are read at each request.
    s.auth.set_role(s.viewer, Role::Operator).await.unwrap();
    assert_eq!(bearer(&app, DOWNLOAD, &viewer).await.status, StatusCode::OK);
}

#[tokio::test]
async fn external_routes_are_declared_for_tokens_and_only_they() {
    async fn h() {}
    let outside = std::panic::catch_unwind(|| {
        let _ = Routes::new().get_external("/api/v1/x", TokenAccess::Any, h);
    });
    assert!(outside.is_err());
    let inside = std::panic::catch_unwind(|| {
        let _ = Routes::new().get("/api/external/v1/x", Access::Authenticated, h);
    });
    assert!(inside.is_err());
    let method = std::panic::catch_unwind(|| {
        let _ = Routes::new().post("/api/external/v1/x", Access::Authenticated, h);
    });
    assert!(method.is_err());
    let table = routes();
    let table = table.table();
    let entry = table
        .entries()
        .iter()
        .find(|decl| decl.path == STATUS)
        .unwrap();
    assert_eq!(entry.token, Some(TokenAccess::Scope(Scope::StatusRead)));
    assert_eq!(entry.method, "GET");
    assert!(
        table
            .entries()
            .iter()
            .filter(|decl| decl.path.starts_with("/api/external/"))
            .all(|decl| decl.method == "GET")
    );
}

#[tokio::test]
async fn only_get_is_possible_under_the_prefix() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    let mut request = Request::post(STATUS)
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .header(header::ORIGIN, format!("http://{HOST}"))
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "192.0.2.1:50000".parse::<SocketAddr>().unwrap(),
    ));
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    // Without the Origin of a browser a change is refused before anything else, a token or not.
    let mut request = Request::post(STATUS)
        .header(header::HOST, HOST)
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "192.0.2.1:50000".parse::<SocketAddr>().unwrap(),
    ));
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn the_host_is_still_checked_for_a_token() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    let mut request = Request::get(STATUS)
        .header(header::HOST, "evil.example")
        .header(header::AUTHORIZATION, format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    request.extensions_mut().insert(ConnectInfo(
        "192.0.2.1:50000".parse::<SocketAddr>().unwrap(),
    ));
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::MISDIRECTED_REQUEST);
}

fn tight_tokens() -> TokenLimits {
    TokenLimits {
        read: ClassLimit {
            per_minute: 1,
            burst: 3,
        },
        heavy: ClassLimit {
            per_minute: 1,
            burst: 1,
        },
        refused: ClassLimit {
            per_minute: 1,
            burst: 3,
        },
    }
}

/// Address limits out of the way, token limits tight.
fn tight_app(s: &Station) -> Router {
    build_app(
        s.context()
            .with_rate_limits(RateLimits::default())
            .with_token_limits(tight_tokens()),
    )
}

#[tokio::test]
async fn each_token_has_its_own_allowance_with_retry_after() {
    let s = station().await;
    let app = tight_app(&s);
    let (_, a) = s
        .token(s.admin, &["status:read", "products:download"])
        .await;
    let (_, b) = s.token(s.admin, &["status:read"]).await;
    for _ in 0..3 {
        assert_eq!(bearer(&app, STATUS, &a).await.status, StatusCode::OK);
    }
    let limited = bearer(&app, STATUS, &a).await;
    assert_eq!(limited.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(limited.code(), "api.rate_limited");
    let wait: u64 = limited
        .headers
        .get(header::RETRY_AFTER)
        .unwrap()
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!(wait >= 1);
    // Two tokens behind one proxy address: the other has its whole allowance.
    for _ in 0..3 {
        assert_eq!(bearer(&app, STATUS, &b).await.status, StatusCode::OK);
    }
    assert_eq!(
        bearer(&app, STATUS, &b).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // The heavy class of a token is counted apart from its reads.
    assert_eq!(bearer(&app, DOWNLOAD, &a).await.status, StatusCode::OK);
    assert_eq!(
        bearer(&app, DOWNLOAD, &a).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn the_limit_of_the_owner_does_not_apply_to_the_token() {
    let s = station().await;
    // The address limit is generous, the user limit does not exist for a token.
    let app = build_app(
        s.context()
            .with_rate_limits(RateLimits::default())
            .with_token_limits(TokenLimits::default()),
    );
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    for _ in 0..100 {
        assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
    }
}

#[tokio::test]
async fn the_limit_by_address_comes_first() {
    let s = station().await;
    let tight = RateLimits {
        enabled: true,
        classes: [ClassLimit {
            per_minute: 1,
            burst: 2,
        }; 6],
        max_keys: 1_024,
    };
    let app = build_app(
        s.context()
            .with_rate_limits(tight)
            .with_token_limits(TokenLimits::default()),
    );
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
    assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
    let reply = bearer(&app, STATUS, &token).await;
    assert_eq!(reply.status, StatusCode::TOO_MANY_REQUESTS);
    // Another address is not limited by it.
    let other = send(
        &app,
        "192.0.2.77",
        STATUS,
        &[("authorization", &format!("Bearer {token}"))],
    )
    .await;
    assert_eq!(other.status, StatusCode::OK);
}

#[tokio::test]
async fn refused_tokens_are_counted_by_address_and_spare_the_valid_ones() {
    let s = station().await;
    let app = tight_app(&s);
    let (_, token) = s
        .token(s.admin, &["status:read", "products:download"])
        .await;
    let unknown = format!("swrt_{}", "7".repeat(64));
    for _ in 0..3 {
        assert_eq!(
            bearer(&app, STATUS, &unknown).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
    let over = bearer(&app, STATUS, &unknown).await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(over.headers.get(header::RETRY_AFTER).is_some());
    // Malformed ones and tokens on the wrong routes count too, and stay refused.
    assert_eq!(
        send(&app, "192.0.2.1", STATUS, &[("authorization", "Bearer x")])
            .await
            .status,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        bearer(&app, INTERNAL, &unknown).await.status,
        StatusCode::TOO_MANY_REQUESTS
    );
    // A valid token of the same address is not touched, and a missing credential is not a refusal.
    assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
    assert_eq!(
        send(&app, "192.0.2.1", STATUS, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Another address has its own count.
    let elsewhere = send(
        &app,
        "192.0.2.50",
        STATUS,
        &[("authorization", &format!("Bearer {unknown}"))],
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn authentication_not_active_answers_unauthorized() {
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
    let context = ApiContext::new(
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
        Arc::new(MemoryAssets::sample()),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_auth(auth.clone())
    .with_rate_limits(RateLimits::disabled());
    let app = crate::router::build(context, routes());
    let token = format!("swrt_{}", "a".repeat(64));
    let reply = bearer(&app, STATUS, &token).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    // The open station of ADR-031 does not reach the external API without a credential.
    assert_eq!(
        send(&app, "192.0.2.1", STATUS, &[]).await.status,
        StatusCode::UNAUTHORIZED
    );
    let _ = auth.shutdown(Duration::from_secs(5));
    let _ = database.shutdown(Duration::from_secs(5));
    let _ = threads.shutdown(Duration::from_secs(5));
}

#[tokio::test]
async fn the_life_of_a_token_is_published_without_the_token() {
    let s = station().await;
    let events = s.auth.token_events().subscribe(16);
    let app = s.open_app();
    let (id, token) = s.token(s.admin, &["status:read"]).await;
    assert_eq!(bearer(&app, STATUS, &token).await.status, StatusCode::OK);
    s.auth.revoke_api_token(id).await.unwrap();
    let mut seen = Vec::new();
    while let Some(delivery) = events.try_recv() {
        let text = format!("{:?}", delivery.event);
        assert!(!text.contains(&token) && !text.contains("swrt_"), "{text}");
        seen.push(delivery.event);
    }
    assert!(matches!(seen[0], TokenEvent::Created { .. }), "{seen:?}");
    assert!(
        seen.iter()
            .any(|e| matches!(e, TokenEvent::FirstUsed { .. }))
    );
    assert!(seen.iter().any(|e| matches!(e, TokenEvent::Revoked { .. })));
}

/// The leakage suite: a canary token goes through every kind of request, and neither the token,
/// its hash nor its first digits appear in any answer or log entry. The refusals are logged.
/// The one test of this binary that installs the global log subscriber.
#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn the_token_is_in_no_answer_and_no_log_entry() {
    let handle = swr_logging::init(swr_logging::LogSettings {
        level: swr_logging::__tracing::Level::DEBUG,
        console: false,
        directory: None,
        ..swr_logging::LogSettings::default()
    })
    .unwrap();
    let s = station().await;
    let app = s.open_app();
    let (id, canary) = s.token(s.admin, &["status:read"]).await;
    let created = s.auth.list_api_tokens(None).await.unwrap();
    let digits = canary.strip_prefix("swrt_").unwrap().to_owned();
    let hash = swr_auth::ApiToken::parse(&canary).unwrap().hash();
    let visible = created.iter().find(|t| t.id == id).unwrap().prefix.clone();
    let secrets = [canary.clone(), digits.clone(), hash, visible];
    let cookie = s.session_cookie().await;
    let bearer_header = format!("Bearer {canary}");

    let mut replies = Vec::new();
    replies.push(
        send(
            &app,
            "192.0.2.1",
            STATUS,
            &[("authorization", &bearer_header)],
        )
        .await,
    );
    // In the path, the query and a second header; as a refused token elsewhere; invalid beside
    // a valid one; a session beside it.
    replies.push(
        send(
            &app,
            "192.0.2.1",
            &format!("/api/external/v1/{canary}"),
            &[("authorization", &bearer_header)],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            &format!("{STATUS}?access_token={canary}"),
            &[],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            &format!("{STATUS}?access_token={canary}"),
            &[("authorization", &bearer_header)],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            STATUS,
            &[
                ("authorization", &bearer_header),
                ("authorization", &bearer_header),
            ],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            INTERNAL,
            &[("authorization", &bearer_header)],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            &format!("/api/v1/{canary}"),
            &[("authorization", &bearer_header), ("cookie", &cookie)],
        )
        .await,
    );
    replies.push(
        send(
            &app,
            "192.0.2.1",
            DOWNLOAD,
            &[("authorization", &bearer_header)],
        )
        .await,
    );
    let damaged = format!("Bearer {canary}0");
    replies.push(send(&app, "192.0.2.1", STATUS, &[("authorization", &damaged)]).await);
    s.auth.revoke_api_token(id).await.unwrap();
    replies.push(
        send(
            &app,
            "192.0.2.1",
            STATUS,
            &[("authorization", &bearer_header)],
        )
        .await,
    );

    for reply in &replies {
        let mut everything = reply.text.clone();
        for (name, value) in &reply.headers {
            let _ = write!(
                everything,
                "\n{name}: {}",
                value.to_str().unwrap_or_default()
            );
        }
        for secret in &secrets {
            assert!(
                !everything.contains(secret.as_str()),
                "answer: {everything}"
            );
        }
    }
    let entries = handle.buffer().latest(1_000);
    assert!(!entries.is_empty());
    let mut refused = 0;
    for entry in &entries {
        let line = swr_logging::console_line(entry);
        let stored = swr_logging::json_line(entry);
        let hidden = swr_logging::query::redacted((**entry).clone());
        for secret in &secrets {
            assert!(!line.contains(secret.as_str()), "log: {line}");
            assert!(!stored.contains(secret.as_str()), "log: {stored}");
            assert!(!swr_logging::console_line(&hidden).contains(secret.as_str()));
        }
        if entry.message == "API token refused" {
            refused += 1;
            // The identifier is there under a name the log does not drop, never the token.
            assert!(
                entry.fields.iter().any(|(name, _)| name == "key_id"),
                "{line}"
            );
            assert!(
                entry.fields.iter().all(|(_, value)| value != "[redacted]"),
                "{line}"
            );
        }
    }
    assert!(refused >= 5, "{refused} refusals logged");
    assert!(handle.shutdown(Duration::from_secs(10)));
}

#[tokio::test]
async fn a_deprecated_route_carries_the_headers_of_the_policy_on_every_answer() {
    let s = station().await;
    let app = s.open_app();
    let (_, token) = s.token(s.admin, &["status:read"]).await;
    let reply = bearer(&app, DEPRECATED, &token).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(reply.headers["deprecation"], "@1767225600");
    assert_eq!(reply.headers["sunset"], "Fri, 01 Jan 2027 00:00:00 GMT");
    assert_eq!(
        reply.headers[header::LINK],
        "</docs/api/migration>; rel=\"deprecation\""
    );
    // An error of the route has them too; a refusal before the route does not (nothing is read).
    let reply = bearer(&app, &format!("{DEPRECATED}/x"), &token).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert!(reply.headers.get("deprecation").is_none());
    let reply = send(&app, "192.0.2.1", DEPRECATED, &[]).await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert!(reply.headers.get("deprecation").is_none());
    // The other routes are untouched.
    let reply = bearer(&app, STATUS, &token).await;
    for name in ["deprecation", "sunset", "link"] {
        assert!(reply.headers.get(name).is_none(), "{name}");
    }
}

#[test]
fn only_a_route_of_the_external_api_can_be_deprecated() {
    let outcome = std::panic::catch_unwind(|| {
        let _ = Routes::new()
            .get(INTERNAL, Access::Authenticated, ok)
            .deprecated(DEPRECATION);
    });
    assert!(outcome.is_err());
}
