// SPDX-License-Identifier: GPL-3.0-or-later

//! The event bus: notifications from any context to any number of subscribers.
//!
//! Every subscription has its own bounded queue. Publishing never blocks and never waits for a
//! subscriber: when a queue is full the **oldest** event of that subscriber is replaced and a
//! counter is incremented, and the subscriber learns how many events it lost with the next event
//! it receives. A subscriber that stops reading therefore costs a fixed amount of memory and
//! never delays a publisher or another subscriber
//! ([data-flow.md](../../../docs/architecture/data-flow.md), rule 6). The bus does not depend on a
//! runtime ([ADR-013](../../../docs/architecture/decisions/ADR-013-runtime-agnostic-core.md)):
//! subscribers receive from a dedicated thread (`recv_blocking`, `try_recv`) or from an
//! asynchronous task (`recv`).
//!
//! The bus carries notifications, not samples and not commands.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use async_channel::{Receiver, Sender, TryRecvError};

/// Smallest queue a subscription can have.
const MIN_CAPACITY: usize = 1;

/// A bus of events of type `T`. Cloning shares the same bus.
///
/// `T` is cloned once per subscriber, so it should be cheap to clone (handles, `Arc`s).
#[derive(Debug)]
pub struct EventBus<T> {
    shared: Arc<Shared<T>>,
}

#[derive(Debug)]
struct Shared<T> {
    subscribers: Mutex<Vec<Slot<T>>>,
    closed: AtomicBool,
    published: AtomicU64,
}

#[derive(Debug)]
struct Slot<T> {
    sender: Sender<T>,
    counters: Arc<Counters>,
}

#[derive(Debug, Default)]
struct Counters {
    /// Lost events not yet reported to the subscriber.
    unreported: AtomicU64,
    /// Every event lost since the subscription was made.
    total: AtomicU64,
}

impl<T> Clone for EventBus<T> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<T: Clone> Default for EventBus<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> EventBus<T> {
    /// A bus with no subscriber.
    #[must_use]
    pub fn new() -> Self {
        Self {
            shared: Arc::new(Shared {
                subscribers: Mutex::new(Vec::new()),
                closed: AtomicBool::new(false),
                published: AtomicU64::new(0),
            }),
        }
    }

    /// Subscribes with a queue of `capacity` events (at least 1). The subscription receives the
    /// events published from now on. On a closed bus the subscription is closed already.
    #[must_use]
    pub fn subscribe(&self, capacity: usize) -> Subscription<T> {
        let (sender, receiver) = async_channel::bounded(capacity.max(MIN_CAPACITY));
        let counters = Arc::new(Counters::default());
        let mut subscribers = lock(&self.shared.subscribers);
        if self.shared.closed.load(Ordering::Acquire) {
            sender.close();
        } else {
            subscribers.push(Slot {
                sender,
                counters: Arc::clone(&counters),
            });
        }
        Subscription {
            receiver,
            counters,
            capacity: capacity.max(MIN_CAPACITY),
        }
    }

    /// Publishes an event to every subscriber. Never blocks and never waits for a subscriber; a
    /// full queue loses its oldest event, which is counted. Subscriptions that were dropped are
    /// removed.
    pub fn publish(&self, event: T) {
        if self.shared.closed.load(Ordering::Acquire) {
            return;
        }
        self.shared.published.fetch_add(1, Ordering::Relaxed);
        let mut subscribers = lock(&self.shared.subscribers);
        let Some(last) = subscribers.len().checked_sub(1) else {
            return;
        };
        let mut index = 0;
        let mut event = Some(event);
        subscribers.retain(|slot| {
            // The last subscriber receives the original, the others a clone.
            let message = if index == last {
                event.take()
            } else {
                event.clone()
            };
            index += 1;
            let Some(message) = message else {
                return true;
            };
            match slot.sender.force_send(message) {
                Ok(None) => true,
                Ok(Some(_replaced)) => {
                    slot.counters.unreported.fetch_add(1, Ordering::Relaxed);
                    slot.counters.total.fetch_add(1, Ordering::Relaxed);
                    true
                }
                Err(_closed) => false,
            }
        });
    }

    /// Closes the bus: subscribers receive what is still queued, then `None`; later events are
    /// ignored.
    pub fn close(&self) {
        let mut subscribers = lock(&self.shared.subscribers);
        self.shared.closed.store(true, Ordering::Release);
        for slot in subscribers.drain(..) {
            slot.sender.close();
        }
    }

