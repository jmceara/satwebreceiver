// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory of the event stream (task 365, ADR-041 decision 6): the last events in order, a
//! number for each, and the count of the open streams.
//!
//! One ring serves every client. A client holds only the number of the last event it was sent, so
//! a slow one costs nothing to the others and nothing to the producers: when the ring has gone past
//! it, it is told (`stream.gap`) and goes on from the oldest event kept. No queue grows with the
//! number of clients.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_auth::Scope;
use swr_core::{PerformanceProfile, ProfileId, ShutdownSignal};
use tokio::sync::watch;

use crate::system::format_time;

/// Events kept for resumption.
const MEMORY: usize = 1_024;
/// Events kept on the Raspberry Pi 3.
const PI3_MEMORY: usize = 256;
/// Streams of one token.
const PER_TOKEN: usize = 2;
/// Streams in all.
const TOTAL: usize = 8;
/// Streams in all on the Raspberry Pi 3.
const PI3_TOTAL: usize = 4;
/// A comment this often keeps the connection and the proxy alive.
const KEEP_ALIVE: Duration = Duration::from_secs(20);
/// A client that cannot be written to for this long is dropped.
const STALL: Duration = Duration::from_secs(30);
/// How often an open stream looks at its token again (the ADR allows 60 s after an expiry).
const RECHECK: Duration = Duration::from_secs(5);

/// The bounds of the event stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamLimits {
    /// Events kept in memory for `Last-Event-ID`.
    pub memory: usize,
    /// Streams open at once for one token.
    pub per_token: usize,
    /// Streams open at once in all.
    pub total: usize,
    /// Interval of the comment that keeps a quiet stream open.
    pub keep_alive: Duration,
    /// Time a client may leave a written chunk unread before the stream is dropped.
    pub stall: Duration,
    /// Interval between two checks that the token is still good.
    pub recheck: Duration,
}

impl Default for StreamLimits {
    fn default() -> Self {
        Self {
            memory: MEMORY,
            per_token: PER_TOKEN,
            total: TOTAL,
            keep_alive: KEEP_ALIVE,
            stall: STALL,
            recheck: RECHECK,
        }
    }
}

impl StreamLimits {
    /// The constants of the profile: the Raspberry Pi 3 has the lower ones.
    #[must_use]
    pub fn for_profile(profile: &PerformanceProfile) -> Self {
        let mut limits = Self::default();
        if profile.id() == ProfileId::RaspberryPi3 {
            limits.memory = PI3_MEMORY;
            limits.total = PI3_TOTAL;
        }
        limits
    }
}

/// What happened, as the stream names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EventType {
    ProductStored,
    ProductCompleted,
    ReceptionStarted,
    ReceptionEnded,
    AlertRaised,
    AlertEnded,
    /// Events were lost; never filtered out.
    Gap,
}

impl EventType {
    /// The types a client can ask for, in the order of the contract.
    pub(crate) const FILTERABLE: [Self; 6] = [
        Self::ProductStored,
        Self::ProductCompleted,
        Self::ReceptionStarted,
        Self::ReceptionEnded,
        Self::AlertRaised,
        Self::AlertEnded,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ProductStored => "product.stored",
            Self::ProductCompleted => "product.completed",
            Self::ReceptionStarted => "reception.started",
            Self::ReceptionEnded => "reception.ended",
            Self::AlertRaised => "alert.raised",
            Self::AlertEnded => "alert.ended",
            Self::Gap => "stream.gap",
        }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> {
        Self::FILTERABLE
            .into_iter()
            .find(|candidate| candidate.name() == name)
    }

    /// The scope a client needs to receive the type.
    pub(crate) fn scope(self) -> Scope {
        match self {
            Self::ProductStored | Self::ProductCompleted => Scope::ProductsRead,
            Self::ReceptionStarted | Self::ReceptionEnded => Scope::ReceptionsRead,
            Self::AlertRaised | Self::AlertEnded | Self::Gap => Scope::AlertsRead,
        }
    }

    /// The collection the resource of the event lives in.
    fn collection(self) -> &'static str {
        match self {
            Self::ProductStored | Self::ProductCompleted => "products",
            Self::ReceptionStarted | Self::ReceptionEnded => "receptions",
            Self::AlertRaised | Self::AlertEnded | Self::Gap => "alerts",
        }
    }
}

/// One event of the memory.
#[derive(Debug)]
pub(crate) struct StreamEvent {
    /// Its number: the SSE `id`, increasing, never reused in a run.
    pub(crate) seq: u64,
    pub(crate) kind: EventType,
    /// UTC.
    pub(crate) time: String,
    /// The identifier of the product, reception or alert; empty for a gap.
    pub(crate) object: String,
}

