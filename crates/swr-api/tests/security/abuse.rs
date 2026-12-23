// SPDX-License-Identifier: GPL-3.0-or-later

//! Abuse tests: session fixation and replay, oversized requests and slow connections over a real
//! loopback socket. The message flood and the connection limits of the WebSocket are in
//! `websocket_security.rs`, the request and sign-in limits in `rate_limit.rs`; the suite runs
//! them with these (`docs/security/security-tests.md`).

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use swr_api::{AUTH_SESSION_PATH, AUTH_SIGN_OUT_EVERYWHERE_PATH, AUTH_SIGN_OUT_PATH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::common::{PASSWORD, Served, Station, call};

async fn session_is_valid(s: &Station, cookie: &str) -> bool {
    let reply = call(
        &s.app,
        Method::GET,
        "/api/v1/system/platform",
        None,
        Some(cookie),
    )
    .await;
    reply.status == StatusCode::OK
}

#[tokio::test(flavor = "multi_thread")]
async fn a_session_identifier_chosen_by_the_attacker_is_never_adopted() {
    let s = Station::start().await;
    let chosen = "swr_session=attacker-chosen-identifier-0123456789abcdefghij";
    assert!(!session_is_valid(&s, chosen).await);
    let reply = s.sign_in("admin", PASSWORD, Some(chosen)).await;
    assert_eq!(reply.status, StatusCode::OK);
    let issued = reply.session_cookie();
    assert_ne!(issued, chosen, "the identifier is issued by the server");
    assert!(session_is_valid(&s, &issued).await);
    assert!(
        !session_is_valid(&s, chosen).await,
        "the attacker's identifier became valid"
    );
    // The same through the other cookie name the server reads.
    let secure = "__Host-swr_session=attacker-chosen-identifier-0123456789abcdefghij";
    let reply = s.sign_in("admin", PASSWORD, Some(secure)).await;
    assert!(!session_is_valid(&s, secure).await);
    assert_ne!(reply.session_cookie(), secure);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_replayed_session_is_refused_after_every_way_a_session_ends() {
    let s = Station::start().await;

    // Sign-out.
    let first = s.cookie("operator").await;
    assert!(session_is_valid(&s, &first).await);
    let out = call(&s.app, Method::POST, AUTH_SIGN_OUT_PATH, None, Some(&first)).await;
    assert_eq!(out.status, StatusCode::NO_CONTENT);
    assert!(!session_is_valid(&s, &first).await, "replay after sign-out");
    // Signing out twice with the old cookie changes nothing and reveals nothing.
    let again = call(&s.app, Method::POST, AUTH_SIGN_OUT_PATH, None, Some(&first)).await;
    assert!(again.status.is_success() || again.status == StatusCode::UNAUTHORIZED);

    // A new sign-in renews: the identifier the browser held stops working.
    let held = s.cookie("operator").await;
    let renewed = s.sign_in("operator", PASSWORD, Some(&held)).await;
    assert_eq!(renewed.status, StatusCode::OK);
    assert!(!session_is_valid(&s, &held).await, "replay after renewal");
    assert!(session_is_valid(&s, &renewed.session_cookie()).await);

    // Sign out everywhere.
    let before = s.cookie("viewer").await;
    let all = call(
        &s.app,
        Method::POST,
        AUTH_SIGN_OUT_EVERYWHERE_PATH,
        Some("{}".to_owned()),
        Some(&before),
    )
    .await;
    assert!(all.status.is_success(), "{}", all.text());
    assert!(
        !session_is_valid(&s, &before).await,
        "replay after sign-out everywhere"
    );

    // The session answer of a replayed identifier is the anonymous one.
    let anonymous = call(&s.app, Method::GET, AUTH_SESSION_PATH, None, Some(&before)).await;
    assert!(!anonymous.text().contains("viewer"));
}

/// Sends `bytes` to the server and returns the status line of the answer, if any.
async fn raw(addr: std::net::SocketAddr, bytes: &[u8]) -> Option<String> {
    let mut stream = TcpStream::connect(addr).await.ok()?;
    let _ = stream.write_all(bytes).await;
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        let mut chunk = [0u8; 1024];
        loop {
            match stream.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    out.extend_from_slice(&chunk[..n]);
                    if out.windows(4).any(|w| w == b"\r\n\r\n") {
                        break;
                    }
                }
            }
        }
    })
    .await;
    String::from_utf8_lossy(&out)
        .lines()
        .next()
        .map(str::to_owned)
}

