// SPDX-License-Identifier: GPL-3.0-or-later

//! FFT engine (task 047): complex IQ blocks in, power spectra in dBFS out, at a configured rate.
//!
//! - Sizes are powers of two from [`MIN_SIZE`] up to the performance profile limit
//!   (`fftMaxSize`); the output rate is bounded by `fftMaxFramesPerSecond`.
//! - A frame is the most recent `size` samples at a frame instant; frame instants are `stride`
//!   samples apart, where the stride is the larger of the rate interval and the shortest hop the
//!   overlap allows. Spectra are never produced per input block.
//! - Everything is allocated by [`FftEngine::new`] and [`FftEngine::reconfigure`] (control side);
//!   [`FftEngine::process`] allocates nothing. Plans are kept by a planner inside the engine and
//!   reused when a size comes back.
//! - Normalization: a complex tone of amplitude `A` (full scale 1.0) centered on a bin reads
//!   `20·log10(A)` dBFS with every window; white noise of power `σ²` reads `σ²·ENBW/N` per bin.
//!   Output is DC-centered (index `N/2` is 0 Hz).
//!
//! Conventions and measurements: `docs/modules/swr-dsp.md#fft-engine`.

mod window;

use std::sync::Arc;

use rustfft::num_complex::Complex32;
use rustfft::{Fft, FftPlanner};
use swr_core::{Cf32, Parameter, PerformanceProfile};

use crate::convert::ToCf32;
use crate::error::DspError;

pub use window::Window;

/// Smallest FFT size the engine accepts.
pub const MIN_SIZE: usize = 16;

/// Largest overlap between consecutive frames (a fraction of the frame).
pub const MAX_OVERLAP: f32 = 0.9;

/// Lowest reported level: powers below `10^(DBFS_FLOOR/10)` read as this value (no `-inf`).
pub const DBFS_FLOOR: f32 = -200.0;

/// `10^(DBFS_FLOOR/10)`.
const POWER_FLOOR: f32 = 1e-20;

/// Bounds of the FFT engine, from the performance profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FftLimits {
    /// Largest size (`fftMaxSize`), a power of two.
    pub max_size: usize,
    /// Highest output rate (`fftMaxFramesPerSecond`).
    pub max_frames_per_second: u32,
}

impl FftLimits {
    /// The limits of a performance profile, overrides included.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        Self {
            max_size: profile.count(Parameter::FftMaxSize),
            max_frames_per_second: profile.value(Parameter::FftMaxFramesPerSecond),
        }
    }
}

/// Configuration of the FFT engine.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FftConfig {
    /// Number of bins, a power of two within the limits.
    pub size: usize,
    /// Analysis window.
    pub window: Window,
    /// Largest fraction of a frame shared with the previous frame, in `[0, MAX_OVERLAP]`. Bounds
    /// the frame rate at high output rates; at low rates frames do not overlap.
    pub overlap: f32,
    /// Sample rate of the input, in samples per second (above 0).
    pub sample_rate: u64,
    /// Requested output rate, in spectra per second (1 to the limit).
    pub frames_per_second: u32,
}

impl FftConfig {
    /// Checks the configuration against the limits.
    ///
    /// # Errors
    ///
    /// `FftSizeNotAllowed` for a size that is not a power of two within `[MIN_SIZE, max_size]`;
    /// `FftRateNotAllowed` for a rate of 0 or above the limit; `FftParameterInvalid` for an
    /// overlap outside `[0, MAX_OVERLAP]` or a sample rate of 0.
    pub fn validate(&self, limits: &FftLimits) -> Result<(), DspError> {
        if !self.size.is_power_of_two() || self.size < MIN_SIZE || self.size > limits.max_size {
            return Err(DspError::FftSizeNotAllowed {
                size: self.size,
                min: MIN_SIZE,
                max: limits.max_size,
            });
        }
        if self.frames_per_second == 0 || self.frames_per_second > limits.max_frames_per_second {
            return Err(DspError::FftRateNotAllowed {
                frames_per_second: self.frames_per_second,
                max: limits.max_frames_per_second,
            });
        }
        if !(0.0..=MAX_OVERLAP).contains(&self.overlap) {
            return Err(DspError::FftParameterInvalid {
                parameter: "overlap",
            });
        }
        if self.sample_rate == 0 {
            return Err(DspError::FftParameterInvalid {
                parameter: "sample_rate",
            });
        }
        Ok(())
    }

