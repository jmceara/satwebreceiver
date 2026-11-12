// SPDX-License-Identifier: GPL-3.0-or-later

//! Bounded queues of the sample path (task 058): a single-producer queue with an explicit overflow
//! policy, and a fan-out of one producer to several such queues.
//!
//! - **Bounded.** The capacity is fixed at construction (from the performance profile:
//!   `processingQueueCapacity`, `tapQueueCapacity`, …); nothing grows.
//! - **The producer never blocks.** A push on a full queue applies the queue's [`OverflowPolicy`] and
//!   returns at once; every item that does not reach the consumer is counted.
//! - **Gaps are reported where they are.** Every offered item gets a sequence number; the consumer
//!   receives each item with the count of items lost just before it ([`Received::lost`]), so the
//!   discontinuity flag lands on the first delivered item after the gap, whatever the policy.
//! - **No allocation** on push or pop after construction, and no lock: the ring is the lock-free
//!   bounded queue of `concurrent-queue`; a consumer waiting in [`Receiver::pop_timeout`] is woken
//!   with a thread unpark.
//! - **Waiting for room is opt-in.** A producer that must not lose items (a link between two
//!   pipeline threads, task 070) calls [`Sender::wait_room`] before its push: it parks until the
//!   consumer takes an item, the queue closes or the timeout ends. The push itself never blocks.
//!
//! Design and measurements: `docs/modules/swr-core.md#bounded-queues`.

mod fanout;

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use concurrent_queue::{ConcurrentQueue, ForcePushError, PopError, PushError};

pub use fanout::{FanOutPushed, FanOutSender, fan_out};

/// What a push does when the queue is full.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OverflowPolicy {
    /// The new item is dropped and counted; the queued items are kept. For a consumer that must
    /// see contiguous runs (the processing queue).
    DropNewest,
    /// The oldest queued item is dropped and counted; the new item is queued. For a consumer that
    /// wants the most recent data (spectrum tap).
    DropOldest,
    /// The new item is handed back to the producer ([`Pushed::Rejected`]) and counted. The
    /// producer decides; a later push of the same item is a new item (the gap stays reported).
    Reject,
}

impl OverflowPolicy {
    /// Stable `snake_case` identifier.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DropNewest => "drop_newest",
            Self::DropOldest => "drop_oldest",
            Self::Reject => "reject",
        }
    }
}

/// Errors of queue construction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    /// A capacity of 0, or a fan-out with no output.
    InvalidCapacity,
}

impl std::fmt::Display for QueueError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCapacity => f.write_str("a queue needs a capacity of at least 1"),
        }
    }
}

impl std::error::Error for QueueError {}

/// Result of a push.
#[derive(Debug, PartialEq, Eq)]
pub enum Pushed<T> {
    /// Queued.
    Accepted,
    /// Queued after dropping the oldest queued item (`DropOldest`).
    DroppedOldest,
    /// The queue was full; the new item was dropped (`DropNewest`).
    DroppedNewest,
    /// The queue was full; the item is handed back (`Reject`).
    Rejected(T),
    /// The consumer is gone or the queue was closed; the item is handed back, nothing is counted.
    Closed(T),
}

impl<T> Pushed<T> {
    /// Whether the item is in the queue.
    #[must_use]
    pub fn is_queued(&self) -> bool {
        matches!(self, Self::Accepted | Self::DroppedOldest)
    }
}

/// An item with the number of items lost immediately before it.
#[derive(Debug, PartialEq, Eq)]
pub struct Received<T> {
    /// The item.
    pub item: T,
    /// Items offered to this queue after the previous delivered item and never delivered
    /// (dropped by the policy or rejected).
    pub lost: u64,
}

impl<T> Received<T> {
    /// Whether items were lost before this one.
    #[must_use]
    pub fn discontinuity(&self) -> bool {
        self.lost > 0
    }
}

/// Why a non-blocking pop returned nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TryPopError {
    /// Nothing queued now.
    Empty,
    /// Closed and drained: nothing will come.
    Closed,
}

/// What [`Sender::wait_room`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// The queue has room for one item: the next push of this (single) producer is queued.
    Available,
    /// The queue stayed full for the whole timeout.
    Timeout,
    /// The queue is closed: a push would return `Closed`.
    Closed,
}

/// Why a blocking pop returned nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopTimeoutError {
    /// Nothing arrived within the timeout.
    Timeout,
    /// Closed and drained: nothing will come.
    Closed,
}

