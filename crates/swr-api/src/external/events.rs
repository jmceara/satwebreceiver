// SPDX-License-Identifier: GPL-3.0-or-later

//! `GET /api/external/v1/events` (task 365, ADR-041 decision 6): a server-sent event stream of
//! the products, receptions and alerts of the station, for the programs that would otherwise poll.
//!
//! The route takes any valid token; the scope of each type is checked here, because a client may
//! ask for several types with different scopes. The stream is a plain HTTP body: the limit of a
//! request (the answer's time to be ready) ends with the headers, and what follows is bounded by
//! the checks of this module instead:
//!
//! - **the token**: revoked (and so disabled or deleted owner, reset password) ends it at once;
//!   an expiry, or an owner that lost a permission the stream needs, at the next check
//!   ([`StreamLimits::recheck`]);
//! - **the client**: a chunk left unread for [`StreamLimits::stall`] drops the connection;
//! - **the station**: the shutdown signal ends the stream with an orderly last comment.
//!
//! Every client reads the one memory of [`EventStream`], so a slow one costs the others nothing.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::fmt::Write as _;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use axum::Extension;
use axum::body::{Body, Bytes};
use axum::extract::{RawQuery, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Serialize;
use swr_auth::{ApiPrincipal, AuthError, Authenticator, Scope, TokenEvent};
use swr_core::{ShutdownSignal, Subscription};
use tokio::sync::{Notify, watch};
use tokio::time::{Interval, Sleep, interval_at, sleep};

use super::common::{UNKNOWN, invalid, pairs};
use super::stream::{EventStream, EventType, Place, Step, StreamEvent, StreamLimits};
use crate::connections::ConnectionControl;
use crate::error::ApiError;
use crate::response::ApiFailure;
use crate::system::{ApiContext, format_time};

/// Events read from the memory at a time.
const BATCH: usize = 64;
/// How long a client that reconnects waits, in milliseconds (the `retry` field).
const RETRY_MS: u32 = 3_000;
/// The longest list of types a request names: the contract has six.
const MAX_TYPES: usize = 12;

const NO_BUFFERING: HeaderName = HeaderName::from_static("x-accel-buffering");

#[derive(Serialize)]
struct Data<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    time: &'a str,
    id: Option<&'a str>,
    resource: Option<String>,
}

fn encode(event: &StreamEvent) -> Bytes {
    let data = Data {
        kind: event.kind.name(),
        time: &event.time,
        id: (event.kind != EventType::Gap).then_some(event.object.as_str()),
        resource: event.resource(),
    };
    frame(event.seq, event.kind.name(), &data)
}

fn gap(resume_after: u64) -> Bytes {
    let time = format_time(SystemTime::now());
    let data = Data {
        kind: EventType::Gap.name(),
        time: &time,
        id: None,
        resource: None,
    };
    frame(resume_after, EventType::Gap.name(), &data)
}

fn frame(seq: u64, name: &str, data: &Data<'_>) -> Bytes {
    let json = serde_json::to_string(data).unwrap_or_default();
    let mut text = String::new();
    let _ = write!(text, "id: {seq}\nevent: {name}\ndata: {json}\n\n");
    Bytes::from(text)
}

fn comment(text: &str) -> Bytes {
    Bytes::from(format!(": {text}\n\n"))
}

