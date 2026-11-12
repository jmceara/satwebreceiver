// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ imbalance estimate (task 163): gain and phase error between I and Q, measured on a signal
//! whose DC offset is already removed. Reported as a metric; nothing is corrected.
//!
//! With `i = A·cos θ` and `q = g·A·sin(θ + φ)` the second moments are `E[i²] = A²/2`,
//! `E[q²] = g²A²/2` and `E[i·q] = g·A²·sin φ / 2`, so
//! `gain = 10·log10(E[q²]/E[i²]) = 20·log10 g` and `φ = asin(E[i·q] / √(E[i²]·E[q²]))`.
//! The estimate holds for any signal whose balanced form has equal I and Q power and no I/Q
//! correlation (noise, tones, a modulated carrier); a signal that is itself asymmetric reads as
//! imbalance.

use swr_core::Cf32;

/// Samples needed before an estimate is returned.
pub const MIN_SAMPLES: u64 = 1024;

/// Gain and phase imbalance between I and Q.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImbalanceEstimate {
    /// Power of Q over power of I, in dB (`20·log10 g`); 0 when balanced.
    pub gain_db: f64,
    /// Phase error between I and Q, in degrees; 0 when the channels are in quadrature.
    pub phase_deg: f64,
}

/// Accumulates the second moments of I and Q since the last [`ImbalanceEstimator::reset`].
///
/// Double-precision sums; for very long runs call `reset` periodically (once per reporting
/// interval) so the window follows the signal.
#[derive(Clone, Debug, Default)]
pub struct ImbalanceEstimator {
    sum_ii: f64,
    sum_qq: f64,
    sum_iq: f64,
    count: u64,
}

impl ImbalanceEstimator {
    /// An empty estimator.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds samples to the window. Allocates nothing.
    pub fn update(&mut self, samples: &[Cf32]) {
        for s in samples {
            let (i, q) = (f64::from(s.re), f64::from(s.im));
            self.sum_ii += i * i;
            self.sum_qq += q * q;
            self.sum_iq += i * q;
        }
        self.count += samples.len() as u64;
    }

    /// Samples in the window.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Clears the window.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// The estimate, or `None` before [`MIN_SAMPLES`] samples or when either channel has no power.
    #[must_use]
    pub fn estimate(&self) -> Option<ImbalanceEstimate> {
        if self.count < MIN_SAMPLES || self.sum_ii <= 0.0 || self.sum_qq <= 0.0 {
            return None;
        }
        let correlation = (self.sum_iq / (self.sum_ii * self.sum_qq).sqrt()).clamp(-1.0, 1.0);
        Some(ImbalanceEstimate {
            gain_db: 10.0 * (self.sum_qq / self.sum_ii).log10(),
            phase_deg: correlation.asin().to_degrees(),
        })
    }
}
