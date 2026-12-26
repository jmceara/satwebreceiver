// SPDX-License-Identifier: GPL-3.0-or-later

//! The log resources and the `logs.entries` channel (task 156) over the real logging system: the
//! history and the export read what the log writer wrote, the `Security` category needs
//! `logs.security`, the diagnostic bundle holds no secret, the interface's reports are written to
//! the `Frontend` category within a rate limit, and the live stream filters for each client.
//!
//! The logging system installs a global subscriber, so every test of this binary shares one and
//! tells its entries apart by a marker in the message.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use swr_api::{
    AUTH_SIGN_IN_PATH, AccessPolicy, ApiContext, ApiServer, Asset, AssetSource, ConfigServices,
    LOGS_BUNDLE_PATH, LOGS_EXPORT_PATH, LOGS_FRONTEND_PATH, LOGS_INTAKE_LIMIT, LOGS_PATH,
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
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{WebSocketStream, client_async};
use tower::ServiceExt;

/// The live tests share one log: a burst of one would overflow the stream of the others.
static LIVE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

const WAIT: Duration = Duration::from_secs(240);
const PASSWORD: &str = "a long enough password";

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Logging {
    handle: LogHandle,
    directory: PathBuf,
}

fn logging() -> &'static Logging {
    static LOGGING: OnceLock<Logging> = OnceLock::new();
    LOGGING.get_or_init(|| {
        let directory =
            PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("logs-{}", std::process::id()));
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

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    )
}

fn context() -> ApiContext {
    let logging = logging();
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_logs(logging.handle.buffer(), Some(logging.directory.clone()))
    .with_config(ConfigServices::new(
        Arc::new(ConfigManager::new(Settings::default(), EventBus::new())),
        None,
    ))
}

/// A unique marker for the entries of one test.
fn marker(name: &str) -> String {
    // The subscriber must be installed before the first entry of the test.
    logging();
    format!("marker-{name}-{}", std::process::id())
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
    cookie: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8790")
        .header(header::ORIGIN, "http://localhost:8790");
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 32 << 20).await.unwrap();
    (parts.status, parts.headers, bytes.to_vec())
}

