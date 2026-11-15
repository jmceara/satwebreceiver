// SPDX-License-Identifier: GPL-3.0-or-later

//! The outgoing queue of one client: fixed capacity, never waited for by a publisher.
//!
//! A publisher (the hub) pushes and goes on, whatever the client does. When the queue is full
//! the update is dropped for this client only and counted, per reason and per channel; the next
//! message of the channel tells the client how many it lost (`dropped`).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use swr_core::ChannelEvent;
use tokio::sync::Notify;

use crate::ws::channels::DropPolicy;
use crate::ws::stats::{DropReason, WsCounters};

/// A binary message of a channel (task 048): the payload of a binary frame without its header.
/// The payload is shared by every client that asked for the same resolution; the header, which is
/// per client (`binaryId`, `seq`, `dropped`), is written when the frame is sent.
#[derive(Debug, Clone)]
pub(crate) struct BinaryEvent {
    pub(crate) channel: Arc<str>,
    pub(crate) time: SystemTime,
    /// Payload kind of the binary frame header.
    pub(crate) kind: u8,
    pub(crate) payload: Arc<[u8]>,
}

/// What a client queue holds: a JSON event, whose text one rendering serves every client, or a
/// binary event.
#[derive(Debug, Clone)]
pub(crate) enum Message {
    Json(ChannelEvent),
    Binary(BinaryEvent),
}

impl Message {
    pub(crate) fn channel(&self) -> &str {
        match self {
            Self::Json(event) => event.channel(),
            Self::Binary(event) => &event.channel,
        }
    }

    pub(crate) fn channel_arc(&self) -> &Arc<str> {
        match self {
            Self::Json(event) => event.channel_arc(),
            Self::Binary(event) => &event.channel,
        }
    }

    /// The JSON text of a JSON event; empty for a binary one.
    #[cfg(test)]
    pub(crate) fn data(&self) -> &str {
        match self {
            Self::Json(event) => event.data(),
            Self::Binary(_) => "",
        }
    }
}

impl From<ChannelEvent> for Message {
    fn from(event: ChannelEvent) -> Self {
        Self::Json(event)
    }
}

impl From<BinaryEvent> for Message {
    fn from(event: BinaryEvent) -> Self {
        Self::Binary(event)
    }
}

/// A message taken from the queue, ready to be written.
#[derive(Debug)]
pub(crate) struct Outgoing {
    pub(crate) event: Message,
    /// Messages of the channel sent on this connection, this one included.
    pub(crate) seq: u64,
    /// Updates of the channel lost since the previous message of the channel.
    pub(crate) dropped: u64,
    /// The identifier of the channel in its binary frames, for a binary channel.
    pub(crate) binary_id: Option<u16>,
}

#[derive(Debug)]
struct Account {
    channel: Arc<str>,
    seq: u64,
    dropped: u64,
    binary_id: Option<u16>,
}

#[derive(Debug, Default)]
struct State {
    items: VecDeque<Message>,
    accounts: Vec<Account>,
}

impl State {
    fn account(&mut self, channel: &str) -> Option<&mut Account> {
        self.accounts.iter_mut().find(|a| &*a.channel == channel)
    }
}

/// The queue. Memory is bounded by `capacity` messages plus one counter pair per subscribed
/// channel, whatever the client does.
#[derive(Debug)]
pub(crate) struct ClientQueue {
    capacity: usize,
    state: Mutex<State>,
    ready: Notify,
    counters: Arc<WsCounters>,
}

