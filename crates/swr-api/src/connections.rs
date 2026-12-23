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
use tokio::sync::{Notify, Semaphore, mpsc};
use tower::ServiceExt;

use crate::limits::ApiLimits;

/// Shortest time between two log entries about refused connections.
const REFUSAL_LOG_INTERVAL: Duration = Duration::from_secs(10);

/// A handle a handler can use to close the connection its request came on (task 365): the event
/// stream drops a client that does not read, which no read of the body could do.
#[derive(Clone, Debug)]
pub(crate) struct ConnectionControl {
    abort: Arc<Notify>,
}

impl ConnectionControl {
    fn new() -> Self {
        Self {
            abort: Arc::new(Notify::new()),
        }
    }

    /// Closes the connection; the answer in progress is cut.
    pub(crate) fn close(&self) {
        self.abort.notify_one();
    }

    async fn closed(&self) {
        self.abort.notified().await;
    }
}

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
            let control = ConnectionControl::new();
            let own = control.clone();
            let service = service_fn(move |mut request: axum::extract::Request<Incoming>| {
                request.extensions_mut().insert(ConnectInfo(peer));
                request.extensions_mut().insert(own.clone());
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
                    () = control.closed() => break,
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use axum::Extension;
    use axum::body::Body;
    use axum::routing::get;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};

    use super::*;

    /// A handler can cut its own connection, which the event stream does to a client that does not
    /// read (task 365): the peer sees the end of the connection although the answer never ends.
    #[tokio::test]
    async fn a_handler_can_close_its_connection_in_the_middle_of_an_answer() {
        async fn endless(
            Extension(control): Extension<ConnectionControl>,
        ) -> axum::response::Response {
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                control.close();
            });
            let chunks = futures_util::stream::unfold((), |()| async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                Some((
                    Ok::<_, std::convert::Infallible>(axum::body::Bytes::from_static(b": x\n\n")),
                    (),
                ))
            });
            axum::response::Response::new(Body::from_stream(chunks))
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shutdown = ShutdownSignal::new();
        let limits = ConnectionLimits::from(&ApiLimits::default());
        let router = Router::new().route("/endless", get(endless));
        let server = tokio::spawn(serve(listener, router, limits, shutdown.clone(), "test"));
        let mut socket = TcpStream::connect(address).await.unwrap();
        socket
            .write_all(format!("GET /endless HTTP/1.1\r\nHost: {address}\r\n\r\n").as_bytes())
            .await
            .unwrap();
        let mut received = Vec::new();
        let read =
            tokio::time::timeout(Duration::from_secs(10), socket.read_to_end(&mut received)).await;
        assert!(read.is_ok(), "the connection was not closed");
        assert!(String::from_utf8_lossy(&received).contains(": x"));
        shutdown.trigger();
        tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .unwrap()
            .unwrap();
    }
}
