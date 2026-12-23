// SPDX-License-Identifier: GPL-3.0-or-later

//! Coarse carrier frequency from the averaged spectrum: the place where a band as wide as the
//! symbol rate holds the most power. It needs no synchronization and works at the noise levels of
//! the lowest codes; its resolution is one bin.

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use swr_core::Cf32;

const SIZE: usize = 1024;
/// Spectra averaged for one estimate.
const SPECTRA: usize = 128;

#[derive(Clone)]
pub(super) struct CoarseFrequency {
    fft: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    block: Vec<Complex32>,
    scratch: Vec<Complex32>,
    power: Vec<f32>,
    spectra: usize,
    bin_hz: f64,
    /// Half of the band, and the largest offset looked at, in bins.
    half_band: usize,
    max_offset: usize,
}

impl CoarseFrequency {
    /// The caller has checked that the band fits the sample rate at every offset.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    pub(super) fn new(sample_rate: f64, symbol_rate: f64, max_offset_hz: f64) -> Self {
        let fft = FftPlanner::new().plan_fft_forward(SIZE);
        let bin_hz = sample_rate / SIZE as f64;
        Self {
            window: crate::fft::Window::Hann.coefficients(SIZE),
            block: Vec::with_capacity(SIZE),
            scratch: vec![Complex32::new(0.0, 0.0); fft.get_inplace_scratch_len()],
            power: vec![0.0; SIZE],
            spectra: 0,
            bin_hz,
            half_band: (symbol_rate / 2.0 / bin_hz).round() as usize,
            max_offset: (max_offset_hz / bin_hz).round() as usize,
            fft,
        }
    }

    /// Adds samples; gives the offset (Hz) when enough spectra are averaged, and starts again.
    pub(super) fn process(&mut self, samples: &[Cf32]) -> Option<f64> {
        for &sample in samples {
            let sample = Complex32::new(sample.re, sample.im);
            self.block.push(sample * self.window[self.block.len()]);
            if self.block.len() < SIZE {
                continue;
            }
            self.fft
                .process_with_scratch(&mut self.block, &mut self.scratch);
            for (sum, value) in self.power.iter_mut().zip(&self.block) {
                *sum += value.norm_sqr();
            }
            self.block.clear();
            self.spectra += 1;
            if self.spectra == SPECTRA {
                let offset = self.strongest_band();
                self.reset();
                return Some(offset);
            }
        }
        None
    }

    fn strongest_band(&self) -> f64 {
        // Bin of an offset counted from the lowest frequency.
        let at = |index: usize| f64::from(self.power[(index + SIZE / 2) % SIZE]);
        let centre = SIZE / 2;
        let first = centre - self.max_offset;
        let mut sum: f64 = (first - self.half_band..=first + self.half_band)
            .map(at)
            .sum();
        let (mut best, mut best_sum) = (first, sum);
        for middle in first + 1..=centre + self.max_offset {
            sum += at(middle + self.half_band) - at(middle - 1 - self.half_band);
            if sum > best_sum {
                (best, best_sum) = (middle, sum);
            }
        }
        #[allow(clippy::cast_precision_loss)]
        {
            (best as f64 - centre as f64) * self.bin_hz
        }
    }

    pub(super) fn reset(&mut self) {
        self.block.clear();
        self.power.fill(0.0);
        self.spectra = 0;
    }
}

impl std::fmt::Debug for CoarseFrequency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoarseFrequency")
            .field("spectra", &self.spectra)
            .finish_non_exhaustive()
    }
}
