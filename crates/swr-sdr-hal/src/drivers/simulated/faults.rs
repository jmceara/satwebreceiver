// SPDX-License-Identifier: GPL-3.0-or-later

//! Fault injection of the simulated driver: a test control kept outside the device contract.
//!
//! Faults belong to a simulated unit and persist across connections until cleared, except the
//! disconnection, which ends the current connection only (the unit counts as plugged in again at
//! the next Connect) and the sample loss, which is consumed by the next read.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

/// Fault state of one unit, shared by the bench, the open device and its reader.
#[derive(Debug, Default)]
pub(crate) struct FaultState {
    pub(crate) busy_on_open: AtomicBool,
    pub(crate) permission_denied: AtomicBool,
    pub(crate) open_delay_ms: AtomicU64,
    pub(crate) lost: AtomicBool,
    pub(crate) stall: AtomicBool,
    pub(crate) pending_loss: AtomicU64,
    /// Whether the unit's Bias-T output is powered: set by the settings the device applies and
    /// kept when the device is released, like the output of a real unit.
    pub(crate) bias_output: AtomicBool,
}

impl FaultState {
    pub(crate) fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    pub(crate) fn open_delay(&self) -> Duration {
        Duration::from_millis(self.open_delay_ms.load(Ordering::Relaxed))
    }
}

/// Test control of one simulated unit. Cloning gives another handle to the same unit.
#[derive(Clone, Debug)]
pub struct FaultControl(pub(crate) Arc<FaultState>);

impl FaultControl {
    /// Connect fails with `sdr.device_busy` while set (the unit is "open in another process").
    pub fn set_busy_on_open(&self, busy: bool) {
        self.0.busy_on_open.store(busy, Ordering::Release);
    }

    /// Connect fails with `sdr.permission_denied` while set.
    pub fn set_permission_denied(&self, denied: bool) {
        self.0.permission_denied.store(denied, Ordering::Release);
    }

    /// Connect takes at least `delay` before answering (slow open); zero removes the delay.
    pub fn set_open_delay(&self, delay: Duration) {
        let ms = u64::try_from(delay.as_millis()).unwrap_or(u64::MAX);
        self.0.open_delay_ms.store(ms, Ordering::Relaxed);
    }

    /// The unit is unplugged now: the reader of a running stream returns
    /// `StreamError::Disconnected`, the device reports `ConnectionState::Lost` and its operations
    /// fail with `sdr.device_disconnected`. The next Connect finds the unit plugged in again.
    pub fn disconnect(&self) {
        self.0.lost.store(true, Ordering::Release);
    }

    /// While set, every read waits for its whole timeout and returns `StreamError::Timeout`.
    pub fn set_read_timeout(&self, stall: bool) {
        self.0.stall.store(stall, Ordering::Release);
    }

    /// The next read reports `samples` lost before it (discontinuity, counted in the status).
    pub fn lose_samples(&self, samples: u64) {
        self.0.pending_loss.fetch_add(samples, Ordering::AcqRel);
    }

    /// Whether the Bias-T output of the unit is powered now. It follows the Bias-T of the last
    /// settings the unit applied (a unit with a Bias-T only) and stays as it was when the device
    /// is released or lost: only a command switches it off. Not a fault: a bench reading that
    /// lets tests check what was commanded to the unit.
    #[must_use]
    pub fn bias_tee_output(&self) -> bool {
        self.0.bias_output.load(Ordering::Acquire)
    }

    /// Clears every fault (the Bias-T output is not a fault and stays as it is).
    pub fn clear(&self) {
        self.set_busy_on_open(false);
        self.set_permission_denied(false);
        self.set_open_delay(Duration::ZERO);
        self.set_read_timeout(false);
        self.0.lost.store(false, Ordering::Release);
        self.0.pending_loss.store(0, Ordering::Release);
    }
}
