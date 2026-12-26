// SPDX-License-Identifier: GPL-3.0-or-later

//! The event stream of the external API (task 365, ADR-041 decision 6): each event from its
//! source, the filter and the scopes, order and numbers, a client that reads slowly, resumption
//! inside and beyond the memory, the end of the stream with its token, the bounds, and the
//! shutdown over a real connection.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![allow(clippy::too_many_lines)]

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::{Body, BodyDataStream};
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use futures_util::StreamExt;
use serde_json::Value;
use swr_alert::{AlertEvent, AlertRecord, AlertSeverity, AlertSource, RecordKind, Trigger};
use swr_api::{
    AccessPolicy, ApiContext, ApiLimits, ApiServer, Asset, AssetSource, ConfigServices, RateLimits,
    StreamLimits, SystemStatus, publish_events, router,
};
use swr_auth::{AuthOptions, Authenticator, Clock, HashParams, NewToken, Password, Role};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::ReceptionStatus;
use swr_storage::receptions::ReceptionEvent;
use swr_storage::{ProductStore, StoreOptions, StoredProduct};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const HOST: &str = "localhost:8787";
const PASSWORD: &str = "correct horse battery";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};
const GRADIENT: &[u8] = include_bytes!("../../../tests/data/api/gradient-64x48-16bit.png");
const EVENTS: &str = "/api/external/v1/events";
const DAY: Duration = Duration::from_hours(24);
const TIMEOUT: Duration = Duration::from_secs(240);

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// Wall and monotonic time moved by the test.
struct ManualClock {
    state: Mutex<(SystemTime, Instant)>,
}

impl ManualClock {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((SystemTime::now(), Instant::now())),
        })
    }

    fn advance(&self, by: Duration) {
        let mut state = self.state.lock().unwrap();
        state.0 += by;
        state.1 += by;
    }
}

impl Clock for ManualClock {
    fn wall(&self) -> SystemTime {
        self.state.lock().unwrap().0
    }

    fn monotonic(&self) -> Instant {
        self.state.lock().unwrap().1
    }
}

/// Short timers, so that a test can observe a keep-alive, a check of the token or a stalled client.
fn quick() -> StreamLimits {
    StreamLimits {
        keep_alive: Duration::from_millis(150),
        stall: Duration::from_secs(5),
        recheck: Duration::from_millis(40),
        ..StreamLimits::default()
    }
}

