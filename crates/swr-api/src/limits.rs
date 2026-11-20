// SPDX-License-Identifier: GPL-3.0-or-later

//! Request limits of the REST API, defined in one place
//! (`docs/architecture/api-conventions.md`, `docs/security/baseline.md` API-3).

use std::time::Duration;

use swr_core::{Parameter, PerformanceProfile};

/// Default request body limit: 64 KiB.
pub const DEFAULT_MAX_BODY_BYTES: usize = 64 * 1024;
/// Default limit of the request line and headers together: 16 KiB.
pub const DEFAULT_MAX_HEADER_BYTES: usize = 16 * 1024;
/// Default limit of the query string: 4 KiB (task 119). The longest legitimate one, a product
/// filter with many values, stays well under it.
pub const DEFAULT_MAX_QUERY_BYTES: usize = 4 * 1024;
/// Default duration limit of one request.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Default limit of one incoming WebSocket message: 16 KiB.
pub const DEFAULT_WS_MAX_MESSAGE_BYTES: usize = 16 * 1024;
/// Default number of simultaneous WebSocket connections.
pub const DEFAULT_WS_MAX_CONNECTIONS: usize = 16;
/// Default number of channel subscriptions of one client.
pub const DEFAULT_WS_MAX_SUBSCRIPTIONS: usize = 32;
/// Default capacity of the outgoing queue of one client, in messages. The running server takes
/// it from the performance profile instead ([`ApiLimits::for_profile`]).
pub const DEFAULT_WS_QUEUE_CAPACITY: usize = 64;
/// Default capacity of the queue between the event bus and the hub, in events.
pub const DEFAULT_WS_BUS_CAPACITY: usize = 256;
/// Default time between two keep-alive pings.
pub const DEFAULT_WS_PING_INTERVAL: Duration = Duration::from_secs(20);
/// Default time without any frame from the client after which the connection is closed.
pub const DEFAULT_WS_PONG_TIMEOUT: Duration = Duration::from_secs(60);
/// Default longest time to write one frame to a client before the connection is closed.
pub const DEFAULT_WS_WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// Default time to wait for the closing handshake of a client.
pub const DEFAULT_WS_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
/// Default number of invalid messages within the window that closes the connection.
pub const DEFAULT_WS_MAX_VIOLATIONS: usize = 5;
/// Default window in which invalid messages are counted.
pub const DEFAULT_WS_VIOLATION_WINDOW: Duration = Duration::from_secs(60);
/// Default longest time to wait for the clients to close when the application stops.
pub const DEFAULT_WS_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
/// Default period of the `system.status` channel.
pub const DEFAULT_WS_STATUS_INTERVAL: Duration = Duration::from_secs(5);

/// Limits of the WebSocket endpoint (`docs/architecture/api-conventions.md#limits-and-closing`),
/// defined here and nowhere else. Task 027 makes them configurable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsLimits {
    /// Largest incoming message (frame and message), in bytes; a larger one closes the
    /// connection with 1009 before it is read.
    pub max_message_bytes: usize,
    /// Simultaneous connections; the excess is refused at the handshake with 503.
    pub max_connections: usize,
    /// Channels one client may be subscribed to at the same time.
    pub max_subscriptions: usize,
    /// Messages that may wait in the outgoing queue of one client.
    pub queue_capacity: usize,
    /// Events that may wait between the event bus and the hub.
    pub bus_capacity: usize,
    /// Time between two pings.
    pub ping_interval: Duration,
    /// A connection from which no frame arrives for this long is closed.
    pub pong_timeout: Duration,
    /// A frame that cannot be written in this time closes the connection (a client that does
    /// not read).
    pub write_timeout: Duration,
    /// Time to wait for the answer to our close frame.
    pub close_timeout: Duration,
    /// Invalid messages within `violation_window` that close the connection with 1008.
    pub max_violations: usize,
    /// Window in which invalid messages are counted.
    pub violation_window: Duration,
    /// Longest wait for the clients to close when the application stops.
    pub shutdown_timeout: Duration,
    /// Period at which `system.status` is published when nothing changes.
    pub status_interval: Duration,
}

