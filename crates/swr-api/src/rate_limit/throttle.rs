// SPDX-License-Identifier: GPL-3.0-or-later

//! Sign-in throttling (task 121, `docs/security/authentication.md#passwords`,
//! `docs/security/rate-limiting.md#sign-in-throttling`).
//!
//! Failures are counted per client address, per user name (whether the account exists or not:
//! the name typed is the key) and per pair of both. After [`FREE_FAILURES`] consecutive failures
//! of an address or of a name, each attempt must wait [`BASE_DELAY`] doubled per further failure,
//! at most [`MAX_DELAY`], counted from the last failure. An attempt that must wait is refused
//! before the password is hashed and does not count. A success forgets the failures of its pair
//! only: they are taken off the address and the name, so signing in to one's own account does not
//! clear the failures made against other accounts. A key forgets its failures [`FORGET_AFTER`]
//! after the last one. There is no lock-out: the longest wait is [`MAX_DELAY`].

use std::future::Future;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use swr_auth::AuthError;

use super::lru::Lru;
use super::{Key, LOG_WINDOW_NANOS, nanos};

/// Consecutive failures without delay.
pub const FREE_FAILURES: u32 = 5;
/// The delay after the first failure beyond [`FREE_FAILURES`]; it doubles with each further one.
pub const BASE_DELAY: Duration = Duration::from_secs(1);
/// The longest delay.
pub const MAX_DELAY: Duration = Duration::from_mins(15);
/// A key with no failure for this long starts again from zero.
pub const FORGET_AFTER: Duration = Duration::from_hours(1);

#[derive(Debug, Clone, Copy)]
struct Failures {
    count: u32,
    /// Nanoseconds of the clock of the last failure.
    last: u64,
    /// Log window of the last `Security` entry about this key, `u64::MAX` when none.
    logged_window: u64,
}

impl Default for Failures {
    fn default() -> Self {
        Self {
            count: 0,
            last: 0,
            logged_window: u64::MAX,
        }
    }
}

/// An attempt refused by the throttle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Throttled {
    /// Seconds to wait, at least 1.
    pub(crate) retry_after: u32,
    /// Whether the aggregated log entry of the client address is due (one per address and
    /// minute).
    pub(crate) log: bool,
}

impl Failures {
    /// The failures that still count at `now`.
    fn current(self, now: u64) -> u32 {
        if now.saturating_sub(self.last) >= nanos(FORGET_AFTER) {
            0
        } else {
            self.count
        }
    }

    /// Nanoseconds still to wait at `now`, 0 when an attempt may be made.
    fn wait(self, now: u64) -> u64 {
        let count = self.current(now);
        if count < FREE_FAILURES {
            return 0;
        }
        let delay = delay_after(count);
        (self.last.saturating_add(nanos(delay))).saturating_sub(now)
    }
}

/// The delay that follows `count` consecutive failures.
#[must_use]
pub fn delay_after(count: u32) -> Duration {
    if count < FREE_FAILURES {
        return Duration::ZERO;
    }
    let doublings = (count - FREE_FAILURES).min(20);
    BASE_DELAY.saturating_mul(1 << doublings).min(MAX_DELAY)
}

#[derive(Debug)]
struct Tables {
    addresses: Lru<Key, Failures>,
    users: Lru<Key, Failures>,
    pairs: Lru<(Key, Key), Failures>,
}

/// The failure counters of sign-in and password change, bounded like the limiter.
#[derive(Debug)]
pub(crate) struct SignInThrottle {
    tables: Mutex<Tables>,
}

impl SignInThrottle {
    pub(crate) fn new(max_keys: usize) -> Self {
        Self {
            tables: Mutex::new(Tables {
                addresses: Lru::new(max_keys),
                users: Lru::new(max_keys),
                pairs: Lru::new(max_keys),
            }),
        }
    }

    fn tables(&self) -> std::sync::MutexGuard<'_, Tables> {
        self.tables.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether an attempt of `user` from `address` may be made at `now`. Known and unknown names
    /// are treated alike.
    pub(crate) fn check(&self, address: Key, user: Key, now: u64) -> Result<(), Throttled> {
        let mut tables = self.tables();
        let by_user = tables
            .users
            .get_mut(&user)
            .map_or(0, |failures| failures.wait(now));
        let (by_address, log) = match tables.addresses.get_mut(&address) {
            Some(failures) => {
                let wait = failures.wait(now);
                let window = now / LOG_WINDOW_NANOS;
                let log = failures.logged_window != window;
                if wait.max(by_user) > 0 && log {
                    failures.logged_window = window;
                }
                (wait, log)
            }
            None => (0, true),
        };
        let wait = by_address.max(by_user);
        if wait == 0 {
            Ok(())
        } else {
            Err(Throttled {
                retry_after: super::seconds(wait),
                log,
            })
        }
    }

