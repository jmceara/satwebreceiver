// SPDX-License-Identifier: GPL-3.0-or-later

//! `security` section (task 118): the session expiry and, from task 120, the WebSocket connection
//! limits. Never a secret: credentials live in the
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
}

impl Default for Security {
    fn default() -> Self {
        Self {
            session_idle_minutes: DEFAULT_SESSION_IDLE_MINUTES,
            session_lifetime_days: DEFAULT_SESSION_LIFETIME_DAYS,
            ws_max_connections: DEFAULT_WS_MAX_CONNECTIONS,
            ws_max_connections_per_user: DEFAULT_WS_MAX_CONNECTIONS_PER_USER,
            ws_max_connections_per_address: DEFAULT_WS_MAX_CONNECTIONS_PER_ADDRESS,
        }
    }
}
