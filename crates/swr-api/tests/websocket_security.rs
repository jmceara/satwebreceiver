// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration tests of the security of the WebSocket endpoint (task 120) over real loopback
//! connections: the handshake with and without authentication, the closing of connections whose
//! session ends, the closed message set, the message rate, the connection limits per user and per
//! address, and the release of everything a connection held on every way it ends.

// Helpers outside `#[test]` functions may unwrap and panic.
#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, ApiLimits, ApiServer, Asset, AssetSource, CLOSE_SESSION_ENDED,
    CLOSE_SESSION_RENEWED, WsLimits, plan,
};
use swr_auth::{
    AuthOptions, Authenticator, ClientInfo, Clock, HashParams, Password, Role, SessionPolicy,
    SessionToken,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, PlatformInfo, Service, ShutdownSignal, StandardState,
    ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::{Error as WsClientError, Message};
use tokio_tungstenite::{WebSocketStream, client_async};

type Ws = WebSocketStream<TcpStream>;

const WAIT: Duration = Duration::from_secs(240);
const PASSWORD: &str = "correct horse battery";
const NEW_PASSWORD: &str = "another long passphrase";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};
const IDLE: Duration = Duration::from_mins(15);

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

/// Wall and monotonic clocks moved by the test.
struct ManualClock {
    state: Mutex<(SystemTime, Instant)>,
}

impl ManualClock {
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

/// A server on a free loopback port with an authentication service.
struct Station {
    server: Option<ApiServer>,
    addr: SocketAddr,
    context: ApiContext,
    auth: Authenticator,
    clock: Arc<ManualClock>,
    database: Database,
    threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Station {
    /// `admin`: whether an administrator exists, so that authentication is active.
    async fn start(admin: bool, ws: WsLimits) -> Self {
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
        let clock = Arc::new(ManualClock {
            state: Mutex::new((
                UNIX_EPOCH + Duration::from_secs(2_000_000_000),
                Instant::now(),
            )),
        });
        let auth = Authenticator::start_with_options(
            database.clone(),
            AuthOptions {
                sessions: SessionPolicy {
                    idle: IDLE,
                    lifetime: Duration::from_hours(24),
                    max_per_user: 16,
                },
                clock: clock.clone(),
                ..AuthOptions::new(FAST)
            },
            &threads,
        )
        .unwrap();
        if admin {
            auth.create_user("admin", Role::Admin, pw(PASSWORD))
                .await
                .unwrap();
        }
        auth.refresh().await.unwrap();
        let mut network = swr_config::Settings::default().network;
        network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
        network.port = 0;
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
        // Many handshakes in quick succession: the upgrade class of the rate limiter (task 121)
        // is tested in `rate_limit.rs`.
        .with_rate_limits(swr_api::RateLimits::disabled())
        .with_auth(auth.clone());
        let mut server = ApiServer::new(plan(&network), context.clone());
        server.start(ShutdownSignal::new()).unwrap();
        let addr = server.local_addr().unwrap();
        Self {
            server: Some(server),
            addr,
            context,
            auth,
            clock,
            database,
            threads,
            _dir: dir,
        }
    }

    /// Short timers, so that the session watch acts within a test.
    fn fast() -> WsLimits {
        WsLimits {
            session_check_interval: Duration::from_millis(50),
            status_interval: Duration::from_millis(100),
            ..WsLimits::default()
        }
    }

    async fn stop(mut self) {
        let mut server = self.server.take().unwrap();
        tokio::task::spawn_blocking(move || server.stop())
            .await
            .unwrap();
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }

    fn stats(&self) -> swr_api::WsStats {
        self.context.hub().stats()
    }

    fn origin(&self) -> String {
        format!("http://{}", self.addr)
    }

    async fn sign_in(&self, name: &str, password: &str) -> SessionToken {
        self.auth
            .sign_in(name, pw(password), &client())
            .await
            .unwrap()
            .token
    }

    async fn connect(&self, token: Option<&SessionToken>) -> Ws {
        let origin = self.origin();
        try_connect(self.addr, Some(&origin), token).await.unwrap()
    }
}

fn pw(text: &str) -> Password {
    Password::new(text.into())
}

fn client() -> ClientInfo {
    ClientInfo {
        address: "127.0.0.1".to_owned(),
        user_agent: "test".to_owned(),
    }
}

async fn try_connect(
    addr: SocketAddr,
    origin: Option<&str>,
    token: Option<&SessionToken>,
) -> Result<Ws, WsClientError> {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    if let Some(origin) = origin {
        request
            .headers_mut()
            .insert("Origin", origin.parse().unwrap());
    }
    if let Some(token) = token {
        request.headers_mut().insert(
            "Cookie",
            format!("{}={}", swr_api::SESSION_COOKIE, token.expose())
                .parse()
                .unwrap(),
        );
    }
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request, stream).await.map(|(ws, _)| ws)
}

/// The HTTP status of a refused handshake.
fn refused_status(result: Result<Ws, WsClientError>) -> u16 {
    match result {
        Err(WsClientError::Http(response)) => response.status().as_u16(),
        Ok(_) => panic!("the handshake was accepted"),
        Err(other) => panic!("unexpected error: {other}"),
    }
}

async fn within<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(WAIT, future).await.expect("timed out")
}