    /// Samples between frame instants: the larger of `ceil(sample_rate / frames_per_second)` and
    /// the shortest hop the overlap allows (`size − floor(size · overlap)`).
    #[must_use]
    pub fn stride(&self) -> usize {
        let interval = self
            .sample_rate
            .div_ceil(u64::from(self.frames_per_second.max(1)));
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )] // overlap in [0, 0.9] and size ≤ 2^16
        let shared = (self.size as f64 * f64::from(self.overlap)).floor() as usize;
        let hop = self.size - shared.min(self.size - 1);
        usize::try_from(interval).unwrap_or(usize::MAX).max(hop)
    }
}

/// One spectrum, borrowed from the engine for the duration of the callback.
#[derive(Debug)]
pub struct Spectrum<'a> {
    /// Number of the spectrum since the engine was configured or reset, from 0.
    pub sequence: u64,
    /// Index, since configuration or reset, of the sample after the last one of the frame.
    pub end_sample: u64,
    /// Sample rate of the input.
    pub sample_rate: u64,
    /// Normalized linear power per bin (full-scale tone = 1.0), DC-centered: average this.
    pub power: &'a [f32],
    /// The same values in dBFS, floored at [`DBFS_FLOOR`].
    pub dbfs: &'a [f32],
}

impl Spectrum<'_> {
    /// Width of a bin in hertz.
    #[must_use]
    pub fn bin_width_hz(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let width = self.sample_rate as f64 / self.power.len() as f64;
        width
    }

    /// Frequency offset from the center of the output index `index`, in hertz.
    #[must_use]
    pub fn offset_hz(&self, index: usize) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let bins = index as f64 - (self.power.len() / 2) as f64;
        bins * self.bin_width_hz()
    }
}

/// The FFT engine. Not shared between threads: one per spectrum tap.
pub struct FftEngine {
    config: FftConfig,
    stride: usize,
    planner: FftPlanner<f32>,
    plan: Arc<dyn Fft<f32>>,
    window: Vec<f32>,
    /// `1 / (Σw)²`.
    scale: f32,
    /// Last `size` input samples, circular; `position` is the oldest once full.
    history: Vec<Cf32>,
    position: usize,
    filled: usize,
    /// Samples until the next frame instant.
    countdown: usize,
    work: Vec<Complex32>,
    scratch: Vec<Complex32>,
    power: Vec<f32>,
    dbfs: Vec<f32>,
    samples: u64,
    sequence: u64,
}

impl std::fmt::Debug for FftEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FftEngine")
            .field("config", &self.config)
            .field("stride", &self.stride)
            .field("samples", &self.samples)
            .field("sequence", &self.sequence)
            .finish_non_exhaustive()
    }
}

impl FftEngine {
    /// Builds an engine: plan, window and every buffer. Control side.
    ///
    /// # Errors
    ///
    /// As [`FftConfig::validate`].
    pub fn new(config: FftConfig, limits: &FftLimits) -> Result<Self, DspError> {
        config.validate(limits)?;
        let mut planner = FftPlanner::new();
        let plan = planner.plan_fft_forward(config.size);
        let mut engine = Self {
            config,
            stride: 0,
            planner,
            plan,
            window: Vec::new(),
            scale: 0.0,
            history: Vec::new(),
            position: 0,
            filled: 0,
            countdown: 0,
            work: Vec::new(),
            scratch: Vec::new(),
            power: Vec::new(),
            dbfs: Vec::new(),
            samples: 0,
            sequence: 0,
        };
        engine.build();
        Ok(engine)
    }

    /// Applies a new configuration: rebuilds the buffers and takes the plan of the new size from
    /// the engine's planner (a size used before reuses its plan). Clears the history. Control
    /// side: it allocates; never call it from the data path.
    ///
    /// # Errors
    ///
    /// As [`FftConfig::validate`]; on error the engine keeps its configuration.
    pub fn reconfigure(&mut self, config: FftConfig, limits: &FftLimits) -> Result<(), DspError> {
        config.validate(limits)?;
        if config.size != self.config.size {
            self.plan = self.planner.plan_fft_forward(config.size);
        }
        self.config = config;
        self.build();
        Ok(())
    }

    fn build(&mut self) {
        let size = self.config.size;
        self.stride = self.config.stride();
        self.window = self.config.window.coefficients(size);
        let sum: f64 = self.window.iter().map(|&w| f64::from(w)).sum();
        #[allow(clippy::cast_possible_truncation)]
        let scale = (1.0 / (sum * sum)) as f32;
        self.scale = scale;
        self.history = vec![Cf32::default(); size];
        self.work = vec![Complex32::default(); size];
        self.scratch = vec![Complex32::default(); self.plan.get_inplace_scratch_len()];
        self.power = vec![0.0; size];
        self.dbfs = vec![DBFS_FLOOR; size];
        self.reset();
    }

