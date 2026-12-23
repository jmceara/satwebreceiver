// SPDX-License-Identifier: GPL-3.0-or-later

//! The accept loop of one listener (task 343): serves each connection with the HTTP/1 server of
//! `hyper`, which `axum::serve` does not let configure.
//!
//! - **Header-read timeout.** A connection that has not sent a complete request line and headers
//!   within [`ApiLimits::header_read_timeout`] is closed. The same timer runs while a kept-alive
//!   connection waits for its next request, so it is also the idle timeout. It does not apply to
//!   the body, to a handler, or to a connection upgraded to WebSocket (those have their own limits).
//! - **Connection limit.** At most [`ApiLimits::max_connections`] connections are open at once on
//!   one listener; one beyond it is closed at once and counted, the refusals logged at most once
//!   every [`REFUSAL_LOG_INTERVAL`].
//! - **Graceful shutdown.** When the signal triggers no connection is accepted, the open ones finish
//!   their current request and close, and the loop returns when the last one is gone.
//!
//! The peer address reaches the handlers as `ConnectInfo<SocketAddr>`, as with `axum::serve`.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ConnectInfo;
use axum::serve::Listener;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use swr_core::ShutdownSignal;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Semaphore, mpsc};
use tower::ServiceExt;

use crate::limits::ApiLimits;

/// Shortest time between two log entries about refused connections.
const REFUSAL_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// The limits of one listener's connections.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ConnectionLimits {
    header_read_timeout: Duration,
    max_connections: usize,
}

impl From<&ApiLimits> for ConnectionLimits {
    fn from(limits: &ApiLimits) -> Self {
        Self {
            header_read_timeout: limits.header_read_timeout,
            max_connections: limits.max_connections,
        }
    }
}

/// Serves `router` on `listener` until `shutdown` triggers and the open connections are gone.
/// `name` identifies the listener in the log.
pub(crate) async fn serve<L>(
    mut listener: L,
    router: Router,
    limits: ConnectionLimits,
    shutdown: ShutdownSignal,
    name: &'static str,
) where
    L: Listener<Addr = SocketAddr>,
    L::Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let places = Arc::new(Semaphore::new(limits.max_connections.max(1)));
    // Every connection task holds a sender; the receiver ends when the last one is dropped.
    let (alive, mut finished) = mpsc::channel::<()>(1);
    let mut refused: u64 = 0;
    let mut last_log: Option<Instant> = None;
    loop {
        let (io, peer) = tokio::select! {
            accepted = listener.accept() => accepted,
            () = shutdown.wait() => break,
        };
        let Ok(place) = Arc::clone(&places).try_acquire_owned() else {
            drop(io);
            refused += 1;
            if last_log.is_none_or(|at| at.elapsed() >= REFUSAL_LOG_INTERVAL) {
                swr_logging::network!(
                    warn,
                    listener = name,
                    refused,
                    limit = limits.max_connections,
                    "connection limit reached; connections are refused"
                );
                refused = 0;
                last_log = Some(Instant::now());
            }
            continue;
        };
        let router = router.clone();
        let shutdown = shutdown.clone();
        let alive = alive.clone();
        let header_read_timeout = limits.header_read_timeout;
        tokio::spawn(async move {
            let _place = place;
            let _alive = alive;
            let service = service_fn(move |mut request: axum::extract::Request<Incoming>| {
                request.extensions_mut().insert(ConnectInfo(peer));
                let router = router.clone();
                async move {
                    Ok::<_, Infallible>(
                        router.oneshot(request).await.unwrap_or_else(|e| match e {}),
                    )
                }
            });
            let connection = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(header_read_timeout)
                .serve_connection(TokioIo::new(io), service)
                .with_upgrades();
            let mut connection = std::pin::pin!(connection);
            let mut stopping = false;
            loop {
                tokio::select! {
                    result = connection.as_mut() => {
                        if let Err(error) = result {
                            swr_logging::network!(debug, %peer, %error, "connection closed with an error");
                        }
                        break;
                    }
                    () = shutdown.wait(), if !stopping => {
                        stopping = true;
                        connection.as_mut().graceful_shutdown();
                    }
                }
            }
        });
    }
    drop(listener);
    drop(alive);
    // Ends when every connection task has dropped its sender.
    let _ = finished.recv().await;
}
