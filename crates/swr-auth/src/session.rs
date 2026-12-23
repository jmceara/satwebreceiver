// SPDX-License-Identifier: GPL-3.0-or-later

//! The session life cycle (task 118, `docs/security/authentication.md#sessions`): the expiry
//! policy, the clock, the causes of the end of a session, the event that reports it and the
//! in-memory record of a live session.
//!
//! **Time.** Within one run of the server, the idle and absolute ages of a session are measured
//! on the monotonic clock, so a jump of the wall clock (a station without a real-time clock sets
//! it at start-up or when the network time arrives) neither ends nor extends a session. A session
//! read from the store (after a restart, or when the in-memory map dropped it) gets its ages from
//! the stored wall-clock times; a stored time more than [`CLOCK_SKEW_TOLERANCE`] in the future
//! means the clock moved backwards since, and the session is treated as expired: the rule fails
//! safe.

use std::time::{Duration, Instant, SystemTime};

use crate::service::Principal;

/// Default most live sessions per user: a new sign-in beyond it revokes the oldest.
pub const MAX_SESSIONS_PER_USER: u32 = 16;
/// The last activity of a session is written to the store at most once per this interval.
pub const ACTIVITY_WRITE_INTERVAL: Duration = Duration::from_secs(60);
/// A stored time at most this far in the future is taken as "now" (small clock corrections).
pub const CLOCK_SKEW_TOLERANCE: Duration = Duration::from_secs(300);
/// Longest user-agent summary kept with a session, in bytes.
pub const MAX_USER_AGENT_SUMMARY: usize = swr_storage::credentials::MAX_USER_AGENT_BYTES;

/// The two clocks the sessions use. Injected so the tests control time.
pub trait Clock: Send + Sync + 'static {
    /// Wall-clock time, stored with the sessions.
    fn wall(&self) -> SystemTime;
    /// Monotonic time, for the ages of the sessions within one run.
    fn monotonic(&self) -> Instant;
}

/// The operating system clocks.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn wall(&self) -> SystemTime {
        SystemTime::now()
    }

    fn monotonic(&self) -> Instant {
        Instant::now()
    }
}

/// How long sessions last and how many a user may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionPolicy {
    /// A session not used for this long ends.
    pub idle: Duration,
    /// A session ends this long after sign-in, used or not.
    pub lifetime: Duration,
    /// Most live sessions per user.
    pub max_per_user: u32,
}

impl SessionPolicy {
    /// The defaults of the `security` section: 8 h idle, 7 days absolute, 16 per user.
    pub const DEFAULT: Self = Self {
        idle: Duration::from_secs(swr_config::DEFAULT_SESSION_IDLE_MINUTES * 60),
        lifetime: Duration::from_secs(swr_config::DEFAULT_SESSION_LIFETIME_DAYS * 86_400),
        max_per_user: MAX_SESSIONS_PER_USER,
    };

    /// The policy of a validated `security` section.
    #[must_use]
    pub fn from_config(security: &swr_config::Security) -> Self {
        Self {
            idle: Duration::from_secs(security.session_idle_minutes.saturating_mul(60)),
            lifetime: Duration::from_secs(security.session_lifetime_days.saturating_mul(86_400)),
            max_per_user: MAX_SESSIONS_PER_USER,
        }
    }
}

impl Default for SessionPolicy {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Why a session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EndCause {
    /// The user signed out.
    SignOut,
    /// The user signed out everywhere.
    SignOutEverywhere,
    /// The user changed the password (the other sessions).
    PasswordChanged,
    /// The session was replaced by a new identifier (password change, a new sign-in).
    Renewed,
    /// The user was disabled.
    UserDisabled,
    /// The user was removed.
    UserDeleted,
    /// The role of the user changed.
    RoleChanged,
    /// An administrator revoked it.
    Revoked,
    /// The user reached the most sessions; the oldest ended.
    Limit,
    /// Not used for the inactivity timeout.
    IdleTimeout,
    /// Older than the absolute lifetime.
    Lifetime,
}

impl EndCause {
    /// Every cause.
    pub const ALL: [Self; 11] = [
        Self::SignOut,
        Self::SignOutEverywhere,
        Self::PasswordChanged,
        Self::Renewed,
        Self::UserDisabled,
        Self::UserDeleted,
        Self::RoleChanged,
        Self::Revoked,
        Self::Limit,
        Self::IdleTimeout,
        Self::Lifetime,
    ];