    /// Forgets the history and restarts the counters, keeping the configuration. Allocates nothing.
    pub fn reset(&mut self) {
        self.position = 0;
        self.filled = 0;
        self.countdown = self.config.size;
        self.samples = 0;
        self.sequence = 0;
    }

    /// Current configuration.
    #[must_use]
    pub fn config(&self) -> &FftConfig {
        &self.config
    }

    /// Samples between spectra.
    #[must_use]
    pub fn stride(&self) -> usize {
        self.stride
    }

    /// Output rate actually produced, in spectra per second (at most the configured rate).
    #[must_use]
    pub fn effective_frames_per_second(&self) -> f64 {
        #[allow(clippy::cast_precision_loss)]
        let rate = self.config.sample_rate as f64 / self.stride as f64;
        rate
    }

    /// Feeds input samples; `on_spectrum` receives every spectrum whose frame instant falls in
    /// this input, in order. Returns the number of spectra produced. Allocates nothing.
    ///
    /// The input is in any sample format of a device. Only the samples of a frame are read and
    /// converted: at the rates of a display they are a small part of the stream (2 048 of every
    /// 200 000 at 3 MS/s and 15 frames per second), and the rest is skipped untouched.
    pub fn process<S: ToCf32>(
        &mut self,
        input: &[S],
        mut on_spectrum: impl FnMut(&Spectrum<'_>),
    ) -> usize {
        let mut rest = input;
        let mut produced = 0;
        while !rest.is_empty() {
            let take = rest.len().min(self.countdown);
            let (now, later) = rest.split_at(take);
            // Samples more than `size` before the next frame instant are never part of a frame.
            let skip = take.min(self.countdown.saturating_sub(self.config.size));
            self.push_history(&now[skip..]);
            rest = later;
            self.countdown -= take;
            self.samples += take as u64;
            if self.countdown == 0 {
                self.countdown = self.stride;
                if self.filled == self.config.size {
                    self.compute();
                    on_spectrum(&Spectrum {
                        sequence: self.sequence,
                        end_sample: self.samples,
                        sample_rate: self.config.sample_rate,
                        power: &self.power,
                        dbfs: &self.dbfs,
                    });
                    self.sequence += 1;
                    produced += 1;
                }
            }
        }
        produced
    }

    fn push_history<S: ToCf32>(&mut self, chunk: &[S]) {
        // Every destination below has at least the length of its source, so no conversion fails.
        let size = self.config.size;
        if chunk.len() >= size {
            let _ = S::convert(&chunk[chunk.len() - size..], &mut self.history);
            self.position = 0;
            self.filled = size;
            return;
        }
        let first = chunk.len().min(size - self.position);
        let (head, tail) = chunk.split_at(first);
        let _ = S::convert(head, &mut self.history[self.position..]);
        let _ = S::convert(tail, &mut self.history);
        self.position = (self.position + chunk.len()) % size;
        self.filled = (self.filled + chunk.len()).min(size);
    }

    fn compute(&mut self) {
        // Oldest sample first: history[position..] then history[..position].
        let (newer, older) = self.history.split_at(self.position);
        for ((out, &w), x) in self
            .work
            .iter_mut()
            .zip(&self.window)
            .zip(older.iter().chain(newer))
        {
            *out = Complex32::new(x.re * w, x.im * w);
        }
        self.plan
            .process_with_scratch(&mut self.work, &mut self.scratch);
        // FFT shift: output index i holds bin (i + N/2) mod N.
        let half = self.config.size / 2;
        let (low, high) = self.work.split_at(half);
        let bins = high.iter().chain(low);
        for ((p, db), x) in self.power.iter_mut().zip(self.dbfs.iter_mut()).zip(bins) {
            let value = x.norm_sqr() * self.scale;
            *p = value;
            *db = 10.0 * value.max(POWER_FLOOR).log10();
        }
    }

    /// Whether the engine holds the plan `plan` (test of plan reuse).
    #[cfg(test)]
    fn plan_is(&self, plan: &Arc<dyn Fft<f32>>) -> bool {
        Arc::ptr_eq(&self.plan, plan)
    }
}

#[cfg(test)]
mod tests;