struct Station {
    app: Router,
    context: ApiContext,
    index: ImageIndex,
    store: ProductStore,
    auth: Authenticator,
    clock: Arc<ManualClock>,
    receptions: EventBus<ReceptionEvent>,
    alerts: EventBus<AlertEvent>,
    shutdown: ShutdownSignal,
    admin: i64,
    // Kept alive for the stores; the last field to drop.
    _credentials: Database,
    _threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Station {
    /// A station whose feed runs in this test (`spawn_feed`), or that leaves it to the server.
    async fn new(limits: StreamLimits, spawn_feed: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let credentials = Database::open_credentials(
            &swr_config::Database::default(),
            &dir.path().join("credentials"),
            DatabaseOptions {
                read_connections: 1,
                ..DatabaseOptions::default()
            },
            &threads,
            EventBus::new(),
        );
        let clock = ManualClock::new();
        let auth = Authenticator::start_with_options(
            credentials.clone(),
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
        auth.refresh().await.unwrap();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &dir.path().join("data"),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let root = dir.path().join("products");
        let store = ProductStore::start_at(
            root.clone(),
            StoreOptions {
                database: Some(database.clone()),
                ..StoreOptions::new(64)
            },
            &threads,
        )
        .unwrap();
        let cache = dir.path().join("cache");
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |area| {
                if area == swr_storage::Area::Cache {
                    cache.clone()
                } else {
                    root.clone()
                }
            }),
            &store.stored_events(),
            &EventBus::new(),
            64,
            WorkerOptions {
                renditions: Arc::new(|| RenditionSettings {
                    preview_max_side: 32,
                    tile_size: 16,
                    ..RenditionSettings::default()
                }),
                ..WorkerOptions::fixed(16)
            },
            &threads,
        )
        .unwrap();
        let platform = Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        );
        let receptions = EventBus::<ReceptionEvent>::new();
        let alerts = EventBus::<AlertEvent>::new();
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform,
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_auth(auth.clone())
        .with_rate_limits(RateLimits::disabled())
        .with_config(ConfigServices::new(
            Arc::new(ConfigManager::new(Settings::default(), EventBus::new())),
            None,
        ))
        .with_images(index.clone(), database.clone())
        .with_receptions(database.clone(), receptions.clone())
        .with_alerts(database, alerts.clone())
        .with_stream_limits(limits);
        let shutdown = ShutdownSignal::new();
        let station = Self {
            app: router(context.clone()),
            context,
            index,
            store,
            auth,
            clock,
            receptions,
            alerts,
            shutdown,
            admin,
            _credentials: credentials,
            _threads: threads,
            _dir: dir,
        };
        if spawn_feed {
            station.start_feed().await;
        }
        station
    }

    /// Starts the feed and waits until it has subscribed to every source, as the server does.
    async fn start_feed(&self) {
        let index = self.index.events();
        let before = index.subscriber_count();
        tokio::spawn(publish_events(self.context.clone(), self.shutdown.clone()));
        until("the feed subscribes", || {
            self.receptions.subscriber_count() == 1
                && self.alerts.subscriber_count() == 1
                && index.subscriber_count() == before + 1
        })
        .await;
    }

    async fn token_for(&self, owner: i64, scopes: &[&str], days: Option<u32>) -> (i64, String) {
        let created = self
            .auth
            .create_api_token(
                owner,
                Password::new(PASSWORD.into()),
                NewToken {
                    name: "stream".to_owned(),
                    scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
                    expires_in_days: days,
                },
            )
            .await
            .unwrap();
        (created.info.id, created.token.expose().to_owned())
    }

    /// A token of the administrator that opens the three kinds of event.
    async fn token(&self) -> (i64, String) {
        self.token_for(
            self.admin,
            &["products:read", "receptions:read", "alerts:read"],
            None,
        )
        .await
    }

    async fn request(&self, path: &str, headers: &[(&str, &str)]) -> axum::response::Response {
        let mut request = Request::builder()
            .method(Method::GET)
            .uri(path)
            .header(header::HOST, HOST);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        let peer: SocketAddr = "192.0.2.1:50000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        self.app.clone().oneshot(request).await.unwrap()
    }

    /// Opens the stream; the answer is the headers, the frames come from [`Sse`].
    async fn open(&self, token: &str, query: &str, last_id: Option<&str>) -> Sse {
        let bearer = format!("Bearer {token}");
        let mut headers = vec![("authorization", bearer.as_str())];
        if let Some(id) = last_id {
            headers.push(("last-event-id", id));
        }
        let path = if query.is_empty() {
            EVENTS.to_owned()
        } else {
            format!("{EVENTS}?{query}")
        };
        let response = self.request(&path, &headers).await;
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        Sse::new(response)
    }

    /// The answer to a request that is refused: status, error code and text.
    async fn refused(&self, token: &str, query: &str) -> (StatusCode, String, String) {
        let path = format!("{EVENTS}?{query}");
        let response = self
            .request(&path, &[("authorization", &format!("Bearer {token}"))])
            .await;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let code = serde_json::from_str::<Value>(&text).map_or_else(
            |_| String::new(),
            |body| {
                body["error"]["code"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned()
            },
        );
        (status, code, text)
    }

    fn offer(&self, name: &str, minute: u64, status: &str) {
        let time = 1_700_000_000 + minute * 60;
        let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time));
        let mut product = Some(StoredProduct {
            plugin: "goes-hrit".to_owned(),
            satellite: Some("example-geo-1".to_owned()),
            kind: "image-abi".to_owned(),
            name: name.to_owned(),
            bytes: GRADIENT.to_vec(),
            record: format!(
                "format=swr-product-record/1\nstatus={status}\nimage.channel=C13\n\
                 image.region=Full Disk\nimage.time_utc={stamp}\nimage.format=png\n"
            ),
            received: UNIX_EPOCH + Duration::from_secs(time + 5),
            product_time: Some(UNIX_EPOCH + Duration::from_secs(time)),
            reception: None,
        });
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.store.offer(product.take().unwrap()) {
                Ok(()) => return,
                Err(back) => {
                    assert!(
                        Instant::now() < deadline,
                        "the store never took the product"
                    );
                    product = Some(back);
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    fn raise(&self, id: &str, kind: RecordKind, source: AlertSource) {
        let now = SystemTime::now();
        self.alerts.publish(AlertEvent {
            id: Arc::from(id),
            record: AlertRecord {
                alert: 1,
                kind,
                rule: Arc::from("rule"),
                source,
                trigger: Trigger::Active,
                severity: AlertSeverity::Critical,
                subjects: vec![Arc::from("rtlsdr:sn:SERIAL-1234")],
                subject_count: 1,
                value: None,
                occurrences: 0,
                since: now,
                raised: now,
                resolved: None,
                at: now,
            },
        });
    }

    fn alert(&self, id: &str) {
        self.raise(id, RecordKind::Raised, AlertSource::DeviceDisconnected);
    }

    fn stop(&self) {
        self.shutdown.trigger();
    }
}

async fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// One block of the stream.
#[derive(Debug, Clone, Default)]
struct Frame {
    id: Option<String>,
    event: Option<String>,
    data: Option<Value>,
    comments: Vec<String>,
    retry: Option<String>,
}

fn parse(block: &str) -> Frame {
    let mut frame = Frame::default();
    for line in block.lines() {
        if let Some(text) = line.strip_prefix(": ") {
            frame.comments.push(text.to_owned());
        } else if let Some(id) = line.strip_prefix("id: ") {
            frame.id = Some(id.to_owned());
        } else if let Some(event) = line.strip_prefix("event: ") {
            frame.event = Some(event.to_owned());
        } else if let Some(data) = line.strip_prefix("data: ") {
            frame.data = Some(serde_json::from_str(data).unwrap());
        } else if let Some(retry) = line.strip_prefix("retry: ") {
            frame.retry = Some(retry.to_owned());
        } else {
            panic!("a line the format does not have: {line:?}");
        }
    }
    frame
}

impl Frame {
    fn seq(&self) -> u64 {
        self.id.as_deref().unwrap().parse().unwrap()
    }

    fn kind(&self) -> &str {
        self.event.as_deref().unwrap()
    }

    fn object(&self) -> &str {
        self.data.as_ref().unwrap()["id"].as_str().unwrap()
    }
}

struct Sse {
    headers: HeaderMap,
    body: BodyDataStream,
    buffer: String,
}

impl Sse {
    fn new(response: axum::response::Response) -> Self {
        let (parts, body) = response.into_parts();
        Self {
            headers: parts.headers,
            body: body.into_data_stream(),
            buffer: String::new(),
        }
    }

    /// The next block, or `None` when the stream ended.
    async fn block(&mut self) -> Option<Frame> {
        loop {
            if let Some(end) = self.buffer.find("\n\n") {
                let block: String = self.buffer.drain(..end + 2).collect();
                return Some(parse(block.trim_end_matches('\n')));
            }
            let chunk = tokio::time::timeout(TIMEOUT, self.body.next())
                .await
                .expect("the stream sent nothing for too long")?;
            self.buffer
                .push_str(&String::from_utf8_lossy(&chunk.unwrap()));
        }
    }

    /// The next event, leaving out the comments and the `retry`.
    async fn event(&mut self) -> Frame {
        loop {
            let frame = self.block().await.expect("the stream ended");
            if frame.event.is_some() {
                return frame;
            }
        }
    }

    /// The events until `count` have come.
    async fn events(&mut self, count: usize) -> Vec<Frame> {
        let mut found = Vec::new();
        while found.len() < count {
            found.push(self.event().await);
        }
        found
    }

    /// Everything until the end of the stream: the comments, in order.
    async fn until_end(&mut self) -> Vec<String> {
        let mut comments = Vec::new();
        while let Some(frame) = self.block().await {
            comments.extend(frame.comments);
        }
        comments
    }

    /// Nothing but comments for `wait`.
    async fn quiet_for(&mut self, wait: Duration) {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            match tokio::time::timeout_at(deadline, self.block()).await {
                Err(_) => return,
                Ok(Some(frame)) => assert!(frame.event.is_none(), "an event: {frame:?}"),
                Ok(None) => panic!("the stream ended"),
            }
        }
    }
}

