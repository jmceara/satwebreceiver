// SPDX-License-Identifier: GPL-3.0-or-later

//! FIR filtering (task 062): filter design, a streaming FIR on complex samples with real or complex
//! taps, and a decimating FIR.
//!
//! - **Delay line:** a double-length buffer (each sample written at `p` and `p + N`), so the last
//!   `N` samples are always one contiguous slice and the dot product runs over two equal-length
//!   slices with no index arithmetic.
//! - **Dot product:** real taps use the explicit SIMD kernel of [`crate::simd`] (NEON on ARM64,
//!   SSE2 on `x86_64`, scalar elsewhere); complex taps eight independent partial sums per component
//!   that the compiler vectorizes. Both sum in a fixed order: the result does not depend on how the
//!   input is split into blocks (streaming is bit-identical to one-shot filtering).
//! - **Decimation:** only the kept outputs are computed (`N / M` multiply-adds per input sample, the
//!   cost of a polyphase structure); its outputs are bit-identical to every `M`-th output of the
//!   full-rate filter.
//! - **Long filters:** [`FftFir`] filters by overlap-save with a fixed latency of one block; on the
//!   development host it is faster than the direct form from 31 taps on (measurements in the
//!   module document).
//! - Allocation only at construction; `process` allocates nothing.
//!
//! Conventions and measurements: `docs/modules/swr-dsp.md#filtering`.

pub mod design;
mod fftfir;

use swr_core::Cf32;

use crate::error::DspError;

pub use fftfir::FftFir;

pub use design::{
    LowpassSpec, MAX_TAPS, bandpass, kaiser_beta, kaiser_taps, kaiser_window, lowpass,
    root_raised_cosine,
};

/// Lanes of the partial sums of the dot product.
const LANES: usize = 8;

/// The filters pad their taps to a multiple of this length (the step of the SIMD dot product).
const PAD: usize = 4;

/// Taps of a FIR filter: real (`f32`) or complex ([`Cf32`]). The samples are given as separate
/// real and imaginary parts (the layout of the filters' history, [`SampleWindow`]).
pub trait Tap: Copy + Default + Send + Sync + 'static {
    /// `Σ taps[k] · (re[k] + j·im[k])` over the length of `taps` (`re` and `im` at least as long),
    /// in a fixed order.
    fn dot(taps: &[Self], re: &[f32], im: &[f32]) -> Cf32;

    /// `out[j] = Σ taps[k] · x[j + k]` for every `j < out.len()` (`re` and `im` at least
    /// `out.len() + taps.len() − 1` long). Each output equals [`Tap::dot`] on its window up to the
    /// order of the additions.
    fn filter(taps: &[Self], re: &[f32], im: &[f32], out: &mut [Cf32]) {
        let n = taps.len();
        for (j, y) in out.iter_mut().enumerate() {
            *y = Self::dot(taps, &re[j..j + n], &im[j..j + n]);
        }
    }

    /// The tap as a complex number.
    fn complex(self) -> Cf32;
}

impl Tap for f32 {
    fn complex(self) -> Cf32 {
        Cf32::new(self, 0.0)
    }

    fn dot(taps: &[Self], re: &[f32], im: &[f32]) -> Cf32 {
        crate::simd::dot_real_split(taps, re, im)
    }

    fn filter(taps: &[Self], re: &[f32], im: &[f32], out: &mut [Cf32]) {
        crate::simd::fir_real_split(taps, re, im, out);
    }
}

impl Tap for Cf32 {
    fn complex(self) -> Cf32 {
        self
    }

    fn dot(taps: &[Self], re: &[f32], im: &[f32]) -> Cf32 {
        let n = taps.len();
        let (re, im) = (&re[..n], &im[..n]);
        let (t_chunks, t_rest) = taps.as_chunks::<LANES>();
        let (r_chunks, r_rest) = re.as_chunks::<LANES>();
        let (i_chunks, i_rest) = im.as_chunks::<LANES>();
        let mut sre = [0.0f32; LANES];
        let mut sim = [0.0f32; LANES];
        for ((tc, rc), ic) in t_chunks.iter().zip(r_chunks).zip(i_chunks) {
            for lane in 0..LANES {
                let (h, xr, xi) = (tc[lane], rc[lane], ic[lane]);
                sre[lane] += h.re * xr - h.im * xi;
                sim[lane] += h.re * xi + h.im * xr;
            }
        }
        let mut sum = Cf32::new(sre.iter().sum(), sim.iter().sum());
        for ((h, &xr), &xi) in t_rest.iter().zip(r_rest).zip(i_rest) {
            sum.re += h.re * xr - h.im * xi;
            sum.im += h.re * xi + h.im * xr;
        }
        sum
    }
}