impl ClientQueue {
    pub(crate) fn new(capacity: usize, counters: Arc<WsCounters>) -> Self {
        let capacity = capacity.max(1);
        Self {
            capacity,
            state: Mutex::new(State {
                items: VecDeque::with_capacity(capacity),
                accounts: Vec::new(),
            }),
            ready: Notify::new(),
            counters,
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts accounting for a channel the client subscribed to.
    pub(crate) fn add_channel(&self, channel: &Arc<str>) {
        self.add_account(channel, None);
    }

    /// Starts accounting for a binary channel; its frames carry `binary_id`.
    pub(crate) fn add_binary_channel(&self, channel: &Arc<str>, binary_id: u16) {
        self.add_account(channel, Some(binary_id));
    }

    fn add_account(&self, channel: &Arc<str>, binary_id: Option<u16>) {
        let mut state = self.lock();
        if state.account(channel).is_none() {
            state.accounts.push(Account {
                channel: Arc::clone(channel),
                seq: 0,
                dropped: 0,
                binary_id,
            });
        }
    }

    /// Forgets a channel and discards what is queued for it: nothing of the channel is sent after
    /// the client unsubscribed.
    pub(crate) fn remove_channel(&self, channel: &str) {
        let mut state = self.lock();
        state.accounts.retain(|a| &*a.channel != channel);
        state.items.retain(|e| e.channel() != channel);
    }

    /// Queues an update for the client. Never blocks, never grows the queue past its capacity.
    pub(crate) fn push(&self, policy: DropPolicy, event: impl Into<Message>) {
        let event = event.into();
        let mut state = self.lock();
        if state.account(event.channel()).is_none() {
            return;
        }
        match policy {
            DropPolicy::Latest => {
                let position = state
                    .items
                    .iter()
                    .position(|queued| queued.channel() == event.channel());
                if let Some(position) = position {
                    let channel = Arc::clone(event.channel_arc());
                    if let Some(slot) = state.items.get_mut(position) {
                        *slot = event;
                    }
                    if let Some(account) = state.account(&channel) {
                        account.dropped += 1;
                    }
                    self.counters.count_drop(DropReason::Replaced, 1);
                    drop(state);
                    self.ready.notify_one();
                    return;
                }
                self.make_room(&mut state);
            }
            DropPolicy::DropOldest => self.make_room(&mut state),
        }
        state.items.push_back(event);
        drop(state);
        self.ready.notify_one();
    }

    /// Drops the oldest message when the queue is full.
    fn make_room(&self, state: &mut State) {
        while state.items.len() >= self.capacity {
            let Some(oldest) = state.items.pop_front() else {
                break;
            };
            if let Some(account) = state.account(oldest.channel()) {
                account.dropped += 1;
            }
            self.counters.count_drop(DropReason::QueueFull, 1);
        }
    }

    /// The next message to write, with its sequence number and the updates lost before it.
    pub(crate) fn pop(&self) -> Option<Outgoing> {
        let mut state = self.lock();
        loop {
            let event = state.items.pop_front()?;
            if let Some(account) = state.account(event.channel()) {
                account.seq += 1;
                let dropped = std::mem::take(&mut account.dropped);
                return Some(Outgoing {
                    seq: account.seq,
                    dropped,
                    binary_id: account.binary_id,
                    event,
                });
            }
            // A message of a channel that is no longer subscribed: discard it.
        }
    }

    /// Completes when a message may be waiting. A wake-up with an empty queue is possible; the
    /// caller then pops nothing and waits again.
    pub(crate) async fn ready(&self) {
        self.ready.notified().await;
    }

    /// Makes the next [`ready`](Self::ready) complete at once; used when the consumer stopped
    /// before the queue was empty.
    pub(crate) fn wake(&self) {
        self.ready.notify_one();
    }

    pub(crate) fn len(&self) -> usize {
        self.lock().items.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;
    use std::time::SystemTime;

    fn queue(capacity: usize) -> (ClientQueue, Arc<WsCounters>) {
        let counters = Arc::new(WsCounters::default());
        (ClientQueue::new(capacity, Arc::clone(&counters)), counters)
    }

    fn event(channel: &str, data: &str) -> ChannelEvent {
        ChannelEvent::new(channel, SystemTime::UNIX_EPOCH, data)
    }

    fn name(channel: &str) -> Arc<str> {
        Arc::from(channel)
    }

    fn drain(queue: &ClientQueue) -> Vec<(String, String, u64, u64)> {
        std::iter::from_fn(|| queue.pop())
            .map(|o| {
                (
                    o.event.channel().to_owned(),
                    o.event.data().to_owned(),
                    o.seq,
                    o.dropped,
                )
            })
            .collect()
    }

    #[test]
    fn messages_come_out_in_order_with_per_channel_sequence_numbers() {
        let (queue, _) = queue(8);
        queue.add_channel(&name("a.one"));
        queue.add_channel(&name("a.two"));
        queue.push(DropPolicy::DropOldest, event("a.one", "1"));
        queue.push(DropPolicy::DropOldest, event("a.two", "x"));
        queue.push(DropPolicy::DropOldest, event("a.one", "2"));
        assert_eq!(
            drain(&queue),
            [
                ("a.one".into(), "1".into(), 1, 0),
                ("a.two".into(), "x".into(), 1, 0),
                ("a.one".into(), "2".into(), 2, 0),
            ]
        );
        assert!(queue.pop().is_none());
    }

    #[test]
    fn a_state_channel_keeps_only_the_newest_value() {
        let (queue, counters) = queue(8);
        queue.add_channel(&name("system.status"));
        for value in 1..=5 {
            queue.push(
                DropPolicy::Latest,
                event("system.status", &value.to_string()),
            );
        }
        assert_eq!(queue.len(), 1);
        assert_eq!(drain(&queue), [("system.status".into(), "5".into(), 1, 4)]);
        assert_eq!(counters.dropped_replaced.load(Ordering::Relaxed), 4);
        assert_eq!(counters.dropped_queue_full.load(Ordering::Relaxed), 0);
        // The loss is reported once.
        queue.push(DropPolicy::Latest, event("system.status", "6"));
        assert_eq!(drain(&queue), [("system.status".into(), "6".into(), 2, 0)]);
    }

    #[test]
    fn a_full_queue_drops_the_oldest_message_and_never_exceeds_its_capacity() {
        let (queue, counters) = queue(4);
        queue.add_channel(&name("a.log"));
        for value in 0..1000 {
            queue.push(DropPolicy::DropOldest, event("a.log", &value.to_string()));
            assert!(queue.len() <= 4);
        }
        let out = drain(&queue);
        assert_eq!(out.len(), 4);
        // The newest four survive, and the first of them reports everything lost before it.
        assert_eq!(out[0].1, "996");
        assert_eq!(out[0].3, 996);
        assert_eq!(out[3].1, "999");
        assert_eq!(counters.dropped_queue_full.load(Ordering::Relaxed), 996);
    }

    #[test]
    fn a_busy_channel_cannot_push_out_the_state_of_another_forever() {
        let (queue, counters) = queue(3);
        queue.add_channel(&name("system.status"));
        queue.add_channel(&name("a.log"));
        queue.push(DropPolicy::Latest, event("system.status", "s"));
        for value in 0..10 {
            queue.push(DropPolicy::DropOldest, event("a.log", &value.to_string()));
        }
        assert_eq!(queue.len(), 3);
        // The state message was the oldest one and is the one that was displaced; it is
        // counted for its own channel, so its next message tells the client.
        queue.push(DropPolicy::Latest, event("system.status", "t"));
        let out = drain(&queue);
        let status = out.iter().find(|m| m.0 == "system.status").unwrap();
        assert_eq!(status.1, "t");
        assert_eq!(status.3, 1);
        assert!(counters.dropped_queue_full.load(Ordering::Relaxed) >= 8);
    }

    #[test]
    fn updates_for_channels_that_are_not_subscribed_are_ignored() {
        let (queue, counters) = queue(4);
        queue.push(DropPolicy::Latest, event("a.one", "1"));
        assert_eq!(queue.len(), 0);
        assert_eq!(counters.snapshot().dropped_total(), 0);
    }

    #[test]
    fn unsubscribing_discards_what_was_queued_for_the_channel() {
        let (queue, _) = queue(8);
        queue.add_channel(&name("a.one"));
        queue.add_channel(&name("a.two"));
        queue.push(DropPolicy::DropOldest, event("a.one", "1"));
        queue.push(DropPolicy::DropOldest, event("a.two", "2"));
        queue.remove_channel("a.one");
        assert_eq!(drain(&queue), [("a.two".into(), "2".into(), 1, 0)]);
        // Subscribing again starts the sequence over.
        queue.add_channel(&name("a.one"));
        queue.push(DropPolicy::DropOldest, event("a.one", "3"));
        assert_eq!(drain(&queue), [("a.one".into(), "3".into(), 1, 0)]);
    }

    #[test]
    fn a_zero_capacity_still_holds_one_message() {
        let (queue, _) = queue(0);
        queue.add_channel(&name("a.log"));
        queue.push(DropPolicy::DropOldest, event("a.log", "1"));
        queue.push(DropPolicy::DropOldest, event("a.log", "2"));
        assert_eq!(drain(&queue), [("a.log".into(), "2".into(), 1, 1)]);
    }

    #[tokio::test]
    async fn a_waiting_consumer_is_woken_by_a_push() {
        let (queue, _) = queue(2);
        let queue = Arc::new(queue);
        queue.add_channel(&name("a.log"));
        let waiting = {
            let queue = Arc::clone(&queue);
            tokio::spawn(async move {
                loop {
                    if let Some(out) = queue.pop() {
                        return out.event.data().to_owned();
                    }
                    queue.ready().await;
                }
            })
        };
        tokio::task::yield_now().await;
        queue.push(DropPolicy::DropOldest, event("a.log", "hello"));
        assert_eq!(waiting.await.unwrap(), "hello");
    }

    #[tokio::test]
    async fn a_push_before_the_wait_is_not_lost() {
        let (queue, _) = queue(2);
        queue.add_channel(&name("a.log"));
        queue.push(DropPolicy::DropOldest, event("a.log", "early"));
        // The permit stored by the push completes the wait at once.
        tokio::time::timeout(std::time::Duration::from_secs(2), queue.ready())
            .await
            .unwrap();
        assert_eq!(queue.pop().unwrap().event.data(), "early");
    }
}