    /// Number of live subscriptions.
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        lock(&self.shared.subscribers)
            .iter()
            .filter(|slot| !slot.sender.is_closed())
            .count()
    }

    /// Number of events published since the bus was created.
    #[must_use]
    pub fn published(&self) -> u64 {
        self.shared.published.load(Ordering::Relaxed)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The receiving side of one subscription. Dropping it unsubscribes.
#[derive(Debug)]
pub struct Subscription<T> {
    receiver: Receiver<T>,
    counters: Arc<Counters>,
    capacity: usize,
}

/// An event with the number of events this subscription lost before it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delivery<T> {
    /// The event.
    pub event: T,
    /// Events lost to a full queue since the previous delivery.
    pub dropped: u64,
}

impl<T> Subscription<T> {
    fn deliver(&self, event: T) -> Delivery<T> {
        Delivery {
            event,
            dropped: self.counters.unreported.swap(0, Ordering::Relaxed),
        }
    }

    /// Waits for the next event; `None` once the bus is closed and the queue is empty.
    pub async fn recv(&self) -> Option<Delivery<T>> {
        let event = self.receiver.recv().await.ok()?;
        Some(self.deliver(event))
    }

    /// Blocks the calling thread for the next event; `None` once the bus is closed and the queue
    /// is empty. For dedicated threads only.
    #[must_use]
    pub fn recv_blocking(&self) -> Option<Delivery<T>> {
        let event = self.receiver.recv_blocking().ok()?;
        Some(self.deliver(event))
    }

    /// The next event if one is queued. Never blocks.
    #[must_use]
    pub fn try_recv(&self) -> Option<Delivery<T>> {
        match self.receiver.try_recv() {
            Ok(event) => Some(self.deliver(event)),
            Err(TryRecvError::Empty | TryRecvError::Closed) => None,
        }
    }

    /// Events waiting in the queue.
    #[must_use]
    pub fn len(&self) -> usize {
        self.receiver.len()
    }

    /// Whether no event is waiting.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.receiver.is_empty()
    }

    /// Capacity of the queue.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Events this subscription lost to a full queue since it was made.
    #[must_use]
    pub fn dropped_total(&self) -> u64 {
        self.counters.total.load(Ordering::Relaxed)
    }
}

/// A notification addressed to a named channel, the event of the Web API channels.
///
/// `data` is the JSON text of the channel's data object, rendered **once** by the producer, so
/// that sending it to many clients costs no serialization and no copy. The shape of the data of
/// each channel is documented with the channel (`docs/modules/swr-api.md`). Cloning copies two
/// pointers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEvent {
    channel: Arc<str>,
    time: SystemTime,
    data: Arc<str>,
}

impl ChannelEvent {
    /// An event for `channel` (`<area>.<subject>`), published at `time`, carrying the JSON text
    /// `data`.
    #[must_use]
    pub fn new(channel: impl Into<Arc<str>>, time: SystemTime, data: impl Into<Arc<str>>) -> Self {
        Self {
            channel: channel.into(),
            time,
            data: data.into(),
        }
    }

    /// The channel name.
    #[must_use]
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// The channel name as a shared handle.
    #[must_use]
    pub fn channel_arc(&self) -> &Arc<str> {
        &self.channel
    }

    /// The moment of publication.
    #[must_use]
    pub fn time(&self) -> SystemTime {
        self.time
    }

    /// The JSON text of the data.
    #[must_use]
    pub fn data(&self) -> &str {
        &self.data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::task::{Context, Poll, Wake, Waker};
    use std::thread;
    use std::time::{Duration, Instant};

    /// Drives a future to completion on the calling thread (the core has no runtime).
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        struct Unpark(thread::Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
            thread::park_timeout(Duration::from_secs(5));
        }
    }

    #[test]
    fn events_reach_every_subscriber_in_order() {
        let bus = EventBus::new();
        let first = bus.subscribe(8);
        let second = bus.subscribe(8);
        for value in 1..=3 {
            bus.publish(value);
        }
        for subscription in [&first, &second] {
            let received: Vec<_> = std::iter::from_fn(|| subscription.try_recv())
                .map(|d| (d.event, d.dropped))
                .collect();
            assert_eq!(received, [(1, 0), (2, 0), (3, 0)]);
        }
        assert_eq!(bus.published(), 3);
    }

