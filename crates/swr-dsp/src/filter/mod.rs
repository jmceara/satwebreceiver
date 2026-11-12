// SPDX-License-Identifier: GPL-3.0-or-later

//! FIR filtering (task 062): filter design, a streaming FIR on complex samples with real or complex
//! taps, and a decimating FIR.
//!
//! - **Delay line:** a double-length buffer (each sample written at `p` and `p + N`), so the last
//!   `N` samples are always one contiguous slice and the dot product runs over two equal-length
//!   slices with no index arithmetic.
//! - **Dot product:** eight independent partial sums per component, combined in a fixed order: the
//!   compiler vectorizes it (SSE2/AVX on `x86_64`, NEON on ARM64) and the result does not depend on
//!   how the input is split into blocks (streaming is bit-identical to one-shot filtering).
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

/// Taps of a FIR filter: real (`f32`) or complex ([`Cf32`]).
pub trait Tap: Copy + Default + Send + Sync + 'static {
    /// `Σ taps[k] · window[k]` over two slices of equal length, in a fixed order.
    fn dot(taps: &[Self], window: &[Cf32]) -> Cf32;

    /// The tap as a complex number.
    fn complex(self) -> Cf32;
}

impl Tap for f32 {
    fn complex(self) -> Cf32 {
        Cf32::new(self, 0.0)
    }

    fn dot(taps: &[Self], window: &[Cf32]) -> Cf32 {
        let (t_chunks, t_rest) = taps.as_chunks::<LANES>();
        let (w_chunks, w_rest) = window.as_chunks::<LANES>();
        let mut re = [0.0f32; LANES];
        let mut im = [0.0f32; LANES];
        for (tc, wc) in t_chunks.iter().zip(w_chunks) {
            for lane in 0..LANES {
                re[lane] += tc[lane] * wc[lane].re;
                im[lane] += tc[lane] * wc[lane].im;
            }
        }
        let mut sum = Cf32::new(re.iter().sum(), im.iter().sum());
        for (&h, x) in t_rest.iter().zip(w_rest) {
            sum.re += h * x.re;
            sum.im += h * x.im;
        }
        sum
    }
}

impl Tap for Cf32 {
    fn complex(self) -> Cf32 {
        self
    }

    fn dot(taps: &[Self], window: &[Cf32]) -> Cf32 {
        let (t_chunks, t_rest) = taps.as_chunks::<LANES>();
        let (w_chunks, w_rest) = window.as_chunks::<LANES>();
        let mut re = [0.0f32; LANES];
        let mut im = [0.0f32; LANES];
        for (tc, wc) in t_chunks.iter().zip(w_chunks) {
            for lane in 0..LANES {
                let (h, x) = (tc[lane], wc[lane]);
                re[lane] += h.re * x.re - h.im * x.im;
                im[lane] += h.re * x.im + h.im * x.re;
            }
        }
        let mut sum = Cf32::new(re.iter().sum(), im.iter().sum());
        for (h, x) in t_rest.iter().zip(w_rest) {
            sum.re += h.re * x.re - h.im * x.im;
            sum.im += h.re * x.im + h.im * x.re;
        }
        sum
    }
}

/// Delay line and reversed taps shared by both filters.
#[derive(Clone, Debug)]
struct Core<T: Tap> {
    /// Taps in reverse order, so that `y[n] = Σ reversed[k] · line[k]` over the oldest-first window.
    reversed: Vec<T>,
    /// Double-length delay line.
    line: Vec<Cf32>,
    /// Write position in `0..N`.
    position: usize,
}

impl<T: Tap> Core<T> {
    fn new(taps: &[T]) -> Result<Self, DspError> {
        if taps.is_empty() || taps.len() > MAX_TAPS {
            return Err(DspError::InvalidParameter {
                block: "fir",
                parameter: "taps",
            });
        }
        Ok(Self {
            reversed: taps.iter().rev().copied().collect(),
            line: vec![Cf32::default(); 2 * taps.len()],
            position: 0,
        })
    }

    #[inline]
    fn push(&mut self, sample: Cf32) {
        let n = self.reversed.len();
        self.line[self.position] = sample;
        self.line[self.position + n] = sample;
        self.position += 1;
        if self.position == n {
            self.position = 0;
        }
    }

    /// Output for the newest sample pushed: the window is the last `N` samples, oldest first.
    #[inline]
    fn output(&self) -> Cf32 {
        let n = self.reversed.len();
        T::dot(&self.reversed, &self.line[self.position..self.position + n])
    }

    fn reset(&mut self) {
        self.line.fill(Cf32::default());
        self.position = 0;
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
        self.core.reversed.len()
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
        for (&x, y) in input.iter().zip(output.iter_mut()) {
            self.core.push(x);
            *y = self.core.output();
        }
        Ok(())
    }

    /// Filters `samples` in place. Allocates nothing.
    pub fn process_in_place(&mut self, samples: &mut [Cf32]) {
        for x in samples {
            self.core.push(*x);
            *x = self.core.output();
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
        for &x in input {
            self.core.push(x);
            self.countdown -= 1;
            if self.countdown == 0 {
                output[written] = self.core.output();
                written += 1;
                self.countdown = self.factor;
            }
        }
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
