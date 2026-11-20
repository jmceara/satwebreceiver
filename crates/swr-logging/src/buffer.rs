// SPDX-License-Identifier: GPL-3.0-or-later

//! Entries and the bounded in-memory buffer of recent entries.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use async_channel::{Receiver, Sender};
use tracing::Level;

use crate::Category;

/// Longest message kept, in characters; longer ones are cut and marked.
pub const MAX_MESSAGE_CHARS: usize = 1024;
/// Longest field value kept, in characters.
pub const MAX_FIELD_CHARS: usize = 256;
/// Most fields kept per entry.
pub const MAX_FIELDS: usize = 16;
/// Marker appended to a truncated text.
pub const TRUNCATED: &str = "...[truncated]";

/// One log entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Sequence number, increasing by one per entry from 1.
    pub seq: u64,
    /// UTC timestamp, RFC 3339.
    pub timestamp: String,
    /// Level.
    pub level: Level,
    /// Category.
    pub category: Category,
    /// Message, in English.
    pub message: String,
    /// Fields in the order they were given.
    pub fields: Vec<(String, String)>,
}

/// Name of a level as shown to the operator.
#[must_use]
pub fn level_name(level: Level) -> &'static str {
    if level == Level::ERROR {
        "error"
    } else if level == Level::WARN {
        "warning"
    } else if level == Level::INFO {
        "information"
    } else if level == Level::DEBUG {
        "debug"
    } else {
        "trace"
    }
}

/// Level with the given operator-facing name (the inverse of [`level_name`]).
#[must_use]
pub fn level_from_name(name: &str) -> Option<Level> {
    match name {
        "error" => Some(Level::ERROR),
        "warning" => Some(Level::WARN),
        "information" => Some(Level::INFO),
        "debug" => Some(Level::DEBUG),
        "trace" => Some(Level::TRACE),
        _ => None,
    }
}

pub(crate) fn truncate(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(max_chars).collect();
    cut.push_str(TRUNCATED);
    cut
}

struct State {
    entries: VecDeque<Arc<Entry>>,
    next_seq: u64,
    subscribers: Vec<Sender<Arc<Entry>>>,
}

/// Fixed-capacity buffer of the most recent entries; the oldest is overwritten.
pub struct RecentBuffer {
    capacity: usize,
    state: Mutex<State>,
}

/// Bounded, lossy subscription to new entries: when the subscriber does not read, the oldest
/// pending entries are dropped and counted; the logging caller is never delayed.
pub struct Subscription {
    receiver: Receiver<Arc<Entry>>,
}

impl Subscription {
    /// Next pending entry, if any.
    #[must_use]
    pub fn try_next(&self) -> Option<Arc<Entry>> {
        self.receiver.try_recv().ok()
    }

    /// Waits for the next entry (asynchronous side); `None` when the buffer is gone.
    pub async fn next(&self) -> Option<Arc<Entry>> {
        self.receiver.recv().await.ok()
    }
}

impl RecentBuffer {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            state: Mutex::new(State {
                entries: VecDeque::new(),
                next_seq: 1,
                subscribers: Vec::new(),
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Appends an entry, assigning its sequence number, and notifies the subscribers.
    pub(crate) fn push(&self, mut entry: Entry) -> Arc<Entry> {
        let mut state = self.lock();
        entry.seq = state.next_seq;
        state.next_seq += 1;
        let entry = Arc::new(entry);
        if state.entries.len() == self.capacity {
            state.entries.pop_front();
        }
        state.entries.push_back(Arc::clone(&entry));
        state.subscribers.retain(|subscriber| {
            match subscriber.force_send(Arc::clone(&entry)) {
                // Full: the oldest pending entry was replaced.
                Ok(_) => true,
                Err(async_channel::SendError(_)) => false,
            }
        });
        entry
    }

    /// The latest `count` entries, oldest first.
    #[must_use]
    pub fn latest(&self, count: usize) -> Vec<Arc<Entry>> {
        let state = self.lock();
        let skip = state.entries.len().saturating_sub(count);
        state.entries.iter().skip(skip).cloned().collect()
    }

    /// Entries with a sequence number greater than `seq`, oldest first, at most `limit`.
    #[must_use]
    pub fn after(&self, seq: u64, limit: usize) -> Vec<Arc<Entry>> {
        let state = self.lock();
        state
            .entries
            .iter()
            .filter(|e| e.seq > seq)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Subscribes to new entries with a pending queue of `capacity` entries.
    #[must_use]
    pub fn subscribe(&self, capacity: usize) -> Subscription {
        let (sender, receiver) = async_channel::bounded(capacity.max(1));
        self.lock().subscribers.push(sender);
        Subscription { receiver }
    }

    /// Number of entries currently held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.lock().entries.len()
    }

    /// Whether the buffer holds no entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(message: &str) -> Entry {
        Entry {
            seq: 0,
            timestamp: "t".to_owned(),
            level: Level::INFO,
            category: Category::System,
            message: message.to_owned(),
            fields: Vec::new(),
        }
    }

    #[test]
    fn capacity_is_respected_and_sequences_increase() {
        let buffer = RecentBuffer::new(3);
        for i in 0..5 {
            buffer.push(entry(&format!("m{i}")));
        }
        let all = buffer.latest(10);
        assert_eq!(all.len(), 3);
        assert_eq!(all.iter().map(|e| e.seq).collect::<Vec<_>>(), [3, 4, 5]);
        assert_eq!(all[0].message, "m2");
        assert_eq!(buffer.latest(2).len(), 2);
        assert_eq!(buffer.latest(2)[1].seq, 5);
    }

    #[test]
    fn read_after_a_sequence_number() {
        let buffer = RecentBuffer::new(10);
        for i in 0..6 {
            buffer.push(entry(&format!("m{i}")));
        }
        let rest = buffer.after(4, 10);
        assert_eq!(rest.iter().map(|e| e.seq).collect::<Vec<_>>(), [5, 6]);
        assert_eq!(buffer.after(0, 2).len(), 2);
        assert_eq!(buffer.after(6, 10).len(), 0);
    }

    #[test]
    fn slow_subscriber_loses_oldest_without_blocking() {
        let buffer = RecentBuffer::new(100);
        let subscription = buffer.subscribe(2);
        for i in 0..10 {
            buffer.push(entry(&format!("m{i}")));
        }
        let first = subscription.try_next().unwrap();
        let second = subscription.try_next().unwrap();
        assert_eq!((first.seq, second.seq), (9, 10));
        assert!(subscription.try_next().is_none());
    }

    #[test]
    fn dropped_subscription_is_removed() {
        let buffer = RecentBuffer::new(10);
        drop(buffer.subscribe(2));
        buffer.push(entry("x"));
        assert!(buffer.lock().subscribers.is_empty());
    }

    #[test]
    fn long_text_is_truncated_with_a_marker() {
        let long = "a".repeat(2000);
        let cut = truncate(&long, MAX_MESSAGE_CHARS);
        assert_eq!(
            cut.chars().count(),
            MAX_MESSAGE_CHARS + TRUNCATED.chars().count()
        );
        assert!(cut.ends_with(TRUNCATED));
        assert_eq!(truncate("short", 10), "short");
    }

    #[test]
    fn level_names() {
        assert_eq!(level_name(Level::WARN), "warning");
        assert_eq!(level_name(Level::INFO), "information");
    }
}
