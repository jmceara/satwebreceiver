// SPDX-License-Identifier: GPL-3.0-or-later

//! One WebSocket connection: reads the requests of the client, writes the answers and the
//! queued events, keeps the connection alive and ends it in an orderly way.
//!
//! Everything the connection does is bounded: the incoming message size is limited by the
//! transport, the outgoing queue by its capacity, every write by a timeout and the silence of
//! the client by the keep-alive timeout. A client that stops reading is closed after the write
//! timeout; until then its queue drops updates and nobody else is affected.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use axum::body::Bytes;
use axum::extract::ws::{CloseFrame, Message, WebSocket};
use swr_auth::{AuthError, PermissionSet};
use swr_core::ShutdownSignal;

use crate::limits::WsLimits;
use crate::response::RequestId;
use crate::ws::channels::{LOGS_CHANNEL, SPECTRUM_CHANNEL};
use crate::ws::hub::{Client, ForcedClose};
use crate::ws::protocol::{
    ClientMessage, FieldProblem, Rejected, WsError, parse_client_message, render_error,
    render_event, render_subscribed, render_subscribed_binary, render_unsubscribed,
};
use crate::ws::queue::Message as Queued;
use crate::ws::spectrum::{BINARY_HEADER_LEN, write_binary_header};
use crate::ws::stats::WsCounters;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Close code: the server is shutting down.
const CLOSE_GOING_AWAY: u16 = 1001;
/// Close code: policy violation (repeated invalid or excessive messages).
const CLOSE_POLICY: u16 = 1008;
/// Close code: message too big.
const CLOSE_TOO_BIG: u16 = 1009;
/// Close code: the session ended, or authentication became required (task 120). The client
/// signs in again; reconnecting without a new session is refused.
pub const CLOSE_SESSION_ENDED: u16 = 4401;
/// Close code: the session was renewed (own password change, task 120). The client reconnects at
/// once with its new cookie.
pub const CLOSE_SESSION_RENEWED: u16 = 4402;

/// Limits the rate of the messages of one connection: a bucket of `burst` tokens refilled at
/// `rate` per second; a message takes one (task 120).
#[derive(Debug)]
pub(crate) struct RateLimiter {
    rate: f64,
    burst: f64,
    tokens: f64,
    last: Instant,
}

impl RateLimiter {
    pub(crate) fn new(rate: u32, burst: u32, now: Instant) -> Self {
        let burst = f64::from(burst.max(1));
        Self {
            rate: f64::from(rate.max(1)),
            burst,
            tokens: burst,
            last: now,
        }
    }

    /// Whether a message arriving at `now` is within the rate; takes its token when it is.
    pub(crate) fn allow(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.last).as_secs_f64();
        self.last = now;
        self.tokens = (self.tokens + elapsed * self.rate).min(self.burst);
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

/// Counts the invalid messages of a connection within a window; the connection closes when they
/// are too many.
#[derive(Debug)]
pub(crate) struct ViolationTracker {
    max: usize,
    window: Duration,
    recent: VecDeque<Instant>,
}

impl ViolationTracker {
    pub(crate) fn new(max: usize, window: Duration) -> Self {
        Self {
            max: max.max(1),
            window,
            recent: VecDeque::new(),
        }
    }

    /// Records a violation at `now`; returns whether the connection must close.
    pub(crate) fn record(&mut self, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|first| now.saturating_duration_since(*first) > self.window)
        {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
        while self.recent.len() > self.max {
            self.recent.pop_front();
        }
        self.recent.len() >= self.max
    }
}

/// How a connection ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exit {
    /// We close with this code; the client is given time to answer.
    Close(u16, &'static str),
    /// The client closed or the transport failed.
    Gone,
    /// Nothing arrived from the client for the keep-alive timeout.
    KeepAliveTimeout,
    /// A frame could not be written in time: the client does not read.
    WriteTimeout,
}

impl Exit {
    fn name(self) -> &'static str {
        match self {
            Self::Close(CLOSE_GOING_AWAY, _) => "server_shutdown",
            Self::Close(CLOSE_POLICY, _) => "policy_violation",
            Self::Close(CLOSE_TOO_BIG, _) => "message_too_big",
            Self::Close(CLOSE_SESSION_ENDED, _) => "session_ended",
            Self::Close(CLOSE_SESSION_RENEWED, _) => "session_renewed",
            Self::Close(..) => "closed_by_server",
            Self::Gone => "client_gone",
            Self::KeepAliveTimeout => "keep_alive_timeout",
            Self::WriteTimeout => "write_timeout",
        }
    }
}