// ---- the events and their sources --------------------------------------------------------------

#[tokio::test]
async fn each_event_comes_from_its_source_in_order_with_its_address() {
    let station = Station::new(quick(), true).await;
    let (_, token) = station.token().await;
    let mut stream = station.open(&token, "", None).await;
    assert_eq!(stream.headers[header::CONTENT_TYPE], "text/event-stream");
    assert_eq!(stream.headers["x-accel-buffering"], "no");
    assert!(
        stream.headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("no-cache")
    );
    assert!(stream.headers.get(header::CONTENT_LENGTH).is_none());
    let first = stream.block().await.unwrap();
    assert_eq!(first.retry.as_deref(), Some("3000"));

    // A product still being received enters the index, then ends; another arrives complete.
    station.offer("one.png", 1, "in_progress");
    let stored = stream.event().await;
    assert_eq!(stored.kind(), "product.stored");
    let product = stored.object().to_owned();
    assert!(
        station
            .index
            .change_status(&product, ReceptionStatus::Complete)
            .unwrap()
    );
    let completed = stream.event().await;
    assert_eq!(completed.kind(), "product.completed");
    assert_eq!(completed.object(), product);
    station.offer("two.png", 2, "complete");
    let second = stream.event().await;
    assert_eq!(second.kind(), "product.stored");
    assert_ne!(second.object(), product);

    // Receptions: a checkpoint is not an event.
    for event in [
        ReceptionEvent::Opened {
            id: "r1".to_owned(),
        },
        ReceptionEvent::Checkpointed {
            id: "r1".to_owned(),
        },
        ReceptionEvent::Closed {
            id: "r1".to_owned(),
        },
    ] {
        station.receptions.publish(event);
    }
    let reception = stream.events(2).await;
    assert_eq!(reception[0].kind(), "reception.started");
    assert_eq!(reception[1].kind(), "reception.ended");
    assert!(reception.iter().all(|f| f.object() == "r1"));

    // Alerts: a repeat is not an event, and a `security.*` alert is never one.
    station.alert("run-1");
    station.raise(
        "run-1",
        RecordKind::Repeated,
        AlertSource::DeviceDisconnected,
    );
    station.raise("sec-1", RecordKind::Raised, AlertSource::SecurityLockout);
    station.raise("sec-1", RecordKind::Resolved, AlertSource::SecurityLockout);
    station.raise(
        "run-1",
        RecordKind::Resolved,
        AlertSource::DeviceDisconnected,
    );
    station.alert("run-2");
    station.raise(
        "run-2",
        RecordKind::Withdrawn,
        AlertSource::DeviceDisconnected,
    );
    let alerts = stream.events(4).await;
    let names: Vec<_> = alerts.iter().map(Frame::kind).collect();
    assert_eq!(
        names,
        ["alert.raised", "alert.ended", "alert.raised", "alert.ended"]
    );
    let objects: Vec<_> = alerts.iter().map(Frame::object).collect();
    assert_eq!(objects, ["run-1", "run-1", "run-2", "run-2"]);
    stream.quiet_for(Duration::from_millis(300)).await;

    // The shape: only `type`, `time`, `id` and `resource`; the line `event` repeats the type;
    // the numbers increase; the resource is an address the token can read.
    let all = [vec![stored, completed, second], reception, alerts].concat();
    let mut last = 0;
    for frame in &all {
        let data = frame.data.as_ref().unwrap();
        let mut keys: Vec<_> = data.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["id", "resource", "time", "type"]);
        assert_eq!(data["type"], frame.kind());
        assert!(data["time"].as_str().unwrap().ends_with('Z'));
        let collection = match frame.kind().split('.').next().unwrap() {
            "product" => "products",
            "reception" => "receptions",
            _ => "alerts",
        };
        assert_eq!(
            data["resource"],
            format!("/api/external/v1/{collection}/{}", frame.object())
        );
        assert!(frame.seq() > last);
        last = frame.seq();
        // Nothing of the source, the subjects or the files.
        let text = data.to_string();
        for private in ["rtlsdr", "SERIAL-1234", ".png", "security", "\\\\"] {
            assert!(!text.contains(private), "{private} in {text}");
        }
    }
    // The address of a product opens with the same token.
    let reply = station
        .request(
            &format!("/api/external/v1/products/{product}"),
            &[("authorization", &format!("Bearer {token}"))],
        )
        .await;
    assert_eq!(reply.status(), StatusCode::OK);
    station.stop();
}