/// History of the last `width − 1` samples followed by a piece of input, contiguous, with the real
/// and imaginary parts in separate arrays: the window ending at each input sample is one slice of
/// each, the samples are stored before any window is read, and the SIMD kernels load whole vectors
/// of one component. Inputs are taken in pieces of [`SampleWindow::PIECE`] samples; the buffers
/// are allocated once.
#[derive(Clone, Debug)]
pub(crate) struct SampleWindow {
    re: Vec<f32>,
    im: Vec<f32>,
    width: usize,
}

impl SampleWindow {
    /// Input samples loaded at a time.
    pub(crate) const PIECE: usize = 1024;

    /// A zero history for windows of `width ≥ 1` samples.
    pub(crate) fn new(width: usize) -> Self {
        let len = width - 1 + Self::PIECE;
        Self {
            re: vec![0.0; len],
            im: vec![0.0; len],
            width,
        }
    }

    /// Calls `each(offset, re, im, len)` for every piece of up to [`Self::PIECE`] input samples
    /// starting at `input[offset]`: `re` and `im` hold the `width − 1` samples before the piece
    /// and its `len` samples, so the window ending at piece sample `j` is `re[j..j + width]`.
    #[inline]
    pub(crate) fn pieces(
        &mut self,
        input: &[Cf32],
        mut each: impl FnMut(usize, &[f32], &[f32], usize),
    ) {
        let history = self.width - 1;
        for (p, piece) in input.chunks(Self::PIECE).enumerate() {
            let len = piece.len();
            let (re, im) = (
                &mut self.re[history..history + len],
                &mut self.im[history..history + len],
            );
            for ((x, r), i) in piece.iter().zip(re.iter_mut()).zip(im.iter_mut()) {
                *r = x.re;
                *i = x.im;
            }
            each(
                p * Self::PIECE,
                &self.re[..history + len],
                &self.im[..history + len],
                len,
            );
            self.re.copy_within(len..len + history, 0);
            self.im.copy_within(len..len + history, 0);
        }
    }

    /// Calls `each(i, re, im)` for every sample `input[i]` in order, `re` and `im` being the last
    /// `width` samples up to and including it, oldest first.
    #[inline]
    pub(crate) fn run(&mut self, input: &[Cf32], mut each: impl FnMut(usize, &[f32], &[f32])) {
        let width = self.width;
        self.pieces(input, |offset, re, im, len| {
            for j in 0..len {
                each(offset + j, &re[j..j + width], &im[j..j + width]);
            }
        });
    }

    pub(crate) fn reset(&mut self) {
        self.re.fill(0.0);
        self.im.fill(0.0);
    }
}

/// History and reversed taps shared by both filters.
#[derive(Clone, Debug)]
struct Core<T: Tap> {
    /// Taps in reverse order, so that `y[n] = Σ reversed[k] · window[k]` over the oldest-first
    /// window; zero taps in front (on the oldest samples) make the length a multiple of [`PAD`], so
    /// that the SIMD dot product has no scalar tail. They add exact zeros.
    reversed: Vec<T>,
    /// Taps of the filter as given (without the padding).
    taps: usize,
    window: SampleWindow,
}

impl<T: Tap> Core<T> {
    fn new(taps: &[T]) -> Result<Self, DspError> {
        if taps.is_empty() || taps.len() > MAX_TAPS {
            return Err(DspError::InvalidParameter {
                block: "fir",
                parameter: "taps",
            });
        }
        let padded = taps.len().next_multiple_of(PAD);
        let reversed: Vec<T> = std::iter::repeat_n(T::default(), padded - taps.len())
            .chain(taps.iter().rev().copied())
            .collect();
        Ok(Self {
            reversed,
            taps: taps.len(),
            window: SampleWindow::new(padded),
        })
    }

    /// Writes the filter output after every input sample to `output[..input.len()]`.
    #[inline]
    fn run(&mut self, input: &[Cf32], output: &mut [Cf32]) {
        let reversed = &self.reversed;
        self.window.pieces(input, |offset, re, im, len| {
            T::filter(reversed, re, im, &mut output[offset..offset + len]);
        });
    }

