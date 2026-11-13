// SPDX-License-Identifier: GPL-3.0-or-later

//! Carrier recovery for BPSK: a second-order Costas loop.
//!
//! Each sample is rotated by the loop phase, `y = x·e^{−jφ}`. The phase error of BPSK is
//! `e = clip(Re y · Im y, −1, 1)` (zero when the constellation lies on the real axis, in either of
//! the two positions: the 180° ambiguity is left to frame synchronization). The loop filter is
//! proportional-integral ([`super::LoopGains`]): `f ← clip(f + K_i·e, ±f_max)`,
//! `φ ← φ + f + K_p·e`. The frequency `f` (radians per sample) is the estimate of the carrier
//! offset; `f_max` bounds the acquisition range.
//!
//! The loop frequency is also averaged over each window ([`CostasLoop::mean_frequency_hz`]).
//!
//! Lock indicator, measured over windows of `lock_window` samples:
//! `(Σ Re² − Σ Im²) / (Σ Re² + Σ Im²)`: near 1 when the energy lies on the real axis (locked,
//! high signal-to-noise ratio), near 0 for noise or a carrier that still rotates.

use std::f32::consts::PI;

use swr_core::Cf32;

use super::{LockDetector, LoopGains, invalid};
use crate::error::DspError;

/// Configuration of a [`CostasLoop`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CostasConfig {
    /// Loop natural bandwidth, radians per sample, in `(0, 1)`.
    pub loop_bandwidth: f64,
    /// Damping, `(0, 4]`.
    pub damping: f64,
    /// Largest frequency offset tracked, hertz, in `[0, fs/2)`.
    pub max_offset_hz: f64,
    /// Samples per lock-indicator window, at least 64.
    pub lock_window: usize,
    /// Indicator from which the loop is declared locked, `(0, 1)`.
    pub lock_on: f32,
    /// Indicator below which it is declared unlocked again, `≤ lock_on`.
    pub lock_off: f32,
}

/// BPSK Costas loop.
#[derive(Clone, Debug)]
pub struct CostasLoop {
    sample_rate: f64,
    gains: (f32, f32),
    max_frequency: f32,
    phase: f32,
    frequency: f32,
    lock_window: usize,
    window_count: usize,
    window_i: f32,
    window_q: f32,
    window_frequency: f64,
    mean_frequency: Option<f64>,
    lock: LockDetector,
}

impl CostasLoop {
    /// A loop at `sample_rate` samples per second.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for any value outside the ranges of [`CostasConfig`].
    pub fn new(sample_rate: f64, config: &CostasConfig) -> Result<Self, DspError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(invalid("costas", "sample_rate"));
        }
        let gains = LoopGains::new(config.loop_bandwidth, config.damping)?;
        if !(config.max_offset_hz.is_finite()
            && config.max_offset_hz >= 0.0
            && config.max_offset_hz < sample_rate / 2.0)
        {
            return Err(invalid("costas", "max_offset_hz"));
        }
        if config.lock_window < 64 {
            return Err(invalid("costas", "lock_window"));
        }
        if !(config.lock_on > 0.0 && config.lock_on < 1.0) {
            return Err(invalid("costas", "lock_on"));
        }
        let lock = LockDetector::new(config.lock_on, config.lock_off)?;
        #[allow(clippy::cast_possible_truncation)]
        Ok(Self {
            sample_rate,
            gains: (gains.proportional as f32, gains.integral as f32),
            max_frequency: (2.0 * std::f64::consts::PI * config.max_offset_hz / sample_rate) as f32,
            phase: 0.0,
            frequency: 0.0,
            lock_window: config.lock_window,
            window_count: 0,
            window_i: 0.0,
            window_q: 0.0,
            window_frequency: 0.0,
            mean_frequency: None,
            lock,
        })
    }

    /// Removes the carrier in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        let (kp, ki) = self.gains;
        let max = self.max_frequency;
        let mut phase = self.phase;
        let mut frequency = self.frequency;
        for x in samples.iter_mut() {
            let (sin, cos) = phase.sin_cos();
            let y = Cf32::new(x.re * cos + x.im * sin, x.im * cos - x.re * sin);
            let error = (y.re * y.im).clamp(-1.0, 1.0);
            frequency = (frequency + ki * error).clamp(-max, max);
            phase += frequency + kp * error;
            if phase > PI {
                phase -= 2.0 * PI;
            } else if phase < -PI {
                phase += 2.0 * PI;
            }
            *x = y;
            self.window_i += y.re * y.re;
            self.window_q += y.im * y.im;
            self.window_frequency += f64::from(frequency);
            self.window_count += 1;
            if self.window_count == self.lock_window {
                #[allow(clippy::cast_precision_loss)]
                let mean = self.window_frequency / self.lock_window as f64;
                self.mean_frequency = Some(mean);
                self.window_frequency = 0.0;
                let total = self.window_i + self.window_q;
                let metric = if total > 0.0 {
                    (self.window_i - self.window_q) / total
                } else {
                    0.0
                };
                self.lock.update(metric);
                self.window_count = 0;
                self.window_i = 0.0;
                self.window_q = 0.0;
            }
        }
        self.phase = phase;
        self.frequency = frequency;
    }

    /// Removes the carrier from `input` into `output`, which must be at least as long.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall`: nothing is written and the state is unchanged.
    pub fn process_into(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        let out = &mut output[..input.len()];
        out.copy_from_slice(input);
        self.process(out);
        Ok(())
    }

    /// **Estimate:** carrier frequency offset, hertz (the loop frequency).
    #[must_use]
    pub fn frequency_hz(&self) -> f64 {
        f64::from(self.frequency) * self.sample_rate / (2.0 * std::f64::consts::PI)
    }

    /// **Estimate:** carrier frequency offset averaged over the last lock window, hertz; `None`
    /// before the first window. Less jitter than [`CostasLoop::frequency_hz`].
    #[must_use]
    pub fn mean_frequency_hz(&self) -> Option<f64> {
        self.mean_frequency
            .map(|f| f * self.sample_rate / (2.0 * std::f64::consts::PI))
    }

    /// Loop phase, radians in `[−π, π]`.
    #[must_use]
    pub fn phase(&self) -> f32 {
        self.phase
    }

    /// Whether the lock indicator says locked.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.lock.locked()
    }

    /// **Estimate:** lock indicator of the last completed window, `[−1, 1]`; `None` before it.
    #[must_use]
    pub fn lock_metric(&self) -> Option<f32> {
        self.lock.metric()
    }

    /// Back to a new loop: phase and frequency 0, unlocked.
    pub fn reset(&mut self) {
        self.phase = 0.0;
        self.frequency = 0.0;
        self.window_count = 0;
        self.window_i = 0.0;
        self.window_q = 0.0;
        self.window_frequency = 0.0;
        self.mean_frequency = None;
        self.lock.reset();
    }
}
