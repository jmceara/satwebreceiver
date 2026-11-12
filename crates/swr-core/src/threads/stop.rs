// SPDX-License-Identifier: GPL-3.0-or-later

//! Stop token of a supervised thread: checked without a lock in the thread's loop, waited on with a
//! timeout between iterations.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[derive(Default)]
struct State {
    stopped: AtomicBool,
    lock: Mutex<()>,
    changed: Condvar,
}

/// Stop request of one thread. Cloning shares it; stopping is permanent.
#[derive(Clone, Default)]
pub struct StopToken {
    state: Arc<State>,
}

impl std::fmt::Debug for StopToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StopToken")
            .field("stopped", &self.is_stopped())
            .finish()
    }
}

impl StopToken {
    /// A token not yet stopped.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a stop was requested. One atomic load: usable in any loop.
    #[must_use]
    pub fn is_stopped(&self) -> bool {
        self.state.stopped.load(Ordering::Acquire)
    }

    /// Requests the stop and wakes every waiter.
    pub fn stop(&self) {
        let _guard = self
            .state
            .lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.state.stopped.store(true, Ordering::Release);
        self.state.changed.notify_all();
    }

    /// Waits up to `timeout` for a stop request. Returns `true` if stopped. Not for the per-block
    /// path of the acquisition context (it takes the token's lock).
    #[must_use]
    pub fn wait_timeout(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut guard = self
            .state
            .lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            if self.is_stopped() {
                return true;
            }
            let Some(remaining) = deadline
                .checked_duration_since(Instant::now())
                .filter(|r| !r.is_zero())
            else {
                return false;
            };
            guard = self
                .state
                .changed
                .wait_timeout(guard, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;

    #[test]
    fn a_stop_wakes_a_waiter_and_is_permanent() {
        let token = StopToken::new();
        assert!(!token.is_stopped());
        assert!(!token.wait_timeout(Duration::from_millis(5)));
        let waiter = {
            let token = token.clone();
            thread::spawn(move || token.wait_timeout(Duration::from_secs(10)))
        };
        thread::sleep(Duration::from_millis(20));
        token.stop();
        assert!(waiter.join().unwrap_or(false));
        assert!(token.is_stopped());
        assert!(token.wait_timeout(Duration::ZERO));
    }
}
