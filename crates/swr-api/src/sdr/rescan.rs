// SPDX-License-Identifier: GPL-3.0-or-later

//! The guard of the operator's rescan: one at a time, and not more often than a shortest
//! interval. A rescan is cheap for the device manager, but a driver's enumeration can touch the
//! USB bus, so a client that presses the button in a loop is slowed down here and not at the
//! driver.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::error::ApiError;
use crate::response::ApiFailure;

/// Shortest time from the end of one rescan of the operator to the start of the next.
pub const DEFAULT_MIN_RESCAN_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug)]
struct State {
    busy: AtomicBool,
    last_end: Mutex<Option<Instant>>,
    min_interval: Duration,
}

/// Admits the rescans. Cloning shares it.
#[derive(Clone, Debug)]
pub(crate) struct RescanGuard {
    state: Arc<State>,
}

/// The right to run one rescan; releasing it records the time it ended.
#[derive(Debug)]
pub(crate) struct RescanPermit {
    state: Arc<State>,
}

impl Drop for RescanPermit {
    fn drop(&mut self) {
        *self
            .state
            .last_end
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        self.state.busy.store(false, Ordering::Release);
    }
}

/// Why a rescan was refused.
#[derive(Debug)]
pub(crate) enum Refusal {
    /// Another rescan is running.
    InProgress,
    /// The last one ended too recently; the wait left, rounded up to whole seconds.
    TooSoon(u32),
}

impl RescanGuard {
    pub(crate) fn new(min_interval: Duration) -> Self {
        Self {
            state: Arc::new(State {
                busy: AtomicBool::new(false),
                last_end: Mutex::new(None),
                min_interval,
            }),
        }
    }

    /// Admits a rescan, or says why not.
    pub(crate) fn begin(&self) -> Result<RescanPermit, Refusal> {
        let state = &self.state;
        if state
            .busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(Refusal::InProgress);
        }
        let last = *state
            .last_end
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(wait) = last
            .map(|end| state.min_interval.saturating_sub(end.elapsed()))
            .filter(|wait| !wait.is_zero())
        {
            state.busy.store(false, Ordering::Release);
            let seconds = u32::try_from(wait.as_secs() + u64::from(wait.subsec_nanos() > 0))
                .unwrap_or(u32::MAX);
            return Err(Refusal::TooSoon(seconds.max(1)));
        }
        Ok(RescanPermit {
            state: Arc::clone(state),
        })
    }
}

impl From<Refusal> for ApiFailure {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::InProgress => Self::api(ApiError::RescanInProgress),
            Refusal::TooSoon(seconds) => Self::from(
                swr_core::Error::from(ApiError::RescanRateLimited)
                    .with_retry_after_seconds(seconds),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_rescan_is_refused_while_the_first_runs() {
        let guard = RescanGuard::new(Duration::ZERO);
        let first = guard.begin().unwrap();
        assert!(matches!(guard.begin(), Err(Refusal::InProgress)));
        drop(first);
        assert!(guard.begin().is_ok());
    }

    #[test]
    fn a_rescan_right_after_another_is_rate_limited_with_the_wait() {
        let guard = RescanGuard::new(Duration::from_secs(30));
        drop(guard.begin().unwrap());
        match guard.begin() {
            Err(Refusal::TooSoon(seconds)) => assert!((1..=30).contains(&seconds)),
            other => panic!("expected a rate limit, got {other:?}"),
        }
        // A refusal is not a rescan: it neither holds the guard nor restarts the interval.
        assert!(matches!(guard.begin(), Err(Refusal::TooSoon(_))));
    }

    #[test]
    fn the_interval_passes() {
        let guard = RescanGuard::new(Duration::from_millis(30));
        drop(guard.begin().unwrap());
        assert!(guard.begin().is_err());
        std::thread::sleep(Duration::from_millis(60));
        assert!(guard.begin().is_ok());
    }

    #[test]
    fn the_refusals_map_to_conflict_and_too_many_requests() {
        let busy = ApiFailure::from(Refusal::InProgress);
        assert_eq!(busy.status().as_u16(), 409);
        assert_eq!(busy.error().code(), "api.rescan_in_progress");
        let soon = ApiFailure::from(Refusal::TooSoon(3));
        assert_eq!(soon.status().as_u16(), 429);
        assert_eq!(soon.error().code(), "api.rescan_rate_limited");
        assert_eq!(soon.error().retry_after_seconds(), Some(3));
    }
}