async fn send_json(ws: &mut Ws, value: &Value) {
    within(ws.send(Message::text(value.to_string())))
        .await
        .unwrap();
}

/// The next text message as JSON; pings and pongs are skipped. `None` when the stream ended.
async fn next_json(ws: &mut Ws) -> Option<Value> {
    loop {
        match within(ws.next()).await {
            Some(Ok(Message::Text(text))) => return Some(serde_json::from_str(&text).unwrap()),
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {}
            _ => return None,
        }
    }
}

/// Reads until the close frame and returns its code; text messages before it are skipped. The
/// stream is then read to its end, which sends the answer to the close frame.
async fn close_code(ws: &mut Ws) -> Option<u16> {
    loop {
        match within(ws.next()).await {
            Some(Ok(Message::Close(Some(CloseFrame { code, .. })))) => {
                while let Some(Ok(_)) = within(ws.next()).await {}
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
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Subscribes to `system.status` and checks the answer (subscribed, or already subscribed): the
/// connection is usable.
async fn usable(ws: &mut Ws) {
    send_json(
        ws,
        &json!({"type":"subscribe","id":"u","channel":"system.status"}),
    )
    .await;
    loop {
        let message = next_json(ws).await.expect("an answer");
        if message["type"] == "subscribed"
            || message["error"]["code"] == "api.ws_already_subscribed"
        {
            return;
        }
        assert_eq!(message["type"], "event", "{message}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_handshake_needs_a_valid_session_and_an_allowed_origin_while_authentication_is_active()
{
    let station = Station::start(true, Station::fast()).await;
    let origin = station.origin();
    let addr = station.addr;
    let token = station.sign_in("admin", PASSWORD).await;

    // No session, an unknown token, and an expired session: 401 before the upgrade.
    assert_eq!(
        refused_status(try_connect(addr, Some(&origin), None).await),
        401
    );
    let unknown = SessionToken::generate().unwrap();
    assert_eq!(
        refused_status(try_connect(addr, Some(&origin), Some(&unknown)).await),
        401
    );
    // A foreign or missing origin: 403, whatever the session.
    assert_eq!(
        refused_status(try_connect(addr, Some("http://evil.example"), Some(&token)).await),
        403
    );
    assert_eq!(
        refused_status(try_connect(addr, None, Some(&token)).await),
        403
    );
    // Valid.
    let mut ws = station.connect(Some(&token)).await;
    usable(&mut ws).await;
    drop(ws);

    let stale = station.sign_in("admin", PASSWORD).await;
    station.clock.advance(IDLE);
    assert_eq!(
        refused_status(try_connect(addr, Some(&origin), Some(&stale)).await),
        401,
        "an expired session"
    );
    assert_eq!(
        station.stats().connections_accepted,
        1,
        "nothing refused was admitted"
    );
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn without_authentication_the_handshake_needs_only_an_allowed_origin() {
    let station = Station::start(false, Station::fast()).await;
    let origin = station.origin();
    let mut ws = station.connect(None).await;
    usable(&mut ws).await;
    assert_eq!(
        refused_status(try_connect(station.addr, Some("http://evil.example"), None).await),
        403
    );
    assert_eq!(
        refused_status(try_connect(station.addr, None, None).await),
        403
    );
    let _ = origin;
    drop(ws);
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_connection_closes_when_its_session_ends() {
    let station = Station::start(true, Station::fast()).await;
    let operator = station
        .auth
        .create_user("operator1", Role::Operator, pw(PASSWORD))
        .await
        .unwrap();
    let viewer = station
        .auth
        .create_user("viewer1", Role::Viewer, pw(PASSWORD))
        .await
        .unwrap();
    let bound = Duration::from_secs(2);

    // Sign-out: that session's connection only.
    let one = station.sign_in("admin", PASSWORD).await;
    let two = station.sign_in("admin", PASSWORD).await;
    let mut first = station.connect(Some(&one)).await;
    let mut second = station.connect(Some(&two)).await;
    usable(&mut first).await;
    usable(&mut second).await;
    let started = Instant::now();
    station.auth.sign_out(&one).await.unwrap();
    assert_eq!(close_code(&mut first).await, Some(CLOSE_SESSION_ENDED));
    assert!(started.elapsed() < bound, "{:?}", started.elapsed());
    usable(&mut second).await;

    // The user disabled.
    let op = station.sign_in("operator1", PASSWORD).await;
    let mut ws = station.connect(Some(&op)).await;
    usable(&mut ws).await;
    station.auth.set_enabled(operator.id, false).await.unwrap();
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_SESSION_ENDED));

    // A role change.
    let view = station.sign_in("viewer1", PASSWORD).await;
    let mut ws = station.connect(Some(&view)).await;
    usable(&mut ws).await;
    station
        .auth
        .set_role(viewer.id, Role::Operator)
        .await
        .unwrap();
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_SESSION_ENDED));

    // The own password change renews the session: the client reconnects with the new cookie.
    let renewed = station
        .auth
        .change_password(&two, pw(PASSWORD), pw(NEW_PASSWORD), &client())
        .await
        .unwrap();
    assert_eq!(close_code(&mut second).await, Some(CLOSE_SESSION_RENEWED));
    let mut again = station.connect(Some(&renewed.token)).await;
    usable(&mut again).await;

    // Expiry of an idle session, found by the periodic check.
    let idle = station.sign_in("admin", NEW_PASSWORD).await;
    let mut ws = station.connect(Some(&idle)).await;
    usable(&mut ws).await;
    station.clock.advance(IDLE);
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_SESSION_ENDED));

    // The renewed session was idle as long: its connection closed with the same expiry.
    assert_eq!(close_code(&mut again).await, Some(CLOSE_SESSION_ENDED));
    eventually("the closes to be counted", || {
        station.stats().closed_session_ended == 6
    })
    .await;
    eventually("every client gone", || {
        station.stats().clients_connected == 0
    })
    .await;
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_without_a_session_close_once_authentication_becomes_active() {
    let station = Station::start(false, Station::fast()).await;
    let mut ws = station.connect(None).await;
    usable(&mut ws).await;
    station
        .auth
        .create_user("admin", Role::Admin, pw(PASSWORD))
        .await
        .unwrap();
    assert!(station.auth.refresh().await.unwrap());
    assert_eq!(close_code(&mut ws).await, Some(CLOSE_SESSION_ENDED));
    assert_eq!(
        refused_status(try_connect(station.addr, Some(&station.origin()), None).await),
        401
    );
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn unknown_fields_are_refused_and_counted_as_violations() {
    let station = Station::start(false, Station::fast()).await;
    let mut ws = station.connect(None).await;
    send_json(
        &mut ws,
        &json!({"type":"subscribe","id":"x","channel":"system.status","token":"secret-value"}),
    )
    .await;
    let error = next_json(&mut ws).await.unwrap();
    assert_eq!(error["type"], "error");
    assert_eq!(error["id"], "x");
    assert_eq!(error["error"]["code"], "api.ws_unknown_field");
    assert!(
        !error.to_string().contains("secret-value"),
        "the input is never echoed"
    );
    // The counter may be raised after the answer is sent: wait for it instead of reading at once.
    eventually("the violation to be counted", || {
        station.stats().invalid_messages == 1
    })
    .await;
    usable(&mut ws).await;
    assert_eq!(station.stats().invalid_messages, 1);
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_flood_is_throttled_then_closed_and_other_clients_keep_their_rate() {
    let station = Station::start(
        false,
        WsLimits {
            messages_per_second: 5,
            message_burst: 10,
            ..Station::fast()
        },
    )
    .await;
    let mut calm = station.connect(None).await;
    usable(&mut calm).await;
    let mut flood = station.connect(None).await;
    // Valid requests, far faster than the rate.
    for n in 0..40 {
        let request = json!({"type":"unsubscribe","id":format!("f{n}"),"channel":"system.status"});
        if flood
            .send(Message::text(request.to_string()))
            .await
            .is_err()
        {
            break;
        }
    }
    let mut rate_limited = 0;
    let code = loop {
        match within(flood.next()).await {
            Some(Ok(Message::Text(text))) => {
                let message: Value = serde_json::from_str(&text).unwrap();
                if message["error"]["code"] == "api.ws_rate_limited" {
                    rate_limited += 1;
                }
            }
            Some(Ok(Message::Close(frame))) => break frame.map(|f| u16::from(f.code)),
            Some(Ok(_)) => {}
            Some(Err(_)) | None => break None,
        }
    };
    assert_eq!(code, Some(1008));
    assert!(rate_limited >= 4, "{rate_limited}");
    assert!(station.stats().rate_limited_messages >= 5);
    assert_eq!(station.stats().closed_policy_violation, 1);
    // The calm client still receives `system.status` at its period.
    let started = Instant::now();
    let mut events = 0;
    while events < 3 {
        if next_json(&mut calm).await.unwrap()["type"] == "event" {
            events += 1;
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_connections_of_one_user_are_bounded_without_disturbing_the_others() {
    let station = Station::start(
        true,
        WsLimits {
            max_connections_per_user: 2,
            ..Station::fast()
        },
    )
    .await;
    station
        .auth
        .create_user("viewer1", Role::Viewer, pw(PASSWORD))
        .await
        .unwrap();
    let a = station.sign_in("admin", PASSWORD).await;
    let b = station.sign_in("admin", PASSWORD).await;
    let mut first = station.connect(Some(&a)).await;
    let mut second = station.connect(Some(&b)).await;
    usable(&mut first).await;
    let origin = station.origin();
    assert_eq!(
        refused_status(try_connect(station.addr, Some(&origin), Some(&a)).await),
        503,
        "the same user, another connection"
    );
    let v = station.sign_in("viewer1", PASSWORD).await;
    let mut other = station.connect(Some(&v)).await;
    usable(&mut other).await;
    usable(&mut second).await;
    usable(&mut first).await;
    assert_eq!(station.stats().refused_user_limit, 1);
    drop(first);
    eventually("a place to free", || station.stats().clients_connected == 2).await;
    let mut third = station.connect(Some(&a)).await;
    usable(&mut third).await;
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_connections_from_one_address_are_bounded() {
    let station = Station::start(
        false,
        WsLimits {
            max_connections_per_address: 3,
            ..Station::fast()
        },
    )
    .await;
    let mut open = Vec::new();
    for _ in 0..3 {
        open.push(station.connect(None).await);
    }
    assert_eq!(
        refused_status(try_connect(station.addr, Some(&station.origin()), None).await),
        503
    );
    assert_eq!(station.stats().refused_address_limit, 1);
    for ws in &mut open {
        usable(ws).await;
    }
    open.pop();
    eventually("a place to free", || station.stats().clients_connected == 2).await;
    open.push(station.connect(None).await);
    station.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn every_way_a_connection_ends_releases_what_it_held() {
    let station = Station::start(
        true,
        WsLimits {
            max_violations: 1,
            ..Station::fast()
        },
    )
    .await;
    let hub = station.context.hub().clone();
    let token = station.sign_in("admin", PASSWORD).await;
    let started = Instant::now();
    let cycles = 2_000;
    for n in 0..cycles {
        let mut ws = station.connect(Some(&token)).await;
        usable(&mut ws).await;
        match n % 4 {
            // The client closes.
            0 => {
                ws.close(None).await.unwrap();
                while let Some(Ok(_)) = within(ws.next()).await {}
            }
            // The client goes away without a close frame.
            1 => drop(ws),
            // An invalid message closes it (one violation allowed here).
            2 => {
                ws.send(Message::text("not json")).await.unwrap();
                assert_eq!(close_code(&mut ws).await, Some(1008));
            }
            // A binary frame, refused, closes it the same way.
            _ => {
                ws.send(Message::binary(vec![1, 2, 3])).await.unwrap();
                assert_eq!(close_code(&mut ws).await, Some(1008));
            }
        }
        // The server sees some ends a moment later (an abrupt drop): wait for the release.
        eventually("the release of the connection", || {
            hub.stats().clients_connected == 0
        })
        .await;
    }
    // The session end path, fewer times: each needs a new session.
    for _ in 0..50 {
        let session = station.sign_in("admin", PASSWORD).await;
        let mut ws = station.connect(Some(&session)).await;
        usable(&mut ws).await;
        station.auth.sign_out(&session).await.unwrap();
        assert_eq!(close_code(&mut ws).await, Some(CLOSE_SESSION_ENDED));
    }
    eventually("every client to be released", || {
        hub.stats().clients_connected == 0
    })
    .await;
    assert_eq!(hub.subscribers("system.status"), 0);
    let stats = hub.stats();
    assert_eq!(stats.connections_accepted, cycles + 50);
    assert_eq!(stats.closed_policy_violation, cycles / 2);
    assert_eq!(stats.closed_session_ended, 50);
    // Admission still works at the limits: nothing leaked a place.
    let mut held = Vec::new();
    for _ in 0..hub.limits().max_connections_per_user {
        held.push(station.connect(Some(&token)).await);
    }
    assert_eq!(hub.stats().clients_connected, 8);
    drop(held);
    eventually("the last clients to be released", || {
        hub.stats().clients_connected == 0
    })
    .await;
    println!("{} cycles in {:?}", cycles + 50, started.elapsed());
    station.stop().await;
}