    /// Runs one password check (`run`) unless the throttle refuses it first, then counts its
    /// outcome: a wrong password ([`AuthError::SignInFailed`], [`AuthError::CurrentPasswordIncorrect`])
    /// is a failure, a success forgets the failures of the pair, anything else (a malformed request,
    /// a busy hash pool) counts nothing. When the throttle refuses, `run` is never called, so no
    /// password is hashed.
    pub(crate) async fn attempt<T, F, Fut>(
        &self,
        address: Key,
        user: Key,
        now: u64,
        run: F,
    ) -> Result<Result<T, AuthError>, Throttled>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T, AuthError>>,
    {
        self.check(address, user, now)?;
        let outcome = run().await;
        match &outcome {
            Ok(_) => self.succeeded(address, user),
            Err(AuthError::SignInFailed { .. } | AuthError::CurrentPasswordIncorrect) => {
                self.failed(address, user, now);
            }
            Err(_) => {}
        }
        Ok(outcome)
    }

    /// Counts a failed attempt.
    pub(crate) fn failed(&self, address: Key, user: Key, now: u64) {
        let mut tables = self.tables();
        let add = |failures: &mut Failures| {
            failures.count = failures.current(now).saturating_add(1);
            failures.last = now;
        };
        add(tables.addresses.entry(address, Failures::default).0);
        add(tables.users.entry(user, Failures::default).0);
        add(tables.pairs.entry((address, user), Failures::default).0);
    }