/// Counters of one queue, read from atomics at any time (hook of the processing metrics, task 066).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueStats {
    /// Fixed capacity.
    pub capacity: usize,
    /// Items queued now.
    pub len: usize,
    /// Highest number of items queued at once.
    pub high_water: usize,
    /// Items offered by the producer (queued, dropped or rejected; not those pushed after close).
    pub offered: u64,
    /// Items handed to the consumer.
    pub delivered: u64,
    /// New items dropped on a full queue (`DropNewest`).
    pub dropped_newest: u64,
    /// Queued items dropped to make room (`DropOldest`).
    pub dropped_oldest: u64,
    /// Items handed back on a full queue (`Reject`).
    pub rejected: u64,
}

impl QueueStats {
    /// Every item that will never reach the consumer because of the capacity.
    #[must_use]
    pub fn lost(&self) -> u64 {
        self.dropped_newest + self.dropped_oldest + self.rejected
    }

    /// Fill in percent of the capacity (input of the degradation load signal, task 059).
    #[must_use]
    pub fn fill_percent(&self) -> u32 {
        let percent = self.len.saturating_mul(100) / self.capacity.max(1);
        u32::try_from(percent.min(100)).unwrap_or(100)
    }
}

/// State shared by the two ends of a queue.
struct Shared<T> {
    ring: ConcurrentQueue<(u64, T)>,
    policy: OverflowPolicy,
    capacity: usize,
    high_water: AtomicUsize,
    offered: AtomicU64,
    delivered: AtomicU64,
    dropped_newest: AtomicU64,
    dropped_oldest: AtomicU64,
    rejected: AtomicU64,
    /// The consumer is about to park and wants an unpark.
    waiting: AtomicBool,
    /// Thread of the consumer's blocking pops, bound by the first one.
    consumer: OnceLock<Thread>,
    /// The producer is about to park in `wait_room` and wants an unpark.
    producer_waiting: AtomicBool,
    /// Thread of the producer's `wait_room`, bound by the first call.
    producer: OnceLock<Thread>,
}

impl<T> Shared<T> {
    fn new(capacity: usize, policy: OverflowPolicy) -> Result<Self, QueueError> {
        if capacity == 0 {
            return Err(QueueError::InvalidCapacity);
        }
        Ok(Self {
            ring: ConcurrentQueue::bounded(capacity),
            policy,
            capacity,
            high_water: AtomicUsize::new(0),
            offered: AtomicU64::new(0),
            delivered: AtomicU64::new(0),
            dropped_newest: AtomicU64::new(0),
            dropped_oldest: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            waiting: AtomicBool::new(false),
            consumer: OnceLock::new(),
            producer_waiting: AtomicBool::new(false),
            producer: OnceLock::new(),
        })
    }

    fn stats(&self) -> QueueStats {
        QueueStats {
            capacity: self.capacity,
            len: self.ring.len(),
            high_water: self.high_water.load(Ordering::Relaxed),
            offered: self.offered.load(Ordering::Relaxed),
            delivered: self.delivered.load(Ordering::Relaxed),
            dropped_newest: self.dropped_newest.load(Ordering::Relaxed),
            dropped_oldest: self.dropped_oldest.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
        }
    }

    /// Wakes a consumer parked in `pop_timeout`. Lock-free.
    fn wake(&self) {
        // Pairs with the fence of the consumer between `waiting = true` and its last check.
        fence(Ordering::SeqCst);
        if self.waiting.load(Ordering::SeqCst)
            && let Some(thread) = self.consumer.get()
        {
            thread.unpark();
        }
    }

    /// Wakes a producer parked in `wait_room`. Lock-free; called after each pop.
    fn wake_producer(&self) {
        // Pairs with the fence of the producer between `producer_waiting = true` and its last
        // check.
        fence(Ordering::SeqCst);
        if self.producer_waiting.load(Ordering::SeqCst)
            && let Some(thread) = self.producer.get()
        {
            thread.unpark();
        }
    }

    fn close(&self) {
        self.ring.close();
        self.wake();
        self.wake_producer();
    }