impl Default for WsLimits {
    fn default() -> Self {
        Self {
            max_message_bytes: DEFAULT_WS_MAX_MESSAGE_BYTES,
            max_connections: DEFAULT_WS_MAX_CONNECTIONS,
            max_subscriptions: DEFAULT_WS_MAX_SUBSCRIPTIONS,
            queue_capacity: DEFAULT_WS_QUEUE_CAPACITY,
            bus_capacity: DEFAULT_WS_BUS_CAPACITY,
            ping_interval: DEFAULT_WS_PING_INTERVAL,
            pong_timeout: DEFAULT_WS_PONG_TIMEOUT,
            write_timeout: DEFAULT_WS_WRITE_TIMEOUT,
            close_timeout: DEFAULT_WS_CLOSE_TIMEOUT,
            max_violations: DEFAULT_WS_MAX_VIOLATIONS,
            violation_window: DEFAULT_WS_VIOLATION_WINDOW,
            shutdown_timeout: DEFAULT_WS_SHUTDOWN_TIMEOUT,
            status_interval: DEFAULT_WS_STATUS_INTERVAL,
        }
    }
}

/// Limits applied to every request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiLimits {
    /// Largest request body, in bytes.
    pub max_body_bytes: usize,
    /// Largest size of the request target and headers together, in bytes.
    pub max_header_bytes: usize,
    /// Longest query string, in bytes (task 119).
    pub max_query_bytes: usize,
    /// Longest time a request may take, from the first byte read by the handler chain to the
    /// response.
    pub request_timeout: Duration,
    /// Limits of the WebSocket endpoint.
    pub ws: WsLimits,
}

impl ApiLimits {
    /// The default limits with the values the performance profile sizes: the outgoing queue of a
    /// WebSocket client (`wsClientQueueCapacity`).
    #[must_use]
    pub fn for_profile(profile: &PerformanceProfile) -> Self {
        let mut limits = Self::default();
        limits.ws.queue_capacity = profile.count(Parameter::WsClientQueueCapacity);
        limits
    }
}

impl Default for ApiLimits {
    fn default() -> Self {
        Self {
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            max_header_bytes: DEFAULT_MAX_HEADER_BYTES,
            max_query_bytes: DEFAULT_MAX_QUERY_BYTES,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            ws: WsLimits::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_documented_values() {
        let limits = ApiLimits::default();
        assert_eq!(limits.max_body_bytes, 65_536);
        assert_eq!(limits.max_header_bytes, 16_384);
        assert_eq!(limits.request_timeout, Duration::from_secs(30));
    }

    #[test]
    fn the_profile_sizes_the_client_queue() {
        use swr_core::{ProfileId, SelectionReason};
        let pi3 =
            PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
        assert_eq!(ApiLimits::for_profile(&pi3).ws.queue_capacity, 32);
        let pc = PerformanceProfile::catalog(
            ProfileId::LinuxComputer,
            SelectionReason::OperatingSystem,
            Some(8),
        );
        assert_eq!(ApiLimits::for_profile(&pc).ws.queue_capacity, 64);
        assert_eq!(
            ApiLimits::for_profile(&pc).max_body_bytes,
            DEFAULT_MAX_BODY_BYTES
        );
    }

    #[test]
    fn websocket_defaults_are_the_documented_values() {
        let ws = WsLimits::default();
        assert_eq!(ws.max_message_bytes, 16_384);
        assert_eq!(ws.max_connections, 16);
        assert_eq!(ws.max_subscriptions, 32);
        assert_eq!(ws.queue_capacity, 64);
        assert_eq!(ws.ping_interval, Duration::from_secs(20));
        assert_eq!(ws.pong_timeout, Duration::from_secs(60));
        assert_eq!(ws.max_violations, 5);
        assert_eq!(ws.status_interval, Duration::from_secs(5));
        assert!(ws.ping_interval < ws.pong_timeout);
    }
}