    #[test]
    fn a_full_queue_loses_its_oldest_event_and_reports_the_loss() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(3);
        for value in 1..=10 {
            bus.publish(value);
        }
        assert_eq!(subscription.len(), 3);
        assert_eq!(subscription.capacity(), 3);
        assert_eq!(subscription.dropped_total(), 7);
        let first = subscription.try_recv().unwrap();
        // The newest events survive; the loss is told with the first delivery after it.
        assert_eq!(
            first,
            Delivery {
                event: 8,
                dropped: 7
            }
        );
        assert_eq!(subscription.try_recv().unwrap().dropped, 0);
        assert_eq!(subscription.try_recv().unwrap().event, 10);
        assert!(subscription.try_recv().is_none());
        assert_eq!(subscription.dropped_total(), 7);
    }

    #[test]
    fn capacity_is_at_least_one() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(0);
        bus.publish("a");
        bus.publish("b");
        assert_eq!(subscription.capacity(), 1);
        assert_eq!(subscription.try_recv().unwrap().event, "b");
    }

    #[test]
    fn a_stalled_subscriber_neither_blocks_the_publisher_nor_grows() {
        let bus = EventBus::new();
        let stalled = bus.subscribe(4);
        let live = bus.subscribe(1024);
        let started = Instant::now();
        for value in 0..100_000_u32 {
            bus.publish(value);
            if value % 1024 == 1023 {
                while live.try_recv().is_some() {}
            }
        }
        // Publishing 100 000 events past a subscriber that never reads is fast and bounded.
        assert!(started.elapsed() < Duration::from_secs(60));
        assert_eq!(stalled.len(), 4);
        assert_eq!(stalled.dropped_total(), 100_000 - 4);
        assert_eq!(live.dropped_total(), 0);
    }

    #[test]
    fn a_slow_subscriber_does_not_change_what_another_receives() {
        let bus = EventBus::new();
        let slow = bus.subscribe(2);
        let fast = bus.subscribe(100);
        for value in 0..50 {
            bus.publish(value);
        }
        let received: Vec<_> = std::iter::from_fn(|| fast.try_recv())
            .map(|d| d.event)
            .collect();
        assert_eq!(received, (0..50).collect::<Vec<_>>());
        assert_eq!(slow.len(), 2);
    }

    #[test]
    fn dropped_subscriptions_are_removed() {
        let bus = EventBus::new();
        let kept = bus.subscribe(2);
        let gone = bus.subscribe(2);
        assert_eq!(bus.subscriber_count(), 2);
        drop(gone);
        assert_eq!(bus.subscriber_count(), 1);
        bus.publish(1);
        assert_eq!(bus.subscriber_count(), 1);
        assert_eq!(kept.try_recv().unwrap().event, 1);
    }

    #[test]
    fn closing_delivers_what_is_queued_and_then_ends() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(4);
        bus.publish(1);
        bus.close();
        bus.publish(2);
        assert_eq!(subscription.recv_blocking().unwrap().event, 1);
        assert!(subscription.recv_blocking().is_none());
        assert!(block_on(subscription.recv()).is_none());
        let late = bus.subscribe(4);
        assert!(late.recv_blocking().is_none());
        assert_eq!(bus.subscriber_count(), 0);
    }

    #[test]
    fn a_blocked_thread_wakes_on_publish() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(4);
        let reader = thread::spawn(move || subscription.recv_blocking().map(|d| d.event));
        thread::sleep(Duration::from_millis(50));
        bus.publish("hello");
        assert_eq!(reader.join().unwrap(), Some("hello"));
    }

    #[test]
    fn an_asynchronous_task_receives_from_another_thread() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(4);
        let publisher = bus.clone();
        let handle = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            publisher.publish(7);
        });
        assert_eq!(block_on(subscription.recv()).unwrap().event, 7);
        handle.join().unwrap();
    }

    #[test]
    fn publishing_from_many_threads_keeps_every_queue_bounded() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(16);
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let bus = bus.clone();
                thread::spawn(move || {
                    for value in 0..5_000_u32 {
                        bus.publish(value);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(subscription.len(), 16);
        assert_eq!(subscription.dropped_total(), 20_000 - 16);
    }

    #[test]
    fn channel_events_expose_their_parts_and_share_the_text() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(5);
        let event = ChannelEvent::new("system.status", time, "{\"a\":1}");
        let copy = event.clone();
        assert_eq!(copy.channel(), "system.status");
        assert_eq!(copy.time(), time);
        assert_eq!(copy.data(), "{\"a\":1}");
        assert!(Arc::ptr_eq(&event.data, &copy.data));
        assert_eq!(&**copy.channel_arc(), "system.status");
    }
}