    /// The stored and logged name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::SignOut => "sign_out",
            Self::SignOutEverywhere => "sign_out_everywhere",
            Self::PasswordChanged => "password_changed",
            Self::Renewed => "renewed",
            Self::UserDisabled => "user_disabled",
            Self::UserDeleted => "user_deleted",
            Self::RoleChanged => "role_changed",
            Self::Revoked => "revoked",
            Self::Limit => "limit",
            Self::IdleTimeout => "idle_timeout",
            Self::Lifetime => "lifetime",
        }
    }

    /// The cause of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|cause| cause.name() == name)
    }

    /// Whether the session expired (rather than being ended by someone).
    #[must_use]
    pub fn is_expiry(self) -> bool {
        matches!(self, Self::IdleTimeout | Self::Lifetime)
    }
}

/// Published on the session bus of the [`crate::Authenticator`] for every session that ends,
/// once. Task 120 closes the WebSocket connections of the session; the composition root logs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEnded {
    /// The public identifier of the session.
    pub session_id: i64,
    /// Its user.
    pub user_id: i64,
    /// Why it ended.
    pub cause: EndCause,
}

/// A security event the alerts read (task 314, `AUTH-6`). It carries the client address and, for a
/// failed sign-in, the user name only when the account exists: never a password, a token, a hash
/// or the name typed for an account that does not exist.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityEvent {
    /// A sign-in failed: unknown user, wrong password or disabled user, which look the same.
    SignInFailed {
        /// The client address.
        client: String,
        /// The user name, when the account exists.
        user: Option<String>,
    },
    /// Sign-in attempts from the client are being refused after repeated failures.
    Lockout {
        /// The client address.
        client: String,
    },
}

/// The answer of [`crate::Authenticator::validate`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionCheck {
    /// The session is valid; its last activity is now.
    Valid(Principal),
    /// No such session (never existed, or purged).
    Missing,
    /// The session expired ([`EndCause::IdleTimeout`] or [`EndCause::Lifetime`]).
    Expired(EndCause),
    /// The session was ended by someone (sign-out, revocation, user change…).
    Revoked(EndCause),
}

impl SessionCheck {
    /// The principal of a valid session.
    #[must_use]
    pub fn principal(self) -> Option<Principal> {
        match self {
            Self::Valid(principal) => Some(principal),
            _ => None,
        }
    }
}

/// The client of a new session, as seen at sign-in (for the administration list).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientInfo {
    /// The client address.
    pub address: String,
    /// A summary of the user agent: printable ASCII, at most [`MAX_USER_AGENT_SUMMARY`] bytes.
    pub user_agent: String,
}

impl ClientInfo {
    /// The client of a request: its address and the raw `User-Agent` header, summarized.
    #[must_use]
    pub fn new(address: &str, user_agent: Option<&str>) -> Self {
        let clean = |text: &str, limit: usize| -> String {
            text.chars()
                .map(|c| {
                    if c.is_ascii_graphic() || c == ' ' {
                        c
                    } else {
                        '?'
                    }
                })
                .take(limit)
                .collect::<String>()
                .trim()
                .to_owned()
        };
        Self {
            address: clean(address, swr_storage::credentials::MAX_CLIENT_ADDRESS_BYTES),
            user_agent: clean(user_agent.unwrap_or(""), MAX_USER_AGENT_SUMMARY),
        }
    }
}

/// A session as listed for the administration (task 173). Never carries the token or its hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    /// Public identifier.
    pub id: i64,
    /// The user.
    pub user_id: i64,
    /// Sign-in time.
    pub created_at: SystemTime,
    /// Last recorded activity (at most [`ACTIVITY_WRITE_INTERVAL`] behind).
    pub last_used_at: SystemTime,
    /// When the absolute lifetime ends.
    pub expires_at: SystemTime,
    /// Client address seen at sign-in.
    pub client_address: String,
    /// User-agent summary seen at sign-in.
    pub user_agent: String,
    /// `None` while live; the cause once ended (until purged).
    pub ended: Option<EndCause>,
}

/// The in-memory record of a live session. Ages are kept as an offset plus a monotonic instant,
/// so no instant before the start of the process is ever needed.
#[derive(Debug, Clone)]
pub(crate) struct Live {
    pub(crate) principal: Principal,
    /// Age at `base`.
    created_age: Duration,
    base: Instant,
    /// Idle time at `last`.
    idle_offset: Duration,
    last: Instant,
    /// When the last activity was last written to the store.
    written: Instant,
}

impl Live {
    /// A session just created.
    pub(crate) fn new(principal: Principal, now: Instant) -> Self {
        Self {
            principal,
            created_age: Duration::ZERO,
            base: now,
            idle_offset: Duration::ZERO,
            last: now,
            written: now,
        }
    }