/// The types a request asks for, each with its scope held; without the parameter, every type the
/// token may read.
fn selected(raw: Option<&str>, principal: &ApiPrincipal) -> Result<Vec<EventType>, ApiFailure> {
    let mut asked: Option<Vec<EventType>> = None;
    for (name, value) in pairs(raw, &[])? {
        if name != "types" {
            return Err(invalid(vec![UNKNOWN]));
        }
        let problem = || {
            invalid(vec![(
                "types",
                "external.invalid_parameter",
                "types lists event types separated by commas.",
            )])
        };
        let mut kinds = Vec::new();
        for text in value.split(',') {
            let kind = EventType::from_name(text).ok_or_else(problem)?;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if kinds.len() > MAX_TYPES {
            return Err(problem());
        }
        asked = Some(kinds);
    }
    let missing = |scope: Scope| {
        ApiFailure::from(swr_core::Error::from(AuthError::ScopeMissing {
            scope: scope.name(),
        }))
    };
    let kinds = match asked {
        Some(kinds) => {
            if let Some(kind) = kinds.iter().find(|kind| !principal.allows(kind.scope())) {
                return Err(missing(kind.scope()));
            }
            kinds
        }
        None => EventType::FILTERABLE
            .into_iter()
            .filter(|kind| principal.allows(kind.scope()))
            .collect(),
    };
    if kinds.is_empty() {
        return Err(missing(EventType::ProductStored.scope()));
    }
    Ok(kinds)
}

/// The `Last-Event-ID` the client sends again after a break; anything else is no id.
fn resume_point(headers: &HeaderMap) -> Option<u64> {
    headers
        .get("last-event-id")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

/// `GET /events`.
pub(super) async fn events(
    State(context): State<ApiContext>,
    Extension(principal): Extension<ApiPrincipal>,
    control: Option<Extension<ConnectionControl>>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let kinds = selected(raw.as_deref(), &principal)?;
    let auth = context
        .auth()
        .cloned()
        .ok_or_else(|| ApiFailure::api(ApiError::Internal))?;
    let stream = context.event_stream().clone();
    let place = stream
        .admit(principal.token_id)
        .ok_or_else(|| ApiFailure::api(ApiError::StreamLimit))?;
    let limits = *stream.limits();
    let last = resume_point(&headers).unwrap_or_else(|| stream.newest());
    let mut needed: Vec<Scope> = Vec::new();
    for kind in &kinds {
        if !needed.contains(&kind.scope()) {
            needed.push(kind.scope());
        }
    }
    let pulse = Arc::new(Pulse::default());
    tokio::spawn(watch_writes(
        Arc::clone(&pulse),
        place.clone(),
        limits.stall,
        control.map(|Extension(control)| control),
        principal.token_id,
    ));
    let mut pending = VecDeque::new();
    pending.push_back(Bytes::from(format!("retry: {RETRY_MS}\n\n")));
    let run = Run {
        woken: stream.watch(),
        shutdown: stream.shutdown(),
        revoked: auth.token_events().subscribe(16),
        checks: interval_at(
            tokio::time::Instant::now() + limits.recheck,
            limits.recheck.max(Duration::from_millis(1)),
        ),
        quiet: Box::pin(sleep(limits.keep_alive)),
        stream,
        auth,
        token_id: principal.token_id,
        needed,
        kinds,
        last,
        limits,
        pulse,
        pending,
        ending: false,
        place,
    };
    let body = Body::from_stream(futures_util::stream::unfold(run, step));
    let mut response = Response::new(body);
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/event-stream"),
    );
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("no-cache, no-transform"),
    );
    // Asks nginx, and the proxies that read it, not to hold the stream back.
    headers.insert(NO_BUFFERING, HeaderValue::from_static("no"));
    Ok(response)
}

/// When a chunk was handed to the transport and not yet asked for again, and whether the client was
/// dropped for it.
#[derive(Default)]
struct Pulse {
    writing: Mutex<Option<Instant>>,
    stalled: AtomicBool,
    closed: AtomicBool,
    done: Notify,
}

