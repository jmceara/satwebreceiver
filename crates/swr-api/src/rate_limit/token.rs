// SPDX-License-Identifier: GPL-3.0-or-later

//! The limits of the external API (task 362, ADR-041 decision 7).
//!
//! - **Per token.** Each token has its own allowance, instead of the one of its owner: reads and
//!   heavy requests (the downloads), as constants of the performance profile. The key is the
//!   identifier of the token, never the token.
//! - **Refused tokens per address.** Every refused token counts against the client address of the
//!   request; past [`REFUSED_PER_MINUTE`] a minute the refusal becomes `429`. A valid token of the
//!   same address is not affected: behind a proxy many clients share one address.

use std::sync::Mutex;

use swr_core::{PerformanceProfile, ProfileId};

use super::lru::Lru;
use super::{
    ClassLimit, DEFAULT_BURST_SECONDS, Decision, Key, LOG_WINDOW_NANOS, Slot, admit, lock, seconds,
};

/// Reads a minute of one token, computer and Raspberry Pi 4/5 profiles.
pub const TOKEN_READ_PER_MINUTE: u32 = 600;
/// Reads a minute of one token, Raspberry Pi 3 profile.
pub const PI3_TOKEN_READ_PER_MINUTE: u32 = 300;
/// Heavy requests (downloads) a minute of one token.
pub const TOKEN_HEAVY_PER_MINUTE: u32 = 15;
/// Heavy requests a minute of one token, Raspberry Pi 3 profile.
pub const PI3_TOKEN_HEAVY_PER_MINUTE: u32 = 6;
/// Refused tokens a minute that one client address may send before its refusals become `429`.
pub const REFUSED_PER_MINUTE: u32 = 30;

/// Tracked tokens: live tokens are 50 at most, each with two classes, and revoked ones may linger.
const TOKEN_KEYS: usize = 256;
/// Tracked addresses of refused tokens at least.
const MIN_ADDRESS_KEYS: usize = 256;

/// The limits of the external API.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TokenLimits {
    /// Reads of one token.
    pub read: ClassLimit,
    /// Heavy requests of one token.
    pub heavy: ClassLimit,
    /// Refused tokens of one client address.
    pub refused: ClassLimit,
}

impl Default for TokenLimits {
    fn default() -> Self {
        Self::with_rates(TOKEN_READ_PER_MINUTE, TOKEN_HEAVY_PER_MINUTE)
    }
}

impl TokenLimits {
    fn with_rates(read: u32, heavy: u32) -> Self {
        Self {
            read: ClassLimit::new(read, DEFAULT_BURST_SECONDS),
            heavy: ClassLimit::new(heavy, DEFAULT_BURST_SECONDS),
            // Up to the limit at once, then one every two seconds.
            refused: ClassLimit {
                per_minute: REFUSED_PER_MINUTE,
                burst: REFUSED_PER_MINUTE,
            },
        }
    }

    /// The constants of the profile: the Raspberry Pi 3 has the lower ones.
    #[must_use]
    pub fn for_profile(profile: &PerformanceProfile) -> Self {
        if profile.id() == ProfileId::RaspberryPi3 {
            Self::with_rates(PI3_TOKEN_READ_PER_MINUTE, PI3_TOKEN_HEAVY_PER_MINUTE)
        } else {
            Self::default()
        }
    }
}

/// The tables of the token limits of one limiter.
pub(crate) struct TokenState {
    limits: TokenLimits,
    tokens: Mutex<Lru<(i64, bool), Slot>>,
    refused: Mutex<Lru<Key, Slot>>,
}

impl std::fmt::Debug for TokenState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenState")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

impl TokenState {
    pub(crate) fn new(limits: TokenLimits, address_keys: usize) -> Self {
        Self {
            limits,
            tokens: Mutex::new(Lru::new(TOKEN_KEYS)),
            refused: Mutex::new(Lru::new(address_keys.max(MIN_ADDRESS_KEYS))),
        }
    }

    pub(crate) fn limits(&self) -> TokenLimits {
        self.limits
    }

    /// Admits or refuses one request of the token `id`; `heavy` picks the class.
    pub(crate) fn check(&self, id: i64, heavy: bool, now: u64) -> Decision {
        let limit = if heavy {
            self.limits.heavy
        } else {
            self.limits.read
        };
        let mut table = lock(&self.tokens);
        let (slot, _) = table.entry((id, heavy), Slot::new);
        decide(slot, now, limit)
    }

    /// Counts one refused token of the client address `key`; refuses when the address is over its
    /// limit of refused tokens.
    pub(crate) fn count_refused(&self, key: Key, now: u64) -> Decision {
        let mut table = lock(&self.refused);
        let (slot, _) = table.entry(key, Slot::new);
        decide(slot, now, self.limits.refused)
    }
}

fn decide(slot: &mut Slot, now: u64, limit: ClassLimit) -> Decision {
    match admit(slot, now, limit) {
        Ok(()) => Decision::Admit,
        Err(wait) => {
            slot.refused = slot.refused.saturating_add(1);
            let window = now / LOG_WINDOW_NANOS;
            let log = (slot.logged_window != window).then(|| {
                slot.logged_window = window;
                std::mem::take(&mut slot.refused)
            });
            Decision::Refuse {
                retry_after: seconds(wait),
                log,
            }
        }
    }
}
