// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests of the WebSocket endpoint over a real loopback connection: subscription,
//! system status, validation, limits, slow clients, disconnection and shutdown.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::future::Future;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, ApiLimits, ApiServer, Asset, AssetSource, ChannelRegistry, Clock,
    DropPolicy, WsLimits, plan,
};
use swr_auth::Permission;
use swr_core::{
    BuildInfo, BuildKind, ChannelEvent, EventBus, PlatformInfo, Service, ShutdownSignal,
    StandardState, StateReason,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::{WebSocketStream, client_async};

type Ws = WebSocketStream<TcpStream>;

const WAIT: Duration = Duration::from_secs(240);
/// Events published in the slow client test.
const EVENTS: u64 = 300;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// A running server on a free loopback port, with the handles a test needs.
struct Harness {
    server: Option<ApiServer>,
    addr: SocketAddr,
    context: ApiContext,
    shutdown: ShutdownSignal,
}

impl Harness {
    fn start(ws: WsLimits) -> Self {
        Self::start_with(ws, |context| context)
    }

    fn start_with(ws: WsLimits, customize: impl FnOnce(ApiContext) -> ApiContext) -> Self {
        let mut network = swr_config::Settings::default().network;
        network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
        network.port = 0;
        let plan = plan(&network);
        let registry = ChannelRegistry::standard()
            .with_channel("test.one", DropPolicy::DropOldest, Permission::MonitorView)
            .with_channel("test.two", DropPolicy::DropOldest, Permission::MonitorView)
            .with_channel(
                "test.three",
                DropPolicy::DropOldest,
                Permission::MonitorView,
            )
            .with_channel("test.state", DropPolicy::Latest, Permission::MonitorView);
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            swr_core::Platform::from_description(
                swr_core::PlatformDescription::from_identification(
                    PlatformInfo::new(None, None, "x86_64", None),
                    swr_core::OsFamily::Linux,
                ),
                &swr_core::ProfileOverrides::new(),
            ),
            swr_api::SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_limits(ApiLimits {
            ws,
            ..ApiLimits::default()
        })
        .with_channels(registry);
        let context = customize(context);
        let mut server = ApiServer::new(plan, context.clone());
        let shutdown = ShutdownSignal::new();
        server.start(shutdown.clone()).unwrap();
        let addr = server.local_addr().unwrap();
        Self {
            server: Some(server),
            addr,
            context,
            shutdown,
        }
    }

    /// Short timers, so that timeouts can be observed in a test.
    fn fast() -> WsLimits {
        WsLimits {
            status_interval: Duration::from_millis(100),
            ..WsLimits::default()
        }
    }

    async fn stop(mut self) {
        let mut server = self.server.take().unwrap();
        tokio::task::spawn_blocking(move || server.stop())
            .await
            .unwrap();
    }

    fn publish(&self, channel: &str, data: &str) {
        self.context
            .event_bus()
            .publish(ChannelEvent::new(channel, SystemTime::now(), data));
    }

    fn stats(&self) -> swr_api::WsStats {
        self.context.hub().stats()
    }

    async fn connect(&self) -> Ws {
        connect(self.addr).await
    }
}

fn request(addr: SocketAddr, origin: Option<&str>) -> axum::http::Request<()> {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("Origin", origin.parse().unwrap());
    }
    request
}

async fn connect(addr: SocketAddr) -> Ws {
    try_connect(addr, Some(&format!("http://{addr}")))
        .await
        .unwrap()
}

async fn try_connect(
    addr: SocketAddr,
    origin: Option<&str>,
) -> Result<Ws, tokio_tungstenite::tungstenite::Error> {
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request(addr, origin), stream)
        .await
        .map(|(ws, _)| ws)
}

async fn within<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(WAIT, future).await.expect("timed out")
}

async fn send_json(ws: &mut Ws, value: Value) {
    within(ws.send(Message::text(value.to_string())))
        .await
        .unwrap();
}

async fn subscribe(ws: &mut Ws, id: &str, channel: &str) {
    send_json(
        ws,
        serde_json::json!({"type":"subscribe","id":id,"channel":channel}),
    )
    .await;
}