async fn plain_get(addr: std::net::SocketAddr) -> Option<String> {
    raw(
        addr,
        format!("GET /api/v1/system/info HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n")
            .as_bytes(),
    )
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn oversized_requests_are_refused_and_the_server_keeps_serving() {
    let s = Station::start().await;
    let served = Served::start(s.context.clone());
    let addr = served.addr;

    // A body far over the limit, declared and then sent.
    let body = "x".repeat(2 << 20);
    let request = format!(
        "POST /api/v1/auth/sign-in HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The server may close the socket before the client has sent everything: the refusal is then
    // a reset, never an acceptance.
    let line = raw(addr, request.as_bytes()).await;
    assert!(
        line.as_deref()
            .is_none_or(|l| l.contains(" 413 ") || l.contains(" 400 ")),
        "{line:?}"
    );
    // The declared length alone is enough to refuse it: the answer comes without the body.
    let head_only = request.split("\r\n\r\n").next().unwrap().to_owned() + "\r\n\r\n";
    let line = raw(addr, head_only.as_bytes()).await;
    assert!(
        line.as_deref().is_some_and(|l| l.contains(" 413 ")),
        "{line:?}"
    );

    // A chunked body without end, over the limit.
    let chunked = format!(
        "POST /api/v1/auth/sign-in HTTP/1.1\r\nHost: {addr}\r\nOrigin: http://{addr}\r\n\
         Content-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n\
         200000\r\n{}\r\n",
        "y".repeat(0x20_0000)
    );
    let line = raw(addr, chunked.as_bytes()).await;
    assert!(
        line.as_deref()
            .is_none_or(|l| l.contains(" 413 ") || l.contains(" 400 ")),
        "{line:?}"
    );

    // Headers over the limit.
    let big = format!(
        "GET /api/v1/system/info HTTP/1.1\r\nHost: {addr}\r\nX-Big: {}\r\nConnection: close\r\n\r\n",
        "h".repeat(256 * 1024)
    );
    let line = raw(addr, big.as_bytes()).await;
    assert!(
        line.as_deref()
            .is_none_or(|l| l.contains(" 431 ") || l.contains(" 400 ") || l.contains(" 413 ")),
        "{line:?}"
    );

    // A request target over the limit.
    let long_target = format!(
        "GET /api/v1/system/info?{} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n",
        "q".repeat(64 * 1024)
    );
    let line = raw(addr, long_target.as_bytes()).await;
    assert!(
        line.as_deref().is_none_or(|l| !l.contains(" 200 ")),
        "{line:?}"
    );

    // Still serving.
    let line = plain_get(addr).await.unwrap();
    assert!(line.contains(" 200 "), "{line}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn slow_connections_do_not_keep_other_clients_waiting() {
    let s = Station::start().await;
    let served = Served::start(s.context.clone());
    let addr = served.addr;

    // Many connections that start a request and never finish it (slowloris).
    let mut held = Vec::new();
    for _ in 0..300 {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /api/v1/system/info HTTP/1.1\r\nHost: localhost\r\nX-Slow: ")
            .await
            .unwrap();
        held.push(stream);
    }
    // And some that trickle a byte at a time.
    for stream in held.iter_mut().take(20) {
        stream.write_all(b"a").await.unwrap();
    }
    let started = Instant::now();
    for _ in 0..10 {
        let line = plain_get(addr).await.unwrap_or_default();
        assert!(line.contains(" 200 "), "{line}");
    }
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "ten requests took {:?} with 300 slow connections open",
        started.elapsed()
    );
    drop(held);
    served.stop().await;
}

/// Long run (it waits for the server's own timeout), enabled with `SWR_SECURITY_LONG=1`: a
/// connection that never finishes its headers must be closed by the server. Recorded in
/// `docs/security/test-results.md`; the header-read timeout of task 343 (10 s by default) closes it.
#[tokio::test(flavor = "multi_thread")]
async fn a_connection_that_never_finishes_its_headers_is_closed_by_the_server() {
    if std::env::var_os("SWR_SECURITY_LONG").is_none() {
        println!("skipped: set SWR_SECURITY_LONG=1 to run the 45 s header-timeout probe");
        return;
    }
    let s = Station::start().await;
    let served = Served::start(s.context.clone());
    let mut stream = TcpStream::connect(served.addr).await.unwrap();
    stream
        .write_all(b"GET /api/v1/system/info HTTP/1.1\r\nHost: l")
        .await
        .unwrap();
    let started = Instant::now();
    let mut chunk = [0u8; 256];
    let closed = tokio::time::timeout(Duration::from_secs(45), stream.read(&mut chunk)).await;
    println!("closed after {:?}: {closed:?}", started.elapsed());
    served.stop().await;
    assert!(
        closed.is_ok(),
        "the server still holds the connection after 45 s"
    );
}
