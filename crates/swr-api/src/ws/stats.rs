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
    pub(crate) refused_user: AtomicU64,
    pub(crate) refused_address: AtomicU64,
    pub(crate) messages_sent: AtomicU64,
    pub(crate) invalid_messages: AtomicU64,
    pub(crate) rate_limited: AtomicU64,
    pub(crate) closed_session: AtomicU64,
    pub(crate) closed_policy: AtomicU64,
    pub(crate) closed_too_big: AtomicU64,
    pub(crate) closed_keep_alive: AtomicU64,
    pub(crate) closed_write_timeout: AtomicU64,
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
            refused_user_limit: self.refused_user.load(Ordering::Relaxed),
            refused_address_limit: self.refused_address.load(Ordering::Relaxed),
            messages_sent: self.messages_sent.load(Ordering::Relaxed),
            invalid_messages: self.invalid_messages.load(Ordering::Relaxed),
            rate_limited_messages: self.rate_limited.load(Ordering::Relaxed),
            closed_session_ended: self.closed_session.load(Ordering::Relaxed),
            closed_policy_violation: self.closed_policy.load(Ordering::Relaxed),
            closed_message_too_big: self.closed_too_big.load(Ordering::Relaxed),
            closed_keep_alive: self.closed_keep_alive.load(Ordering::Relaxed),
            closed_write_timeout: self.closed_write_timeout.load(Ordering::Relaxed),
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
    /// Handshakes refused because of a connection limit (or the application stopping).
    pub connections_refused: u64,
    /// Of them, refused because the user had as many connections as allowed (task 120).
    pub refused_user_limit: u64,
    /// Of them, refused because the client address had as many connections as allowed.
    pub refused_address_limit: u64,
    /// Messages written to clients (events, answers and errors).
    pub messages_sent: u64,
    /// Invalid messages received (the rate-limited ones included).
    pub invalid_messages: u64,
    /// Messages refused because the connection sent faster than its rate (task 120).
    pub rate_limited_messages: u64,
    /// Connections closed because their session ended or authentication became required.
    pub closed_session_ended: u64,
    /// Connections closed for repeated invalid or excessive messages (1008).
    pub closed_policy_violation: u64,
    /// Connections closed for a message over the size limit (1009).
    pub closed_message_too_big: u64,
    /// Connections dropped because nothing arrived for the keep-alive timeout.
    pub closed_keep_alive: u64,
    /// Connections dropped because a frame could not be written in time (a stalled consumer).
    pub closed_write_timeout: u64,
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