#[tokio::test]
async fn a_quiet_stream_sends_a_comment_to_keep_the_connection_open() {
    let station = Station::new(quick(), true).await;
    let (_, token) = station.token().await;
    let mut stream = station.open(&token, "", None).await;
    let _retry = stream.block().await.unwrap();
    for _ in 0..2 {
        let started = Instant::now();
        let frame = stream.block().await.unwrap();
        assert_eq!(frame.comments, ["keep-alive"]);
        assert!(started.elapsed() >= Duration::from_millis(100));
    }
    station.stop();
}

// ---- filter and scopes -------------------------------------------------------------------------

#[tokio::test]
async fn the_filter_and_the_scopes_decide_what_a_client_gets() {
    let station = Station::new(quick(), true).await;
    let (_, all) = station.token().await;

    // A filter: other types do not arrive, even when they come first.
    let mut only = station
        .open(&all, "types=alert.ended,product.stored", None)
        .await;
    station.alert("a1");
    station.receptions.publish(ReceptionEvent::Opened {
        id: "r1".to_owned(),
    });
    station.raise("a1", RecordKind::Resolved, AlertSource::DeviceDisconnected);
    let got = only.events(1).await;
    assert_eq!(got[0].kind(), "alert.ended");
    only.quiet_for(Duration::from_millis(200)).await;

    // Without the parameter: every type the scopes allow. Alerts alone: nothing else.
    let (_, alerts_only) = station
        .token_for(station.admin, &["alerts:read"], None)
        .await;
    let mut limited = station.open(&alerts_only, "", None).await;
    station.receptions.publish(ReceptionEvent::Opened {
        id: "r2".to_owned(),
    });
    station.alert("a2");
    let got = limited.events(1).await;
    assert_eq!((got[0].kind(), got[0].object()), ("alert.raised", "a2"));

    // A type without its scope is refused, naming the scope; so is a token with no scope for any.
    let (status, code, text) = station
        .refused(&alerts_only, "types=alert.raised,product.stored")
        .await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::FORBIDDEN, "auth.scope_missing")
    );
    assert!(text.contains("products:read"), "{text}");
    let (_, status_only) = station
        .token_for(station.admin, &["status:read"], None)
        .await;
    let (status, code, _) = station.refused(&status_only, "").await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::FORBIDDEN, "auth.scope_missing")
    );

    // A query that is not valid.
    for query in [
        "types=product.deleted",
        "types=",
        "types=stream.gap",
        "types=a,,b",
        "limit=5",
        "types=alert.raised&types=alert.ended",
        "types=%ff",
    ] {
        let (status, code, _) = station.refused(&all, query).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert!(code.starts_with("external."), "{query}: {code}");
    }
    let (_, code, text) = station.refused(&all, "types=product.deleted").await;
    assert_eq!(code, "external.invalid_query");
    assert!(text.contains("\"types\""), "{text}");

    // No token, a malformed one, and a session cookie alone are the answers of every route.
    let response = station.request(EVENTS, &[]).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(response.headers()[header::WWW_AUTHENTICATE], "Bearer");
    let response = station
        .request(EVENTS, &[("authorization", "Bearer swrt_nope")])
        .await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    let session = station
        .auth
        .sign_in(
            "admin",
            Password::new(PASSWORD.into()),
            &swr_auth::ClientInfo::new("192.0.2.9", None),
        )
        .await
        .unwrap();
    let cookie = format!("swr_session={}", session.token.expose());
    let response = station.request(EVENTS, &[("cookie", &cookie)]).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    // A token in the query string is not read.
    let response = station.request(&format!("{EVENTS}?token={all}"), &[]).await;
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    station.stop();
}