/// Who opened the connection, as the authorization of subscriptions needs it.
#[derive(Debug, Clone)]
pub(crate) struct WsSubject {
    /// The permissions of the subject, resolved once at the handshake.
    pub(crate) granted: PermissionSet,
    /// The user name, for the security log; `None` while authentication is not active.
    pub(crate) user: Option<String>,
}

impl Exit {
    /// Counts the end of a connection in the counter of its reason.
    fn count(self, counters: &WsCounters) {
        let counter = match self {
            Self::Close(CLOSE_POLICY, _) => &counters.closed_policy,
            Self::Close(CLOSE_TOO_BIG, _) => &counters.closed_too_big,
            Self::Close(CLOSE_SESSION_ENDED | CLOSE_SESSION_RENEWED, _) => &counters.closed_session,
            Self::KeepAliveTimeout => &counters.closed_keep_alive,
            Self::WriteTimeout => &counters.closed_write_timeout,
            Self::Close(..) | Self::Gone => return,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// The close of a connection the hub asked for.
fn forced_exit(reason: ForcedClose) -> Exit {
    match reason {
        ForcedClose::SessionEnded => Exit::Close(CLOSE_SESSION_ENDED, "the session ended"),
        ForcedClose::SessionRenewed => {
            Exit::Close(CLOSE_SESSION_RENEWED, "the session was renewed")
        }
        ForcedClose::AuthenticationRequired => {
            Exit::Close(CLOSE_SESSION_ENDED, "authentication is required")
        }
    }
}

impl WsSubject {
    /// Refuses a subscription to a known channel whose permission the subject lacks, with the
    /// `auth.forbidden` error (class `not_permitted`) and a security log entry. An unknown
    /// channel is left to the subscription itself.
    pub(crate) fn check(&self, client: &Client, channel: &str) -> Result<(), WsError> {
        match client.channel_permission(channel) {
            Some(permission) if !self.granted.contains(permission) => {
                crate::authorization::log_denial(
                    self.user.as_deref(),
                    permission.name(),
                    &format!("channel {channel}"),
                );
                Err(WsError::refused(&swr_core::Error::from(
                    AuthError::Forbidden,
                )))
            }
            _ => Ok(()),
        }
    }
}

/// What to do after handling a frame.
enum Flow {
    Continue,
    Exit(Exit),
}

pub(crate) struct Connection {
    socket: WebSocket,
    client: Client,
    /// What the subject of the handshake may subscribe to; fixed for the connection: any change
    /// of the session or of the role of its user ends the session, and the hub then closes the
    /// connection (task 120).
    subject: WsSubject,
    limits: WsLimits,
    request_id: RequestId,
    shutdown: ShutdownSignal,
    counters: Arc<WsCounters>,
}

impl Connection {
    pub(crate) fn new(
        socket: WebSocket,
        client: Client,
        subject: WsSubject,
        limits: WsLimits,
        request_id: RequestId,
        shutdown: ShutdownSignal,
        counters: Arc<WsCounters>,
    ) -> Self {
        Self {
            socket,
            client,
            subject,
            limits,
            request_id,
            shutdown,
            counters,
        }
    }

    /// Serves the connection until it ends, then releases everything it held.
    pub(crate) async fn run(mut self) {
        let started = Instant::now();
        swr_logging::network!(
            debug,
            request_id = self.request_id.as_str(),
            "websocket opened"
        );
        let exit = self.serve().await;
        exit.count(&self.counters);
        if let Exit::Close(CLOSE_SESSION_ENDED | CLOSE_SESSION_RENEWED, reason) = exit {
            crate::ws::security_log(
                "websocket closed: authorization ended",
                self.request_id.as_str(),
                self.subject.user.as_deref(),
                reason,
            );
        }
        self.finish(exit).await;
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        swr_logging::network!(
            debug,
            request_id = self.request_id.as_str(),
            reason = exit.name(),
            duration_ms,
            "websocket closed"
        );
        // `self.client` drops here: subscriptions and queue are released.
    }

    async fn serve(&mut self) -> Exit {
        let ping_every = self.limits.ping_interval;
        let mut ping = tokio::time::interval_at(
            tokio::time::Instant::now() + ping_every,
            ping_every.max(Duration::from_millis(1)),
        );
        ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut last_seen = tokio::time::Instant::now();
        let mut violations =
            ViolationTracker::new(self.limits.max_violations, self.limits.violation_window);
        let mut rate = RateLimiter::new(
            self.limits.messages_per_second,
            self.limits.message_burst,
            Instant::now(),
        );
        let control = Arc::clone(self.client.control_handle());
        loop {
            let deadline = last_seen + self.limits.pong_timeout;
            tokio::select! {
                biased;
                () = self.shutdown.wait() => {
                    return Exit::Close(CLOSE_GOING_AWAY, "the server is shutting down");
                }
                reason = control.closed() => return forced_exit(reason),
                incoming = self.socket.recv() => {
                    // Any frame, a pong included, shows that the client is alive.
                    last_seen = tokio::time::Instant::now();
                    let data = matches!(incoming, Some(Ok(Message::Text(_) | Message::Binary(_))));
                    if data && !rate.allow(Instant::now()) {
                        // Over the rate: refused without being handled, counted as a violation.
                        self.counters.rate_limited.fetch_add(1, Ordering::Relaxed);
                        let rejected = Rejected { id: None, error: WsError::RateLimited };
                        if let Flow::Exit(exit) = self.refuse(rejected, &mut violations).await {
                            return exit;
                        }
                        continue;
                    }
                    if let Flow::Exit(exit) = self.on_incoming(incoming, &mut violations).await {
                        return exit;
                    }
                }
                () = self.client.queue().ready() => {
                    if let Err(exit) = self.flush().await {
                        return exit;
                    }
                }
                _ = ping.tick() => {
                    if let Err(exit) = self.send(Message::Ping(Bytes::new())).await {
                        return exit;
                    }
                }
                () = tokio::time::sleep_until(deadline) => return Exit::KeepAliveTimeout,
            }
        }
    }

    async fn on_incoming(
        &mut self,
        incoming: Option<Result<Message, axum::Error>>,
        violations: &mut ViolationTracker,
    ) -> Flow {
        match incoming {
            None => Flow::Exit(Exit::Gone),
            Some(Err(error)) => {
                // The transport refuses a message over the limit before reading it.
                if error.to_string().contains("too long") {
                    let refused = Rejected {
                        id: None,
                        error: WsError::MessageTooBig,
                    };
                    return self.refuse(refused, violations).await;
                }
                Flow::Exit(Exit::Gone)
            }
            Some(Ok(Message::Text(text))) => {
                match parse_client_message(text.as_bytes(), self.limits.max_message_bytes) {
                    Ok(message) => self.apply(message, violations).await,
                    Err(rejected) => self.refuse(rejected, violations).await,
                }
            }
            Some(Ok(Message::Binary(_))) => {
                let rejected = Rejected {
                    id: None,
                    error: WsError::BinaryNotSupported,
                };
                self.refuse(rejected, violations).await
            }
            // The transport answers pings by itself; pongs only prove the client is alive. After
            // a close frame the transport completes the closing handshake and `recv` ends.
            Some(Ok(Message::Ping(_) | Message::Pong(_) | Message::Close(_))) => Flow::Continue,
        }
    }

    async fn apply(&mut self, message: ClientMessage, violations: &mut ViolationTracker) -> Flow {
        let (id, answer) = match message {
            ClientMessage::Subscribe {
                id,
                channel,
                params,
            } => {
                let answer = if let Err(error) = self.subject.check(&self.client, &channel) {
                    Err(error)
                } else if channel == SPECTRUM_CHANNEL {
                    // The one channel with parameters, which may wait for the device's worker.
                    self.client
                        .subscribe_spectrum(params.as_ref())
                        .await
                        .map(|binary_id| render_subscribed_binary(&id, &channel, binary_id))
                } else if channel == LOGS_CHANNEL {
                    // The filter of the log stream; `Security` entries need `logs.security`.
                    let hide_security = !self
                        .subject
                        .granted
                        .contains(swr_auth::Permission::LogsSecurity);
                    self.client
                        .subscribe_logs(params.as_ref(), hide_security)
                        .map(|()| render_subscribed(&id, &channel))
                } else if params.is_some() {
                    // The other channels take no parameters.
                    Err(WsError::MalformedMessage(vec![FieldProblem::invalid(
                        "params",
                    )]))
                } else {
                    self.client
                        .subscribe(&channel)
                        .map(|()| render_subscribed(&id, &channel))
                };
                (id, answer)
            }
            ClientMessage::Unsubscribe { id, channel } => {
                let answer = self
                    .client
                    .unsubscribe(&channel)
                    .map(|()| render_unsubscribed(&id, &channel));
                (id, answer)
            }
        };
        match answer {
            Ok(text) => match self.send_text(text).await {
                Ok(()) => Flow::Continue,
                Err(exit) => Flow::Exit(exit),
            },
            Err(error) => {
                let rejected = Rejected {
                    id: Some(id),
                    error,
                };
                self.refuse(rejected, violations).await
            }
        }
    }

    /// Answers an invalid or refused request with an `error` message and, for invalid input,
    /// counts it toward closing the connection.
    async fn refuse(&mut self, rejected: Rejected, violations: &mut ViolationTracker) -> Flow {
        let Rejected { id, error } = rejected;
        if let Err(exit) = self.send_error(id.as_deref(), &error).await {
            return Flow::Exit(exit);
        }
        if error == WsError::MessageTooBig {
            return Flow::Exit(Exit::Close(CLOSE_TOO_BIG, "message too big"));
        }
        if error.is_violation() {
            self.counters
                .invalid_messages
                .fetch_add(1, Ordering::Relaxed);
            if violations.record(Instant::now()) {
                crate::ws::security_log(
                    "websocket closed: repeated invalid or excessive messages",
                    self.request_id.as_str(),
                    self.subject.user.as_deref(),
                    error.code(),
                );
                return match self.send_error(None, &WsError::TooManyViolations).await {
                    Ok(()) => Flow::Exit(Exit::Close(CLOSE_POLICY, "too many invalid messages")),
                    Err(exit) => Flow::Exit(exit),
                };
            }
        }
        Flow::Continue
    }

    /// Writes the queued events, at most one queue's worth, so that the client's requests and
    /// the keep-alive are served even when events never stop.
    async fn flush(&mut self) -> Result<(), Exit> {
        for _ in 0..self.limits.queue_capacity.max(1) {
            let Some(out) = self.client.queue().pop() else {
                return Ok(());
            };
            match &out.event {
                Queued::Json(event) => {
                    let text = render_event(
                        event.channel(),
                        out.seq,
                        event.time(),
                        out.dropped,
                        event.data(),
                    );
                    self.send_text(text).await?;
                }
                Queued::Binary(event) => {
                    let mut frame = Vec::with_capacity(BINARY_HEADER_LEN + event.payload.len());
                    write_binary_header(
                        &mut frame,
                        event.kind,
                        out.binary_id.unwrap_or(0),
                        out.seq,
                        event.time,
                        out.dropped,
                    );
                    frame.extend_from_slice(&event.payload);
                    self.send(Message::Binary(frame.into())).await?;
                    self.counters.messages_sent.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        if self.client.queue().len() > 0 {
            self.client.queue().wake();
        }
        Ok(())
    }

    async fn send_error(&mut self, id: Option<&str>, error: &WsError) -> Result<(), Exit> {
        let text = render_error(id, error, self.request_id.as_str());
        self.send_text(text).await
    }

    async fn send_text(&mut self, text: String) -> Result<(), Exit> {
        self.send(Message::Text(text.into())).await?;
        self.counters.messages_sent.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Writes one frame, giving up after the write timeout.
    async fn send(&mut self, message: Message) -> Result<(), Exit> {
        match tokio::time::timeout(self.limits.write_timeout, self.socket.send(message)).await {
            Ok(Ok(())) => Ok(()),
            Ok(Err(_)) => Err(Exit::Gone),
            Err(_) => Err(Exit::WriteTimeout),
        }
    }

    /// Ends the connection: a close frame and a bounded wait for the answer when we close,
    /// nothing when the client is gone or does not read.
    async fn finish(&mut self, exit: Exit) {
        let Exit::Close(code, reason) = exit else {
            return;
        };
        let frame = Message::Close(Some(CloseFrame {
            code,
            reason: reason.into(),
        }));
        let closing = async {
            if self.socket.send(frame).await.is_err() {
                return;
            }
            // The client's close frame ends the stream; anything else is ignored.
            loop {
                match self.socket.recv().await {
                    Some(Ok(_)) => {}
                    None => return,
                    // The stream fails at once when input was refused unread (a message over the
                    // limit): dropping the socket now, with that input still in its receive
                    // buffer, makes the TCP stack reset the connection, and on Windows the reset
                    // discards the close frame before the client reads it. Hold the socket until
                    // the bounded close timeout instead.
                    Some(Err(_)) => std::future::pending::<()>().await,
                }
            }
        };
        let _ = tokio::time::timeout(self.limits.close_timeout, closing).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(base: Instant, millis: u64) -> Instant {
        base + Duration::from_millis(millis)
    }

    #[test]
    fn the_fifth_violation_in_the_window_closes() {
        let base = Instant::now();
        let mut tracker = ViolationTracker::new(5, Duration::from_secs(60));
        for step in 0..4 {
            assert!(!tracker.record(at(base, step * 10)), "violation {step}");
        }
        assert!(tracker.record(at(base, 50)));
    }

    #[test]
    fn violations_older_than_the_window_do_not_count() {
        let base = Instant::now();
        let mut tracker = ViolationTracker::new(3, Duration::from_millis(100));
        assert!(!tracker.record(at(base, 0)));
        assert!(!tracker.record(at(base, 10)));
        // The first two are 500 ms old now.
        assert!(!tracker.record(at(base, 510)));
        assert!(!tracker.record(at(base, 520)));
        assert!(tracker.record(at(base, 530)));
    }

    #[test]
    fn a_limit_of_zero_still_allows_one_closing_violation() {
        let mut tracker = ViolationTracker::new(0, Duration::from_secs(1));
        assert!(tracker.record(Instant::now()));
    }

    #[test]
    fn the_tracker_never_holds_more_than_its_limit() {
        let base = Instant::now();
        let mut tracker = ViolationTracker::new(4, Duration::from_secs(3600));
        for step in 0..1000 {
            tracker.record(at(base, step));
            assert!(tracker.recent.len() <= 4);
        }
    }

    #[test]
    fn the_rate_limiter_allows_the_burst_then_the_sustained_rate() {
        let base = Instant::now();
        let mut rate = RateLimiter::new(10, 20, base);
        assert_eq!(
            (0..30).filter(|_| rate.allow(base)).count(),
            20,
            "the burst"
        );
        assert!(!rate.allow(at(base, 50)), "half a token after 50 ms");
        assert!(rate.allow(at(base, 100)), "one token after 100 ms");
        assert!(!rate.allow(at(base, 100)));
        // A long pause refills to the burst, not beyond.
        let later = at(base, 60_000);
        assert_eq!((0..30).filter(|_| rate.allow(later)).count(), 20);
    }

    #[test]
    fn exits_have_log_names() {
        assert_eq!(Exit::Gone.name(), "client_gone");
        assert_eq!(Exit::KeepAliveTimeout.name(), "keep_alive_timeout");
        assert_eq!(Exit::WriteTimeout.name(), "write_timeout");
        assert_eq!(Exit::Close(CLOSE_GOING_AWAY, "").name(), "server_shutdown");
        assert_eq!(Exit::Close(CLOSE_POLICY, "").name(), "policy_violation");
        assert_eq!(Exit::Close(CLOSE_TOO_BIG, "").name(), "message_too_big");
        assert_eq!(Exit::Close(1000, "").name(), "closed_by_server");
    }
}
