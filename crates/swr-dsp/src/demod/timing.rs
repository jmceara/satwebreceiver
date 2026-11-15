// SPDX-License-Identifier: GPL-3.0-or-later

//! Symbol timing recovery: Mueller & Müller timing error detector on complex symbols with a
//! fractional interpolator ([`MmseInterpolator`]) and a second-order loop.
//!
//! The loop keeps the position of the next symbol as an integer sample index and a fraction `μ`,
//! and the samples per symbol `ω`. The symbols are taken in groups of [`GROUP`] (task 239): the
//! symbols of a group are interpolated at the positions predicted from the group start,
//! `μ + k·ω`, so they do not wait for each other; the error of each is computed from the last
//! three symbols and their decisions `c = sgn(Re) + j·sgn(Im)`:
//! `e = clip(Re[(y_k − y_{k−2})·c*_{k−1} − (c_k − c_{k−2})·y*_{k−1}], −1, 1)`; after the group,
//! `ω ← clip(ω + K_i·Σe_k, ω₀(1 ± δ))` and the position advances by
//! `G·ω + K_p·Σe_k + K_i·Σ(G − k)·e_k`, where the per-symbol loop arrives after the same errors.
//! A correction acts up to `G − 1` symbols later, negligible at the loop bandwidths used (a time
//! constant of hundreds of symbols) (M. Mueller, H. Müller, *Timing Recovery in Digital
//! Synchronous Data Receivers*, IEEE Trans. Commun. 24(5), 1976; the complex form with decisions
//! on both axes is insensitive to a residual carrier phase).
//!
//! A group is processed only when the samples of its last symbol are there; the samples of an
//! unfinished group wait for the next call, so the output does not depend on how the stream is
//! split into blocks (at most `GROUP − 1` symbols are held back at the end of a stream).
//!
//! Lock indicator over windows of at least `lock_window` symbols (a window ends with the group
//! that completes it): `(mean |y|)² / mean |y|²`: 1 for symbols of constant magnitude,
//! `π/4 ≈ 0.785` for complex Gaussian noise; it does not depend on the carrier phase.

use swr_core::Cf32;

use super::{LockDetector, LoopGains, MmseInterpolator, invalid};
use crate::error::DspError;

/// Configuration of a [`SymbolSync`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SymbolSyncConfig {
    /// Nominal samples per symbol of the input, in `[2, 64]`.
    pub samples_per_symbol: f64,
    /// Loop natural bandwidth, radians per symbol, in `(0, 1)`.
    pub loop_bandwidth: f64,
    /// Damping, `(0, 4]`.
    pub damping: f64,
    /// Largest relative deviation of the symbol period from nominal, `(0, 0.05]`.
    pub max_deviation: f64,
    /// Interpolator taps (even, 4 to 32).
    pub interpolator_taps: usize,
    /// Interpolator phases (2 to 1024).
    pub interpolator_phases: usize,
    /// Interpolator design band, cycles per sample, `[0.05, 0.45]`.
    pub interpolator_bandwidth: f64,
    /// Symbols per lock-indicator window, at least 64.
    pub lock_window: usize,
    /// Indicator from which timing is declared locked, `(0, 1)`.
    pub lock_on: f32,
    /// Indicator below which it is declared unlocked, `≤ lock_on`.
    pub lock_off: f32,
}

/// Symbols per loop update.
pub const GROUP: usize = 4;

/// Mueller & Müller symbol synchronizer.
#[derive(Clone, Debug)]
pub struct SymbolSync {
    interpolator: MmseInterpolator,
    buffer: Vec<Cf32>,
    pending: usize,
    skip: usize,
    max_block: usize,
    /// Most samples kept from one piece to the next (an unfinished group).
    hold: usize,
    gains: (f64, f64),
    omega_nominal: f64,
    omega_limit: f64,
    omega: f64,
    mu: f64,
    /// The last two symbols of the previous group, newest first.
    symbols: [Cf32; 2],
    lock_window: usize,
    window_count: usize,
    window_abs: f64,
    window_power: f64,
    lock: LockDetector,
}

