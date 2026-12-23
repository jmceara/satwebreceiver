// SPDX-License-Identifier: GPL-3.0-or-later

//! `security` section (task 118): the session expiry, from task 120 the WebSocket connection
//! limits and from task 121 the request rate limits. Never a secret: credentials live in the
//! credential store (`docs/security/authentication.md`). The bounds keep expiry always on; a value
//! outside them is rejected by the validation, never clamped.

use serde::Serialize;

/// Default inactivity timeout of a session, in minutes (8 h).
pub const DEFAULT_SESSION_IDLE_MINUTES: u64 = 480;
/// Shortest inactivity timeout, in minutes.
pub const MIN_SESSION_IDLE_MINUTES: u64 = 15;
/// Longest inactivity timeout, in minutes (24 h).
pub const MAX_SESSION_IDLE_MINUTES: u64 = 1_440;
/// Default absolute lifetime of a session, in days.
pub const DEFAULT_SESSION_LIFETIME_DAYS: u64 = 7;
/// Shortest absolute lifetime, in days.
pub const MIN_SESSION_LIFETIME_DAYS: u64 = 1;
/// Longest absolute lifetime, in days.
pub const MAX_SESSION_LIFETIME_DAYS: u64 = 30;
/// Default limit of simultaneous WebSocket connections: `0`, the value of the performance profile
/// (16; 8 on the Raspberry Pi 3).
pub const DEFAULT_WS_MAX_CONNECTIONS: u64 = 0;
/// Highest limit of simultaneous WebSocket connections (and of the two limits below).
pub const MAX_WS_CONNECTIONS: u64 = 64;
/// Default limit of simultaneous WebSocket connections of one user.
pub const DEFAULT_WS_MAX_CONNECTIONS_PER_USER: u64 = 8;
/// Default limit of simultaneous WebSocket connections from one client address.
pub const DEFAULT_WS_MAX_CONNECTIONS_PER_ADDRESS: u64 = 8;

/// Default of `rateLimitEnabled`: the request rate limiter is on.
pub const DEFAULT_RATE_LIMIT_ENABLED: bool = true;
/// Default of the three request rates: `0`, the value of the performance profile.
pub const DEFAULT_RATE_LIMIT_PER_MINUTE: u64 = 0;
/// Lowest read rate other than `0`, per minute: below it the interface itself is limited.
pub const MIN_RATE_LIMIT_READ_PER_MINUTE: u64 = 600;
/// Highest read rate, per minute.
pub const MAX_RATE_LIMIT_READ_PER_MINUTE: u64 = 12_000;
/// Lowest state-changing rate other than `0`, per minute.
pub const MIN_RATE_LIMIT_WRITE_PER_MINUTE: u64 = 60;
/// Highest state-changing rate, per minute.
pub const MAX_RATE_LIMIT_WRITE_PER_MINUTE: u64 = 3_000;
/// Lowest heavy-operation rate other than `0`, per minute.
pub const MIN_RATE_LIMIT_HEAVY_PER_MINUTE: u64 = 6;
/// Highest heavy-operation rate, per minute.
pub const MAX_RATE_LIMIT_HEAVY_PER_MINUTE: u64 = 600;
/// Default burst, in seconds of allowance: a client may send this many seconds' worth of requests
/// at once.
pub const DEFAULT_RATE_LIMIT_BURST_SECONDS: u64 = 20;
/// Shortest burst, in seconds of allowance.
pub const MIN_RATE_LIMIT_BURST_SECONDS: u64 = 5;
/// Longest burst, in seconds of allowance.
pub const MAX_RATE_LIMIT_BURST_SECONDS: u64 = 60;

/// Default time a client has to send the request line and headers, in seconds (task 343).
pub const DEFAULT_HTTP_HEADER_READ_TIMEOUT_SECONDS: u64 = 10;
/// Shortest header-read time, in seconds.
pub const MIN_HTTP_HEADER_READ_TIMEOUT_SECONDS: u64 = 2;
/// Longest header-read time, in seconds.
pub const MAX_HTTP_HEADER_READ_TIMEOUT_SECONDS: u64 = 60;
/// Default number of simultaneous HTTP connections (per listener).
pub const DEFAULT_HTTP_MAX_CONNECTIONS: u64 = 512;
/// Fewest simultaneous HTTP connections.
pub const MIN_HTTP_MAX_CONNECTIONS: u64 = 16;
/// Most simultaneous HTTP connections.
pub const MAX_HTTP_MAX_CONNECTIONS: u64 = 4_096;

/// `security` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// A session not used for this many minutes ends.
    pub session_idle_minutes: u64,
    /// A session ends this many days after sign-in, used or not.
    pub session_lifetime_days: u64,
    /// Simultaneous WebSocket connections, 1 to 64; `0` takes the value of the performance profile.
    pub ws_max_connections: u64,
    /// Simultaneous WebSocket connections of one signed-in user, 1 to 64.
    pub ws_max_connections_per_user: u64,
    /// Simultaneous WebSocket connections from one client address, 1 to 64.
    pub ws_max_connections_per_address: u64,
    /// Whether the request rate limiter is on (task 121). It may be off only while the server
    /// listens on a loopback address; sign-in throttling is always on.
    pub rate_limit_enabled: bool,
    /// Read requests per minute of one client, 600 to 12000; `0` takes the value of the
    /// performance profile. Files of the interface follow the same rate.
    pub rate_limit_read_per_minute: u64,
    /// State-changing requests per minute of one client, 60 to 3000; `0` takes the profile's.
    pub rate_limit_write_per_minute: u64,
    /// Heavy operations per minute of one client, 6 to 600; `0` takes the profile's.
    pub rate_limit_heavy_per_minute: u64,
    /// Burst of every class, in seconds of its allowance, 5 to 60.
    pub rate_limit_burst_seconds: u64,
    /// Seconds a client has to send the request line and headers once connected, 2 to 60; a
    /// connection that is slower is closed (task 343).
    pub http_header_read_timeout_seconds: u64,
    /// Simultaneous HTTP connections of each listener, 16 to 4096; a connection beyond it is
    /// refused.
    pub http_max_connections: u64,
}

impl Default for Security {
    fn default() -> Self {
        Self {
            session_idle_minutes: DEFAULT_SESSION_IDLE_MINUTES,
            session_lifetime_days: DEFAULT_SESSION_LIFETIME_DAYS,
            ws_max_connections: DEFAULT_WS_MAX_CONNECTIONS,
            ws_max_connections_per_user: DEFAULT_WS_MAX_CONNECTIONS_PER_USER,
            ws_max_connections_per_address: DEFAULT_WS_MAX_CONNECTIONS_PER_ADDRESS,
            rate_limit_enabled: DEFAULT_RATE_LIMIT_ENABLED,
            rate_limit_read_per_minute: DEFAULT_RATE_LIMIT_PER_MINUTE,
            rate_limit_write_per_minute: DEFAULT_RATE_LIMIT_PER_MINUTE,
            rate_limit_heavy_per_minute: DEFAULT_RATE_LIMIT_PER_MINUTE,
            rate_limit_burst_seconds: DEFAULT_RATE_LIMIT_BURST_SECONDS,
            http_header_read_timeout_seconds: DEFAULT_HTTP_HEADER_READ_TIMEOUT_SECONDS,
            http_max_connections: DEFAULT_HTTP_MAX_CONNECTIONS,
        }
    }
}
