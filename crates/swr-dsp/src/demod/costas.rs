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
//! **Update in groups of [`GROUP`] samples while locked** (an idea of an existing open-source
//! receiver, credited in `docs/modules/swr-dsp.md#demodulation`; own formulation): the samples of a
//! group are rotated by the phase predicted from the group start, `φ_k = φ + k·f`, so their sines
//! and cosines do not wait for each other and are computed together ([`crate::simd`]); after
//! the group, `f ← clip(f + K_i·Σe_k, ±f_max)` and
//! `φ ← φ + G·f + K_p·Σe_k + K_i·Σ(G − k)·e_k`, the phase and frequency the per-sample loop reaches
//! after the same errors. A correction acts up to `G − 1` samples later: negligible while tracking
//! (the loop's time constant is hundreds of samples), but during acquisition at large offsets (a
//! beat of a few samples per cycle) it weakens the pull-in, so the group has one sample (the
//! per-sample loop) until the lock indicator reports lock. The size of each group is decided at
//! its start and the position in it is kept across calls; the sums of a group are taken in a fixed
//! order: the output does not depend on how the stream is split into blocks.
//!
//! The loop frequency is also averaged over each window ([`CostasLoop::mean_frequency_hz`]).
//!
//! Lock indicator, measured over windows of at least `lock_window` samples (a window ends with
//! the group that completes it):
//! `(Σ Re² − Σ Im²) / (Σ Re² + Σ Im²)`: near 1 when the energy lies on the real axis (locked,
//! high signal-to-noise ratio), near 0 for noise or a carrier that still rotates.

use std::f32::consts::PI;

use swr_core::Cf32;

use super::{LockDetector, LoopGains, invalid};
use crate::error::DspError;

/// Samples per loop update while locked.
pub const GROUP: usize = crate::simd::GROUP;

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
    /// Phase at the start of the current group.
    phase: f32,
    /// Frequency during the current group.
    frequency: f32,
    /// Position in the current group.
    group_index: usize,
    /// Size of the current group: [`GROUP`] when it started locked, else 1.
    group_size: usize,
    /// Phase errors of the current group so far (zero beyond its position).
    group_errors: [f32; GROUP],
    /// Squares of the in-phase and quadrature components of the current group so far.
    group_i: [f32; GROUP],
    group_q: [f32; GROUP],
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
            group_index: 0,
            group_size: 1,
            group_errors: [0.0; GROUP],
            group_i: [0.0; GROUP],
            group_q: [0.0; GROUP],
            lock_window: config.lock_window,
            window_count: 0,
            window_i: 0.0,
            window_q: 0.0,
            window_frequency: 0.0,
            mean_frequency: None,
            lock,
        })
    }

    /// The loop update after a group of `size` samples with phase errors `sum` (their sum) and
    /// `weighted` (`Σ (size − k)·e_k`), then the lock and frequency bookkeeping of the group
    /// (`energy_i`, `energy_q`: the sums of the squared components).
    #[inline]
    fn close(&mut self, size: usize, sums: (f32, f32), energy: (f32, f32)) {
        let (kp, ki) = self.gains;
        let max = self.max_frequency;
        let (errors, weighted) = sums;
        let before = self.frequency;
        #[allow(clippy::cast_precision_loss)]
        let count = size as f32;
        let mut phase = self.phase + count * before + kp * errors + ki * weighted;
        if phase > PI {
            phase -= 2.0 * PI;
        } else if phase < -PI {
            phase += 2.0 * PI;
        }
        self.phase = phase;
        self.frequency = (before + ki * errors).clamp(-max, max);
        self.group_index = 0;
        self.window_i += energy.0;
        self.window_q += energy.1;
        self.window_frequency += f64::from(before) * f64::from(count);
        self.window_count += size;
        if self.window_count >= self.lock_window {
            #[allow(clippy::cast_precision_loss)]
            let mean = self.window_frequency / self.window_count as f64;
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

    /// A whole group of [`GROUP`] samples: eight independent rotations
    /// ([`crate::simd::rotate_group`]), then one update.
    #[inline]
    fn group(&mut self, x: &[Cf32; GROUP], y: &mut [Cf32; GROUP]) {
        let [errors, weighted, i2, q2] =
            crate::simd::rotate_group(x, self.phase, self.frequency, y);
        self.close(GROUP, (errors, weighted), (i2, q2));
    }

    /// One sample of the current group (a group of one sample, or a group taken in pieces).
    #[inline]
    fn one(&mut self, x: Cf32) -> Cf32 {
        let k = self.group_index;
        #[allow(clippy::cast_precision_loss)]
        let (y, e, i2, q2) = crate::simd::rotate(x, self.phase + k as f32 * self.frequency);
        if self.group_size == 1 {
            self.close(1, (e, e), (i2, q2));
            return y;
        }
        (self.group_errors[k], self.group_i[k], self.group_q[k]) = (e, i2, q2);
        self.group_index += 1;
        if self.group_index == GROUP {
            let [errors, weighted, i2, q2] =
                crate::simd::rotation_sums(&self.group_errors, &self.group_i, &self.group_q);
            self.close(GROUP, (errors, weighted), (i2, q2));
        }
        y
    }

    /// Whether a whole group starts here; decides the size of the group that starts.
    #[inline]
    fn whole_group_starts(&mut self, remaining: usize) -> bool {
        if self.group_index != 0 {
            return false;
        }
        self.group_size = if self.lock.locked() { GROUP } else { 1 };
        self.group_size == GROUP && remaining >= GROUP
    }

    /// Removes the carrier in place.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        let n = samples.len();
        let mut i = 0;
        while i < n {
            if self.whole_group_starts(n - i)
                && let Some(group) = samples[i..].first_chunk_mut::<GROUP>()
            {
                let x = *group;
                self.group(&x, group);
                i += GROUP;
            } else {
                samples[i] = self.one(samples[i]);
                i += 1;
            }
        }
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
        let n = input.len();
        let mut i = 0;
        while i < n {
            if self.whole_group_starts(n - i)
                && let (Some(x), Some(y)) = (
                    input[i..].first_chunk::<GROUP>(),
                    output[i..].first_chunk_mut::<GROUP>(),
                )
            {
                self.group(x, y);
                i += GROUP;
            } else {
                output[i] = self.one(input[i]);
                i += 1;
            }
        }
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

    /// Loop phase at the start of the current group of [`GROUP`] samples, radians in `[−π, π]`.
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
        self.group_index = 0;
        self.group_size = 1;
        self.group_errors = [0.0; GROUP];
        self.group_i = [0.0; GROUP];
        self.group_q = [0.0; GROUP];
        self.window_count = 0;
        self.window_i = 0.0;
        self.window_q = 0.0;
        self.window_frequency = 0.0;
        self.mean_frequency = None;
        self.lock.reset();
    }
}
