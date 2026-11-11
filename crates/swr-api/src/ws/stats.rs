// SPDX-License-Identifier: GPL-3.0-or-later

//! Counters of the WebSocket endpoint, kept for the monitoring module
//! (`docs/modules/swr-api.md#counters`).

use std::sync::atomic::{AtomicU64, Ordering};

/// Why an update did not reach a client.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropReason {
    /// The outgoing queue of the client was full: its oldest message was dropped.
    QueueFull,
    /// A newer value of a state-like channel replaced one the client had not received.
    Replaced,
    /// The hub fell behind the event bus: the bus dropped its oldest events.
    BusOverflow,
}

/// The live counters; every field is updated with atomic operations.
#[derive(Debug, Default)]
pub(crate) struct WsCounters {
    pub(crate) clients: AtomicU64,
    pub(crate) accepted: AtomicU64,
    pub(crate) refused: AtomicU64,
    pub(crate) messages_sent: AtomicU64,
    pub(crate) invalid_messages: AtomicU64,
    pub(crate) dropped_queue_full: AtomicU64,
    pub(crate) dropped_replaced: AtomicU64,
    pub(crate) dropped_bus_overflow: AtomicU64,
}

impl WsCounters {
    pub(crate) fn count_drop(&self, reason: DropReason, count: u64) {
        let counter = match reason {
            DropReason::QueueFull => &self.dropped_queue_full,
            DropReason::Replaced => &self.dropped_replaced,
            DropReason::BusOverflow => &self.dropped_bus_overflow,
        };
        counter.fetch_add(count, Ordering::Relaxed);
    }

    pub(crate) fn snapshot(&self) -> WsStats {
        WsStats {
            clients_connected: self.clients.load(Ordering::Relaxed),
            connections_accepted: self.accepted.load(Ordering::Relaxed),
            connections_refused: self.refused.load(Ordering::Relaxed),
            messages_sent: self.messages_sent.load(Ordering::Relaxed),
            invalid_messages: self.invalid_messages.load(Ordering::Relaxed),
            dropped_queue_full: self.dropped_queue_full.load(Ordering::Relaxed),
            dropped_replaced: self.dropped_replaced.load(Ordering::Relaxed),
            dropped_bus_overflow: self.dropped_bus_overflow.load(Ordering::Relaxed),
        }
    }
}

/// A reading of the counters of the WebSocket endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WsStats {
    /// Clients connected now.
    pub clients_connected: u64,
    /// Connections accepted since the start.
    pub connections_accepted: u64,
    /// Handshakes refused because of the connection limit (or the application stopping).
    pub connections_refused: u64,
    /// Messages written to clients (events, answers and errors).
    pub messages_sent: u64,
    /// Invalid messages received.
    pub invalid_messages: u64,
    /// Updates dropped because the outgoing queue of a client was full.
    pub dropped_queue_full: u64,
    /// Updates replaced by a newer value of the same state-like channel before delivery.
    pub dropped_replaced: u64,
    /// Updates lost between the event bus and the hub.
    pub dropped_bus_overflow: u64,
}

impl WsStats {
    /// Updates dropped for any reason.
    #[must_use]
    pub fn dropped_total(&self) -> u64 {
        self.dropped_queue_full + self.dropped_replaced + self.dropped_bus_overflow
    }
}