    /// Pushes one item with sequence number `sequence`.
    fn push(&self, sequence: u64, item: T) -> Pushed<T> {
        if self.ring.is_closed() {
            return Pushed::Closed(item);
        }
        let outcome = match self.policy {
            OverflowPolicy::DropOldest => match self.ring.force_push((sequence, item)) {
                Ok(None) => Pushed::Accepted,
                Ok(Some(old)) => {
                    drop(old);
                    self.dropped_oldest.fetch_add(1, Ordering::Relaxed);
                    Pushed::DroppedOldest
                }
                Err(ForcePushError((_, item))) => return Pushed::Closed(item),
            },
            OverflowPolicy::DropNewest | OverflowPolicy::Reject => {
                match self.ring.push((sequence, item)) {
                    Ok(()) => Pushed::Accepted,
                    Err(PushError::Closed((_, item))) => return Pushed::Closed(item),
                    Err(PushError::Full((_, item))) => {
                        if self.policy == OverflowPolicy::Reject {
                            self.rejected.fetch_add(1, Ordering::Relaxed);
                            Pushed::Rejected(item)
                        } else {
                            drop(item);
                            self.dropped_newest.fetch_add(1, Ordering::Relaxed);
                            Pushed::DroppedNewest
                        }
                    }
                }
            }
        };
        self.offered.fetch_add(1, Ordering::Relaxed);
        if outcome.is_queued() {
            self.high_water
                .fetch_max(self.ring.len(), Ordering::Relaxed);
            self.wake();
        }
        outcome
    }
}

/// A read-only view of a queue: its counters and whether it is closed. Taken from either end with
/// `monitor()`, it keeps the queue's memory alive but never its items' consumer or producer role,
/// so a supervisor (status, metrics) can read a queue whose ends live on other threads. Cloning
/// shares it.
pub struct QueueMonitor<T> {
    shared: Arc<Shared<T>>,
}

impl<T> QueueMonitor<T> {
    /// Counters of the queue.
    #[must_use]
    pub fn stats(&self) -> QueueStats {
        self.shared.stats()
    }

    /// Whether the queue is closed (by either end).
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.ring.is_closed()
    }

    /// The overflow policy.
    #[must_use]
    pub fn policy(&self) -> OverflowPolicy {
        self.shared.policy
    }
}

impl<T> Clone for QueueMonitor<T> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> std::fmt::Debug for QueueMonitor<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QueueMonitor")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

/// Builds a single-producer, single-consumer bounded queue.
///
/// # Errors
///
/// `InvalidCapacity` for a capacity of 0.
pub fn bounded<T>(
    capacity: usize,
    policy: OverflowPolicy,
) -> Result<(Sender<T>, Receiver<T>), QueueError> {
    let shared = Arc::new(Shared::new(capacity, policy)?);
    Ok((
        Sender {
            shared: Arc::clone(&shared),
            next: 0,
        },
        Receiver {
            shared,
            expected: 0,
        },
    ))
}

/// Producer end. Not `Clone`: one producer per queue. Dropping it closes the queue; the consumer
/// drains what is queued, then sees `Closed`.
pub struct Sender<T> {
    shared: Arc<Shared<T>>,
    /// Sequence number of the next offered item.
    next: u64,
}

impl<T> Sender<T> {
    /// Offers an item; never blocks. See [`OverflowPolicy`].
    pub fn push(&mut self, item: T) -> Pushed<T> {
        let outcome = self.shared.push(self.next, item);
        if !matches!(outcome, Pushed::Closed(_)) {
            self.next += 1;
        }
        outcome
    }

    /// Waits up to `timeout` until the queue has room for one item or is closed; never pushes.
    ///
    /// For a producer that waits instead of losing (backpressure): with one producer, room seen
    /// here is still there at its next push. The consumer's pops and a close wake it (thread
    /// unpark, no polling). The first call binds the producer to the calling thread; calls from
    /// another thread still work, by polling every millisecond. Allocates nothing.
    pub fn wait_room(&mut self, timeout: Duration) -> Room {
        let start = Instant::now();
        let bound =
            self.shared.producer.get_or_init(thread::current).id() == thread::current().id();
        let ready = |shared: &Shared<T>| {
            if shared.ring.is_closed() {
                Some(Room::Closed)
            } else if shared.ring.is_full() {
                None
            } else {
                Some(Room::Available)
            }
        };
        loop {
            if let Some(room) = ready(&self.shared) {
                return room;
            }
            let Some(remaining) = timeout
                .checked_sub(start.elapsed())
                .filter(|r| !r.is_zero())
            else {
                return Room::Timeout;
            };
            if !bound {
                thread::park_timeout(remaining.min(Duration::from_millis(1)));
                continue;
            }
            self.shared.producer_waiting.store(true, Ordering::SeqCst);
            // Pairs with the fence of `Shared::wake_producer`: either the consumer sees
            // `producer_waiting`, or this check sees its pop (or the close).
            fence(Ordering::SeqCst);
            let room = ready(&self.shared);
            if room.is_none() {
                thread::park_timeout(remaining);
            }
            self.shared.producer_waiting.store(false, Ordering::SeqCst);
            if let Some(room) = room {
                return room;
            }
        }
    }