// ---- a slow client, loss and resumption --------------------------------------------------------

#[tokio::test]
async fn a_slow_client_loses_events_and_is_told_and_others_are_not_affected() {
    let station = Station::new(
        StreamLimits {
            memory: 4,
            stall: Duration::from_secs(60),
            ..quick()
        },
        true,
    )
    .await;
    let (_, token) = station.token().await;
    let mut slow = station.open(&token, "", None).await;
    let mut fast = station.open(&token, "", None).await;
    let _ = (slow.block().await.unwrap(), fast.block().await.unwrap());

    // Ten events while the slow client reads nothing; the fast one follows each one.
    let mut seen = Vec::new();
    for n in 0..10 {
        station.alert(&format!("a{n}"));
        seen.push(fast.event().await);
    }
    let objects: Vec<_> = seen.iter().map(Frame::object).collect();
    assert_eq!(
        objects,
        (0..10).map(|n| format!("a{n}")).collect::<Vec<_>>()
    );
    assert!(seen.windows(2).all(|w| w[1].seq() == w[0].seq() + 1));

    // The slow one starts to read: first the notice, then what the memory still holds, in order.
    // (Its first chunk is the notice of the loss: it had read only the `retry`.)
    let first = slow.event().await;
    assert_eq!(first.kind(), "stream.gap");
    let data = first.data.as_ref().unwrap();
    assert_eq!(data["id"], Value::Null);
    assert_eq!(data["resource"], Value::Null);
    assert_eq!(data["type"], "stream.gap");
    let kept = slow.events(4).await;
    let objects: Vec<_> = kept.iter().map(Frame::object).collect();
    assert_eq!(objects, ["a6", "a7", "a8", "a9"]);
    // The number of the notice is the one before the first event kept, so that a break right
    // after it resumes exactly there.
    assert_eq!(first.seq() + 1, kept[0].seq());
    assert_eq!(kept[3].seq(), seen[9].seq());
    station.stop();
}

