// SPDX-License-Identifier: GPL-3.0-or-later

//! Network hardening (task 124), over real sockets and through the router: the listening policy of
//! ADR-031, native HTTPS with a generated certificate and with the operator's files, the redirect
//! listener, the security headers, the trusted reverse proxies (forwarded headers honored from
//! them and ignored from anyone else), the `Origin` and `Host` rules behind a proxy that terminates
//! HTTPS, the session cookie over HTTPS and the WebSocket through a proxy and over TLS.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::format_push_string, clippy::large_types_passed_by_value)]

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_SESSION_PATH, AUTH_SIGN_IN_PATH, AUTH_SIGN_OUT_PATH, AccessPolicy, ApiContext, ApiLimits,
    ApiServer, Asset, AssetSource, CERTIFICATE_AUTHORITY_PATH, CERTIFICATE_PATH, SystemStatus,
    default_names, plan, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_config::{HttpsMode, Network, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, ServerName};
use tokio_rustls::rustls::version::{TLS12, TLS13};
use tokio_rustls::rustls::{ClientConfig, RootCertStore, SupportedProtocolVersion};
use tokio_tungstenite::client_async;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};
const WAIT: Duration = Duration::from_secs(240);

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context(access: AccessPolicy) -> ApiContext {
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
        access,
        EventBus::new(),
    )
}

fn loopback_network() -> Network {
    let mut network = Settings::default().network;
    network.listen_address = "127.0.0.1".parse().unwrap();
    network.port = 0;
    network
}

// ---- A real server -------------------------------------------------------------------------

struct Running {
    server: Option<ApiServer>,
    addr: SocketAddr,
    redirect: Option<SocketAddr>,
    phone: Option<SocketAddr>,
    authority_pem: Option<String>,
    shutdown: ShutdownSignal,
    dir: tempfile::TempDir,
}

impl Running {
    fn start(configure: impl FnOnce(&mut Network, &Path)) -> Result<Self, String> {
        Self::start_limited(configure, ApiLimits::default())
    }

    fn start_limited(
        configure: impl FnOnce(&mut Network, &Path),
        limits: ApiLimits,
    ) -> Result<Self, String> {
        let dir = tempfile::tempdir().unwrap();
        let mut network = loopback_network();
        configure(&mut network, dir.path());
        let mut plan = plan(&network);
        plan.prepare_tls(
            &dir.path().join("tls"),
            default_names(network.listen_address, &network.allowed_hosts),
        )
        .map_err(|e| e.to_string())?;
        plan.prepare_phone_tls(
            &dir.path().join("tls"),
            default_names(network.listen_address, &network.allowed_hosts),
        )
        .map_err(|e| e.to_string())?;
        let authority_pem = plan
            .tls()
            .or(plan.phone_tls())
            .and_then(|tls| tls.authority_pem().map(str::to_owned));
        let mut context = context(plan.access().clone()).with_limits(limits);
        if let Some(tls) = plan.tls() {
            context = context.with_certificate(tls.clone());
        }
        let mut server = ApiServer::new(plan, context);
        let shutdown = ShutdownSignal::new();
        server.start(shutdown.clone()).map_err(|e| e.to_string())?;
        Ok(Self {
            addr: server.local_addr().unwrap(),
            redirect: server.redirect_addr(),
            phone: server.phone_addr(),
            server: Some(server),
            authority_pem,
            shutdown,
            dir,
        })
    }

    async fn stop(mut self) {
        let mut server = self.server.take().unwrap();
        tokio::task::spawn_blocking(move || server.stop())
            .await
            .unwrap();
        let _ = &self.shutdown;
        let _ = &self.dir;
    }
}

struct Response {
    status: u16,
    headers: HashMap<String, String>,
    body: String,
}

impl Response {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

fn parse(raw: &[u8]) -> Response {
    let text = String::from_utf8_lossy(raw).into_owned();
    let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|code| code.parse().ok())
        .unwrap_or(0);
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    Response {
        status,
        headers,
        body: body.to_owned(),
    }
}

fn request_text(method: &str, path: &str, host: &str, extra: &[(&str, &str)]) -> String {
    let mut text = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n");
    for (name, value) in extra {
        text.push_str(&format!("{name}: {value}\r\n"));
    }
    text.push_str("\r\n");
    text
}

async fn read_all<S: AsyncReadExt + Unpin>(stream: &mut S) -> Vec<u8> {
    let mut data = Vec::new();
    let mut buffer = [0_u8; 4096];
    loop {
        match tokio::time::timeout(WAIT, stream.read(&mut buffer)).await {
            Ok(Ok(0) | Err(_)) | Err(_) => break,
            Ok(Ok(read)) => data.extend_from_slice(&buffer[..read]),
        }
    }
    data
}

