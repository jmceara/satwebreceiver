// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared fixture of the security suite: a router with authentication (three roles) and the real
//! logging system, and the same context served over a real loopback socket.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_SIGN_IN_PATH, AccessPolicy, ApiContext, ApiServer, Asset, AssetSource, ConfigServices,
    SystemStatus, plan, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState, ThreadManager,
};
use swr_logging::{LogHandle, LogSettings};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

/// The password of every test account. It is a canary for the leakage tests.
pub const PASSWORD: &str = "canary-password-4f9a1c7e";
pub const ORIGIN: &str = "http://localhost:8790";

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

pub struct Logging {
    pub handle: LogHandle,
    pub directory: PathBuf,
}

/// The logging system installs a global subscriber: one per test binary.
pub fn logging() -> &'static Logging {
    static LOGGING: OnceLock<Logging> = OnceLock::new();
    LOGGING.get_or_init(|| {
        let directory = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("security-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let handle = swr_logging::init(LogSettings {
            level: swr_logging::__tracing::Level::DEBUG,
            console: false,
            directory: Some(directory.clone()),
            ..LogSettings::default()
        })
        .unwrap();
        Logging { handle, directory }
    })
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The `name=value` part of the cookie set by the answer.
    pub fn session_cookie(&self) -> String {
        self.headers[header::SET_COOKIE]
            .to_str()
            .unwrap()
            .split(';')
            .next()
            .unwrap()
            .to_owned()
    }
}

/// A router with authentication active, three signed-in roles and the real log.
pub struct Station {
    pub app: Router,
    pub context: ApiContext,
    pub auth: Authenticator,
    pub viewer: String,
    pub operator: String,
    pub admin: String,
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

impl Station {
    pub async fn start() -> Self {
        Self::start_with(|context| context).await
    }

    /// The station with `customize` applied to the context before the router is built.
    pub async fn start_with(customize: impl FnOnce(ApiContext) -> ApiContext) -> Self {
        let logs = logging();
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
        for (name, role) in [
            ("viewer", Role::Viewer),
            ("operator", Role::Operator),
            ("admin", Role::Admin),
        ] {
            auth.create_user(name, role, Password::new(PASSWORD.into()))
                .await
                .unwrap();
        }
        auth.refresh().await.unwrap();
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
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_logs(logs.handle.buffer(), Some(logs.directory.clone()))
        .with_config(ConfigServices::new(
            Arc::new(ConfigManager::new(Settings::default(), EventBus::new())),
            None,
        ))
        // The rate limiter (task 121) is tested in `rate_limit.rs` and in the abuse tests that
        // enable it on purpose.
        .with_rate_limits(swr_api::RateLimits::disabled())
        .with_auth(auth.clone());
        let context = customize(context);
        let app = router(context.clone());
        let mut station = Self {
            app,
            context,
            auth,
            viewer: String::new(),
            operator: String::new(),
            admin: String::new(),
            database,
            threads,
            _dir: dir,
        };
        station.viewer = station.cookie("viewer").await;
        station.operator = station.cookie("operator").await;
        station.admin = station.cookie("admin").await;
        station
    }

    pub async fn cookie(&self, name: &str) -> String {
        let reply = self.sign_in(name, PASSWORD, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{name}");
        reply.session_cookie()
    }

    pub async fn sign_in(&self, name: &str, password: &str, cookie: Option<&str>) -> Reply {
        call(
            &self.app,
            Method::POST,
            AUTH_SIGN_IN_PATH,
            Some(json!({"userName": name, "password": password}).to_string()),
            cookie,
        )
        .await
    }
}

/// One request through the router, as a browser on the allowed origin sends it.
pub async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<String>,
    cookie: Option<&str>,
) -> Reply {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8790");
    if method != Method::GET || path == "/api/v1/ws" {
        request = request.header(header::ORIGIN, ORIGIN);
    }
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let body = match body {
        Some(text) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(text)
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 64 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: bytes.to_vec(),
    }
}

/// A request path for a registered path: every `{parameter}` becomes `x`.
pub fn concrete(path: &str) -> String {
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

pub fn parse(reply: &Reply) -> Value {
    serde_json::from_slice(&reply.body).unwrap_or(Value::Null)
}

/// The same context on a free loopback port.
pub struct Served {
    pub server: Option<ApiServer>,
    pub addr: SocketAddr,
    _shutdown: ShutdownSignal,
}

impl Served {
    pub fn start(context: ApiContext) -> Self {
        let mut network = Settings::default().network;
        network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
        network.port = 0;
        let mut server = ApiServer::new(plan(&network), context);
        let shutdown = ShutdownSignal::new();
        server.start(shutdown.clone()).unwrap();
        let addr = server.local_addr().unwrap();
        Self {
            server: Some(server),
            addr,
            _shutdown: shutdown,
        }
    }

    pub async fn stop(mut self) {
        let mut server = self.server.take().unwrap();
        tokio::task::spawn_blocking(move || server.stop())
            .await
            .unwrap();
    }
}
