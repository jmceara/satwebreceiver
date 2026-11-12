// SPDX-License-Identifier: GPL-3.0-or-later

//! FFT-based FIR filtering (overlap-save) for long filters.
//!
//! The input is cut into blocks of `B = L − N + 1` new samples, each preceded by the `N − 1`
//! previous ones; one forward FFT of size `L`, a product with the precomputed response and one
//! inverse FFT give `B` outputs. The output of a sample is available once its block is complete, so
//! the filter has a fixed **latency of `B` samples**: `output[n + B]` of [`FftFir`] equals
//! `output[n]` of the direct [`super::Fir`] (within floating-point tolerance). Lengths in and out are
//! equal, as for the direct filter.

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use swr_core::Cf32;

use super::{MAX_TAPS, Tap};
use crate::error::DspError;

/// Smallest FFT size used.
const MIN_FFT: usize = 512;

/// Overlap-save FIR filter on complex samples.
pub struct FftFir {
    taps: usize,
    block: usize,
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    /// Frequency response divided by `L` (the inverse FFT is not normalized).
    response: Vec<Complex32>,
    /// `[N − 1 previous samples | B new samples]`.
    input: Vec<Complex32>,
    /// New samples in `input` so far.
    fill: usize,
    /// Outputs of the last block, handed out as the next block fills.
    ready: Vec<Cf32>,
    work: Vec<Complex32>,
    scratch: Vec<Complex32>,
}

impl std::fmt::Debug for FftFir {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FftFir")
            .field("taps", &self.taps)
            .field("fft_size", &self.response.len())
            .field("latency", &self.block)
            .finish_non_exhaustive()
    }
}

impl FftFir {
    /// A filter with these taps; the FFT size is the smallest power of two of at least `4·N` and
    /// 512, so each block yields at least three quarters of `L` outputs.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for no taps or more than [`MAX_TAPS`].
    pub fn new<T: Tap>(taps: &[T]) -> Result<Self, DspError> {
        if taps.is_empty() || taps.len() > MAX_TAPS {
            return Err(DspError::InvalidParameter {
                block: "fft_fir",
                parameter: "taps",
            });
        }
        let n = taps.len();
        let size = (4 * n).next_power_of_two().max(MIN_FFT);
        let mut planner = FftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch_len = forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len());
        let mut scratch = vec![Complex32::default(); scratch_len];
        let mut response = vec![Complex32::default(); size];
        #[allow(clippy::cast_precision_loss)]
        let scale = 1.0 / size as f32;
        for (slot, &tap) in response.iter_mut().zip(taps) {
            let c = tap.complex();
            *slot = Complex32::new(c.re * scale, c.im * scale);
        }
        forward.process_with_scratch(&mut response, &mut scratch);
        let block = size - n + 1;
        Ok(Self {
            taps: n,
            block,
            forward,
            inverse,
            response,
            input: vec![Complex32::default(); size],
            fill: 0,
            ready: vec![Cf32::default(); block],
            work: vec![Complex32::default(); size],
            scratch,
        })
    }

    /// Number of taps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.taps
    }

    /// Always `false`: a filter has at least one tap.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// FFT size `L`.
    #[must_use]
    pub fn fft_size(&self) -> usize {
        self.response.len()
    }

    /// Latency in samples (`B = L − N + 1`), added to the group delay of the taps.
    #[must_use]
    pub fn latency(&self) -> usize {
        self.block
    }

    /// Filters `input` into the first `input.len()` samples of `output`, delayed by
    /// [`FftFir::latency`]. Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` is shorter than `input`; the state is unchanged.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        let history = self.taps - 1;
        let mut done = 0;
        while done < input.len() {
            let take = (self.block - self.fill).min(input.len() - done);
            let src = &input[done..done + take];
            let dst = &mut output[done..done + take];
            dst.copy_from_slice(&self.ready[self.fill..self.fill + take]);
            let start = history + self.fill;
            for (slot, x) in self.input[start..start + take].iter_mut().zip(src) {
                *slot = Complex32::new(x.re, x.im);
            }
            self.fill += take;
            done += take;
            if self.fill == self.block {
                self.compute();
            }
        }
        Ok(())
    }

    fn compute(&mut self) {
        let history = self.taps - 1;
        self.work.copy_from_slice(&self.input);
        self.forward
            .process_with_scratch(&mut self.work, &mut self.scratch);
        for (x, h) in self.work.iter_mut().zip(&self.response) {
            *x *= *h;
        }
        self.inverse
            .process_with_scratch(&mut self.work, &mut self.scratch);
        for (out, y) in self.ready.iter_mut().zip(&self.work[history..]) {
            *out = Cf32::new(y.re, y.im);
        }
        // The last N − 1 samples become the history of the next block.
        let size = self.input.len();
        self.input.copy_within(size - history..size, 0);
        self.fill = 0;
    }

    /// Clears the history and the pending outputs (a new stream).
    pub fn reset(&mut self) {
        self.input.fill(Complex32::default());
        self.ready.fill(Cf32::default());
        self.fill = 0;
    }
}