async fn http(addr: SocketAddr, text: &str) -> Response {
    let mut stream = TcpStream::connect(addr).await.unwrap();
    stream.write_all(text.as_bytes()).await.unwrap();
    parse(&read_all(&mut stream).await)
}

fn client_config(
    authority_pem: &str,
    versions: &[&'static SupportedProtocolVersion],
) -> ClientConfig {
    let mut roots = RootCertStore::empty();
    for der in CertificateDer::pem_slice_iter(authority_pem.as_bytes()) {
        roots.add(der.unwrap()).unwrap();
    }
    ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_protocol_versions(versions)
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth()
}

async fn tls_stream(
    addr: SocketAddr,
    authority_pem: &str,
    versions: &[&'static SupportedProtocolVersion],
    name: &str,
) -> tokio_rustls::client::TlsStream<TcpStream> {
    let connector = TlsConnector::from(Arc::new(client_config(authority_pem, versions)));
    let tcp = TcpStream::connect(addr).await.unwrap();
    let name = ServerName::try_from(name.to_owned()).unwrap();
    tokio::time::timeout(WAIT, connector.connect(name, tcp))
        .await
        .expect("handshake timed out")
        .expect("handshake failed")
}

async fn https(running: &Running, text: &str) -> Response {
    let pem = running.authority_pem.as_deref().unwrap();
    let mut stream = tls_stream(running.addr, pem, &[&TLS13, &TLS12], "localhost").await;
    stream.write_all(text.as_bytes()).await.unwrap();
    parse(&read_all(&mut stream).await)
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Starts with a second listener on a free port. A port found free can be taken by another process
/// before the station binds it, and the station then starts without it: another port is tried.
fn start_with_port(
    start: impl Fn(u16) -> Running,
    bound: impl Fn(&Running) -> bool,
) -> (Running, u16) {
    loop {
        let port = free_port();
        let running = start(port);
        if bound(&running) {
            return (running, port);
        }
    }
}

// ---- Listening policy (ADR-031) ---------------------------------------------------------------

#[tokio::test]
async fn the_default_network_listens_on_every_interface_and_starts_without_any_administrator() {
    let mut network = Settings::default().network;
    network.port = 0;
    assert!(network.listen_address.is_unspecified());
    let plan = plan(&network);
    assert!(plan.remote());
    assert_eq!(plan.https(), HttpsMode::Off);
    let mut server = ApiServer::new(plan.clone(), context(plan.access().clone()));
    server.start(ShutdownSignal::new()).unwrap();
    let addr = server.local_addr().unwrap();
    assert!(addr.ip().is_unspecified(), "{addr}");
    let reply = http(
        SocketAddr::new("127.0.0.1".parse().unwrap(), addr.port()),
        &request_text("GET", "/api/v1/system/info", "127.0.0.1", &[]),
    )
    .await;
    assert_eq!(reply.status, 200, "{}", reply.body);
    tokio::task::spawn_blocking(move || server.stop())
        .await
        .unwrap();
}

#[tokio::test]
async fn https_that_is_configured_but_not_prepared_fails_the_start_instead_of_serving_plain_http() {
    let mut network = loopback_network();
    network.https = HttpsMode::Generated;
    let plan = plan(&network);
    let mut server = ApiServer::new(plan.clone(), context(plan.access().clone()));
    let error = server.start(ShutdownSignal::new()).unwrap_err();
    assert!(error.to_string().contains("certificate"), "{error}");
    assert!(server.local_addr().is_none());
}

#[tokio::test]
async fn an_unreadable_certificate_file_fails_the_start_with_a_clear_message() {
    let error = Running::start(|network, dir| {
        network.https = HttpsMode::Files;
        network.certificate_file = dir.join("absent.pem").to_string_lossy().into_owned();
        network.private_key_file = dir.join("absent-key.pem").to_string_lossy().into_owned();
    })
    .err()
    .unwrap();
    assert!(error.contains("absent.pem"), "{error}");
}

// ---- Native HTTPS ---------------------------------------------------------------------------------

#[tokio::test]
async fn a_generated_certificate_serves_https_over_tls_1_3_and_tls_1_2() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let pem = running.authority_pem.clone().unwrap();
    for versions in [&[&TLS13][..], &[&TLS12][..]] {
        let mut stream = tls_stream(running.addr, &pem, versions, "localhost").await;
        let (_, connection) = stream.get_ref();
        let negotiated = connection.protocol_version().unwrap();
        assert_eq!(negotiated, versions[0].version);
        stream
            .write_all(request_text("GET", "/api/v1/system/info", "localhost", &[]).as_bytes())
            .await
            .unwrap();
        let reply = parse(&read_all(&mut stream).await);
        assert_eq!(reply.status, 200, "{}", reply.body);
    }
    // The address is covered too: a phone opens the station by its address.
    let mut stream = tls_stream(running.addr, &pem, &[&TLS13], "127.0.0.1").await;
    stream
        .write_all(request_text("GET", "/api/v1/system/info", "127.0.0.1", &[]).as_bytes())
        .await
        .unwrap();
    assert_eq!(parse(&read_all(&mut stream).await).status, 200);
    running.stop().await;
}

#[tokio::test]
async fn https_answers_carry_the_security_headers_and_the_generated_certificate_no_hsts() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let reply = https(
        &running,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    for name in [
        "content-security-policy",
        "x-content-type-options",
        "referrer-policy",
        "x-frame-options",
        "cross-origin-opener-policy",
        "cross-origin-resource-policy",
        "permissions-policy",
    ] {
        assert!(reply.header(name).is_some(), "{name}");
    }
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    // A browser that remembered HSTS for a certificate the station later replaces could not be
    // let through: the generated certificate does not send it.
    assert_eq!(reply.header("strict-transport-security"), None);
    assert!(
        reply
            .headers
            .keys()
            .all(|name| !name.starts_with("access-control-"))
    );
    running.stop().await;
}

#[tokio::test]
async fn the_operators_certificate_files_are_served_with_hsts() {
    // The operator's files: the material the station generated stands in for them.
    let material = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let tls_dir: PathBuf = material.dir.path().join("tls");
    let pem = material.authority_pem.clone().unwrap();
    let certificate = tls_dir.join("server.pem");
    let key = tls_dir.join("server-key.pem");
    let operator = Running::start(|network, _| {
        network.https = HttpsMode::Files;
        network.certificate_file = certificate.to_string_lossy().into_owned();
        network.private_key_file = key.to_string_lossy().into_owned();
    })
    .unwrap();
    let mut stream = tls_stream(operator.addr, &pem, &[&TLS13], "localhost").await;
    stream
        .write_all(request_text("GET", "/api/v1/system/info", "localhost", &[]).as_bytes())
        .await
        .unwrap();
    let reply = parse(&read_all(&mut stream).await);
    assert_eq!(reply.status, 200);
    assert_eq!(
        reply.header("strict-transport-security"),
        Some("max-age=31536000")
    );
    operator.stop().await;
    material.stop().await;
}

#[tokio::test]
async fn the_certificate_resources_tell_the_fingerprints_and_serve_the_authority() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let reply = https(
        &running,
        &request_text("GET", CERTIFICATE_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["https"], "generated");
    assert_eq!(body["secure"], true);
    assert_eq!(body["authorityDownload"], true);
    let certificate = &body["certificate"];
    assert_eq!(certificate["source"], "generated");
    assert_eq!(certificate["fingerprintSha256"].as_str().unwrap().len(), 95);
    assert!(
        certificate["names"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n == "localhost")
    );
    let download = https(
        &running,
        &request_text("GET", CERTIFICATE_AUTHORITY_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(download.status, 200);
    assert_eq!(
        download.header("content-type"),
        Some("application/x-x509-ca-cert")
    );
    assert!(
        download
            .header("content-disposition")
            .unwrap()
            .contains(".crt"),
        "{:?}",
        download.header("content-disposition")
    );
    assert_eq!(
        download.body.trim(),
        running.authority_pem.as_deref().unwrap().trim()
    );
    // The fingerprint of the downloaded authority is the one the resource states.
    let der = CertificateDer::from_pem_slice(download.body.as_bytes()).unwrap();
    assert_eq!(
        swr_api::fingerprint(der.as_ref()),
        certificate["authorityFingerprintSha256"].as_str().unwrap()
    );
    running.stop().await;
}

#[tokio::test]
async fn without_native_https_the_certificate_resources_say_so() {
    let running = Running::start(|_, _| {}).unwrap();
    let reply = http(
        running.addr,
        &request_text("GET", CERTIFICATE_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    let body = reply.json();
    assert_eq!(body["https"], "off");
    assert_eq!(body["secure"], false);
    assert_eq!(body["certificate"], Value::Null);
    let download = http(
        running.addr,
        &request_text("GET", CERTIFICATE_AUTHORITY_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(download.status, 404);
    running.stop().await;
}

#[tokio::test]
async fn plain_http_sent_to_the_https_port_is_never_answered_and_the_server_goes_on() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let mut stream = TcpStream::connect(running.addr).await.unwrap();
    stream
        .write_all(request_text("GET", "/api/v1/system/info", "localhost", &[]).as_bytes())
        .await
        .unwrap();
    let answer = read_all(&mut stream).await;
    assert!(
        !String::from_utf8_lossy(&answer).contains("200 OK"),
        "{}",
        String::from_utf8_lossy(&answer)
    );
    // Garbage and a silent client do not stop the next connection from being served.
    let mut garbage = TcpStream::connect(running.addr).await.unwrap();
    garbage
        .write_all(&[0x16, 0x03, 0x01, 0xFF, 0xFF, 0x00])
        .await
        .unwrap();
    let _silent = TcpStream::connect(running.addr).await.unwrap();
    let reply = https(
        &running,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    running.stop().await;
}

#[tokio::test]
async fn over_https_the_origin_must_be_https() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let post = |origin: &str| {
        format!(
            "POST {AUTH_SIGN_OUT_PATH} HTTP/1.1\r\nHost: localhost\r\nOrigin: {origin}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
        )
    };
    let accepted = https(&running, &post("https://localhost")).await;
    assert_ne!(accepted.status, 403, "{}", accepted.body);
    let refused = https(&running, &post("http://localhost")).await;
    assert_eq!(refused.status, 403);
    assert_eq!(refused.json()["error"]["code"], "api.origin_not_allowed");
    running.stop().await;
}

#[tokio::test]
async fn the_websocket_works_over_tls_with_an_https_origin() {
    let running = Running::start(|network, _| network.https = HttpsMode::Generated).unwrap();
    let pem = running.authority_pem.clone().unwrap();
    let stream = tls_stream(running.addr, &pem, &[&TLS13], "localhost").await;
    let mut request = "wss://localhost/api/v1/ws".into_client_request().unwrap();
    request
        .headers_mut()
        .insert("Origin", "https://localhost".parse().unwrap());
    let (mut ws, _) = client_async(request, stream).await.unwrap();
    ws.close(None).await.unwrap();
    // A plain `http` origin is refused at the handshake of a secure connection.
    let stream = tls_stream(running.addr, &pem, &[&TLS13], "localhost").await;
    let mut request = "wss://localhost/api/v1/ws".into_client_request().unwrap();
    request
        .headers_mut()
        .insert("Origin", "http://localhost".parse().unwrap());
    assert!(client_async(request, stream).await.is_err());
    running.stop().await;
}

#[tokio::test]
async fn the_generated_certificate_is_kept_across_restarts() {
    let dir = tempfile::tempdir().unwrap();
    let fingerprints: Vec<String> = (0..2)
        .map(|_| {
            let mut network = loopback_network();
            network.https = HttpsMode::Generated;
            let mut plan = plan(&network);
            plan.prepare_tls(
                &dir.path().join("tls"),
                default_names(network.listen_address, &[]),
            )
            .unwrap();
            plan.tls().unwrap().info().fingerprint_sha256.clone()
        })
        .collect();
    assert_eq!(fingerprints[0], fingerprints[1]);
}

// ---- The redirect listener -------------------------------------------------------------------------

#[tokio::test]
async fn the_redirect_listener_sends_plain_requests_to_https_for_an_allowed_host_only() {
    let (running, port) = start_with_port(
        |port| {
            Running::start(|network, _| {
                network.https = HttpsMode::Generated;
                network.http_redirect_port = port;
                network.allowed_hosts = vec!["station.lan".to_owned()];
            })
            .unwrap()
        },
        |running| running.redirect.is_some(),
    );
    let redirect = running.redirect.unwrap();
    assert_eq!(redirect.port(), port);
    let https_port = running.addr.port();
    let reply = http(
        redirect,
        &request_text("GET", "/gallery?satellite=a&x=1", "station.lan:8080", &[]),
    )
    .await;
    assert_eq!(reply.status, 307);
    assert_eq!(
        reply.header("location"),
        Some(format!("https://station.lan:{https_port}/gallery?satellite=a&x=1").as_str())
    );
    assert_eq!(reply.header("cache-control"), Some("no-store"));
    let local = http(redirect, &request_text("GET", "/", "localhost", &[])).await;
    assert_eq!(
        local.header("location"),
        Some(format!("https://localhost:{https_port}/").as_str())
    );
    // An IP literal is allowed on a station that listens on an address; this one is loopback only.
    let ipv6 = http(redirect, &request_text("GET", "/", "[::1]:8080", &[])).await;
    assert_eq!(
        ipv6.header("location"),
        Some(format!("https://[::1]:{https_port}/").as_str())
    );
    // A name the station does not answer to is not redirected to: no open redirector.
    for host in [
        "evil.example",
        "evil.example:8080",
        "localhost.evil.example",
    ] {
        let refused = http(redirect, &request_text("GET", "/", host, &[])).await;
        assert_eq!(refused.status, 421, "{host}");
        assert_eq!(refused.header("location"), None, "{host}");
    }
    // It serves nothing else.
    let api = http(
        redirect,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    assert_eq!(api.status, 307);
    assert!(api.body.is_empty());
    running.stop().await;
}

#[tokio::test]
async fn a_redirect_port_that_is_taken_fails_the_whole_start() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = taken.local_addr().unwrap().port();
    let error = Running::start(|network, _| {
        network.https = HttpsMode::Generated;
        network.http_redirect_port = port;
    })
    .err()
    .unwrap();
    assert!(error.contains("already in use"), "{error}");
}

// ---- The HTTPS address for a phone (ADR-047) ---------------------------------------------------------

fn with_phone(port: u16) -> Running {
    Running::start(|network, _| {
        network.listen_address = "0.0.0.0".parse().unwrap();
        network.phone_https_port = port;
    })
    .unwrap()
}

#[tokio::test]
async fn a_phone_has_an_https_address_beside_the_plain_one_with_its_own_rules() {
    let (running, _) = start_with_port(with_phone, |running| running.phone.is_some());
    let phone = SocketAddr::from(([127, 0, 0, 1], running.phone.unwrap().port()));
    let plain = SocketAddr::from(([127, 0, 0, 1], running.addr.port()));
    let pem = running.authority_pem.clone().unwrap();
    let ask = async |text: String| {
        let mut stream = tls_stream(phone, &pem, &[&TLS13, &TLS12], "localhost").await;
        stream.write_all(text.as_bytes()).await.unwrap();
        parse(&read_all(&mut stream).await)
    };
    // The plain address stays plain and tells where the phone goes.
    let here = http(
        plain,
        &request_text("GET", CERTIFICATE_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(here.json()["https"], "off");
    assert_eq!(here.json()["secure"], false);
    assert_eq!(here.json()["phonePort"], phone.port());
    // Behind a reverse proxy the port is not at the address the browser has.
    let proxied = request_text(
        "GET",
        CERTIFICATE_PATH,
        "localhost",
        &[("X-Forwarded-For", "10.0.0.9")],
    );
    assert_eq!(http(plain, &proxied).await.json()["phonePort"], Value::Null);
    // The phone is on a secure connection, with the certificate of the station and no HSTS: HSTS
    // would close the plain address of the same host in that browser.
    let there = ask(request_text("GET", CERTIFICATE_PATH, "localhost", &[])).await;
    assert_eq!(there.json()["https"], "generated");
    assert_eq!(there.json()["secure"], true);
    assert_eq!(there.json()["authorityDownload"], true);
    assert_eq!(there.header("strict-transport-security"), None);
    // Each address accepts the origin of its own transport only, and the same hosts.
    let open = |origin: &str| {
        request_text(
            "POST",
            "/api/v1/antenna/alignment/phone",
            "localhost",
            &[("Origin", origin)],
        )
    };
    assert_eq!(ask(open("http://localhost")).await.status, 403);
    assert_ne!(ask(open("https://localhost")).await.status, 403);
    assert_eq!(http(plain, &open("https://localhost")).await.status, 403);
    let foreign = ask(request_text("GET", CERTIFICATE_PATH, "evil.example", &[])).await;
    assert_eq!(foreign.status, 421);
    running.stop().await;
}

#[tokio::test]
async fn a_phone_port_that_is_taken_does_not_stop_the_station() {
    let taken = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let running = with_phone(taken.local_addr().unwrap().port());
    assert_eq!(running.phone, None);
    let plain = SocketAddr::from(([127, 0, 0, 1], running.addr.port()));
    let here = http(
        plain,
        &request_text("GET", CERTIFICATE_PATH, "localhost", &[]),
    )
    .await;
    assert_eq!(here.status, 200);
    assert_eq!(here.json()["phonePort"], Value::Null);
    running.stop().await;
}

// ---- Trusted reverse proxies, through the router ------------------------------------------------------

fn proxy_policy(proxies: &[&str], hosts: &[&str]) -> AccessPolicy {
    let mut network = loopback_network();
    network.trusted_proxies = proxies.iter().map(|p| (*p).to_owned()).collect();
    network.allowed_hosts = hosts.iter().map(|h| (*h).to_owned()).collect();
    plan(&network).access().clone()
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

async fn fixture(access: AccessPolicy, with_admin: bool) -> Fixture {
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
        app: router(context(access).with_auth(auth.clone())),
        auth,
        database,
        threads,
        _dir: dir,
    }
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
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

    fn cookie(&self) -> Option<String> {
        self.headers
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap().to_owned())
    }
}

/// A request that arrives from `peer` with these headers; a body marks a JSON request.
async fn send(
    app: &Router,
    method: Method,
    path: &str,
    peer: &str,
    headers: &[(&str, &str)],
    body: Option<Value>,
) -> Reply {
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let mut request = match body {
        Some(body) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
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

const PROXY: &str = "127.0.0.1:41000";
const STRANGER: &str = "192.168.1.77:41000";

fn sign_in_body() -> Value {
    json!({"userName": "admin", "password": PASSWORD})
}

#[tokio::test]
async fn behind_a_trusted_proxy_that_reports_https_the_https_origin_is_accepted_and_hsts_is_sent() {
    let f = fixture(proxy_policy(&["127.0.0.1"], &["station.example"]), true).await;
    let behind = [
        ("host", "station.example"),
        ("origin", "https://station.example"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-for", "203.0.113.9"),
    ];
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        PROXY,
        &behind,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert_eq!(
        reply.headers["strict-transport-security"],
        "max-age=31536000"
    );
    // The session cookie follows the transport the browser used.
    let cookie = reply.cookie().unwrap();
    assert!(cookie.starts_with("__Host-swr_session="), "{cookie}");
    assert!(cookie.contains("; Secure"), "{cookie}");
    assert!(
        cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"),
        "{cookie}"
    );
    assert!(!cookie.contains("Domain"), "{cookie}");
    // The cookie it set signs the next request in, over the same secure route.
    let secure_cookie = cookie.split(';').next().unwrap().to_owned();
    let session = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        PROXY,
        &[
            ("host", "station.example"),
            ("x-forwarded-proto", "https"),
            ("cookie", secure_cookie.as_str()),
        ],
        None,
    )
    .await;
    assert_eq!(session.json()["user"]["name"], "admin");
}

#[tokio::test]
async fn behind_a_proxy_that_speaks_plain_http_nothing_changes() {
    let f = fixture(proxy_policy(&["127.0.0.1"], &["station.example"]), true).await;
    let plain = [
        ("host", "station.example"),
        ("origin", "http://station.example"),
        ("x-forwarded-proto", "http"),
    ];
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        PROXY,
        &plain,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text);
    assert!(reply.headers.get("strict-transport-security").is_none());
    let cookie = reply.cookie().unwrap();
    assert!(cookie.starts_with("swr_session="), "{cookie}");
    assert!(!cookie.contains("Secure"), "{cookie}");
    // An `https` origin without a proxy that says `https` is not the scheme of this connection.
    let mismatch = [
        ("host", "station.example"),
        ("origin", "https://station.example"),
        ("x-forwarded-proto", "http"),
    ];
    let refused = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        PROXY,
        &mismatch,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(refused.code(), "api.origin_not_allowed");
}

#[tokio::test]
async fn forwarded_headers_from_anyone_but_a_trusted_proxy_are_ignored() {
    let f = fixture(proxy_policy(&["127.0.0.1"], &["station.example"]), true).await;
    let forged = [
        ("host", "station.example"),
        ("origin", "https://station.example"),
        ("x-forwarded-proto", "https"),
        ("x-forwarded-host", "station.example"),
    ];
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        STRANGER,
        &forged,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text);
    assert_eq!(reply.code(), "api.origin_not_allowed");
    // The same request without any proxy configured at all, from the loopback peer.
    let f = fixture(AccessPolicy::loopback(), true).await;
    let origin = [
        ("host", "localhost"),
        ("origin", "https://localhost"),
        ("x-forwarded-proto", "https"),
    ];
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        "127.0.0.1:41000",
        &origin,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.headers.get("strict-transport-security").is_none());
    // No HSTS and a plain cookie for a response that was not secure.
    let plain = [
        ("host", "localhost"),
        ("origin", "http://localhost"),
        ("x-forwarded-proto", "https"),
    ];
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        "127.0.0.1:41000",
        &plain,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.headers.get("strict-transport-security").is_none());
    assert!(reply.cookie().unwrap().starts_with("swr_session="));
}

#[tokio::test]
async fn the_host_a_trusted_proxy_forwards_must_be_an_allowed_one() {
    let f = fixture(proxy_policy(&["127.0.0.1"], &["station.example"]), true).await;
    // The proxy rewrote `Host` to the backend (loopback) and forwarded the public name.
    let allowed = [
        ("host", "127.0.0.1:8790"),
        ("x-forwarded-host", "station.example"),
    ];
    let reply = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        PROXY,
        &allowed,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    // A public name nobody allowed is refused, whatever the backend `Host` says.
    let refused = [
        ("host", "127.0.0.1:8790"),
        ("x-forwarded-host", "evil.example"),
    ];
    let reply = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        PROXY,
        &refused,
        None,
    )
    .await;
    assert_eq!(reply.status.as_u16(), 421);
    // The same forwarded name from a peer that is not a proxy is ignored: its `Host` decides.
    let reply = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        STRANGER,
        &allowed,
        None,
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = send(
        &f.app,
        Method::GET,
        AUTH_SESSION_PATH,
        STRANGER,
        &[
            ("host", "evil.example"),
            ("x-forwarded-host", "station.example"),
        ],
        None,
    )
    .await;
    assert_eq!(reply.status.as_u16(), 421);
}

#[tokio::test]
async fn the_first_access_rule_follows_the_client_the_trusted_proxy_reports() {
    let f = fixture(proxy_policy(&["127.0.0.1"], &["station.example"]), false).await;
    let ask = |extra: Vec<(&'static str, &'static str)>, peer: &'static str| {
        let app = f.app.clone();
        async move {
            let mut headers = vec![("host", "station.example")];
            headers.extend(extra);
            send(&app, Method::GET, AUTH_SESSION_PATH, peer, &headers, None)
                .await
                .json()["setup"]["codeRequired"]
                .clone()
        }
    };
    // A request through the same-host proxy from a remote client needs the setup code.
    assert_eq!(
        ask(vec![("x-forwarded-for", "203.0.113.9")], PROXY).await,
        json!(true)
    );
    // A forged loopback prefix is read past: the proxy appended the real address after it.
    assert_eq!(
        ask(vec![("x-forwarded-for", "127.0.0.1, 203.0.113.9")], PROXY).await,
        json!(true)
    );
    // A proxy that reports no client makes every client unknown, so none is local.
    assert_eq!(ask(vec![], PROXY).await, json!(true));
    // The person at the station itself, through the proxy.
    assert_eq!(
        ask(vec![("x-forwarded-for", "127.0.0.1")], PROXY).await,
        json!(false)
    );
    // A peer that is not a trusted proxy cannot claim to be local by what it forwards.
    assert_eq!(
        ask(vec![("x-forwarded-for", "127.0.0.1")], STRANGER).await,
        json!(true)
    );
}

#[tokio::test]
async fn a_trusted_proxy_network_may_be_a_range() {
    let f = fixture(proxy_policy(&["10.20.0.0/16"], &["station.example"]), true).await;
    let behind = [
        ("host", "station.example"),
        ("origin", "https://station.example"),
        ("x-forwarded-proto", "https"),
    ];
    let inside = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        "10.20.5.6:5000",
        &behind,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(inside.status, StatusCode::OK, "{}", inside.text);
    let outside = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        "10.21.5.6:5000",
        &behind,
        Some(sign_in_body()),
    )
    .await;
    assert_eq!(outside.status, StatusCode::FORBIDDEN);
}

// ---- WebSocket through a proxy -----------------------------------------------------------------------------

#[tokio::test]
async fn the_websocket_handshake_through_a_trusted_proxy_accepts_the_https_origin() {
    // The proxy is this test's own loopback connection.
    let proxied = Running::start(|network, _| {
        network.trusted_proxies = vec!["127.0.0.1".to_owned()];
        network.allowed_hosts = vec!["station.example".to_owned()];
    })
    .unwrap();
    let handshake = |addr: SocketAddr, origin: &'static str, proto: &'static str| async move {
        let stream = TcpStream::connect(addr).await.unwrap();
        let mut request = format!("ws://{addr}/api/v1/ws")
            .into_client_request()
            .unwrap();
        let headers = request.headers_mut();
        headers.insert("Origin", origin.parse().unwrap());
        headers.insert("Host", "station.example".parse().unwrap());
        headers.insert("X-Forwarded-Proto", proto.parse().unwrap());
        headers.insert("X-Forwarded-For", "203.0.113.9".parse().unwrap());
        client_async(request, stream).await
    };
    let (mut ws, _) = handshake(proxied.addr, "https://station.example", "https")
        .await
        .unwrap();
    ws.close(None).await.unwrap();
    // The page is on a plain connection: its origin is `http`, and an `https` one is refused.
    assert!(
        handshake(proxied.addr, "https://station.example", "http")
            .await
            .is_err()
    );
    assert!(
        handshake(proxied.addr, "http://station.example", "http")
            .await
            .is_ok()
    );
    proxied.stop().await;

    // The same handshake without a trusted proxy: the `https` origin is not believed.
    let direct = Running::start(|network, _| {
        network.allowed_hosts = vec!["station.example".to_owned()];
    })
    .unwrap();
    assert!(
        handshake(direct.addr, "https://station.example", "https")
            .await
            .is_err()
    );
    assert!(
        handshake(direct.addr, "http://station.example", "https")
            .await
            .is_ok()
    );
    direct.stop().await;
}

#[test]
fn the_default_network_options_keep_https_off_and_trust_no_proxy() {
    let network = Settings::default().network;
    assert_eq!(network.https, HttpsMode::Off);
    assert!(network.trusted_proxies.is_empty());
    let plan = plan(&network);
    let access = plan.access();
    assert!(!access.native_tls());
    assert!(access.trusted_proxies().is_empty());
    assert!(!access.hsts(false));
    assert!(
        access.hsts(true),
        "through a trusted proxy that reports https"
    );
}

// ---- Slow connections (task 343) ------------------------------------------------------------

const HEADER_TIMEOUT: Duration = Duration::from_millis(400);
const PARTIAL_REQUEST: &[u8] = b"GET /api/v1/system/info HTTP/1.1\r\nHost: l";

fn short_header_limits() -> ApiLimits {
    ApiLimits {
        header_read_timeout: HEADER_TIMEOUT,
        ..ApiLimits::default()
    }
}

/// Reads until the server closes; the time it took, or `None` when it did not close in time.
async fn closed_within<S: AsyncReadExt + Unpin>(
    stream: &mut S,
    limit: Duration,
) -> Option<Duration> {
    let started = std::time::Instant::now();
    let mut buffer = [0_u8; 1024];
    loop {
        match tokio::time::timeout(limit, stream.read(&mut buffer)).await {
            Ok(Ok(0) | Err(_)) => return Some(started.elapsed()),
            Ok(Ok(_)) => {}
            Err(_) => return None,
        }
    }
}

#[tokio::test]
async fn a_half_sent_request_is_closed_after_the_header_timeout_on_plain_http() {
    let running = Running::start_limited(|_, _| {}, short_header_limits()).unwrap();
    let mut stream = TcpStream::connect(running.addr).await.unwrap();
    stream.write_all(PARTIAL_REQUEST).await.unwrap();
    let closed = closed_within(&mut stream, Duration::from_secs(240)).await;
    assert!(
        closed.is_some_and(|took| took >= HEADER_TIMEOUT / 2),
        "{closed:?}"
    );
    // A client that is quick is served on the same listener.
    let reply = http(
        running.addr,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    running.stop().await;
}

#[tokio::test]
async fn a_half_sent_request_is_closed_on_the_https_and_the_redirect_listeners() {
    let (running, _) = start_with_port(
        |port| {
            Running::start_limited(
                |network, _| {
                    network.https = HttpsMode::Generated;
                    network.http_redirect_port = port;
                },
                short_header_limits(),
            )
            .unwrap()
        },
        |running| running.redirect.is_some(),
    );
    let pem = running.authority_pem.as_deref().unwrap();
    let mut secure = tls_stream(running.addr, pem, &[&TLS13, &TLS12], "localhost").await;
    secure.write_all(PARTIAL_REQUEST).await.unwrap();
    let mut plain = TcpStream::connect(running.redirect.unwrap()).await.unwrap();
    plain.write_all(PARTIAL_REQUEST).await.unwrap();
    let limit = Duration::from_secs(240);
    assert!(closed_within(&mut secure, limit).await.is_some(), "https");
    assert!(closed_within(&mut plain, limit).await.is_some(), "redirect");
    let reply = https(
        &running,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    running.stop().await;
}

#[tokio::test]
async fn a_connection_idle_between_two_requests_is_closed_after_the_timeout() {
    let running = Running::start_limited(|_, _| {}, short_header_limits()).unwrap();
    let mut stream = TcpStream::connect(running.addr).await.unwrap();
    let keep_alive = "GET /api/v1/system/info HTTP/1.1\r\nHost: localhost\r\n\r\n";
    stream.write_all(keep_alive.as_bytes()).await.unwrap();
    let mut buffer = [0_u8; 8192];
    let read = tokio::time::timeout(WAIT, stream.read(&mut buffer))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&buffer[..read]).starts_with("HTTP/1.1 200"));
    assert!(
        closed_within(&mut stream, Duration::from_secs(240))
            .await
            .is_some()
    );
    running.stop().await;
}

#[tokio::test]
async fn connections_beyond_the_limit_are_closed_at_once_and_the_places_are_freed() {
    let running = Running::start_limited(
        |_, _| {},
        ApiLimits {
            max_connections: 3,
            ..short_header_limits()
        },
    )
    .unwrap();
    let mut held = Vec::new();
    for _ in 0..3 {
        let mut stream = TcpStream::connect(running.addr).await.unwrap();
        stream.write_all(PARTIAL_REQUEST).await.unwrap();
        held.push(stream);
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut extra = TcpStream::connect(running.addr).await.unwrap();
    let took = closed_within(&mut extra, Duration::from_secs(5)).await;
    assert!(took.is_some_and(|took| took < HEADER_TIMEOUT), "{took:?}");
    // The held connections time out, which frees the places.
    for stream in &mut held {
        assert!(
            closed_within(stream, Duration::from_secs(5))
                .await
                .is_some()
        );
    }
    let reply = http(
        running.addr,
        &request_text("GET", "/api/v1/system/info", "localhost", &[]),
    )
    .await;
    assert_eq!(reply.status, 200);
    running.stop().await;
}
