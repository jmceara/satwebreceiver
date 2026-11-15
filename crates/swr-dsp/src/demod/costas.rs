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
//! receiver, credited in `docs/modules/swr-dsp.md#demodulation`; own formulation): the samples of a group are rotated by the phase predicted from the group start,
//! `φ_k = φ + k·f`, so their sine and cosine do not wait for each other (the per-sample loop is
//! bound by that latency); after the group, `f ← clip(f + K_i·Σe_k, ±f_max)` and
//! `φ ← φ + G·f + K_p·Σe_k + K_i·Σ(G − k)·e_k`, the phase and frequency the per-sample loop reaches
//! after the same errors. A correction acts up to `G − 1` samples later: negligible while tracking,
//! but during acquisition at large offsets (a beat of a few samples per cycle) it weakens the
//! pull-in, so the group has one sample (the per-sample loop) until the lock indicator reports
//! lock. The size of each group is decided at its start and the position in it is kept across
//! calls: the output does not depend on how the stream is split into blocks.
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

/// Samples per loop update while locked.
pub const GROUP: usize = 4;

/// The loop state inside [`CostasLoop::process`].
struct GroupState {
    /// Phase at the start of the group.
    phase: f32,
    /// Frequency during the group.
    frequency: f32,
    /// Position in the group.
    index: usize,
    /// Size of the group (1 or [`GROUP`]).
    size: usize,
    /// Phase errors of the group so far.
    errors: [f32; GROUP],
}

impl GroupState {
    /// Rotates `x` (position `k` in the group) by the predicted phase `φ + k·f` and records its
    /// phase error.
    #[inline]
    fn rotate(&mut self, x: Cf32, k: usize) -> Cf32 {
        #[allow(clippy::cast_precision_loss)]
        let (sin, cos) = crate::simd::sin_cos(self.phase + k as f32 * self.frequency);
        let y = Cf32::new(x.re * cos + x.im * sin, x.im * cos - x.re * sin);
        self.errors[k] = (y.re * y.im).clamp(-1.0, 1.0);
        y
    }
}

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
        let mut state = GroupState {
            phase: self.phase,
            frequency: self.frequency,
            index: self.group_index,
            size: self.group_size,
            errors: self.group_errors,
        };
        let mut locked = self.lock.locked();
        let n = samples.len();
        let mut i = 0;
        while i < n {
            if state.index == 0 && locked && n - i >= GROUP {
                // A whole group: four independent rotations, then one update.
                state.size = GROUP;
                let before = state.frequency;
                let mut group = [Cf32::default(); GROUP];
                for (k, (x, y)) in samples[i..i + GROUP].iter().zip(&mut group).enumerate() {
                    *y = state.rotate(*x, k);
                }
                self.update(&mut state);
                for (k, (x, y)) in samples[i..i + GROUP].iter_mut().zip(group).enumerate() {
                    *x = y;
                    // The per-sample bookkeeping sees the group's frequency until its last sample.
                    let frequency = if k + 1 == GROUP {
                        state.frequency
                    } else {
                        before
                    };
                    if self.account(y, frequency) {
                        locked = self.lock.locked();
                    }
                }
                i += GROUP;
                continue;
            }
            if state.index == 0 {
                state.size = if locked { GROUP } else { 1 };
            }
            let y = state.rotate(samples[i], state.index);
            state.index += 1;
            if state.index == state.size {
                self.update(&mut state);
            }
            samples[i] = y;
            if self.account(y, state.frequency) {
                locked = self.lock.locked();
            }
            i += 1;
        }
        self.phase = state.phase;
        self.frequency = state.frequency;
        self.group_index = state.index;
        self.group_size = state.size;
        self.group_errors = state.errors;
    }

    /// Ends a group: the loop update from its errors (summed in a fixed order whatever the size).
    #[inline]
    fn update(&self, state: &mut GroupState) {
        let (kp, ki) = self.gains;
        let max = self.max_frequency;
        let e = state.errors;
        #[allow(clippy::cast_precision_loss)]
        let w = |k: usize| state.size.saturating_sub(k) as f32;
        let sum = (e[0] + e[1]) + (e[2] + e[3]);
        let weighted = (w(0) * e[0] + w(1) * e[1]) + (w(2) * e[2] + w(3) * e[3]);
        #[allow(clippy::cast_precision_loss)]
        let size = state.size as f32;
        let mut phase = state.phase + size * state.frequency + kp * sum + ki * weighted;
        if phase > PI {
            phase -= 2.0 * PI;
        } else if phase < -PI {
            phase += 2.0 * PI;
        }
        state.phase = phase;
        state.frequency = (state.frequency + ki * sum).clamp(-max, max);
        state.index = 0;
        state.errors = [0.0; GROUP];
    }

    /// Per-sample lock and frequency bookkeeping; `true` when a window completed.
    #[inline]
    fn account(&mut self, y: Cf32, frequency: f32) -> bool {
        self.window_i += y.re * y.re;
        self.window_q += y.im * y.im;
        self.window_frequency += f64::from(frequency);
        self.window_count += 1;
        if self.window_count < self.lock_window {
            return false;
        }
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
        true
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
        self.window_count = 0;
        self.window_i = 0.0;
        self.window_q = 0.0;
        self.window_frequency = 0.0;
        self.mean_frequency = None;
        self.lock.reset();
    }
}
