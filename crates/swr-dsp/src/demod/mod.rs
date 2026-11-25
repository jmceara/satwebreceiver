// SPDX-License-Identifier: GPL-3.0-or-later

//! Demodulation blocks (task 078): gain control, carrier recovery, a fractional interpolator,
//! symbol timing recovery and soft-symbol quantization. Generic: every value comes from the caller
//! (a protocol plugin holds the protocol's parameter set); nothing here names a protocol.
//!
//! | Block | Function |
//! |---|---|
//! | [`Agc`] | Normalizes the mean magnitude to a target with bounded attack and decay and a bounded gain |
//! | [`CostasLoop`] | BPSK carrier recovery: second-order loop on the phase error `I·Q`, frequency bounded |
//! | [`QpskCostasLoop`] | QPSK carrier recovery: the same loop on the decision-directed error of order 4 |
//! | [`InPhaseDelay`] | Delays the in-phase component: re-aligns the components of offset QPSK |
//! | [`MmseInterpolator`] | Fractional-delay interpolator, least-squares (MMSE) design over a band |
//! | [`SymbolSync`] | Mueller & Müller timing recovery with the interpolator: one symbol per symbol period |
//! | [`SoftQuantizer`] | Real part of each symbol to a signed 8-bit soft symbol at a fixed mean magnitude |
//!
//! Every block keeps its state across calls, so the output does not depend on how the input is
//! split into blocks (bit-identical), and allocates nothing after construction. Lock indicators
//! are measured over windows counted in samples or symbols, never per call. Conventions:
//! `docs/modules/swr-dsp.md#demodulation`.

mod agc;
mod costas;
mod interp;
mod qpsk;
mod soft;
mod timing;

#[cfg(any(test, feature = "test-support"))]
pub mod testing;
#[cfg(test)]
mod tests;

pub use agc::{Agc, AgcConfig};
pub use costas::{CostasConfig, CostasLoop};
pub use interp::{MAX_INTERPOLATOR_PHASES, MAX_INTERPOLATOR_TAPS, MmseInterpolator};
pub use qpsk::{InPhaseDelay, QpskCostasLoop};
pub use soft::{SoftConfig, SoftQuantizer};
pub use timing::{SymbolSync, SymbolSyncConfig};

use crate::error::DspError;

fn invalid(block: &'static str, parameter: &'static str) -> DspError {
    DspError::InvalidParameter { block, parameter }
}

/// Gains of a second-order (proportional-integral) tracking loop from its normalized natural
/// bandwidth `ω` (radians per update) and damping `ζ`, for a detector of unit gain:
/// `proportional = 4ζω / d`, `integral = 4ω² / d`, `d = 1 + 2ζω + ω²`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LoopGains {
    /// Gain applied to the error for the phase (or timing) update.
    pub proportional: f64,
    /// Gain applied to the error for the frequency (or rate) update.
    pub integral: f64,
}

impl LoopGains {
    /// Gains of a loop of bandwidth `bandwidth` in `(0, 1)` radians per update and damping in
    /// `(0, 4]` (`√2/2` is the usual choice).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` outside those ranges.
    pub fn new(bandwidth: f64, damping: f64) -> Result<Self, DspError> {
        if !(bandwidth.is_finite() && bandwidth > 0.0 && bandwidth < 1.0) {
            return Err(invalid("loop", "bandwidth"));
        }
        if !(damping.is_finite() && damping > 0.0 && damping <= 4.0) {
            return Err(invalid("loop", "damping"));
        }
        let d = 1.0 + 2.0 * damping * bandwidth + bandwidth * bandwidth;
        Ok(Self {
            proportional: 4.0 * damping * bandwidth / d,
            integral: 4.0 * bandwidth * bandwidth / d,
        })
    }
}

/// Lock state with hysteresis over a measured indicator: locked when the indicator reaches `on`,
/// unlocked when it falls below `off` (`off ≤ on`). The indicator is measured by the block over a
/// window; this type only keeps the decision.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LockDetector {
    on: f32,
    off: f32,
    locked: bool,
    metric: Option<f32>,
}

impl LockDetector {
    /// A detector with thresholds `off ≤ on`, both finite.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for thresholds that are not finite or out of order.
    pub fn new(on: f32, off: f32) -> Result<Self, DspError> {
        if !(on.is_finite() && off.is_finite() && off <= on) {
            return Err(invalid("lock_detector", "threshold"));
        }
        Ok(Self {
            on,
            off,
            locked: false,
            metric: None,
        })
    }

    /// Records the indicator of a completed window and updates the state.
    pub fn update(&mut self, metric: f32) {
        self.metric = Some(metric);
        if self.locked {
            self.locked = metric >= self.off;
        } else {
            self.locked = metric >= self.on;
        }
    }

    /// Whether the last windows say locked.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.locked
    }

    /// Indicator of the last completed window; `None` before the first.
    #[must_use]
    pub fn metric(&self) -> Option<f32> {
        self.metric
    }

    /// Forgets the state (unlocked, no indicator).
    pub fn reset(&mut self) {
        self.locked = false;
        self.metric = None;
    }
}
