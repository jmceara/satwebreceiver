// SPDX-License-Identifier: GPL-3.0-or-later

//! The history of a product (task 093): the queue that keeps its writes away from the reception
//! path, and the contract later tasks use to append entries.
//!
//! An entry is appended with [`crate::ImageIndex::append_history`]: it is checked, put in a bounded
//! queue and returned at once. The thread of the index writes the queue to the database in batches
//! ([`History::drain`]), one transaction each. A full queue refuses the entry, counts it and reports
//! it ([`crate::IndexEvent::HistoryDropped`]); nothing here ever blocks the store or the reception.
//! The table is append-only (`swr_storage::history`): there is no way to change or remove an entry.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use swr_storage::history::{MAX_DETAIL_BYTES, NewEntry, is_valid_kind};

/// Entries the queue holds before it refuses more.
pub const QUEUE_CAPACITY: usize = 4_096;
/// Entries written in one transaction.
pub const BATCH: usize = 256;

/// Why an entry was not accepted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistoryRefused {
    /// The kind is not 1 to 32 lowercase letters, digits or `_`.
    InvalidKind,
    /// The detail is not a JSON object, or is over 1 024 octets.
    InvalidDetail,
    /// The queue is full: the entry is lost, counted and reported.
    QueueFull,
    /// The index is stopped.
    Stopped,
}

/// The queue and the counters.
pub(crate) struct History {
    queue: Mutex<VecDeque<NewEntry>>,
    capacity: usize,
    pub(crate) dropped: AtomicU64,
    reported: AtomicU64,
    pub(crate) written: AtomicU64,
    pub(crate) failed: AtomicU64,
}

impl History {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            capacity,
            dropped: AtomicU64::new(0),
            reported: AtomicU64::new(0),
            written: AtomicU64::new(0),
            failed: AtomicU64::new(0),
        }
    }

    /// Queues an entry.
    pub(crate) fn append(
        &self,
        id: &str,
        at: SystemTime,
        kind: &str,
        detail: &serde_json::Value,
    ) -> Result<(), HistoryRefused> {
        if !is_valid_kind(kind) {
            return Err(HistoryRefused::InvalidKind);
        }
        if !detail.is_object() {
            return Err(HistoryRefused::InvalidDetail);
        }
        let detail = detail.to_string();
        if detail.len() > MAX_DETAIL_BYTES {
            return Err(HistoryRefused::InvalidDetail);
        }
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if queue.len() >= self.capacity {
            drop(queue);
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return Err(HistoryRefused::QueueFull);
        }
        queue.push_back(NewEntry {
            id: id.to_owned(),
            at,
            kind: kind.to_owned(),
            detail,
        });
        Ok(())
    }

    /// The next batch, in the order the entries were queued.
    pub(crate) fn drain(&self) -> Vec<NewEntry> {
        let mut queue = self.queue.lock().unwrap_or_else(PoisonError::into_inner);
        let count = queue.len().min(BATCH);
        queue.drain(..count).collect()
    }

    /// How many entries wait.
    #[cfg(test)]
    pub(crate) fn pending(&self) -> usize {
        self.queue
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .len()
    }

    /// The entries lost since the last call (for the event), or 0.
    pub(crate) fn take_unreported(&self) -> u64 {
        let total = self.dropped.load(Ordering::Relaxed);
        let before = self.reported.swap(total, Ordering::Relaxed);
        total.saturating_sub(before)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn entries_keep_their_order_and_come_out_in_batches() {
        let history = History::new(1_000);
        for n in 0..BATCH + 5 {
            history
                .append("id", UNIX_EPOCH, "stored", &serde_json::json!({ "n": n }))
                .unwrap();
        }
        let first = history.drain();
        assert_eq!(first.len(), BATCH);
        assert_eq!(first[0].detail, "{\"n\":0}");
        assert_eq!(history.pending(), 5);
        assert_eq!(history.drain().len(), 5);
        assert!(history.drain().is_empty());
    }

    #[test]
    fn a_full_queue_refuses_counts_and_reports_the_loss_once() {
        let history = History::new(2);
        let detail = serde_json::json!({});
        history.append("a", UNIX_EPOCH, "stored", &detail).unwrap();
        history.append("a", UNIX_EPOCH, "stored", &detail).unwrap();
        for _ in 0..3 {
            assert_eq!(
                history.append("a", UNIX_EPOCH, "stored", &detail),
                Err(HistoryRefused::QueueFull)
            );
        }
        assert_eq!(history.dropped.load(Ordering::Relaxed), 3);
        assert_eq!(history.take_unreported(), 3);
        assert_eq!(history.take_unreported(), 0);
        // Draining makes room again.
        let _ = history.drain();
        history.append("a", UNIX_EPOCH, "stored", &detail).unwrap();
    }

    #[test]
    fn an_invalid_kind_or_detail_is_refused_before_it_is_queued() {
        let history = History::new(10);
        let ok = serde_json::json!({});
        assert_eq!(
            history.append("a", UNIX_EPOCH, "Bad Kind", &ok),
            Err(HistoryRefused::InvalidKind)
        );
        assert_eq!(
            history.append("a", UNIX_EPOCH, "stored", &serde_json::json!([1])),
            Err(HistoryRefused::InvalidDetail)
        );
        let big = serde_json::json!({ "v": "x".repeat(MAX_DETAIL_BYTES) });
        assert_eq!(
            history.append("a", UNIX_EPOCH, "stored", &big),
            Err(HistoryRefused::InvalidDetail)
        );
        assert_eq!(history.pending(), 0);
    }
}