    fn reset(&mut self) {
        self.window.reset();
    }
}

/// Streaming FIR filter on complex samples, with real (`Fir<f32>`) or complex (`Fir<Cf32>`) taps.
/// The history carries over from one block to the next.
#[derive(Clone, Debug)]
pub struct Fir<T: Tap> {
    core: Core<T>,
}

impl<T: Tap> Fir<T> {
    /// A filter with these taps (1 to [`MAX_TAPS`]); the history starts at zero.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for no taps or too many.
    pub fn new(taps: &[T]) -> Result<Self, DspError> {
        Ok(Self {
            core: Core::new(taps)?,
        })
    }

    /// Number of taps.
    #[must_use]
    pub fn len(&self) -> usize {
        self.core.taps
    }

    /// Always `false`: a filter has at least one tap.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Group delay of a linear-phase design, in samples: `(len − 1) / 2`.
    #[must_use]
    pub fn delay(&self) -> usize {
        (self.len() - 1) / 2
    }

    /// Filters `input` into the first `input.len()` samples of `output`. Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` is shorter than `input`; the history is unchanged.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<(), DspError> {
        if output.len() < input.len() {
            return Err(DspError::DestinationTooSmall {
                needed: input.len(),
                available: output.len(),
            });
        }
        self.core.run(input, output);
        Ok(())
    }

    /// Filters `samples` in place. Allocates nothing.
    pub fn process_in_place(&mut self, samples: &mut [Cf32]) {
        // Each window is read from the history buffer, never from `samples`: in place is safe.
        let mut outputs = [Cf32::default(); SampleWindow::PIECE];
        for piece in samples.chunks_mut(SampleWindow::PIECE) {
            self.core.run(piece, &mut outputs);
            piece.copy_from_slice(&outputs[..piece.len()]);
        }
    }

    /// Clears the history (a new stream).
    pub fn reset(&mut self) {
        self.core.reset();
    }
}

/// FIR filter followed by decimation by an integer factor: keeps one output in `factor`, computing
/// only those. The phase carries over from one block to the next.
#[derive(Clone, Debug)]
pub struct DecimatingFir<T: Tap> {
    core: Core<T>,
    factor: usize,
    /// Input samples until the next kept output (1..=factor).
    countdown: usize,
}

impl<T: Tap> DecimatingFir<T> {
    /// A decimating filter; the first kept output is the one of the first input sample.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for no taps, too many, or a factor of 0.
    pub fn new(taps: &[T], factor: usize) -> Result<Self, DspError> {
        if factor == 0 {
            return Err(DspError::InvalidParameter {
                block: "fir",
                parameter: "factor",
            });
        }
        Ok(Self {
            core: Core::new(taps)?,
            factor,
            countdown: 1,
        })
    }

    /// Decimation factor.
    #[must_use]
    pub fn factor(&self) -> usize {
        self.factor
    }

    /// Outputs that `input_len` more input samples produce from the current phase.
    #[must_use]
    pub fn outputs_for(&self, input_len: usize) -> usize {
        if input_len < self.countdown {
            0
        } else {
            (input_len - self.countdown) / self.factor + 1
        }
    }

    /// Filters and decimates `input` into `output`; returns the number of outputs written
    /// ([`DecimatingFir::outputs_for`]). Allocates nothing.
    ///
    /// # Errors
    ///
    /// `DestinationTooSmall` when `output` cannot hold them; the state is unchanged.
    pub fn process(&mut self, input: &[Cf32], output: &mut [Cf32]) -> Result<usize, DspError> {
        let needed = self.outputs_for(input.len());
        if output.len() < needed {
            return Err(DspError::DestinationTooSmall {
                needed,
                available: output.len(),
            });
        }
        let mut written = 0;
        let (factor, mut countdown) = (self.factor, self.countdown);
        let reversed = &self.core.reversed;
        self.core.window.run(input, |_, re, im| {
            countdown -= 1;
            if countdown == 0 {
                output[written] = T::dot(reversed, re, im);
                written += 1;
                countdown = factor;
            }
        });
        self.countdown = countdown;
        Ok(written)
    }

    /// Clears the history and the phase (a new stream).
    pub fn reset(&mut self) {
        self.core.reset();
        self.countdown = 1;
    }
}

#[cfg(test)]
mod tests;