#[tokio::test]
async fn resumption_continues_inside_the_memory_and_says_so_beyond_it() {
    let station = Station::new(
        StreamLimits {
            memory: 4,
            stall: Duration::from_secs(60),
            ..quick()
        },
        true,
    )
    .await;
    let (_, token) = station.token().await;
    let mut stream = station.open(&token, "", None).await;
    for n in 0..3 {
        station.alert(&format!("a{n}"));
    }
    let seen = stream.events(3).await;
    let last = seen[2].id.clone().unwrap();
    drop(stream);

    // Two events missed, inside the memory: they come, with no notice.
    station.alert("a3");
    station.alert("a4");
    let mut again = station.open(&token, "", Some(&last)).await;
    let got = again.events(2).await;
    assert_eq!(
        got.iter().map(Frame::object).collect::<Vec<_>>(),
        ["a3", "a4"]
    );
    assert_eq!(got[0].seq(), seen[2].seq() + 1);
    assert!(got.iter().all(|f| f.kind() == "alert.raised"));
    again.quiet_for(Duration::from_millis(200)).await;
    drop(again);

    // Resuming from the last one received, with nothing new, is quiet.
    let after = got[1].id.clone().unwrap();
    let mut quiet = station.open(&token, "", Some(&after)).await;
    quiet.quiet_for(Duration::from_millis(250)).await;
    drop(quiet);

    // Six more: more than the memory holds.
    for n in 5..11 {
        station.alert(&format!("a{n}"));
    }
    let mut gone = station.open(&token, "", Some(&after)).await;
    let first = gone.event().await;
    assert_eq!(first.kind(), "stream.gap");
    let kept = gone.events(4).await;
    assert_eq!(
        kept.iter().map(Frame::object).collect::<Vec<_>>(),
        ["a7", "a8", "a9", "a10"]
    );
    drop(gone);

    // An id of a run before, or of nothing at all: told of the gap, or no id at all.
    let mut old = station.open(&token, "", Some("5")).await;
    assert_eq!(old.event().await.kind(), "stream.gap");
    drop(old);
    let mut none = station.open(&token, "", Some("not-a-number")).await;
    none.quiet_for(Duration::from_millis(200)).await;
    station.alert("fresh");
    assert_eq!(none.event().await.object(), "fresh");
    station.stop();
}

#[tokio::test]
async fn a_loss_of_a_source_is_announced_to_every_client() {
    // Each source has a queue of 256 for the feed: more than that between two readings of it is a
    // loss before the memory, which the stream turns into a notice in place.
    let station = Station::new(quick(), true).await;
    let (_, token) = station.token().await;
    let mut stream = station.open(&token, "", None).await;
    let _ = stream.block().await.unwrap();
    // Nothing runs in this test's thread until it waits: the whole burst is published before the
    // feed reads a single event.
    for n in 0..600 {
        station.alert(&format!("burst{n}"));
    }
    let mut frames = Vec::new();
    let mut last_event = Instant::now();
    while last_event.elapsed() < Duration::from_millis(800) {
        let frame = stream.block().await.expect("the stream ended");
        if frame.event.is_some() {
            frames.push(frame);
            last_event = Instant::now();
        }
    }
    let notices = frames.iter().filter(|f| f.kind() == "stream.gap").count();
    let events = frames.len() - notices;
    assert!(notices >= 1, "{events} events and no notice");
    assert!((256..600).contains(&events), "{events} events");
    assert!(frames.windows(2).all(|w| w[1].seq() > w[0].seq()));
    station.stop();
}

// ---- the end of a stream -----------------------------------------------------------------------

async fn ends_with(stream: &mut Sse, reason: &str) {
    let comments = tokio::time::timeout(Duration::from_secs(5), stream.until_end())
        .await
        .expect("the stream did not end");
    assert_eq!(
        comments.last().map(String::as_str),
        Some(reason),
        "{comments:?}"
    );
}

