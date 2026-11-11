// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared shutdown signal.
//!
//! One signal is created by the composition root and cloned to every service. It works on
//! dedicated threads (poll or block) and on asynchronous tasks, and does not depend on any
//! runtime ([ADR-013](../../../docs/architecture/decisions/ADR-013-runtime-agnostic-core.md)).

use async_channel::{Receiver, Sender};

/// Shutdown signal. Cloning shares the same signal; triggering it is permanent and idempotent.
#[derive(Debug, Clone)]
pub struct ShutdownSignal {
    // The channel never carries a message: closing it is the signal.
    sender: Sender<()>,
    receiver: Receiver<()>,
}

impl ShutdownSignal {
    /// Creates a signal that has not been triggered.
    #[must_use]
    pub fn new() -> Self {
        let (sender, receiver) = async_channel::bounded(1);
        Self { sender, receiver }
    }

    /// Triggers the signal for every clone. Returns `true` for the call that triggered it.
    #[allow(clippy::must_use_candidate)]
    pub fn trigger(&self) -> bool {
        self.sender.close()
    }

    /// Whether the signal has been triggered. Never blocks.
    #[must_use]
    pub fn is_triggered(&self) -> bool {
        self.sender.is_closed()
    }

    /// Blocks the calling thread until the signal is triggered. For dedicated threads only.
    pub fn wait_blocking(&self) {
        // The channel only ever closes, so the result carries no information.
        let _ = self.receiver.recv_blocking();
    }

    /// Completes when the signal is triggered.
    pub async fn wait(&self) {
        let _ = self.receiver.recv().await;
    }
}

impl Default for ShutdownSignal {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn starts_untriggered_and_triggers_once() {
        let signal = ShutdownSignal::new();
        assert!(!signal.is_triggered());
        assert!(signal.trigger());
        assert!(signal.is_triggered());
        assert!(!signal.trigger());
    }

    #[test]
    fn clones_share_the_signal() {
        let signal = ShutdownSignal::new();
        let clone = signal.clone();
        signal.trigger();
        assert!(clone.is_triggered());
    }

    #[test]
    fn wait_blocking_returns_after_trigger_from_another_thread() {
        let signal = ShutdownSignal::new();
        let waiter = signal.clone();
        let handle = thread::spawn(move || waiter.wait_blocking());
        thread::sleep(Duration::from_millis(50));
        assert!(!handle.is_finished());
        signal.trigger();
        assert!(handle.join().is_ok());
    }

    #[test]
    fn wait_blocking_returns_immediately_when_already_triggered() {
        let signal = ShutdownSignal::new();
        signal.trigger();
        signal.wait_blocking();
    }
}