    /// Closes the queue (shutdown signal): later pushes return `Closed`, the consumer drains.
    pub fn close(&self) {
        self.shared.close();
    }

    /// Whether the queue is closed (by either end).
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.ring.is_closed()
    }

    /// Counters of the queue.
    #[must_use]
    pub fn stats(&self) -> QueueStats {
        self.shared.stats()
    }

    /// The overflow policy.
    #[must_use]
    pub fn policy(&self) -> OverflowPolicy {
        self.shared.policy
    }

    /// A read-only view of the queue's counters that outlives this end.
    #[must_use]
    pub fn monitor(&self) -> QueueMonitor<T> {
        QueueMonitor {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        self.shared.close();
    }
}

impl<T> std::fmt::Debug for Sender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

/// Consumer end. Dropping it closes the queue: the producer's pushes return `Closed` and the queued
/// items are dropped with the queue.
pub struct Receiver<T> {
    shared: Arc<Shared<T>>,
    /// Sequence number the next item has when nothing was lost.
    expected: u64,
}

impl<T> Receiver<T> {
    fn deliver(&mut self, (sequence, item): (u64, T)) -> Received<T> {
        let lost = sequence.saturating_sub(self.expected);
        self.expected = sequence + 1;
        self.shared.delivered.fetch_add(1, Ordering::Relaxed);
        self.shared.wake_producer();
        Received { item, lost }
    }

    /// Takes the oldest queued item, if any. Never blocks.
    ///
    /// # Errors
    ///
    /// `Empty` when nothing is queued; `Closed` when the queue is closed and drained.
    pub fn try_pop(&mut self) -> Result<Received<T>, TryPopError> {
        match self.shared.ring.pop() {
            Ok(entry) => Ok(self.deliver(entry)),
            Err(PopError::Empty) => Err(TryPopError::Empty),
            Err(PopError::Closed) => Err(TryPopError::Closed),
        }
    }

    /// Takes the oldest queued item, waiting up to `timeout` for one.
    ///
    /// The first call binds the consumer to the calling thread, which the producer unparks; calls
    /// from another thread still work, by polling every millisecond. Allocates nothing.
    ///
    /// # Errors
    ///
    /// `Timeout` when nothing arrived in time; `Closed` when the queue is closed and drained.
    pub fn pop_timeout(&mut self, timeout: Duration) -> Result<Received<T>, PopTimeoutError> {
        let start = Instant::now();
        let bound =
            self.shared.consumer.get_or_init(thread::current).id() == thread::current().id();
        loop {
            match self.try_pop() {
                Ok(received) => return Ok(received),
                Err(TryPopError::Closed) => return Err(PopTimeoutError::Closed),
                Err(TryPopError::Empty) => {}
            }
            let Some(remaining) = timeout
                .checked_sub(start.elapsed())
                .filter(|r| !r.is_zero())
            else {
                return Err(PopTimeoutError::Timeout);
            };
            if !bound {
                thread::park_timeout(remaining.min(Duration::from_millis(1)));
                continue;
            }
            self.shared.waiting.store(true, Ordering::SeqCst);
            // Pairs with the fence of `Shared::wake`: either the producer sees `waiting`, or this
            // check sees its item (or the close).
            fence(Ordering::SeqCst);
            match self.try_pop() {
                Ok(received) => {
                    self.shared.waiting.store(false, Ordering::SeqCst);
                    return Ok(received);
                }
                Err(TryPopError::Closed) => {
                    self.shared.waiting.store(false, Ordering::SeqCst);
                    return Err(PopTimeoutError::Closed);
                }
                Err(TryPopError::Empty) => thread::park_timeout(remaining),
            }
            self.shared.waiting.store(false, Ordering::SeqCst);
        }
    }

    /// Closes the queue from the consumer side.
    pub fn close(&self) {
        self.shared.close();
    }

    /// Whether the queue is closed (by either end).
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.ring.is_closed()
    }

    /// Counters of the queue.
    #[must_use]
    pub fn stats(&self) -> QueueStats {
        self.shared.stats()
    }

    /// A read-only view of the queue's counters that outlives this end.
    #[must_use]
    pub fn monitor(&self) -> QueueMonitor<T> {
        QueueMonitor {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.shared.ring.close();
        self.shared.wake_producer();
        // The queued items are dropped now, on the consumer's thread, not when the producer
        // drops its end: a pool block held by a detached consumer returns to its pool at once.
        while self.shared.ring.pop().is_ok() {}
    }
}

impl<T> std::fmt::Debug for Receiver<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Receiver")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests;
