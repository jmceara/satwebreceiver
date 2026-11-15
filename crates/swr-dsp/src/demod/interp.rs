// SPDX-License-Identifier: GPL-3.0-or-later

//! Fractional-delay interpolator with a least-squares (MMSE) design.
//!
//! For each of `phases + 1` fractional positions `μ = p / phases` in `[0, 1]`, the `N` taps `h`
//! minimize `∫_{−B}^{B} |Σₖ h[k]·e^{−j2πfk} − e^{−j2πf(d+μ)}|² df`, with `d = N/2 − 1` and `B` the
//! band (cycles per sample) over which the signal has energy. The normal equations are
//! `Σₖ h[k]·R(m − k) = R(m − d − μ)` with `R(t) = 2B·sinc(2Bt)`; they are solved in double
//! precision at construction (Gaussian elimination with partial pivoting) and rounded once to `f32`.
//! At `μ = 0` the solution is the unit impulse at `d`. Own design from the definition; no table is
//! copied (decision of task 075 for the symbol timing component).
//!
//! The interpolated value of a window `w[0..N]` at `μ` estimates the signal at index `d + μ`.

use std::f64::consts::PI;

use swr_core::Cf32;

use super::invalid;
use crate::error::DspError;

/// Most taps per phase.
pub const MAX_INTERPOLATOR_TAPS: usize = 32;
/// Most phases.
pub const MAX_INTERPOLATOR_PHASES: usize = 1024;

/// Interpolator with a fixed table.
#[derive(Clone, Debug)]
pub struct MmseInterpolator {
    taps: usize,
    phases: usize,
    table: Vec<f32>,
    /// The table with every tap twice (`h0 h0 h1 h1 …`): the layout of interleaved complex
    /// samples (`re0 im0 re1 im1 …`), so that a window and its taps multiply element by element.
    paired: Vec<f32>,
}

fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        (PI * x).sin() / (PI * x)
    }
}

/// Solves `a·x = b` for a small dense system in place (`a` row-major `n × n`); `None` when
/// singular.
fn solve(a: &mut [f64], b: &mut [f64], n: usize) -> Option<()> {
    for col in 0..n {
        let pivot =
            (col..n).max_by(|&i, &j| a[i * n + col].abs().total_cmp(&a[j * n + col].abs()))?;
        if a[pivot * n + col].abs() < 1e-14 {
            return None;
        }
        if pivot != col {
            for k in 0..n {
                a.swap(pivot * n + k, col * n + k);
            }
            b.swap(pivot, col);
        }
        for row in col + 1..n {
            let factor = a[row * n + col] / a[col * n + col];
            for k in col..n {
                a[row * n + k] -= factor * a[col * n + k];
            }
            b[row] -= factor * b[col];
        }
    }
    for row in (0..n).rev() {
        let mut sum = b[row];
        for k in row + 1..n {
            sum -= a[row * n + k] * b[k];
        }
        b[row] = sum / a[row * n + row];
    }
    Some(())
}

impl MmseInterpolator {
    /// An interpolator of `taps` taps (even, 4 to [`MAX_INTERPOLATOR_TAPS`]) and `phases` phases
    /// (2 to [`MAX_INTERPOLATOR_PHASES`]), designed over the band `[−bandwidth, bandwidth]` in
    /// cycles per sample, `bandwidth` in `[0.05, 0.45]`.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` outside those ranges, or when a design is singular.
    pub fn new(taps: usize, phases: usize, bandwidth: f64) -> Result<Self, DspError> {
        if !(4..=MAX_INTERPOLATOR_TAPS).contains(&taps) || !taps.is_multiple_of(2) {
            return Err(invalid("interpolator", "taps"));
        }
        if !(2..=MAX_INTERPOLATOR_PHASES).contains(&phases) {
            return Err(invalid("interpolator", "phases"));
        }
        if !(bandwidth.is_finite() && (0.05..=0.45).contains(&bandwidth)) {
            return Err(invalid("interpolator", "bandwidth"));
        }
        let r = |t: f64| 2.0 * bandwidth * sinc(2.0 * bandwidth * t);
        #[allow(clippy::cast_precision_loss)]
        let d = (taps / 2 - 1) as f64;
        let mut table = Vec::with_capacity((phases + 1) * taps);
        let mut a = vec![0.0; taps * taps];
        let mut b = vec![0.0; taps];
        for p in 0..=phases {
            #[allow(clippy::cast_precision_loss)]
            let mu = p as f64 / phases as f64;
            for m in 0..taps {
                for k in 0..taps {
                    #[allow(clippy::cast_precision_loss)]
                    let lag = m as f64 - k as f64;
                    a[m * taps + k] = r(lag);
                }
                #[allow(clippy::cast_precision_loss)]
                let lag = m as f64 - d - mu;
                b[m] = r(lag);
            }
            solve(&mut a, &mut b, taps).ok_or(invalid("interpolator", "bandwidth"))?;
            #[allow(clippy::cast_possible_truncation)]
            table.extend(b.iter().map(|&h| h as f32));
        }
        let paired = table.iter().flat_map(|&h| [h, h]).collect();
        Ok(Self {
            taps,
            phases,
            table,
            paired,
        })
    }

    /// Taps per phase (the window length).
    #[must_use]
    pub fn taps(&self) -> usize {
        self.taps
    }

    /// Phases (the resolution of `μ` is `1 / phases`).
    #[must_use]
    pub fn phases(&self) -> usize {
        self.phases
    }

    /// Index in the window of the sample the interpolation starts from (`μ = 0`).
    #[must_use]
    pub fn delay(&self) -> usize {
        self.taps / 2 - 1
    }

    /// Taps of the phase nearest to `mu` (clamped to `[0, 1]`).
    #[must_use]
    pub fn phase_taps(&self, mu: f64) -> &[f32] {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let p = (mu.clamp(0.0, 1.0) * self.phases as f64).round() as usize;
        &self.table[p * self.taps..(p + 1) * self.taps]
    }

    /// The signal at `delay() + mu` estimated from `window` (exactly [`MmseInterpolator::taps`]
    /// samples; a shorter window uses only its first whole pairs of samples).
    #[inline]
    #[must_use]
    pub fn interpolate(&self, window: &[Cf32], mu: f64) -> Cf32 {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let p = (mu.clamp(0.0, 1.0) * self.phases as f64).round() as usize;
        let taps = &self.paired[2 * p * self.taps..2 * (p + 1) * self.taps];
        crate::simd::dot_paired(taps, window)
    }
}