/// The next text message as JSON; pings and pongs are skipped. `None` when the stream ended or
/// the peer closed.
async fn next_json(ws: &mut Ws) -> Option<Value> {
    loop {
        match within(ws.next()).await {
            Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

async fn expect_json(ws: &mut Ws) -> Value {
    next_json(ws).await.expect("a message")
}

/// Reads until the close frame and returns its code.
async fn close_code(ws: &mut Ws) -> Option<u16> {
    loop {
        match within(ws.next()).await {
            Some(Ok(Message::Close(Some(CloseFrame { code, .. })))) => {
                return Some(u16::from(code));
            }
            Some(Ok(Message::Close(None)) | Err(_)) | None => return None,
            Some(Ok(_)) => {}
        }
    }
}

async fn eventually(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_subscribes_receives_system_status_and_unsubscribes() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;
    subscribe(&mut ws, "s1", "system.status").await;

    let answer = expect_json(&mut ws).await;
    assert_eq!(
        answer,
        serde_json::json!({"type":"subscribed","id":"s1","channel":"system.status"})
    );
    // The snapshot first, then changes.
    let first = expect_json(&mut ws).await;
    assert_eq!(first["type"], "event");
    assert_eq!(first["channel"], "system.status");
    assert_eq!(first["seq"], 1);
    assert_eq!(first["dropped"], 0);
    assert!(first["time"].as_str().unwrap().ends_with('Z'));
    assert_eq!(first["data"]["state"]["state"], "Running");
    assert!(first["data"]["state"]["reason"].is_null());
    assert!(first["data"]["uptimeSeconds"].is_u64());

    // Uptime moves, so the channel publishes again by itself.
    let second = expect_json(&mut ws).await;
    assert_eq!(second["seq"], 2);

    // A change of state is published at once, not at the next period.
    harness.context.status().set(
        StandardState::Warning(StateReason::new("test.reason", "A test warning.")),
        SystemTime::now(),
    );
    let mut warning = None;
    for _ in 0..10 {
        let event = expect_json(&mut ws).await;
        if event["data"]["state"]["state"] == "Warning" {
            warning = Some(event);
            break;
        }
    }
    let warning = warning.expect("the change of state");
    assert_eq!(warning["data"]["state"]["reason"]["code"], "test.reason");

    send_json(
        &mut ws,
        serde_json::json!({"type":"unsubscribe","id":"u1","channel":"system.status"}),
    )
    .await;
    loop {
        let message = expect_json(&mut ws).await;
        if message["type"] == "unsubscribed" {
            assert_eq!(message["id"], "u1");
            break;
        }
        assert_eq!(
            message["type"], "event",
            "only events may precede the answer"
        );
    }
    // Nothing of the channel arrives after the answer.
    let silence = tokio::time::timeout(Duration::from_millis(400), ws.next()).await;
    assert!(silence.is_err(), "{silence:?}");
    assert!(harness.stats().messages_sent >= 5);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_receives_only_its_channels() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;
    subscribe(&mut ws, "a", "test.one").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    harness.publish("test.two", "{\"n\":2}");
    harness.publish("test.one", "{\"n\":1}");
    let event = expect_json(&mut ws).await;
    assert_eq!(event["channel"], "test.one");
    assert_eq!(event["data"], serde_json::json!({"n":1}));
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_raised_alert_reaches_a_subscribed_client() {
    use swr_alert::{AlertEvent, AlertRecord, AlertSeverity, AlertSource, RecordKind, Trigger};
    let dir = tempfile::tempdir().unwrap();
    let threads = swr_core::ThreadManager::new();
    let database = swr_storage::db::Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        swr_storage::db::DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let alerts = EventBus::<AlertEvent>::new();
    let bus = alerts.clone();
    let harness = Harness::start_with(Harness::fast(), move |context| {
        context.with_alerts(database, bus)
    });
    let mut ws = harness.connect().await;
    subscribe(&mut ws, "a", "alerts.events").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    // The publisher of the channel subscribes to the bus when the server starts.
    let now = SystemTime::now();
    let record = |kind| AlertRecord {
        alert: 1,
        kind,
        rule: Arc::from("lost"),
        source: AlertSource::DeviceDisconnected,
        trigger: Trigger::Active,
        severity: AlertSeverity::Critical,
        subjects: vec![Arc::from("rtlsdr:one")],
        subject_count: 1,
        value: None,
        occurrences: 0,
        since: now,
        raised: now,
        resolved: None,
        at: now,
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    alerts.publish(AlertEvent {
        id: Arc::from("run-1"),
        record: record(RecordKind::Raised),
    });
    let event = expect_json(&mut ws).await;
    assert_eq!(event["channel"], "alerts.events");
    let data = &event["data"];
    assert_eq!(data["event"], "raised");
    assert_eq!(data["alert"]["id"], "run-1");
    assert_eq!(data["alert"]["rule"], "lost");
    assert_eq!(data["alert"]["source"], "device.disconnected");
    assert_eq!(data["alert"]["severity"], "critical");
    assert_eq!(data["alert"]["subjects"], serde_json::json!(["rtlsdr:one"]));
    assert!(data["alert"]["ended"].is_null());
    harness.stop().await;
    drop(threads);
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_channels_and_malformed_messages_get_an_error_and_the_connection_stays() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;

    subscribe(&mut ws, "x1", "no.such").await;
    let unknown = expect_json(&mut ws).await;
    assert_eq!(unknown["type"], "error");
    assert_eq!(unknown["id"], "x1");
    assert_eq!(unknown["error"]["code"], "api.ws_unknown_channel");
    assert_eq!(unknown["error"]["class"], "not_found");
    assert_eq!(unknown["error"]["requestId"].as_str().unwrap().len(), 26);

    send_json(&mut ws, serde_json::json!({"type":"subscribe","id":"y"})).await;
    let fields = expect_json(&mut ws).await;
    assert_eq!(fields["error"]["code"], "api.ws_malformed_message");
    assert_eq!(fields["id"], "y");
    assert_eq!(fields["error"]["fields"][0]["field"], "channel");

    send_json(&mut ws, serde_json::json!({"type":"dance","id":"z"})).await;
    assert_eq!(
        expect_json(&mut ws).await["error"]["code"],
        "api.ws_unknown_type"
    );

    within(ws.send(Message::binary(vec![1, 2, 3])))
        .await
        .unwrap();
    assert_eq!(
        expect_json(&mut ws).await["error"]["code"],
        "api.ws_binary_not_supported"
    );

    // Still usable.
    subscribe(&mut ws, "ok", "test.one").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    assert_eq!(harness.stats().invalid_messages, 4);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn repeated_violations_close_the_connection_with_1008() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;
    for _ in 0..5 {
        within(ws.send(Message::text("{}"))).await.unwrap();
    }
    let mut errors = 0;
    let mut last = Value::Null;
    while let Some(message) = next_json(&mut ws).await {
        assert_eq!(message["type"], "error");
        last = message;
        errors += 1;
    }
    // Four plain errors, then the one that announces the close.
    assert_eq!(errors, 6);
    assert_eq!(last["error"]["code"], "api.ws_too_many_violations");
    let mut ws2 = harness.connect().await;
    for _ in 0..5 {
        within(ws2.send(Message::text("[]"))).await.unwrap();
    }
    assert_eq!(close_code(&mut ws2).await, Some(1008));
    eventually("the clients to be released", || {
        harness.stats().clients_connected == 0
    })
    .await;
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn valid_requests_do_not_count_as_violations() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;
    // Requests that are valid but cannot be honored never close the connection.
    for round in 0..8 {
        send_json(
            &mut ws,
            serde_json::json!({"type":"unsubscribe","id":format!("u{round}"),"channel":"test.one"}),
        )
        .await;
        let error = expect_json(&mut ws).await;
        assert_eq!(error["error"]["code"], "api.ws_not_subscribed");
    }
    subscribe(&mut ws, "s", "test.one").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    subscribe(&mut ws, "s2", "test.one").await;
    assert_eq!(
        expect_json(&mut ws).await["error"]["code"],
        "api.ws_already_subscribed"
    );
    assert_eq!(harness.stats().invalid_messages, 0);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_over_the_limit_closes_the_connection_with_1009() {
    let harness = Harness::start(Harness::fast());
    let mut ws = harness.connect().await;
    let big = "x".repeat(20 * 1024);
    let _ = ws.send(Message::text(big)).await;
    let mut closed_with = None;
    while let Ok(Some(message)) = tokio::time::timeout(WAIT, ws.next()).await {
        match message {
            Ok(Message::Close(Some(frame))) => {
                closed_with = Some(u16::from(frame.code));
                break;
            }
            Ok(_) => {}
            Err(_) => break,
        }
    }
    assert_eq!(closed_with, Some(1009));
    eventually("the client to be released", || {
        harness.stats().clients_connected == 0
    })
    .await;
    // A message just under the limit is accepted (and refused as malformed, not as too big).
    let mut ws = harness.connect().await;
    let almost = format!("{{\"pad\":\"{}\"}}", "x".repeat(16 * 1024 - 20));
    assert!(almost.len() <= 16 * 1024);
    within(ws.send(Message::text(almost))).await.unwrap();
    assert_eq!(
        expect_json(&mut ws).await["error"]["code"],
        "api.ws_malformed_message"
    );
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_above_the_limit_are_refused_at_the_handshake() {
    let harness = Harness::start(WsLimits {
        max_connections: 2,
        ..Harness::fast()
    });
    let first = harness.connect().await;
    let _second = harness.connect().await;
    let refused = try_connect(harness.addr, Some(&format!("http://{}", harness.addr))).await;
    let Err(tokio_tungstenite::tungstenite::Error::Http(response)) = refused else {
        panic!("the third connection must be refused at the handshake: {refused:?}");
    };
    assert_eq!(response.status().as_u16(), 503);
    let body: Value = serde_json::from_slice(response.body().as_deref().unwrap()).unwrap();
    assert_eq!(body["error"]["code"], "api.ws_connection_limit");
    assert_eq!(body["error"]["class"], "temporarily_unavailable");
    assert_eq!(harness.stats().connections_refused, 1);
    assert_eq!(harness.stats().clients_connected, 2);

    // A place frees up when a client leaves.
    drop(first);
    eventually("a free place", || harness.stats().clients_connected == 1).await;
    let _third = harness.connect().await;
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_subscription_limit_is_enforced_per_client() {
    let harness = Harness::start(WsLimits {
        max_subscriptions: 2,
        ..Harness::fast()
    });
    let mut ws = harness.connect().await;
    let mut other = harness.connect().await;
    subscribe(&mut ws, "1", "test.one").await;
    subscribe(&mut ws, "2", "test.two").await;
    subscribe(&mut ws, "3", "test.three").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    let refused = expect_json(&mut ws).await;
    assert_eq!(refused["id"], "3");
    assert_eq!(refused["error"]["code"], "api.ws_subscription_limit");
    // The limit is per client; another client has its own.
    subscribe(&mut other, "1", "test.three").await;
    assert_eq!(expect_json(&mut other).await["type"], "subscribed");
    // Unsubscribing frees a place.
    send_json(
        &mut ws,
        serde_json::json!({"type":"unsubscribe","id":"u","channel":"test.one"}),
    )
    .await;
    assert_eq!(expect_json(&mut ws).await["type"], "unsubscribed");
    subscribe(&mut ws, "4", "test.three").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handshake_needs_an_allowed_origin_and_host() {
    let harness = Harness::start(Harness::fast());
    let addr = harness.addr;
    let status = |result: Result<Ws, tokio_tungstenite::tungstenite::Error>| match result {
        Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
            let code = serde_json::from_slice::<Value>(response.body().as_deref().unwrap())
                .unwrap()["error"]["code"]
                .as_str()
                .unwrap()
                .to_owned();
            (response.status().as_u16(), code)
        }
        other => panic!("expected a refused handshake: {other:?}"),
    };
    assert_eq!(
        status(try_connect(addr, None).await),
        (403, "api.origin_not_allowed".to_owned())
    );
    for origin in [
        "http://evil.example",
        "https://localhost",
        "null",
        "http://localhost.evil.example",
    ] {
        assert_eq!(
            status(try_connect(addr, Some(origin)).await),
            (403, "api.origin_not_allowed".to_owned()),
            "{origin}"
        );
    }
    // A foreign Host is refused before routing, like any request.
    let mut forged = request(addr, Some(&format!("http://{addr}")));
    forged
        .headers_mut()
        .insert("Host", "attacker.example".parse().unwrap());
    let stream = TcpStream::connect(addr).await.unwrap();
    assert_eq!(
        status(client_async(forged, stream).await.map(|(ws, _)| ws)),
        (421, "api.host_not_allowed".to_owned())
    );
    assert_eq!(harness.stats().clients_connected, 0);
    harness.stop().await;
}

/// Sends a raw HTTP request and returns the status line and the body text.
async fn raw_http(addr: SocketAddr, request: &str) -> (u16, String) {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut data = Vec::new();
    within(stream.read_to_end(&mut data)).await.unwrap();
    let text = String::from_utf8_lossy(&data).into_owned();
    let status = text.split(' ').nth(1).unwrap().parse().unwrap();
    let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_owned();
    (status, body)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_that_is_not_an_upgrade_is_refused_in_the_error_format() {
    let harness = Harness::start(Harness::fast());
    let addr = harness.addr;
    let plain = format!(
        "GET /api/v1/ws HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nConnection: close\r\n\r\n"
    );
    let (status, body) = raw_http(addr, &plain).await;
    assert_eq!(status, 400);
    let value: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(value["error"]["code"], "api.ws_handshake_invalid");
    let post = format!(
        "POST /api/v1/ws HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    assert_eq!(raw_http(addr, &post).await.0, 405);
    harness.stop().await;
}

/// Opens a connection by hand: the upgrade is requested but nothing is read afterwards, like a
/// client that stops reading. Returns the stream with the HTTP response consumed.
async fn raw_websocket(addr: SocketAddr) -> TcpStream {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let request = format!(
        "GET /api/v1/ws HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
         Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        within(stream.read_exact(&mut byte)).await.unwrap();
        head.push(byte[0]);
    }
    assert!(String::from_utf8_lossy(&head).starts_with("HTTP/1.1 101"));
    stream
}

/// A masked client text frame (the mask key is zero, which leaves the payload as it is).
fn text_frame(text: &str) -> Vec<u8> {
    let payload = text.as_bytes();
    assert!(payload.len() < 126);
    let mut frame = vec![
        0x81,
        0x80 | u8::try_from(payload.len()).unwrap(),
        0,
        0,
        0,
        0,
    ];
    frame.extend_from_slice(payload);
    frame
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_neither_delays_another_nor_grows_the_server() {
    let harness = Harness::start(WsLimits {
        write_timeout: Duration::from_secs(1),
        queue_capacity: 8,
        ..Harness::fast()
    });
    // The stalled client subscribes and then never reads again.
    let mut stalled = raw_websocket(harness.addr).await;
    stalled
        .write_all(&text_frame(
            r#"{"type":"subscribe","id":"s","channel":"test.one"}"#,
        ))
        .await
        .unwrap();
    // The reading client has the same subscription.
    let mut reader = harness.connect().await;
    subscribe(&mut reader, "r", "test.one").await;
    assert_eq!(expect_json(&mut reader).await["type"], "subscribed");
    eventually("both subscriptions", || {
        // The stalled client's subscribe request has been handled.
        harness.stats().messages_sent >= 2
    })
    .await;

    let payload = format!("\"{}\"", "x".repeat(100 * 1024));
    let publisher = {
        let context = harness.context.clone();
        let payload = payload.clone();
        tokio::spawn(async move {
            let started = Instant::now();
            for _ in 0..EVENTS {
                context.event_bus().publish(ChannelEvent::new(
                    "test.one",
                    SystemTime::now(),
                    payload.as_str(),
                ));
                // A publisher is never held up by a client: every publish is immediate.
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            started.elapsed()
        })
    };

    // The reading client gets the stream up to the last event, in order, and everything it did
    // not get is accounted for in `dropped`.
    let mut received = 0_u64;
    let mut dropped = 0_u64;
    let mut last_seq = 0;
    loop {
        let event = expect_json(&mut reader).await;
        assert_eq!(event["type"], "event");
        let seq = event["seq"].as_u64().unwrap();
        assert!(seq > last_seq);
        last_seq = seq;
        received += 1;
        dropped += event["dropped"].as_u64().unwrap();
        if received + dropped == EVENTS {
            break;
        }
    }
    let publishing = publisher.await.unwrap();
    assert!(
        publishing < Duration::from_secs(15),
        "publishing took {publishing:?}"
    );

    // The stalled client cost the server only its bounded queue: updates were dropped for it and
    // counted, and it was closed once a write could not complete.
    eventually("updates dropped for the stalled client", || {
        harness.stats().dropped_queue_full > 0
    })
    .await;
    eventually("the stalled client to be closed", || {
        harness.stats().clients_connected == 1
    })
    .await;
    assert_eq!(harness.stats().dropped_replaced, 0);
    // Counted as a stalled consumer (task 120).
    assert_eq!(harness.stats().closed_write_timeout, 1);
    drop(stalled);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_abrupt_close_releases_the_subscriptions_and_the_queue() {
    let harness = Harness::start(Harness::fast());
    let mut raw = raw_websocket(harness.addr).await;
    raw.write_all(&text_frame(
        r#"{"type":"subscribe","id":"s","channel":"test.one"}"#,
    ))
    .await
    .unwrap();
    let mut ws = harness.connect().await;
    subscribe(&mut ws, "s", "test.one").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    eventually("two clients", || harness.stats().clients_connected == 2).await;

    // The TCP connection disappears with no close frame.
    drop(raw);
    eventually("the abrupt close to be noticed", || {
        harness.publish("test.one", "1");
        harness.stats().clients_connected == 1
    })
    .await;
    drop(ws);
    eventually("all clients released", || {
        harness.stats().clients_connected == 0
    })
    .await;
    // With nobody subscribed, publishing queues nothing and nothing is dropped.
    let before = harness.stats().dropped_total();
    for _ in 0..100 {
        harness.publish("test.one", "1");
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(harness.stats().dropped_total(), before);
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_silent_dead_connection_is_closed_by_the_keep_alive_timeout() {
    let harness = Harness::start(WsLimits {
        ping_interval: Duration::from_millis(100),
        pong_timeout: Duration::from_millis(500),
        ..Harness::fast()
    });
    // A raw client that does not answer the pings and sends nothing.
    let mut silent = raw_websocket(harness.addr).await;
    eventually("the connection", || harness.stats().clients_connected == 1).await;

    // The server ends the connection by itself: the stream reaches its end.
    let started = Instant::now();
    let mut sink = Vec::new();
    within(silent.read_to_end(&mut sink)).await.unwrap();
    // The lower bound is the keep-alive rule; the upper one only guards against a hang.
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(started.elapsed() >= Duration::from_millis(400));
    eventually("the client to be released", || {
        harness.stats().clients_connected == 0
    })
    .await;

    // A client that answers the pings stays connected for longer than the timeout.
    let mut alive = harness.connect().await;
    // Reading is what answers the pings.
    let until = Instant::now() + Duration::from_millis(1500);
    let mut pings = 0;
    while let Ok(message) =
        tokio::time::timeout(until - Instant::now().min(until), alive.next()).await
    {
        assert!(matches!(message, Some(Ok(Message::Ping(_)))), "{message:?}");
        pings += 1;
    }
    assert!(pings >= 5, "the server pings every 100 ms: {pings}");
    subscribe(&mut alive, "s", "test.one").await;
    assert_eq!(expect_json(&mut alive).await["type"], "subscribed");
    harness.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn application_shutdown_closes_every_client_in_order() {
    let harness = Harness::start(Harness::fast());
    let addr = harness.addr;
    let mut first = harness.connect().await;
    let mut second = harness.connect().await;
    subscribe(&mut first, "a", "system.status").await;
    assert_eq!(expect_json(&mut first).await["type"], "subscribed");
    eventually("two clients", || harness.stats().clients_connected == 2).await;

    let hub = harness.context.hub().clone();
    let shutdown = harness.shutdown.clone();
    let started = Instant::now();
    let stopping = tokio::spawn(async move {
        harness.stop().await;
    });

    // Both clients receive the close frame with 1001 and answer it.
    for ws in [&mut first, &mut second] {
        assert_eq!(close_code(ws).await, Some(1001));
    }
    within(stopping).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(60));
    assert!(shutdown.is_triggered());
    assert_eq!(hub.stats().clients_connected, 0);
    assert!(TcpStream::connect(addr).await.is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_ignores_the_close_does_not_hold_the_shutdown_forever() {
    let harness = Harness::start(WsLimits {
        close_timeout: Duration::from_millis(300),
        ..Harness::fast()
    });
    let _silent = raw_websocket(harness.addr).await;
    eventually("the client", || harness.stats().clients_connected == 1).await;
    let hub = harness.context.hub().clone();
    let started = Instant::now();
    harness.stop().await;
    assert!(started.elapsed() < Duration::from_secs(60));
    assert_eq!(hub.stats().clients_connected, 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn state_channels_give_a_slow_client_the_newest_value() {
    let harness = Harness::start(WsLimits {
        queue_capacity: 4,
        ..Harness::fast()
    });
    let mut ws = harness.connect().await;
    subscribe(&mut ws, "s", "test.state").await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    // Many values arrive while the client does not read.
    for value in 0..50 {
        harness.publish("test.state", &value.to_string());
    }
    // It reads later and sees the current state; the loss is stated in `dropped`.
    loop {
        let event = expect_json(&mut ws).await;
        if event["data"] == 49 {
            break;
        }
    }
    assert!(harness.stats().dropped_replaced + harness.stats().dropped_queue_full <= 49);
    harness.stop().await;
}

// ---- Samples shared with the frontend client tests -------------------------------------------

/// Request identifier and time written in the samples.
const SAMPLE_REQUEST_ID: &str = "01JC9W4M7Q2V8X1N3K5T6Y0ZAB";
const SAMPLE_TIME: &str = "2026-11-10T14:03:07.120Z";

struct FixedClock(Duration);

impl Clock for FixedClock {
    fn uptime(&self) -> Duration {
        self.0
    }
}

fn verify_sample(name: &str, actual: &Value) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api")
        .join(name);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(actual).unwrap();
        text.push('\n');
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
    });
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(actual, &expected, "sample {name} is out of date");
}

/// The message with the values that change from run to run replaced by the ones of the samples.
fn normalized(mut message: Value) -> Value {
    if message["type"] == "event" {
        message["time"] = Value::String(SAMPLE_TIME.to_owned());
    }
    if message["type"] == "error" {
        assert_eq!(message["error"]["requestId"].as_str().unwrap().len(), 26);
        message["error"]["requestId"] = Value::String(SAMPLE_REQUEST_ID.to_owned());
    }
    message
}

#[tokio::test(flavor = "multi_thread")]
async fn the_messages_match_the_samples_the_frontend_tests_read() {
    let harness = Harness::start_with(Harness::fast(), |context| {
        context.with_clock(Arc::new(FixedClock(Duration::from_millis(3_725_900))))
    });
    // The state is the one of a running system since a fixed moment.
    let since = UNIX_EPOCH + Duration::from_millis(1_794_319_387_120);
    harness.context.status().set(StandardState::Running, since);
    // The publisher republishes a moment after the change; a snapshot taken before that still holds
    // the state it started with. Wait, on a connection of its own, until the channel shows the
    // state set above, so the connection of the samples starts from it.
    let mut probe = harness.connect().await;
    send_json(
        &mut probe,
        serde_json::json!({"type":"subscribe","id":"probe","channel":"system.status"}),
    )
    .await;
    loop {
        let message = expect_json(&mut probe).await;
        if message["type"] == "event" && message["data"]["state"]["since"] == SAMPLE_TIME {
            break;
        }
    }
    drop(probe);
    let mut ws = harness.connect().await;

    // Client -> server: the samples are what a client sends, and the server accepts them.
    let subscribe_sample =
        serde_json::json!({"type":"subscribe","id":"c1","channel":"system.status"});
    verify_sample("ws-client-subscribe.json", &subscribe_sample);
    send_json(&mut ws, subscribe_sample).await;
    let subscribed = expect_json(&mut ws).await;
    verify_sample("ws-subscribed.json", &normalized(subscribed));
    let event = expect_json(&mut ws).await;
    assert_eq!(event["seq"], 1);
    verify_sample("ws-event-system-status.json", &normalized(event));

    send_json(
        &mut ws,
        serde_json::json!({"type":"subscribe","id":"c2","channel":"no.such"}),
    )
    .await;
    // Events may arrive between the answers; the error is the one for c2.
    let mut unknown = expect_json(&mut ws).await;
    while unknown["type"] != "error" {
        unknown = expect_json(&mut ws).await;
    }
    verify_sample("ws-error-unknown-channel.json", &normalized(unknown));

    send_json(
        &mut ws,
        serde_json::json!({"type":"subscribe","id":"c3","channel":"Bad Name"}),
    )
    .await;
    let mut malformed = expect_json(&mut ws).await;
    while malformed["type"] != "error" {
        malformed = expect_json(&mut ws).await;
    }
    verify_sample("ws-error-malformed-message.json", &normalized(malformed));

    let unsubscribe_sample =
        serde_json::json!({"type":"unsubscribe","id":"c4","channel":"system.status"});
    verify_sample("ws-client-unsubscribe.json", &unsubscribe_sample);
    send_json(&mut ws, unsubscribe_sample).await;
    let mut unsubscribed = expect_json(&mut ws).await;
    while unsubscribed["type"] != "unsubscribed" {
        unsubscribed = expect_json(&mut ws).await;
    }
    verify_sample("ws-unsubscribed.json", &normalized(unsubscribed));
    harness.stop().await;
}

/// A constellation source that counts the frames asked of it; each answer is a new frame, or no
/// pipeline once `running` is cleared.
struct CountingConstellation {
    asked: std::sync::atomic::AtomicUsize,
    running: std::sync::atomic::AtomicBool,
}

impl swr_api::ConstellationSource for CountingConstellation {
    fn latest(&self) -> Option<Arc<swr_api::ConstellationFrame>> {
        use std::sync::atomic::Ordering;
        self.asked.fetch_add(1, Ordering::SeqCst);
        self.running.load(Ordering::SeqCst).then(|| {
            Arc::new(swr_api::ConstellationFrame {
                instance: "goes-east".to_owned(),
                time: SystemTime::now(),
                locked: Some(true),
                mer_db: Some(14.2),
                modulation: "bpsk",
                points: vec![swr_core::Cf32::new(1.0, 0.1); 2_000],
            })
        })
    }
}

/// The next text message, raw; pings and pongs are skipped.
async fn next_text(ws: &mut Ws) -> Option<String> {
    loop {
        match within(ws.next()).await {
            Some(Ok(Message::Text(text))) => return Some(text.to_string()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_constellation_channel_is_rate_limited_bounded_and_silent_without_subscribers() {
    use std::sync::atomic::Ordering;
    let source = Arc::new(CountingConstellation {
        asked: std::sync::atomic::AtomicUsize::new(0),
        running: std::sync::atomic::AtomicBool::new(true),
    });
    let shared: Arc<dyn swr_api::ConstellationSource> = source.clone();
    let harness = Harness::start_with(Harness::fast(), move |c| c.with_constellation(shared));
    // No subscriber: the source is never asked, so the demodulator copies nothing.
    tokio::time::sleep(Duration::from_millis(700)).await;
    assert_eq!(source.asked.load(Ordering::SeqCst), 0);

    let mut ws = harness.connect().await;
    subscribe(&mut ws, "c1", swr_api::CONSTELLATION_CHANNEL).await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    let start = Instant::now();
    let mut times = Vec::new();
    while start.elapsed() < Duration::from_millis(1_500) {
        let text = next_text(&mut ws).await.unwrap();
        assert!(
            text.len() < swr_api::CONSTELLATION_MAX_MESSAGE_BYTES,
            "{}",
            text.len()
        );
        let event: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(event["channel"], swr_api::CONSTELLATION_CHANNEL);
        assert_eq!(event["data"]["instance"], "goes-east");
        assert_eq!(event["data"]["count"], swr_api::CONSTELLATION_MAX_POINTS);
        assert_eq!(event["data"]["merDb"], 14.2);
        times.push(Instant::now());
    }
    // One message at most every 200 ms: at most 8 in 1.5 s, and the channel does flow.
    assert!((3..=9).contains(&times.len()), "{}", times.len());
    let span = times.last().unwrap().duration_since(times[0]);
    let gaps = u32::try_from(times.len() - 1).unwrap();
    assert!(span / gaps >= Duration::from_millis(150), "{span:?}");

    // The pipeline stops: one message says so, then nothing while nothing changes.
    source.running.store(false, Ordering::SeqCst);
    let mut idle = None;
    for _ in 0..5 {
        let event: Value = serde_json::from_str(&next_text(&mut ws).await.unwrap()).unwrap();
        if event["data"]["instance"].is_null() {
            idle = Some(event);
            break;
        }
    }
    let idle = idle.expect("the message without a pipeline");
    assert_eq!(idle["data"]["count"], 0);
    let quiet = tokio::time::timeout(Duration::from_millis(600), async {
        loop {
            match ws.next().await {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
                other => return other,
            }
        }
    })
    .await;
    assert!(quiet.is_err(), "no repeat of an unchanged state");

    // Unsubscribed: the source is no longer asked.
    send_json(
        &mut ws,
        serde_json::json!({"type":"unsubscribe","id":"u1","channel":swr_api::CONSTELLATION_CHANNEL}),
    )
    .await;
    assert_eq!(expect_json(&mut ws).await["type"], "unsubscribed");
    tokio::time::sleep(Duration::from_millis(300)).await;
    let asked = source.asked.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(source.asked.load(Ordering::SeqCst), asked);
    harness.stop().await;
}

/// A chain source that counts the reads; the packets stage shows `count`.
struct CountingChain {
    asked: std::sync::atomic::AtomicUsize,
    count: std::sync::atomic::AtomicU64,
}

impl swr_api::ChainSource for CountingChain {
    fn chains(&self) -> Vec<swr_api::InstanceChain> {
        use std::sync::atomic::Ordering;
        use swr_pipeline::{Chain, ChainReason, ChainStage, ChainStageId, ChainState};
        self.asked.fetch_add(1, Ordering::SeqCst);
        let n = self.count.load(Ordering::SeqCst);
        vec![swr_api::InstanceChain {
            instance: "goes-east".to_owned(),
            chain: Chain {
                pipeline: "goes-hrit-reception".to_owned(),
                run: Some(1),
                running: true,
                stages: vec![ChainStage {
                    stage: ChainStageId::Packets,
                    state: ChainState::Counting,
                    unit: "packets",
                    input: Some(n + 1),
                    output: Some(n),
                    out_derived: false,
                    lost: Some(vec![ChainReason {
                        reason: "sequence_gap",
                        count: 1,
                    }]),
                    dropped: None,
                    pending: Some(0),
                    produced: None,
                    events: Vec::new(),
                }],
            },
        }]
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_chain_channel_is_silent_without_subscribers_and_sends_changes_at_most_once_a_second() {
    use std::sync::atomic::Ordering;
    let source = Arc::new(CountingChain {
        asked: std::sync::atomic::AtomicUsize::new(0),
        count: std::sync::atomic::AtomicU64::new(10),
    });
    let shared: Arc<dyn swr_api::ChainSource> = source.clone();
    let harness = Harness::start_with(Harness::fast(), move |c| c.with_chain(shared));
    // No subscriber: the counters are never read.
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert_eq!(source.asked.load(Ordering::SeqCst), 0);

    let mut ws = harness.connect().await;
    subscribe(&mut ws, "c1", swr_api::CHAIN_CHANNEL).await;
    assert_eq!(expect_json(&mut ws).await["type"], "subscribed");
    let first: Value = serde_json::from_str(&next_text(&mut ws).await.unwrap()).unwrap();
    assert_eq!(first["channel"], swr_api::CHAIN_CHANNEL);
    let stage = &first["data"]["instances"][0]["stages"][0];
    assert_eq!(first["data"]["instances"][0]["instance"], "goes-east");
    assert_eq!(
        (stage["in"].as_u64(), stage["out"].as_u64()),
        (Some(11), Some(10))
    );
    assert_eq!(stage["lost"][0]["reason"], "sequence_gap");
    assert_eq!(stage["dropped"], Value::Null);

    // An unchanged chain is not sent again; a change arrives, later than one second after the
    // previous message.
    let quiet = tokio::time::timeout(Duration::from_millis(1_500), next_text(&mut ws)).await;
    assert!(quiet.is_err(), "no repeat of an unchanged chain");
    let changed = Instant::now();
    source.count.store(25, Ordering::SeqCst);
    let second: Value = serde_json::from_str(&next_text(&mut ws).await.unwrap()).unwrap();
    assert_eq!(second["data"]["instances"][0]["stages"][0]["out"], 25);
    assert!(changed.elapsed() <= Duration::from_millis(1_300));

    // Unsubscribed: the source is no longer read.
    send_json(
        &mut ws,
        serde_json::json!({"type":"unsubscribe","id":"u1","channel":swr_api::CHAIN_CHANNEL}),
    )
    .await;
    assert_eq!(expect_json(&mut ws).await["type"], "unsubscribed");
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    let asked = source.asked.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1_300)).await;
    assert_eq!(source.asked.load(Ordering::SeqCst), asked);
    harness.stop().await;
}