impl SymbolSync {
    /// A synchronizer that processes input in pieces of at most `max_block` samples (longer
    /// inputs are split; the output does not depend on it).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for any value outside the ranges of [`SymbolSyncConfig`] or a
    /// `max_block` of 0.
    pub fn new(config: &SymbolSyncConfig, max_block: usize) -> Result<Self, DspError> {
        let sps = config.samples_per_symbol;
        if !(sps.is_finite() && (2.0..=64.0).contains(&sps)) {
            return Err(invalid("symbol_sync", "samples_per_symbol"));
        }
        let gains = LoopGains::new(config.loop_bandwidth, config.damping)?;
        if !(config.max_deviation.is_finite()
            && config.max_deviation > 0.0
            && config.max_deviation <= 0.05)
        {
            return Err(invalid("symbol_sync", "max_deviation"));
        }
        if max_block == 0 {
            return Err(invalid("symbol_sync", "max_block"));
        }
        if config.lock_window < 64 {
            return Err(invalid("symbol_sync", "lock_window"));
        }
        if !(config.lock_on > 0.0 && config.lock_on < 1.0) {
            return Err(invalid("symbol_sync", "lock_on"));
        }
        let interpolator = MmseInterpolator::new(
            config.interpolator_taps,
            config.interpolator_phases,
            config.interpolator_bandwidth,
        )?;
        let lock = LockDetector::new(config.lock_on, config.lock_off)?;
        // An unfinished group keeps the samples from its first symbol to the window of its last.
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let hold = (GROUP as f64 * sps * (1.0 + config.max_deviation)).ceil() as usize
            + interpolator.taps()
            + 2;
        Ok(Self {
            buffer: vec![Cf32::default(); max_block + hold],
            interpolator,
            pending: 0,
            skip: 0,
            max_block,
            hold,
            gains: (gains.proportional, gains.integral),
            omega_nominal: sps,
            omega_limit: sps * config.max_deviation,
            omega: sps,
            mu: 0.0,
            symbols: [Cf32::default(); 2],
            lock_window: config.lock_window,
            window_count: 0,
            window_abs: 0.0,
            window_power: 0.0,
            lock,
        })
    }