#[tokio::test]
async fn a_stream_does_not_outlive_its_token() {
    let station = Station::new(quick(), true).await;

    // Revoked.
    let (id, token) = station.token().await;
    let mut stream = station.open(&token, "", None).await;
    let _ = stream.block().await.unwrap();
    station.auth.revoke_api_token(id).await.unwrap();
    ends_with(&mut stream, "end revoked").await;
    assert_eq!(
        station.refused(&token, "").await.0,
        StatusCode::UNAUTHORIZED
    );

    // Expired: at the next check, no matter how quiet the stream is.
    let (_, token) = station
        .token_for(station.admin, &["alerts:read"], Some(1))
        .await;
    let mut stream = station.open(&token, "", None).await;
    let _ = stream.block().await.unwrap();
    station.alert("still-open");
    assert_eq!(stream.event().await.object(), "still-open");
    station.clock.advance(DAY + Duration::from_secs(1));
    ends_with(&mut stream, "end token").await;
    assert_eq!(
        station.refused(&token, "").await.0,
        StatusCode::UNAUTHORIZED
    );

    // The owner is disabled, then another is deleted: their tokens are revoked.
    let operator = station
        .auth
        .create_user("operator", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let (_, token) = station.token_for(operator.id, &["alerts:read"], None).await;
    let mut stream = station.open(&token, "", None).await;
    let _ = stream.block().await.unwrap();
    station.auth.set_enabled(operator.id, false).await.unwrap();
    ends_with(&mut stream, "end revoked").await;

    let doomed = station
        .auth
        .create_user("doomed", Role::Viewer, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let (_, token) = station.token_for(doomed.id, &["products:read"], None).await;
    let mut stream = station.open(&token, "", None).await;
    let _ = stream.block().await.unwrap();
    station.auth.delete_user(doomed.id).await.unwrap();
    ends_with(&mut stream, "end revoked").await;

    // The place of every ended stream was given back.
    until("the places are free", || {
        station.context.event_streams_open() == 0
    })
    .await;
    station.stop();
}

// ---- bounds ------------------------------------------------------------------------------------

#[tokio::test]
async fn streams_are_bounded_for_each_token_and_in_all() {
    let station = Station::new(
        StreamLimits {
            per_token: 2,
            total: 3,
            ..quick()
        },
        true,
    )
    .await;
    let (_, a) = station.token().await;
    let (_, b) = station.token().await;
    let first = station.open(&a, "", None).await;
    let _second = station.open(&a, "", None).await;
    let (status, code, _) = station.refused(&a, "").await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, "api.stream_limit")
    );
    // Another token has its own share, up to the total.
    let _third = station.open(&b, "", None).await;
    let (status, code, _) = station.refused(&b, "").await;
    assert_eq!(
        (status, code.as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, "api.stream_limit")
    );
    assert_eq!(station.context.event_streams_open(), 3);
    // A refusal with a bad query is not a place taken, and a closed stream gives its place back.
    drop(first);
    until("a place is free", || {
        station.context.event_streams_open() == 2
    })
    .await;
    let _again = station.open(&a, "", None).await;
    assert_eq!(station.context.event_streams_open(), 3);
    station.stop();
}

#[tokio::test]
async fn a_client_that_does_not_read_is_dropped_and_nobody_else_is_affected() {
    let station = Station::new(
        StreamLimits {
            stall: Duration::from_millis(300),
            ..quick()
        },
        true,
    )
    .await;
    let (_, token) = station.token().await;
    let mut reader = station.open(&token, "", None).await;
    let _ = reader.block().await.unwrap();
    // This one takes its first chunk and then reads nothing more.
    let mut stuck = station.open(&token, "", None).await;
    let _ = stuck.block().await.unwrap();
    assert_eq!(station.context.event_streams_open(), 2);
    // The reader keeps reading while the other one is waited for.
    let started = Instant::now();
    while station.context.event_streams_open() == 2 {
        assert!(
            started.elapsed() < TIMEOUT,
            "the stuck client was not dropped"
        );
        let frame = reader.block().await.unwrap();
        assert_eq!(frame.comments, ["keep-alive"]);
    }
    // The reader goes on, and a new client has the place.
    station.alert("after");
    assert_eq!(reader.event().await.object(), "after");
    let mut third = station.open(&token, "", None).await;
    let _ = third.block().await.unwrap();
    // The dropped stream ends when it is read again.
    let comments = tokio::time::timeout(Duration::from_secs(5), async {
        let mut frames = 0;
        while stuck.block().await.is_some() {
            frames += 1;
            assert!(frames < 10, "the dropped stream went on");
        }
    })
    .await;
    assert!(comments.is_ok());
    station.stop();
}

