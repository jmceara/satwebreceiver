// SPDX-License-Identifier: GPL-3.0-or-later

//! DC offset removal (task 163): a single-pole DC blocker on I and Q with a configurable time
//! constant, the measured DC level, and an IQ imbalance estimate that is reported, not corrected.
//!
//! - **Blocker:** a running mean `m[n] = m[n-1] + α·(x[n] − m[n-1])` is subtracted from the input,
//!   `y[n] = x[n] − m[n]`, separately on I and Q. Its transfer function is
//!   `H(z) = (1−α)(1−z⁻¹) / (1−(1−α)z⁻¹)`: a zero at 0 Hz and a pole at `1−α`. The smoothing factor
//!   follows from the time constant `τ`: `α = 1 − e^{−1/(τ·fs)}`.
//! - **State:** the mean is kept in double precision, so a run of any length neither drifts nor
//!   accumulates rounding noise. The state survives across blocks; [`DcBlocker::reset`] (or a
//!   block flagged as a discontinuity) forgets it, and the next sample re-seeds the mean, so a
//!   stream start does not show a step.
//! - **Metrics:** [`DcBlocker::dc`] is the current estimate of the offset; [`ImbalanceEstimator`]
//!   measures gain and phase imbalance between I and Q.
//!
//! Conventions: `docs/modules/swr-dsp.md#dc-offset-removal`.

mod imbalance;

use swr_core::Cf32;

use crate::error::DspError;

pub use imbalance::{ImbalanceEstimate, ImbalanceEstimator, MIN_SAMPLES};

/// Level of the DC offset estimate, in the units of the samples (full scale 1.0).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DcLevel {
    /// In-phase offset.
    pub i: f64,
    /// Quadrature offset.
    pub q: f64,
}

impl DcLevel {
    /// Magnitude of the offset.
    #[must_use]
    pub fn magnitude(&self) -> f64 {
        self.i.hypot(self.q)
    }
}

/// Single-pole DC blocker on I and Q.
#[derive(Clone, Debug)]
pub struct DcBlocker {
    sample_rate: f64,
    time_constant_s: f64,
    alpha: f64,
    mean_i: f64,
    mean_q: f64,
    primed: bool,
}

impl DcBlocker {
    /// A blocker with time constant `time_constant_s` at `sample_rate` samples per second.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a sample rate that is not finite and above 0, or a time constant that
    /// is not finite or shorter than one sample period.
    pub fn new(sample_rate: f64, time_constant_s: f64) -> Result<Self, DspError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(DspError::InvalidParameter {
                block: "dc_blocker",
                parameter: "sample_rate",
            });
        }
        let mut blocker = Self {
            sample_rate,
            time_constant_s: 0.0,
            alpha: 0.0,
            mean_i: 0.0,
            mean_q: 0.0,
            primed: false,
        };
        blocker.set_time_constant(time_constant_s)?;
        Ok(blocker)
    }

    /// Changes the time constant, keeping the state. Takes effect at the next sample.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a time constant that is not finite or shorter than one sample period;
    /// the blocker keeps its time constant.
    pub fn set_time_constant(&mut self, time_constant_s: f64) -> Result<(), DspError> {
        if !time_constant_s.is_finite() || time_constant_s * self.sample_rate < 1.0 {
            return Err(DspError::InvalidParameter {
                block: "dc_blocker",
                parameter: "time_constant_s",
            });
        }
        self.time_constant_s = time_constant_s;
        self.alpha = 1.0 - (-1.0 / (time_constant_s * self.sample_rate)).exp();
        Ok(())
    }

    /// Time constant in seconds.
    #[must_use]
    pub fn time_constant_s(&self) -> f64 {
        self.time_constant_s
    }

    /// Smoothing factor `α` of the running mean.
    #[must_use]
    pub fn alpha(&self) -> f64 {
        self.alpha
    }

    /// Approximate −3 dB frequency of the notch, `1/(2π·τ)` (accurate for `τ·fs ≫ 1`).
    #[must_use]
    pub fn cutoff_hz(&self) -> f64 {
        1.0 / (std::f64::consts::TAU * self.time_constant_s)
    }

    /// Time for a step of DC to fall to `fraction` of its size (`0 < fraction < 1`): `−τ·ln(fraction)`
    /// (4.6·τ for 1 %). Returns `None` for a fraction outside `(0, 1)`.
    #[must_use]
    pub fn settling_time_s(&self, fraction: f64) -> Option<f64> {
        (fraction > 0.0 && fraction < 1.0).then(|| -self.time_constant_s * fraction.ln())
    }

    /// Magnitude of the response at `frequency_hz`, from the transfer function (exact).
    #[must_use]
    pub fn response_magnitude(&self, frequency_hz: f64) -> f64 {
        let w = std::f64::consts::TAU * frequency_hz / self.sample_rate;
        let r = 1.0 - self.alpha;
        // |1 − e^{−jw}|² = 2 − 2cos w ; |1 − r·e^{−jw}|² = 1 + r² − 2r·cos w
        let numerator = r * r * (2.0 - 2.0 * w.cos());
        let denominator = 1.0 + r * r - 2.0 * r * w.cos();
        (numerator / denominator).sqrt()
    }

    /// Current estimate of the DC offset (zero before the first sample).
    #[must_use]
    pub fn dc(&self) -> DcLevel {
        DcLevel {
            i: self.mean_i,
            q: self.mean_q,
        }
    }

    /// Forgets the state. The next sample re-seeds the mean, so no step shows at the start of the
    /// new stream. Allocates nothing.
    pub fn reset(&mut self) {
        self.mean_i = 0.0;
        self.mean_q = 0.0;
        self.primed = false;
    }

    #[inline]
    fn step(&mut self, x: Cf32) -> Cf32 {
        let (xi, xq) = (f64::from(x.re), f64::from(x.im));
        if self.primed {
            self.mean_i += self.alpha * (xi - self.mean_i);
            self.mean_q += self.alpha * (xq - self.mean_q);
        } else {
            self.mean_i = xi;
            self.mean_q = xq;
            self.primed = true;
        }
        #[allow(clippy::cast_possible_truncation)] // back to the working format
        Cf32::new((xi - self.mean_i) as f32, (xq - self.mean_q) as f32)
    }

    /// Removes the offset from `samples` in place. Allocates nothing.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        for sample in samples {
            *sample = self.step(*sample);
        }
    }

    /// As [`DcBlocker::process`], resetting first when the block follows a discontinuity (a lost
    /// block, a retune): the old mean no longer describes the signal.
    pub fn process_flagged(&mut self, samples: &mut [Cf32], discontinuity: bool) {
        if discontinuity {
            self.reset();
        }
        self.process(samples);
    }

    /// Removes the offset from `input` into `output` (the first `input.len()` samples). Allocates
    /// nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` is shorter than `input`; nothing is written and the state
    /// does not change.
    pub fn process_into(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        for (x, y) in input.iter().zip(output.iter_mut()) {
            *y = self.step(*x);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
