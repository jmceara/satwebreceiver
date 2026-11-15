// SPDX-License-Identifier: GPL-3.0-or-later

//! Frequency correction (task 061): a numerically controlled oscillator mixer that shifts a complex
//! signal by a fixed frequency, phase-continuous across blocks, and the PPM correction helper.
//!
//! - **Phase accumulator:** 64-bit fixed point (one turn = 2^64). Additions wrap exactly, so the
//!   phase never drifts, whatever the run length; the frequency resolution is `fs / 2^64`. This is
//!   finer than a double-precision accumulator (53-bit mantissa) and needs no `fract` step.
//! - **Rotation:** every [`CHUNK`] samples the exact phasor of the accumulator is computed in double
//!   precision; inside the chunk each sample is rotated by that phasor times a precomputed table of
//!   `e^{j·2π·k·Δ}`, a branch-free loop over equal-length slices that the compiler vectorizes.
//! - **Offset changes** take effect at the next block (calls are sequential: a change is always at a
//!   block boundary) and keep the phase.
//!
//! Conventions: `docs/modules/swr-dsp.md#frequency-correction`.

mod ppm;

use std::f64::consts::TAU;

use swr_core::Cf32;

use crate::error::DspError;

pub use ppm::PpmCorrection;

/// Samples rotated from one exact phasor.
pub const CHUNK: usize = 256;

/// One turn of the phase accumulator, as a float.
const TURN: f64 = 18_446_744_073_709_551_616.0; // 2^64

/// Shifts a complex signal by a fixed frequency: `y[n] = x[n] · e^{j·2π·shift·n/fs}`.
///
/// A signal at `+f` Hz is moved to 0 Hz with a shift of `−f` ([`Mixer::centering`]).
#[derive(Clone, Debug)]
pub struct Mixer {
    sample_rate: f64,
    shift_hz: f64,
    phase: u64,
    increment: u64,
    table: Vec<Cf32>,
}

/// The phasor `e^{j·2π·phase/2^64}`, computed in double precision.
fn phasor(phase: u64) -> Cf32 {
    #[allow(clippy::cast_precision_loss)] // 2^-64 turn resolution is far below f32
    let angle = phase as f64 / TURN * TAU;
    #[allow(clippy::cast_possible_truncation)]
    Cf32::new(angle.cos() as f32, angle.sin() as f32)
}

#[inline]
fn mul(a: Cf32, b: Cf32) -> Cf32 {
    Cf32::new(a.re * b.re - a.im * b.im, a.re * b.im + a.im * b.re)
}

impl Mixer {
    /// A mixer shifting by `shift_hz` at `sample_rate` samples per second.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a sample rate that is not finite and above 0, or a shift that is not
    /// finite or beyond the Nyquist frequency (`|shift| > fs/2`).
    pub fn new(sample_rate: f64, shift_hz: f64) -> Result<Self, DspError> {
        if !(sample_rate.is_finite() && sample_rate > 0.0) {
            return Err(DspError::InvalidParameter {
                block: "mixer",
                parameter: "sample_rate",
            });
        }
        let mut mixer = Self {
            sample_rate,
            shift_hz: 0.0,
            phase: 0,
            increment: 0,
            table: vec![Cf32::default(); CHUNK],
        };
        mixer.set_shift(shift_hz)?;
        Ok(mixer)
    }

    /// A mixer that moves a signal at `signal_offset_hz` to 0 Hz (shift `−signal_offset_hz`).
    ///
    /// # Errors
    ///
    /// As [`Mixer::new`].
    pub fn centering(sample_rate: f64, signal_offset_hz: f64) -> Result<Self, DspError> {
        Self::new(sample_rate, -signal_offset_hz)
    }

    /// Changes the shift; the phase is kept, so the output stays continuous. Takes effect at the
    /// next block. Allocates nothing (the table is rewritten in place).
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for a shift that is not finite or beyond `fs/2`; the mixer keeps its
    /// shift.
    pub fn set_shift(&mut self, shift_hz: f64) -> Result<(), DspError> {
        if !shift_hz.is_finite() || shift_hz.abs() > self.sample_rate / 2.0 {
            return Err(DspError::InvalidParameter {
                block: "mixer",
                parameter: "shift_hz",
            });
        }
        let turns = (shift_hz / self.sample_rate).rem_euclid(1.0);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // turns in [0, 1)
        let increment = ((turns * TURN).round() as u128 % (1u128 << 64)) as u64;
        self.shift_hz = shift_hz;
        self.increment = increment;
        let mut k_phase = 0u64;
        for entry in &mut self.table {
            *entry = phasor(k_phase);
            k_phase = k_phase.wrapping_add(increment);
        }
        Ok(())
    }

    /// Current shift in hertz.
    #[must_use]
    pub fn shift_hz(&self) -> f64 {
        self.shift_hz
    }

    /// Shift actually applied, after quantization to the accumulator (`fs / 2^64` resolution).
    #[must_use]
    pub fn applied_shift_hz(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let turns = self.increment as f64 / TURN;
        let turns = if turns >= 0.5 { turns - 1.0 } else { turns };
        turns * self.sample_rate
    }

    /// Phase of the next sample, in turns `[0, 1)`.
    #[must_use]
    pub fn phase_turns(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let turns = self.phase as f64 / TURN;
        turns
    }

    /// Restarts the phase at 0 (a new stream). Allocates nothing.
    pub fn reset(&mut self) {
        self.phase = 0;
    }

    /// Shifts `input` into `output` (the first `input.len()` samples). Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` is shorter than `input`; nothing is written and the
    /// phase does not advance.
    pub fn process_into(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        if self.is_identity() {
            output[..input.len()].copy_from_slice(input);
            return Ok(());
        }
        for (src, dst) in input.chunks(CHUNK).zip(output.chunks_mut(CHUNK)) {
            let base = phasor(self.phase);
            for ((x, y), r) in src.iter().zip(dst.iter_mut()).zip(&self.table) {
                *y = mul(*x, mul(base, *r));
            }
            self.advance(src.len());
        }
        Ok(())
    }

    /// Shifts `samples` in place. Allocates nothing.
    pub fn process(&mut self, samples: &mut [Cf32]) {
        if self.is_identity() {
            return;
        }
        for chunk in samples.chunks_mut(CHUNK) {
            let base = phasor(self.phase);
            for (x, r) in chunk.iter_mut().zip(&self.table) {
                *x = mul(*x, mul(base, *r));
            }
            self.advance(chunk.len());
        }
    }

    /// No shift and the phase at 0: the rotation is by exactly 1, so the samples pass unchanged
    /// (task 239: a shift of 0 Hz, the default of `engine.frequency_shift`, costs a copy).
    fn is_identity(&self) -> bool {
        self.increment == 0 && self.phase == 0
    }

    fn advance(&mut self, samples: usize) {
        self.phase = self
            .phase
            .wrapping_add(self.increment.wrapping_mul(samples as u64));
    }
}

#[cfg(test)]
mod tests;