#[tokio::test]
async fn the_maximum_of_clients_costs_the_sources_and_the_websocket_nothing() {
    let station = Station::new(quick(), true).await;
    let hub = station.context.hub().stats();
    let bus = station.context.event_bus().subscriber_count();
    let index = station.index.events().subscriber_count();
    let mut streams = Vec::new();
    for _ in 0..4 {
        let (_, token) = station.token().await;
        for _ in 0..2 {
            streams.push(station.open(&token, "", None).await);
        }
    }
    assert_eq!(station.context.event_streams_open(), 8);
    for stream in &mut streams {
        let _ = stream.block().await.unwrap();
    }
    station.alert("to-all");
    for stream in &mut streams {
        assert_eq!(stream.event().await.object(), "to-all");
    }
    // One subscription for each source however many clients; the hub is not touched.
    assert_eq!(station.receptions.subscriber_count(), 1);
    assert_eq!(station.alerts.subscriber_count(), 1);
    assert_eq!(station.index.events().subscriber_count(), index);
    assert_eq!(station.context.event_bus().subscriber_count(), bus);
    let after = station.context.hub().stats();
    assert_eq!(format!("{after:?}"), format!("{hub:?}"));
    assert_eq!(after.clients_connected, 0);
    drop(streams);
    station.stop();
}

// ---- over a real connection --------------------------------------------------------------------

/// Reads until `needle` has come, or fails after the deadline.
async fn read_until(socket: &mut tokio::net::TcpStream, seen: &mut String, needle: &str) {
    let deadline = Instant::now() + TIMEOUT;
    let mut buffer = [0_u8; 4096];
    while !seen.contains(needle) {
        assert!(Instant::now() < deadline, "no {needle:?} in {seen:?}");
        let count = tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buffer))
            .await
            .expect("nothing was sent")
            .unwrap();
        assert!(
            count > 0,
            "the connection ended before {needle:?}: {seen:?}"
        );
        seen.push_str(&String::from_utf8_lossy(&buffer[..count]));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_stream_outlives_the_request_limit_survives_a_slow_reader_and_ends_at_shutdown() {
    let station = Station::new(quick(), false).await;
    // The request limit is short here: the stream must not be bound by it.
    let context = station.context.clone().with_limits(ApiLimits {
        request_timeout: Duration::from_millis(300),
        ..ApiLimits::default()
    });
    let mut network = swr_config::Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(swr_api::plan(&network), context);
    server.start(station.shutdown.clone()).unwrap();
    let address = server.local_addr().unwrap();
    // The publisher of the `alerts.events` channel and the event stream: two subscribers.
    until("the server's feeds subscribe", || {
        station.alerts.subscriber_count() == 2 && station.receptions.subscriber_count() == 2
    })
    .await;
    let (_, token) = station.token().await;

    let mut socket = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!(
        "GET {EVENTS} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\n\
         Accept: text/event-stream\r\n\r\n"
    );
    socket.write_all(request.as_bytes()).await.unwrap();
    let mut seen = String::new();
    read_until(&mut socket, &mut seen, "retry: 3000").await;
    let head = seen.to_ascii_lowercase();
    assert!(head.starts_with("http/1.1 200"), "{seen}");
    assert!(head.contains("content-type: text/event-stream"));
    assert!(head.contains("x-accel-buffering: no"));
    assert!(head.contains("transfer-encoding: chunked"));
    assert!(!head.contains("access-control-"), "no CORS");

    // Past the request limit three times over, still open: the comments keep coming.
    seen.clear();
    read_until(&mut socket, &mut seen, ": keep-alive").await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    // Events that come while this client is not reading arrive afterwards, in order.
    for n in 0..5 {
        station.alert(&format!("late{n}"));
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    seen.clear();
    read_until(&mut socket, &mut seen, "late4").await;
    let order: Vec<_> = (0..5)
        .map(|n| seen.find(&format!("\"id\":\"late{n}\"")).unwrap())
        .collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{seen}");

    // The shutdown ends the stream in order, and the server stops.
    let stopping = tokio::task::spawn_blocking(move || {
        server.stop();
        server
    });
    let mut rest = String::new();
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut buffer = [0_u8; 4096];
    loop {
        assert!(
            Instant::now() < deadline,
            "the stream did not end: {rest:?}"
        );
        let read = tokio::time::timeout(Duration::from_secs(5), socket.read(&mut buffer))
            .await
            .unwrap_or_else(|_| panic!("no end: {rest:?}"));
        match read {
            Ok(0) | Err(_) => break,
            Ok(count) => rest.push_str(&String::from_utf8_lossy(&buffer[..count])),
        }
    }
    assert!(rest.contains(": end shutdown"), "{rest:?}");
    let _server = stopping.await.unwrap();
    assert_eq!(station.context.event_streams_open(), 0);
}