impl StreamEvent {
    /// The address of the object, which the client reads for the state.
    pub(crate) fn resource(&self) -> Option<String> {
        (self.kind != EventType::Gap).then(|| {
            format!(
                "{}/{}/{}",
                super::EXTERNAL_V1,
                self.kind.collection(),
                self.object
            )
        })
    }
}

/// What a client finds after the last event it was sent.
#[derive(Debug)]
pub(crate) enum Step {
    /// Nothing new.
    Idle,
    /// The next events, in order.
    Events(Vec<Arc<StreamEvent>>),
    /// Events were lost; the client goes on after `resume_after`.
    Gap { resume_after: u64 },
}

struct State {
    next: u64,
    ring: VecDeque<Arc<StreamEvent>>,
    per_token: HashMap<i64, usize>,
    open: usize,
}

/// The memory and the counts of the event stream of one station.
pub(crate) struct EventStream {
    limits: StreamLimits,
    state: Mutex<State>,
    newest: watch::Sender<u64>,
    shutdown: OnceLock<ShutdownSignal>,
}

impl EventStream {
    /// A stream whose numbers start at the time, in milliseconds: after a restart every number is
    /// higher than any of the run before, so an old `Last-Event-ID` is always beyond the memory.
    pub(crate) fn new(limits: StreamLimits) -> Self {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |since| u64::try_from(since.as_millis()).unwrap_or(1))
            .max(1);
        Self::seeded(limits, seed)
    }

    pub(crate) fn seeded(limits: StreamLimits, first: u64) -> Self {
        let first = first.max(1);
        Self {
            limits,
            state: Mutex::new(State {
                next: first,
                ring: VecDeque::new(),
                per_token: HashMap::new(),
                open: 0,
            }),
            newest: watch::channel(first - 1).0,
            shutdown: OnceLock::new(),
        }
    }

    pub(crate) fn limits(&self) -> &StreamLimits {
        &self.limits
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Streams open now.
    pub(crate) fn open(&self) -> usize {
        self.lock().open
    }

    /// The signal that ends the streams: the one of the server, once it started.
    pub(crate) fn attach_shutdown(&self, shutdown: ShutdownSignal) {
        let _ = self.shutdown.set(shutdown);
    }

    pub(crate) fn shutdown(&self) -> ShutdownSignal {
        self.shutdown.get().cloned().unwrap_or_default()
    }

    /// Notes an event and wakes the streams.
    pub(crate) fn record(&self, kind: EventType, object: &str) {
        let seq = {
            let mut state = self.lock();
            let seq = state.next;
            state.next += 1;
            state.ring.push_back(Arc::new(StreamEvent {
                seq,
                kind,
                time: format_time(SystemTime::now()),
                object: object.to_owned(),
            }));
            while state.ring.len() > self.limits.memory.max(1) {
                state.ring.pop_front();
            }
            seq
        };
        self.newest.send_replace(seq);
    }

    /// Notes that events were lost before they reached the memory.
    pub(crate) fn record_loss(&self) {
        self.record(EventType::Gap, "");
    }

    /// The number of the newest event; a new client starts after it.
    pub(crate) fn newest(&self) -> u64 {
        self.lock().next - 1
    }

    /// Wakes a stream when something is recorded.
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.newest.subscribe()
    }

    /// What follows `last`, at most `most` events.
    pub(crate) fn after(&self, last: u64, most: usize) -> Step {
        let state = self.lock();
        let newest = state.next - 1;
        if last == newest {
            return Step::Idle;
        }
        if last > newest {
            return Step::Gap {
                resume_after: newest,
            };
        }
        match state.ring.front() {
            Some(front) if front.seq <= last + 1 => {
                let skip = usize::try_from(last + 1 - front.seq).unwrap_or(usize::MAX);
                Step::Events(state.ring.iter().skip(skip).take(most).cloned().collect())
            }
            Some(front) => Step::Gap {
                resume_after: front.seq - 1,
            },
            None => Step::Gap {
                resume_after: newest,
            },
        }
    }

    /// Takes a place for a stream of `token`, or `None` when the token or the station has its
    /// share open.
    pub(crate) fn admit(self: &Arc<Self>, token: i64) -> Option<Place> {
        let mut state = self.lock();
        let own = state.per_token.get(&token).copied().unwrap_or(0);
        if own >= self.limits.per_token || state.open >= self.limits.total {
            return None;
        }
        state.per_token.insert(token, own + 1);
        state.open += 1;
        Some(Place {
            inner: Arc::new(PlaceInner {
                stream: Arc::clone(self),
                token,
                released: AtomicBool::new(false),
            }),
        })
    }
}