    /// Forgets the failures of the pair after a success.
    pub(crate) fn succeeded(&self, address: Key, user: Key) {
        let mut guard = self.tables();
        let tables = &mut *guard;
        let Some(pair) = tables.pairs.remove(&(address, user)).map(|f| f.count) else {
            return;
        };
        for failures in [
            tables.addresses.get_mut(&address),
            tables.users.get_mut(&user),
        ]
        .into_iter()
        .flatten()
        {
            failures.count = failures.count.saturating_sub(pair);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECOND: u64 = 1_000_000_000;

    fn address(last: u8) -> Key {
        super::super::address_key(Some(std::net::IpAddr::from([192, 0, 2, last])))
    }

    fn user(name: u64) -> Key {
        Key::User(name)
    }

    fn wait(throttle: &SignInThrottle, address: Key, user: Key, now: u64) -> Option<u32> {
        throttle
            .check(address, user, now)
            .err()
            .map(|t| t.retry_after)
    }

    #[test]
    fn a_throttled_attempt_never_runs_the_password_check() {
        let throttle = SignInThrottle::new(64);
        let now = 100 * SECOND;
        let runs = std::cell::Cell::new(0);
        let run = || {
            runs.set(runs.get() + 1);
            async { Err::<(), _>(AuthError::SignInFailed { known_user: None }) }
        };
        for _ in 0..FREE_FAILURES {
            let outcome = futures_lite(throttle.attempt(address(1), user(1), now, run));
            assert!(matches!(outcome, Ok(Err(AuthError::SignInFailed { .. }))));
        }
        assert_eq!(runs.get(), FREE_FAILURES);
        let refused = futures_lite(throttle.attempt(address(1), user(1), now, run));
        assert_eq!(refused.unwrap_err().retry_after, 1);
        assert_eq!(
            runs.get(),
            FREE_FAILURES,
            "no password check while throttled"
        );
        // A malformed request or a busy pool counts nothing.
        let busy = || async { Err::<(), _>(AuthError::Busy) };
        let later = now + 2 * SECOND;
        assert!(futures_lite(throttle.attempt(address(1), user(1), later, busy)).is_ok());
        assert!(futures_lite(throttle.attempt(address(1), user(1), later, busy)).is_ok());
        // A success clears the pair.
        let ok = || async { Ok::<(), AuthError>(()) };
        assert!(futures_lite(throttle.attempt(address(1), user(1), later, ok)).is_ok());
        assert!(throttle.check(address(1), user(1), later).is_ok());
    }

    #[test]
    fn one_log_entry_per_address_and_minute() {
        let throttle = SignInThrottle::new(64);
        let now = 100 * SECOND;
        for _ in 0..FREE_FAILURES {
            throttle.failed(address(1), user(1), now);
        }
        let logs: Vec<bool> = (0..50)
            .map(|_| throttle.check(address(1), user(1), now).unwrap_err().log)
            .collect();
        assert_eq!(logs.iter().filter(|log| **log).count(), 1);
        assert!(logs[0]);
    }

    /// Polls a future that never waits (the test closures are ready at once).
    fn futures_lite<F: Future>(future: F) -> F::Output {
        let waker = std::task::Waker::noop();
        let mut context = std::task::Context::from_waker(waker);
        let mut future = std::pin::pin!(future);
        loop {
            if let std::task::Poll::Ready(output) = future.as_mut().poll(&mut context) {
                return output;
            }
        }
    }

    #[test]
    fn the_delay_doubles_and_is_capped() {
        assert_eq!(delay_after(4), Duration::ZERO);
        assert_eq!(delay_after(5), Duration::from_secs(1));
        assert_eq!(delay_after(6), Duration::from_secs(2));
        assert_eq!(delay_after(10), Duration::from_secs(32));
        assert_eq!(delay_after(14), Duration::from_secs(512));
        assert_eq!(delay_after(15), MAX_DELAY);
        assert_eq!(delay_after(u32::MAX), MAX_DELAY);
    }

    #[test]
    fn failures_of_an_address_slow_every_name_from_it() {
        let throttle = SignInThrottle::new(64);
        let now = 100 * SECOND;
        for name in 0..FREE_FAILURES {
            assert!(
                throttle
                    .check(address(1), user(u64::from(name)), now)
                    .is_ok()
            );
            throttle.failed(address(1), user(u64::from(name)), now);
        }
        // Five different names, one address: the sixth attempt waits 1 s, whatever the name.
        assert_eq!(wait(&throttle, address(1), user(99), now), Some(1));
        assert!(throttle.check(address(1), user(99), now + SECOND).is_ok());
        // Another address is not affected.
        assert!(throttle.check(address(2), user(99), now).is_ok());
        throttle.failed(address(1), user(99), now + SECOND);
        assert_eq!(wait(&throttle, address(1), user(98), now + SECOND), Some(2));
    }

    #[test]
    fn failures_against_a_name_slow_it_from_every_address() {
        let throttle = SignInThrottle::new(64);
        let now = 100 * SECOND;
        for last in 0..6_u8 {
            throttle.failed(address(last), user(7), now);
        }
        assert_eq!(wait(&throttle, address(200), user(7), now), Some(2));
        assert!(throttle.check(address(200), user(8), now).is_ok());
    }

    #[test]
    fn the_wait_never_exceeds_the_maximum_and_failures_are_forgotten() {
        let throttle = SignInThrottle::new(64);
        let mut now = SECOND;
        for _ in 0..40 {
            throttle.failed(address(1), user(1), now);
            now += SECOND;
        }
        let waited = wait(&throttle, address(1), user(1), now).expect("throttled");
        assert!(u64::from(waited) <= MAX_DELAY.as_secs(), "{waited}");
        let last = now - SECOND;
        assert!(
            throttle
                .check(address(1), user(1), last + nanos(MAX_DELAY))
                .is_ok()
        );
        // An hour after the last failure the count starts again.
        let later = last + nanos(FORGET_AFTER);
        throttle.failed(address(1), user(1), later);
        assert!(throttle.check(address(1), user(1), later).is_ok());
    }

    #[test]
    fn a_success_forgets_only_its_own_pair() {
        let throttle = SignInThrottle::new(64);
        let now = 100 * SECOND;
        // Four failures against another account and one against the attacker's own, same
        // address; then the attacker signs in to its own account.
        for _ in 0..4 {
            throttle.failed(address(1), user(1), now);
        }
        throttle.failed(address(1), user(2), now);
        throttle.succeeded(address(1), user(2));
        // The four failures against account 1 still count for the address: one more reaches the
        // threshold.
        throttle.failed(address(1), user(3), now);
        assert_eq!(wait(&throttle, address(1), user(4), now), Some(1));
        // The legitimate owner of account 1 signing in from elsewhere clears nothing of address 1.
        throttle.succeeded(address(9), user(1));
        assert_eq!(wait(&throttle, address(1), user(4), now), Some(1));
        // The pair (1, 1) succeeding takes its four failures off the address.
        throttle.succeeded(address(1), user(1));
        assert!(throttle.check(address(1), user(4), now).is_ok());
    }

    #[test]
    fn memory_is_bounded_by_the_tables() {
        let throttle = SignInThrottle::new(16);
        for last in 0..=255_u8 {
            throttle.failed(address(last), user(u64::from(last)), SECOND);
        }
        let tables = throttle.tables();
        assert_eq!(tables.addresses.len(), 16);
        assert_eq!(tables.users.len(), 16);
        assert_eq!(tables.pairs.len(), 16);
    }
}