    /// Most symbols `input_len` more samples can produce (a bound, not the exact count).
    #[must_use]
    pub fn max_outputs(&self, input_len: usize) -> usize {
        let pieces = input_len.div_ceil(self.max_block).max(1);
        let (kp, ki) = self.gains;
        // The smallest advance per symbol: every error at its bound.
        let smallest_step = (self.omega_nominal - self.omega_limit - kp - 3.0 * ki).max(1.0);
        #[allow(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss
        )]
        let per_samples = ((input_len + pieces * self.hold) as f64 / smallest_step).ceil() as usize;
        per_samples + pieces * GROUP
    }

    /// Recovers the symbols of `input` into `output`; returns how many were written. Allocates
    /// nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` is shorter than [`SymbolSync::max_outputs`]; nothing is
    /// processed.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let needed = self.max_outputs(input.len());
        if output.len() < needed {
            return Err(DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            });
        }
        let mut written = 0;
        for piece in input.chunks(self.max_block) {
            written += self.process_piece(piece, &mut output[written..]);
        }
        Ok(written)
    }

    fn process_piece(&mut self, input: &[Cf32], output: &mut [Cf32]) -> usize {
        let taps = self.interpolator.taps();
        if self.skip >= input.len() {
            self.skip -= input.len();
            return 0;
        }
        let input = &input[self.skip..];
        self.skip = 0;
        let total = self.pending + input.len();
        self.buffer[self.pending..total].copy_from_slice(input);
        let (kp, ki) = self.gains;
        let low = self.omega_nominal - self.omega_limit;
        let high = self.omega_nominal + self.omega_limit;
        // The loop state in locals for the duration of the piece (kept in registers).
        let (mut omega, mut mu) = (self.omega, self.mu);
        let [mut previous, mut before] = self.symbols;
        let (mut window_abs, mut window_power, mut window_count) =
            (self.window_abs, self.window_power, self.window_count);
        let (interpolator, buffer, lock_window) =
            (&self.interpolator, &self.buffer, self.lock_window);
        let mut index = 0usize;
        let mut written = 0usize;
        loop {
            // The positions of the symbols of the group, predicted from its start.
            let mut offsets = [0usize; GROUP];
            let mut fractions = [0.0f64; GROUP];
            for k in 0..GROUP {
                #[allow(clippy::cast_precision_loss)]
                let position = mu + k as f64 * omega;
                let whole = position.floor();
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                {
                    offsets[k] = whole as usize;
                }
                fractions[k] = position - whole;
            }
            if index + offsets[GROUP - 1] + taps > total {
                break;
            }
            // y[0], y[1]: the last two symbols of the group before; y[2..]: this group.
            let mut y = [
                before,
                previous,
                Cf32::default(),
                Cf32::default(),
                Cf32::default(),
                Cf32::default(),
            ];
            debug_assert_eq!(y.len(), GROUP + 2);
            for k in 0..GROUP {
                let start = index + offsets[k];
                y[k + 2] = interpolator.interpolate(&buffer[start..start + taps], fractions[k]);
            }
            let (errors, magnitudes, powers) = crate::simd::timing_errors(&y);
            output[written..written + GROUP].copy_from_slice(&y[2..]);
            written += GROUP;
            (before, previous) = (y[GROUP], y[GROUP + 1]);
            // The loop after the group: where the per-symbol loop arrives after the same errors.
            let sum = f64::from((errors[0] + errors[1]) + (errors[2] + errors[3]));
            let weighted =
                f64::from((4.0 * errors[0] + 3.0 * errors[1]) + (2.0 * errors[2] + errors[3]));
            #[allow(clippy::cast_precision_loss)]
            let advance = (GROUP as f64 * omega + kp * sum + ki * weighted).max(1.0);
            omega = (omega + ki * sum).clamp(low, high);
            mu += advance;
            let step = mu.floor();
            mu -= step;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                index += step as usize;
            }
            window_abs += f64::from(magnitudes);
            window_power += f64::from(powers);
            window_count += GROUP;
            if window_count >= lock_window {
                #[allow(clippy::cast_precision_loss)]
                let n = window_count as f64;
                let metric = if window_power > 0.0 {
                    (window_abs / n).powi(2) / (window_power / n)
                } else {
                    0.0
                };
                #[allow(clippy::cast_possible_truncation)]
                self.lock.update(metric as f32);
                window_count = 0;
                window_abs = 0.0;
                window_power = 0.0;
            }
        }
        (self.omega, self.mu) = (omega, mu);
        self.symbols = [previous, before];
        (self.window_abs, self.window_power, self.window_count) =
            (window_abs, window_power, window_count);
        // The samples from the start of the unfinished group stay for the next piece; when the
        // last step went past the end, the samples it jumped over are dropped from the next piece.
        let keep_from = index.min(total);
        self.buffer.copy_within(keep_from..total, 0);
        self.pending = total - keep_from;
        // Samples skipped past the end are skipped at the start of the next piece.
        self.skip = index - keep_from;
        written
    }

    /// **Estimate:** samples per symbol tracked by the loop.
    #[must_use]
    pub fn samples_per_symbol(&self) -> f64 {
        self.omega
    }

    /// **Estimate:** relative deviation of the symbol period from nominal (`ω/ω₀ − 1`).
    #[must_use]
    pub fn rate_deviation(&self) -> f64 {
        self.omega / self.omega_nominal - 1.0
    }

    /// Whether the lock indicator says locked.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.lock.locked()
    }

    /// **Estimate:** lock indicator of the last completed window; `None` before it.
    #[must_use]
    pub fn lock_metric(&self) -> Option<f32> {
        self.lock.metric()
    }

    /// Forgets the history and the symbol position; the rate estimate is kept unless `full`.
    pub fn reset_history(&mut self, full: bool) {
        self.pending = 0;
        self.skip = 0;
        self.mu = 0.0;
        self.symbols = [Cf32::default(); 2];
        self.window_count = 0;
        self.window_abs = 0.0;
        self.window_power = 0.0;
        if full {
            self.omega = self.omega_nominal;
            self.lock.reset();
        }
    }

    /// Back to a new synchronizer.
    pub fn reset(&mut self) {
        self.reset_history(true);
    }
}