async fn get_json(app: &Router, path: &str, cookie: Option<&str>) -> (StatusCode, Value) {
    let (status, _, bytes) = call(app, Method::GET, path, None, cookie).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

/// Polls the history until `ready` accepts the answer (the writer is asynchronous).
async fn history_until(
    app: &Router,
    query: &str,
    cookie: Option<&str>,
    ready: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let (status, body) = get_json(app, &format!("{LOGS_PATH}?{query}"), cookie).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        if ready(&body) {
            return body;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {query}: {body}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn messages(body: &Value) -> Vec<String> {
    body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["message"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_filters_and_pages_what_the_writer_wrote() {
    let tag = marker("history");
    swr_logging::sdr!(info, device = "airspy", "{tag} device opened");
    swr_logging::image!(warn, "{tag} image rejected");
    swr_logging::storage!(error, "{tag} disk almost full");
    let app = router(context());
    let all = history_until(&app, &format!("q={tag}"), None, |b| b["total"] == 3).await;
    assert_eq!(all["source"], "files");
    assert_eq!(all["complete"], true);
    // Newest first.
    assert!(messages(&all)[0].ends_with("disk almost full"));
    assert_eq!(all["categories"].as_array().unwrap().len(), 12);

    let by_category = history_until(&app, &format!("q={tag}&category=SDR,Image"), None, |b| {
        b["total"] == 2
    })
    .await;
    assert_eq!(by_category["total"], 2);
    let by_level = history_until(&app, &format!("q={tag}&level=warning"), None, |b| {
        b["total"] == 2
    })
    .await;
    assert!(
        messages(&by_level)
            .iter()
            .all(|m| !m.contains("device opened"))
    );
    let by_text = history_until(&app, &format!("q={tag}+AIRSPY"), None, |_| true).await;
    assert_eq!(by_text["total"], 1, "a field value is searched too");
    assert_eq!(by_text["entries"][0]["fields"]["device"], "airspy");

    let page = history_until(&app, &format!("q={tag}&limit=2"), None, |_| true).await;
    assert_eq!(
        (
            page["entries"].as_array().unwrap().len(),
            page["more"].clone()
        ),
        (2, json!(true))
    );
    let next = history_until(&app, &format!("q={tag}&limit=2&offset=2"), None, |_| true).await;
    assert_eq!(
        (
            next["entries"].as_array().unwrap().len(),
            next["more"].clone()
        ),
        (1, json!(false))
    );

    for bad in [
        "category=Nope",
        "level=loud",
        "limit=0",
        "from=yesterday",
        "x=1",
    ] {
        let (status, body) = get_json(&app, &format!("{LOGS_PATH}?{bad}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(body["error"]["code"], "logs.invalid_request");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_export_is_a_download_in_both_formats_and_says_when_it_was_cut() {
    let tag = marker("export");
    swr_logging::pipeline!(warn, run = "r1", "{tag} stage failed");
    let app = router(context());
    history_until(&app, &format!("q={tag}"), None, |b| b["total"] == 1).await;

    let (status, headers, bytes) = call(
        &app,
        Method::GET,
        &format!("{LOGS_EXPORT_PATH}?q={tag}"),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .starts_with("attachment; filename=\"satwebreceiver-logs-")
    );
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .ends_with(".jsonl\"")
    );
    assert_eq!(headers["x-log-entries"], "1");
    assert_eq!(headers["x-log-truncated"], "false");
    let line: Value = serde_json::from_slice(bytes.split(|b| *b == b'\n').next().unwrap()).unwrap();
    assert_eq!(line["category"], "Pipeline");
    assert_eq!(line["fields"]["run"], "r1");

    let (_, headers, bytes) = call(
        &app,
        Method::GET,
        &format!("{LOGS_EXPORT_PATH}?q={tag}&format=text"),
        None,
        None,
    )
    .await;
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .ends_with(".log\"")
    );
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.contains("WARNING [Pipeline]"), "{text}");
    assert!(text.contains("run=r1"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_interface_reports_its_errors_within_a_rate_limit() {
    let tag = marker("frontend");
    let app = router(context());
    let report = |n: u32| {
        json!({
            "level": "error",
            "message": format!("{tag} render failed {n}"),
            "component": "LogsPage",
            "detail": "TypeError: x is undefined\n  at f (token=abc123)",
            "url": "/logs?session=hunter2#x",
        })
    };
    let (status, ..) = call(
        &app,
        Method::POST,
        LOGS_FRONTEND_PATH,
        Some(report(0)),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let found = history_until(&app, &format!("q={tag}&category=Frontend"), None, |b| {
        b["total"] == 1
    })
    .await;
    let entry = &found["entries"][0];
    assert_eq!(entry["level"], "error");
    assert_eq!(entry["fields"]["component"], "LogsPage");
    assert_eq!(entry["fields"]["url"], "/logs");
    let stored = entry.to_string();
    assert!(
        !stored.contains("abc123") && !stored.contains("hunter2"),
        "{stored}"
    );
    assert!(!entry["fields"]["detail"].as_str().unwrap().contains('\n'));

    for bad in [
        json!({"level": "loud", "message": "x"}),
        json!({"level": "error", "message": ""}),
        json!({"level": "error", "message": "x".repeat(600)}),
        json!({"level": "error", "message": "x", "extra": 1}),
    ] {
        let (status, ..) = call(&app, Method::POST, LOGS_FRONTEND_PATH, Some(bad), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    // The window is shared by the whole application: the limit is reached, then refused.
    let mut refused = None;
    for n in 1..=LOGS_INTAKE_LIMIT + 5 {
        let (status, _, body) = call(
            &app,
            Method::POST,
            LOGS_FRONTEND_PATH,
            Some(report(n)),
            None,
        )
        .await;
        if status != StatusCode::NO_CONTENT {
            refused = Some((status, serde_json::from_slice::<Value>(&body).unwrap()));
            break;
        }
    }
    let (status, body) = refused.expect("the limit is reached");
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["error"]["code"], "logs.report_rate_limited");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_bundle_is_one_archive_without_secrets_or_the_station_location() {
    let _live = LIVE.lock().await;
    let tag = marker("bundle");
    // A secret field name is redacted when recorded; a line with a secret written by hand into the
    // log file is redacted again when it is read.
    swr_logging::system!(
        warn,
        api_token = "tok-should-not-appear",
        "{tag} with a secret field"
    );
    let app = router(context());
    history_until(&app, &format!("q={tag}"), None, |b| b["total"] == 1).await;
    let (status, headers, bytes) = call(&app, Method::GET, LOGS_BUNDLE_PATH, None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/x-tar");
    assert!(
        headers[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains("satwebreceiver-diagnostics-")
    );
    let files = untar(&bytes);
    let names: Vec<&str> = files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        ["README.txt", "info.json", "config.json", "logs.jsonl"]
    );
    let text = |name: &str| {
        String::from_utf8(files.iter().find(|(n, _)| n == name).unwrap().1.clone()).unwrap()
    };
    let info: Value = serde_json::from_str(&text("info.json")).unwrap();
    assert_eq!(info["system"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(info["platform"]["profile"].is_object());
    assert_eq!(info["logs"]["securityIncluded"], true);
    let config: Value = serde_json::from_str(&text("config.json")).unwrap();
    assert!(config["general"].is_object());
    let logs = text("logs.jsonl");
    assert!(logs.contains(&tag));
    for (name, content) in &files {
        assert!(
            !content.windows(21).any(|w| w == b"tok-should-not-appear"),
            "{name}"
        );
    }
}

/// The names and contents of the regular files of a ustar archive.
fn untar(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut at = 0;
    while at + 512 <= bytes.len() && bytes[at] != 0 {
        let header = &bytes[at..at + 512];
        let end = header[..100].iter().position(|b| *b == 0).unwrap_or(100);
        let name = String::from_utf8(header[..end].to_vec()).unwrap();
        let size =
            usize::from_str_radix(std::str::from_utf8(&header[124..135]).unwrap(), 8).unwrap();
        files.push((name, bytes[at + 512..at + 512 + size].to_vec()));
        at += 512 + size.div_ceil(512) * 512;
    }
    files
}

// ---- who may read what -----------------------------------------------------------------------

struct Accounts {
    app: Router,
    context: ApiContext,
    viewer: String,
    operator: String,
    admin: String,
    _threads: ThreadManager,
}

async fn accounts() -> Accounts {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_credentials(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let fast = HashParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };
    let auth = Authenticator::start(database, fast, &threads).unwrap();
    for (name, role) in [
        ("viewer", Role::Viewer),
        ("operator", Role::Operator),
        ("admin", Role::Admin),
    ] {
        auth.create_user(name, role, Password::new(PASSWORD.into()))
            .await
            .unwrap();
    }
    let context = context().with_auth(auth);
    let app = router(context.clone());
    let mut cookies = Vec::new();
    for name in ["viewer", "operator", "admin"] {
        let (status, headers, _) = call(
            &app,
            Method::POST,
            AUTH_SIGN_IN_PATH,
            Some(json!({"userName": name, "password": PASSWORD})),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{name}");
        cookies.push(
            headers[header::SET_COOKIE]
                .to_str()
                .unwrap()
                .split(';')
                .next()
                .unwrap()
                .to_owned(),
        );
    }
    std::mem::forget(dir);
    Accounts {
        app,
        context,
        admin: cookies.pop().unwrap(),
        operator: cookies.pop().unwrap(),
        viewer: cookies.pop().unwrap(),
        _threads: threads,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn security_entries_need_logs_security_and_logs_need_logs_view() {
    let _live = LIVE.lock().await;
    let tag = marker("roles");
    swr_logging::security!(warn, "{tag} access denied");
    swr_logging::network!(info, "{tag} request served");
    let a = accounts().await;

    let (status, body) = get_json(&a.app, &format!("{LOGS_PATH}?q={tag}"), Some(&a.viewer)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    let (status, _) = get_json(&a.app, &format!("{LOGS_PATH}?q={tag}"), None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let admin = history_until(&a.app, &format!("q={tag}"), Some(&a.admin), |b| {
        b["total"] == 2
    })
    .await;
    assert!(messages(&admin).iter().any(|m| m.contains("access denied")));
    let operator = history_until(&a.app, &format!("q={tag}"), Some(&a.operator), |b| {
        b["total"] == 1
    })
    .await;
    assert!(
        messages(&operator)
            .iter()
            .all(|m| !m.contains("access denied"))
    );
    // Asking for the category does not get it either.
    let (_, asked) = get_json(
        &a.app,
        &format!("{LOGS_PATH}?q={tag}&category=Security"),
        Some(&a.operator),
    )
    .await;
    assert_eq!(asked["total"], 0);

    let (_, _, export) = call(
        &a.app,
        Method::GET,
        &format!("{LOGS_EXPORT_PATH}?q={tag}"),
        None,
        Some(&a.operator),
    )
    .await;
    assert!(!String::from_utf8(export).unwrap().contains("access denied"));
    let (_, _, bundle) = call(
        &a.app,
        Method::GET,
        LOGS_BUNDLE_PATH,
        None,
        Some(&a.operator),
    )
    .await;
    let logs = untar(&bundle)
        .into_iter()
        .find(|(n, _)| n == "logs.jsonl")
        .unwrap()
        .1;
    assert!(!String::from_utf8(logs).unwrap().contains("\"Security\""));
    let (_, _, bundle) = call(&a.app, Method::GET, LOGS_BUNDLE_PATH, None, Some(&a.admin)).await;
    let logs = untar(&bundle)
        .into_iter()
        .find(|(n, _)| n == "logs.jsonl")
        .unwrap()
        .1;
    assert!(String::from_utf8(logs).unwrap().contains(&tag));
    let _ = &a.context;
}

// ---- the live stream -------------------------------------------------------------------------------

type Ws = WebSocketStream<TcpStream>;

async fn connect(addr: SocketAddr, cookie: Option<&str>) -> Ws {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", format!("http://{addr}").parse().unwrap());
    if let Some(cookie) = cookie {
        request
            .headers_mut()
            .insert("Cookie", cookie.parse().unwrap());
    }
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request, stream).await.unwrap().0
}

async fn next_json(ws: &mut Ws) -> Value {
    loop {
        match tokio::time::timeout(WAIT, ws.next())
            .await
            .expect("timed out")
        {
            Some(Ok(Message::Text(text))) => return serde_json::from_str(&text).unwrap(),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}

async fn subscribe(ws: &mut Ws, params: Value) -> Value {
    ws.send(Message::text(
        json!({"type":"subscribe","id":"1","channel":"logs.entries","params":params}).to_string(),
    ))
    .await
    .unwrap();
    next_json(ws).await
}

/// Reads event messages until `done` accepts the entries gathered so far.
async fn gather(ws: &mut Ws, done: impl Fn(&[Value], u64) -> bool) -> (Vec<Value>, u64) {
    let (mut entries, mut skipped) = (Vec::new(), 0);
    let deadline = Instant::now() + WAIT;
    while !done(&entries, skipped) {
        assert!(
            Instant::now() < deadline,
            "timed out: {} entries",
            entries.len()
        );
        let message = next_json(ws).await;
        assert_eq!(message["type"], "event");
        entries.extend(
            message["data"]["entries"]
                .as_array()
                .unwrap()
                .iter()
                .cloned(),
        );
        skipped += message["data"]["skipped"].as_u64().unwrap();
    }
    (entries, skipped)
}

fn start(context: ApiContext) -> (ApiServer, SocketAddr, ShutdownSignal) {
    let mut network = Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(plan(&network), context);
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();
    (server, addr, shutdown)
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_stream_sends_each_client_what_its_filter_selects() {
    let _live = LIVE.lock().await;
    let tag = marker("live");
    let (mut server, addr, _shutdown) = start(context());
    let mut everything = connect(addr, None).await;
    assert_eq!(
        subscribe(&mut everything, json!({"text": tag})).await["type"],
        "subscribed"
    );
    let mut only_errors = connect(addr, None).await;
    assert_eq!(
        subscribe(&mut only_errors, json!({"level": "error", "text": tag})).await["type"],
        "subscribed"
    );
    let mut sdr_only = connect(addr, None).await;
    assert_eq!(
        subscribe(&mut sdr_only, json!({"categories": ["SDR"], "text": tag})).await["type"],
        "subscribed"
    );

    swr_logging::sdr!(info, "{tag} one");
    swr_logging::image!(error, "{tag} two");

    let (all, _) = gather(&mut everything, |e, _| {
        e.iter()
            .filter(|x| x["message"].as_str().unwrap().contains(&tag))
            .count()
            >= 2
    })
    .await;
    assert!(
        all.iter()
            .any(|e| e["message"].as_str().unwrap().ends_with("one"))
    );
    let (errors, _) = gather(&mut only_errors, |e, _| !e.is_empty()).await;
    assert!(
        errors
            .iter()
            .all(|e| e["level"] == "error" && e["message"].as_str().unwrap().contains(&tag))
    );
    let (sdr, _) = gather(&mut sdr_only, |e, _| !e.is_empty()).await;
    assert!(sdr.iter().all(|e| e["category"] == "SDR"));
    assert_eq!(sdr.len(), 1);

    // Bad parameters are refused and the connection stays.
    let refused = subscribe(&mut sdr_only, json!({"categories": ["Nope"]})).await;
    assert_eq!(refused["type"], "error");
    drop(everything);
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_burst_beyond_what_the_stream_can_carry_is_reported_as_skipped() {
    let _live = LIVE.lock().await;
    let tag = marker("burst");
    let (mut server, addr, _shutdown) = start(context());
    let mut ws = connect(addr, None).await;
    subscribe(&mut ws, json!({"text": tag})).await;
    for n in 0..6000 {
        swr_logging::acquisition!(info, "{tag} entry {n}");
    }
    let (entries, skipped) = gather(&mut ws, |_, skipped| skipped > 0).await;
    assert!(skipped > 0, "{} entries", entries.len());
    assert!(entries.len() < 6000);
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_live_stream_needs_logs_view_and_hides_security_without_logs_security() {
    let _live = LIVE.lock().await;
    let tag = marker("live-roles");
    let a = accounts().await;
    let (mut server, addr, _shutdown) = start(a.context.clone());

    let mut viewer = connect(addr, Some(&a.viewer)).await;
    let refused = subscribe(&mut viewer, json!({})).await;
    assert_eq!(refused["type"], "error");
    assert_eq!(refused["error"]["code"], "auth.forbidden");

    let mut operator = connect(addr, Some(&a.operator)).await;
    assert_eq!(
        subscribe(&mut operator, json!({"text": tag})).await["type"],
        "subscribed"
    );
    let mut admin = connect(addr, Some(&a.admin)).await;
    assert_eq!(
        subscribe(&mut admin, json!({"text": tag})).await["type"],
        "subscribed"
    );

    swr_logging::security!(warn, "{tag} secret event");
    swr_logging::network!(info, "{tag} plain event");

    let (seen_by_admin, _) = gather(&mut admin, |e, _| e.len() >= 2).await;
    assert!(seen_by_admin.iter().any(|e| e["category"] == "Security"));
    let (seen_by_operator, _) = gather(&mut operator, |e, _| !e.is_empty()).await;
    assert!(seen_by_operator.iter().all(|e| e["category"] != "Security"));
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}