impl Pulse {
    fn writing_since(&self) -> Option<Instant> {
        *self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn set_writing(&self, since: Option<Instant>) {
        *self
            .writing
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = since;
    }
}

/// Drops a client that does not read: the body is asked for its next chunk only when the transport
/// took the last one, so a chunk left for `stall` means the client is not reading. The place is
/// given back and the connection closed, so a stuck client holds nothing.
async fn watch_writes(
    pulse: Arc<Pulse>,
    place: Place,
    stall: Duration,
    control: Option<ConnectionControl>,
    token_id: i64,
) {
    let every = (stall / 4).max(Duration::from_millis(5));
    loop {
        tokio::select! {
            () = pulse.done.notified() => return,
            () = sleep(every) => {}
        }
        if pulse.closed.load(Ordering::Acquire) {
            return;
        }
        if pulse
            .writing_since()
            .is_some_and(|at| at.elapsed() >= stall)
        {
            pulse.stalled.store(true, Ordering::Release);
            place.release();
            if let Some(control) = control {
                control.close();
            }
            swr_logging::network!(
                info,
                key_id = token_id,
                "event stream dropped: the client does not read"
            );
            return;
        }
    }
}

/// One open stream.
struct Run {
    stream: Arc<EventStream>,
    auth: Authenticator,
    token_id: i64,
    /// The scopes of the types asked for: the stream ends when the token or its owner loses one.
    needed: Vec<Scope>,
    kinds: Vec<EventType>,
    /// The number of the last event read from the memory.
    last: u64,
    limits: StreamLimits,
    woken: watch::Receiver<u64>,
    revoked: Subscription<TokenEvent>,
    checks: Interval,
    quiet: Pin<Box<Sleep>>,
    shutdown: ShutdownSignal,
    pulse: Arc<Pulse>,
    pending: VecDeque<Bytes>,
    ending: bool,
    place: Place,
}

impl Drop for Run {
    fn drop(&mut self) {
        // The place goes back now, not when the watchdog notices: a client that breaks and
        // reconnects at once must find it free.
        self.place.release();
        self.pulse.closed.store(true, Ordering::Release);
        self.pulse.done.notify_one();
    }
}

/// Why `Run::wait` returned.
enum Wake {
    Shutdown,
    Closed,
    Revoked,
    Check,
    Quiet,
    Event,
}

impl Run {
    /// Reads the memory after the last event; whether it moved.
    fn fill(&mut self) -> bool {
        match self.stream.after(self.last, BATCH) {
            Step::Idle => false,
            Step::Events(events) => {
                for event in &events {
                    self.last = event.seq;
                    if event.kind == EventType::Gap || self.kinds.contains(&event.kind) {
                        self.pending.push_back(encode(event));
                    }
                }
                true
            }
            Step::Gap { resume_after } => {
                self.pending.push_back(gap(resume_after));
                self.last = resume_after;
                true
            }
        }
    }

    /// Whether the token is still good and still opens what the stream sends.
    fn good(&self) -> bool {
        self.auth
            .api_token_standing(self.token_id)
            .is_some_and(|principal| self.needed.iter().all(|scope| principal.allows(*scope)))
    }

    fn end(&mut self, reason: &str) {
        self.pending.push_back(comment(&format!("end {reason}")));
        self.ending = true;
    }

    async fn wait(&mut self) {
        let wake = tokio::select! {
            biased;
            () = self.shutdown.wait() => Wake::Shutdown,
            delivery = self.revoked.recv() => match delivery {
                Some(delivery) => match delivery.event {
                    TokenEvent::Revoked { id, .. } if id == self.token_id => Wake::Revoked,
                    _ => Wake::Event,
                },
                None => Wake::Closed,
            },
            _ = self.checks.tick() => Wake::Check,
            () = &mut self.quiet => Wake::Quiet,
            changed = self.woken.changed() => if changed.is_ok() { Wake::Event } else { Wake::Closed },
        };
        match wake {
            Wake::Shutdown => self.end("shutdown"),
            Wake::Closed => self.end("closed"),
            Wake::Revoked => self.end("revoked"),
            Wake::Check if !self.good() => self.end("token"),
            Wake::Quiet => self.pending.push_back(comment("keep-alive")),
            Wake::Check | Wake::Event => {}
        }
    }
}

/// The next chunk of the body.
async fn step(mut run: Run) -> Option<(Result<Bytes, Infallible>, Run)> {
    // Asked again: the transport took the last chunk.
    run.pulse.set_writing(None);
    loop {
        if run.pulse.stalled.load(Ordering::Acquire) {
            return None;
        }
        if let Some(chunk) = run.pending.pop_front() {
            run.pulse.set_writing(Some(Instant::now()));
            let next = tokio::time::Instant::now() + run.limits.keep_alive;
            run.quiet.as_mut().reset(next);
            return Some((Ok(chunk), run));
        }
        if run.ending {
            return None;
        }
        if run.fill() {
            continue;
        }
        run.wait().await;
    }
}
