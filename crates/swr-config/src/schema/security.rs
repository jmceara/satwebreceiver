// SPDX-License-Identifier: GPL-3.0-or-later

//! `security` section (task 118): the session expiry. Never a secret: credentials live in the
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

/// `security` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Security {
    /// A session not used for this many minutes ends.
    pub session_idle_minutes: u64,
    /// A session ends this many days after sign-in, used or not.
    pub session_lifetime_days: u64,
}

impl Default for Security {
    fn default() -> Self {
        Self {
            session_idle_minutes: DEFAULT_SESSION_IDLE_MINUTES,
            session_lifetime_days: DEFAULT_SESSION_LIFETIME_DAYS,
        }
    }
}