struct PlaceInner {
    stream: Arc<EventStream>,
    token: i64,
    released: AtomicBool,
}

impl PlaceInner {
    fn release(&self) {
        if self.released.swap(true, Ordering::AcqRel) {
            return;
        }
        let mut state = self.stream.lock();
        state.open = state.open.saturating_sub(1);
        if let Some(own) = state.per_token.get_mut(&self.token) {
            *own = own.saturating_sub(1);
            if *own == 0 {
                state.per_token.remove(&self.token);
            }
        }
    }
}

impl Drop for PlaceInner {
    fn drop(&mut self) {
        self.release();
    }
}

/// The place of one open stream; it is given back when the last copy is dropped or on
/// [`Place::release`], whichever comes first.
#[derive(Clone)]
pub(crate) struct Place {
    inner: Arc<PlaceInner>,
}

impl Place {
    /// Gives the place back now (a stalled client); a second call does nothing.
    pub(crate) fn release(&self) {
        self.inner.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(memory: usize) -> Arc<EventStream> {
        Arc::new(EventStream::seeded(
            StreamLimits {
                memory,
                ..StreamLimits::default()
            },
            100,
        ))
    }

    fn numbers(step: &Step) -> Vec<u64> {
        match step {
            Step::Events(events) => events.iter().map(|e| e.seq).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn events_have_increasing_numbers_and_a_client_reads_after_its_last() {
        let s = stream(8);
        assert!(matches!(s.after(s.newest(), 10), Step::Idle));
        for id in ["a", "b", "c"] {
            s.record(EventType::ProductStored, id);
        }
        assert_eq!(numbers(&s.after(99, 10)), [100, 101, 102]);
        assert_eq!(numbers(&s.after(100, 10)), [101, 102]);
        assert_eq!(numbers(&s.after(99, 2)), [100, 101]);
        assert!(matches!(s.after(102, 10), Step::Idle));
        let Step::Events(events) = s.after(99, 1) else {
            panic!("events");
        };
        assert_eq!(
            events[0].resource().as_deref(),
            Some("/api/external/v1/products/a")
        );
    }

    #[test]
    fn the_memory_is_bounded_and_a_client_beyond_it_gets_a_gap() {
        let s = stream(3);
        for id in ["a", "b", "c", "d", "e"] {
            s.record(EventType::AlertRaised, id);
        }
        // Kept: 102, 103, 104. A client at 100 lost 101; one at 101 lost nothing.
        assert!(matches!(s.after(100, 10), Step::Gap { resume_after: 101 }));
        assert_eq!(numbers(&s.after(101, 10)), [102, 103, 104]);
        // From the future (another run) and with nothing kept at all.
        assert!(matches!(
            s.after(u64::MAX, 10),
            Step::Gap { resume_after: 104 }
        ));
        let empty = stream(3);
        assert!(matches!(empty.after(5, 10), Step::Gap { resume_after: 99 }));
    }

    #[test]
    fn a_loss_before_the_memory_is_an_event_of_its_own() {
        let s = stream(8);
        s.record_loss();
        let Step::Events(events) = s.after(99, 10) else {
            panic!("events");
        };
        assert_eq!(events[0].kind, EventType::Gap);
        assert_eq!(events[0].resource(), None);
    }

    #[test]
    fn places_are_bounded_for_each_token_and_in_all_and_given_back_once() {
        let s = Arc::new(EventStream::seeded(
            StreamLimits {
                per_token: 2,
                total: 3,
                ..StreamLimits::default()
            },
            1,
        ));
        let a1 = s.admit(1).unwrap();
        let _a2 = s.admit(1).unwrap();
        assert!(s.admit(1).is_none(), "two for each token");
        let _b1 = s.admit(2).unwrap();
        assert!(s.admit(3).is_none(), "three in all");
        assert_eq!(s.open(), 3);
        a1.release();
        a1.release();
        drop(a1);
        assert_eq!(s.open(), 2);
        let _c = s.admit(3).unwrap();
        assert_eq!(s.open(), 3);
    }

    #[test]
    fn every_filterable_type_has_a_name_that_reads_back_and_a_scope() {
        for kind in EventType::FILTERABLE {
            assert_eq!(EventType::from_name(kind.name()), Some(kind));
            let _ = kind.scope();
        }
        assert_eq!(EventType::from_name("stream.gap"), None);
        assert_eq!(EventType::from_name("security.login"), None);
    }

    #[test]
    fn the_defaults_are_the_numbers_of_the_adr() {
        let default = StreamLimits::default();
        assert_eq!(
            (default.memory, default.per_token, default.total),
            (1_024, 2, 8)
        );
    }
}