    /// A session read from the store, with its ages from the wall clock; `Err` with the cause
    /// when it has expired (or a stored time is in the future beyond the tolerance).
    pub(crate) fn loaded(
        principal: Principal,
        created_at: SystemTime,
        last_used_at: SystemTime,
        wall: SystemTime,
        now: Instant,
        policy: &SessionPolicy,
    ) -> Result<Self, EndCause> {
        let age = |stored: SystemTime| match wall.duration_since(stored) {
            Ok(age) => Some(age),
            Err(ahead) if ahead.duration() <= CLOCK_SKEW_TOLERANCE => Some(Duration::ZERO),
            Err(_) => None,
        };
        let created_age = age(created_at).ok_or(EndCause::Lifetime)?;
        let idle_offset = age(last_used_at).ok_or(EndCause::IdleTimeout)?;
        let live = Self {
            principal,
            created_age,
            base: now,
            idle_offset,
            last: now,
            written: now,
        };
        match live.expiry(now, policy) {
            Some(cause) => Err(cause),
            None => Ok(live),
        }
    }

    pub(crate) fn idle(&self, now: Instant) -> Duration {
        self.idle_offset + now.saturating_duration_since(self.last)
    }

    fn age(&self, now: Instant) -> Duration {
        self.created_age + now.saturating_duration_since(self.base)
    }

    /// The cause when the session has expired at `now`: the absolute lifetime first.
    pub(crate) fn expiry(&self, now: Instant, policy: &SessionPolicy) -> Option<EndCause> {
        if self.age(now) >= policy.lifetime {
            Some(EndCause::Lifetime)
        } else if self.idle(now) >= policy.idle {
            Some(EndCause::IdleTimeout)
        } else {
            None
        }
    }

    /// Records an activity; returns whether it is due to be written to the store.
    pub(crate) fn touch(&mut self, now: Instant) -> bool {
        self.last = now;
        self.idle_offset = Duration::ZERO;
        if now.saturating_duration_since(self.written) >= ACTIVITY_WRITE_INTERVAL {
            self.written = now;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user::Role;

    fn principal() -> Principal {
        Principal {
            session_id: 1,
            user_id: 1,
            name: "op".into(),
            role: Role::Operator,
            must_change_password: false,
        }
    }

    const POLICY: SessionPolicy = SessionPolicy {
        idle: Duration::from_mins(15),
        lifetime: Duration::from_hours(24),
        max_per_user: 4,
    };

    #[test]
    fn cause_names_round_trip_and_fit_the_store() {
        for cause in EndCause::ALL {
            assert_eq!(EndCause::from_name(cause.name()), Some(cause));
            assert!(cause.name().len() <= swr_storage::credentials::MAX_CAUSE_BYTES);
        }
        assert_eq!(EndCause::from_name("other"), None);
        assert!(EndCause::Lifetime.is_expiry() && !EndCause::SignOut.is_expiry());
    }

    #[test]
    fn the_policy_follows_the_configuration() {
        assert_eq!(
            SessionPolicy::from_config(&swr_config::Security::default()),
            SessionPolicy::DEFAULT
        );
        assert_eq!(SessionPolicy::DEFAULT.idle, Duration::from_hours(8));
        assert_eq!(
            SessionPolicy::DEFAULT.lifetime,
            Duration::from_hours(168)
        );
    }

    #[test]
    fn activity_is_written_at_a_bounded_rate() {
        let start = Instant::now();
        let mut live = Live::new(principal(), start);
        assert!(!live.touch(start + Duration::from_secs(1)));
        assert!(!live.touch(start + Duration::from_secs(59)));
        assert!(live.touch(start + ACTIVITY_WRITE_INTERVAL));
        assert!(!live.touch(start + ACTIVITY_WRITE_INTERVAL + Duration::from_secs(30)));
    }

    #[test]
    fn a_stored_time_in_the_future_fails_safe() {
        let wall = SystemTime::UNIX_EPOCH + Duration::from_secs(2_000_000_000);
        let now = Instant::now();
        let small = wall + Duration::from_secs(60);
        assert!(Live::loaded(principal(), small, small, wall, now, &POLICY).is_ok());
        let far = wall + CLOCK_SKEW_TOLERANCE + Duration::from_secs(1);
        assert_eq!(
            Live::loaded(principal(), far, wall, wall, now, &POLICY).err(),
            Some(EndCause::Lifetime)
        );
        assert_eq!(
            Live::loaded(principal(), wall, far, wall, now, &POLICY).err(),
            Some(EndCause::IdleTimeout)
        );
    }

    #[test]
    fn the_client_is_summarized() {
        let client = ClientInfo::new(
            "192.0.2.1",
            Some(&format!("Mozilla\u{7}/5.0 {}", "x".repeat(400))),
        );
        assert!(client.user_agent.starts_with("Mozilla?/5.0"));
        assert_eq!(client.user_agent.len(), MAX_USER_AGENT_SUMMARY);
        assert_eq!(ClientInfo::new("::1", None).user_agent, "");
    }
}
