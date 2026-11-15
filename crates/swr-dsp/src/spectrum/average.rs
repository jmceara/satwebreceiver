// SPDX-License-Identifier: GPL-3.0-or-later

//! Spectrum averaging and the noise floor estimate (task 052).
//!
//! Averaging is done on the **linear power** of every FFT bin (`Spectrum::power`), never on dB
//! values: the mean of dB values is biased low for noise. The result is converted to dBFS once,
//! after averaging. All buffers are sized when the FFT size is known and reused, so a frame costs
//! no allocation here.
//!
//! * `Off`: every spectrum is published as computed.
//! * `Block`: the mean of `count` consecutive spectra, published once per `count` spectra (the
//!   output rate is the spectrum rate divided by `count`; the variance of a noise bin falls by
//!   `count`).
//! * `Exponential`: `avg <- avg + a * (power - avg)` with `a = 1 - exp(-dt / tau)`, `dt` the time
//!   between two spectra (from the hop of the FFT engine, not the wall clock), published for every
//!   spectrum. The first spectrum after a reset starts the average.

use crate::error::DspError;

/// Fewest spectra of a block average.
pub const MIN_BLOCK: u32 = 2;
/// Most spectra of a block average.
pub const MAX_BLOCK: u32 = 256;
/// Shortest time constant of the exponential average, milliseconds.
pub const MIN_TIME_CONSTANT_MS: u32 = 10;
/// Longest time constant of the exponential average, milliseconds.
pub const MAX_TIME_CONSTANT_MS: u32 = 60_000;

/// Averaging mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AverageMode {
    /// No averaging.
    #[default]
    Off,
    /// Mean of consecutive blocks of spectra.
    Block,
    /// Exponential moving average with a time constant.
    Exponential,
}

impl AverageMode {
    /// The name used on the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Block => "block",
            Self::Exponential => "exponential",
        }
    }

    /// Reads an API name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "off" => Some(Self::Off),
            "block" => Some(Self::Block),
            "exponential" => Some(Self::Exponential),
            _ => None,
        }
    }
}

/// Averaging configuration: the mode and the parameter of each mode (both are kept, so a switch
/// of mode does not lose the other value).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AverageConfig {
    /// Mode in use.
    pub mode: AverageMode,
    /// Spectra per block of the block mode, [`MIN_BLOCK`] to [`MAX_BLOCK`].
    pub count: u32,
    /// Time constant of the exponential mode, milliseconds.
    pub time_constant_ms: u32,
}

impl Default for AverageConfig {
    fn default() -> Self {
        Self {
            mode: AverageMode::Off,
            count: 8,
            time_constant_ms: 1000,
        }
    }
}

impl AverageConfig {
    /// Checks both parameters.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` naming the parameter outside its range.
    pub fn validate(&self) -> Result<(), DspError> {
        if !(MIN_BLOCK..=MAX_BLOCK).contains(&self.count) {
            return Err(DspError::InvalidParameter {
                block: "spectrum",
                parameter: "averageCount",
            });
        }
        if !(MIN_TIME_CONSTANT_MS..=MAX_TIME_CONSTANT_MS).contains(&self.time_constant_ms) {
            return Err(DspError::InvalidParameter {
                block: "spectrum",
                parameter: "averageTimeConstantMs",
            });
        }
        Ok(())
    }
}

/// The averaging state of one tap.
#[derive(Debug)]
pub(super) struct Averager {
    config: AverageConfig,
    /// Running sum (block) or running average (exponential), linear power.
    state: Vec<f32>,
    /// Spectra folded in since the last output (block) or since the reset (exponential).
    folded: u32,
    /// Averaged power handed on.
    output: Vec<f32>,
    /// Same in dBFS.
    output_db: Vec<f32>,
    /// Scratch of the median.
    scratch: Vec<f32>,
}

/// Lowest linear power converted to dB (the floor of the FFT engine).
const POWER_FLOOR: f32 = 1e-20;

impl Averager {
    pub(super) fn new() -> Self {
        Self {
            config: AverageConfig::default(),
            state: Vec::new(),
            folded: 0,
            output: Vec::new(),
            output_db: Vec::new(),
            scratch: Vec::new(),
        }
    }

    /// Sets the configuration and the FFT size, dropping what was accumulated. Buffers are
    /// reallocated only when the size changes.
    pub(super) fn configure(&mut self, config: AverageConfig, size: usize) {
        self.config = config;
        if self.state.len() != size {
            self.state = vec![0.0; size];
            self.output = vec![0.0; size];
            self.output_db = vec![0.0; size];
            self.scratch = vec![0.0; size];
        }
        self.reset();
    }

    /// Forgets what was accumulated (a break in the samples).
    pub(super) fn reset(&mut self) {
        self.folded = 0;
    }

    /// Folds one spectrum in. `dt_s` is the time since the previous spectrum (used by the
    /// exponential mode). Returns the averaged levels in dBFS and the noise floor when there is
    /// something to publish, `None` while a block is still filling.
    pub(super) fn push(&mut self, power: &[f32], dt_s: f64) -> Option<(&[f32], f32)> {
        if power.len() != self.state.len() {
            return None;
        }
        match self.config.mode {
            AverageMode::Off => self.output.copy_from_slice(power),
            AverageMode::Block => {
                if self.folded == 0 {
                    self.state.copy_from_slice(power);
                } else {
                    for (s, &p) in self.state.iter_mut().zip(power) {
                        *s += p;
                    }
                }
                self.folded += 1;
                if self.folded < self.config.count {
                    return None;
                }
                #[allow(clippy::cast_precision_loss)] // at most 256
                let scale = 1.0 / self.folded as f32;
                for (o, &s) in self.output.iter_mut().zip(&self.state) {
                    *o = s * scale;
                }
                self.folded = 0;
            }
            AverageMode::Exponential => {
                if self.folded == 0 {
                    self.state.copy_from_slice(power);
                } else {
                    let tau = f64::from(self.config.time_constant_ms) / 1000.0;
                    #[allow(clippy::cast_possible_truncation)] // alpha is in [0, 1]
                    let alpha = (1.0 - (-dt_s.max(0.0) / tau).exp()) as f32;
                    for (s, &p) in self.state.iter_mut().zip(power) {
                        *s += alpha * (p - *s);
                    }
                }
                self.folded = self.folded.saturating_add(1);
                self.output.copy_from_slice(&self.state);
            }
        }
        for (db, &p) in self.output_db.iter_mut().zip(&self.output) {
            *db = 10.0 * p.max(POWER_FLOOR).log10();
        }
        let floor = noise_floor_db(&self.output_db, &mut self.scratch);
        Some((&self.output_db, floor))
    }
}

/// Noise floor estimate of a spectrum in dBFS: the median of its bins, a statistic that a few
/// carriers (a minority of the bins) do not move. `scratch` holds a copy and must be as long as
/// `levels`; an empty spectrum reads negative infinity.
///
/// For noise only, the median of the bins of a single spectrum is about 1.6 dB under the mean
/// power (the power of a bin is exponentially distributed); the bias shrinks as spectra are
/// averaged (about 0.2 dB for 8 spectra, under 0.1 dB from 16).
pub(super) fn noise_floor_db(levels: &[f32], scratch: &mut [f32]) -> f32 {
    let n = levels.len();
    if n == 0 || scratch.len() < n {
        return f32::NEG_INFINITY;
    }
    let scratch = &mut scratch[..n];
    scratch.copy_from_slice(levels);
    let (_, median, _) = scratch.select_nth_unstable_by(n / 2, f32::total_cmp);
    *median
}

#[cfg(test)]
mod tests {
    use super::*;

    fn averager(mode: AverageMode, count: u32, tau_ms: u32, size: usize) -> Averager {
        let mut a = Averager::new();
        a.configure(
            AverageConfig {
                mode,
                count,
                time_constant_ms: tau_ms,
            },
            size,
        );
        a
    }

    /// Deterministic noise power: exponentially distributed (the power of a complex Gaussian
    /// bin) with mean 1, from a small LCG.
    fn noise_power(seed: &mut u64, out: &mut [f32]) {
        for p in out {
            *seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            #[allow(clippy::cast_precision_loss)]
            let u = ((*seed >> 11) as f64 + 0.5) / (1_u64 << 53) as f64;
            #[allow(clippy::cast_possible_truncation)]
            {
                *p = (-u.ln()) as f32;
            }
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn variance(values: &[f32]) -> f64 {
        let n = values.len() as f64;
        let mean = values.iter().map(|&v| f64::from(v)).sum::<f64>() / n;
        values
            .iter()
            .map(|&v| (f64::from(v) - mean).powi(2))
            .sum::<f64>()
            / n
    }

    #[test]
    fn off_passes_every_spectrum_through_in_dbfs() {
        let mut a = averager(AverageMode::Off, 8, 1000, 4);
        let (db, _) = a.push(&[1.0, 0.1, 0.01, 0.001], 0.1).unwrap();
        for (got, want) in db.iter().zip([0.0, -10.0, -20.0, -30.0]) {
            assert!((got - want).abs() < 1e-4, "{got} {want}");
        }
    }

    #[test]
    fn block_average_is_the_linear_mean_published_once_per_block() {
        let mut a = averager(AverageMode::Block, 4, 1000, 1);
        assert!(a.push(&[1.0], 0.1).is_none());
        assert!(a.push(&[0.0], 0.1).is_none());
        assert!(a.push(&[0.0], 0.1).is_none());
        // Linear mean (1 + 0 + 0 + 0.5) / 4 = 0.375, not the mean of the dB values.
        let (db, _) = a.push(&[0.5], 0.1).unwrap();
        assert!((db[0] - 10.0 * 0.375_f32.log10()).abs() < 1e-4);
        // The next block starts clean.
        assert!(a.push(&[2.0], 0.1).is_none());
    }

    #[test]
    fn block_average_reduces_the_variance_of_noise_by_the_block_size() {
        const SIZE: usize = 4096;
        let mut seed = 7;
        let mut frame = vec![0.0; SIZE];
        noise_power(&mut seed, &mut frame);
        // Exponential noise power has a variance equal to the square of its mean (1).
        let base = variance(&frame);
        assert!((base - 1.0).abs() < 0.1, "{base}");
        for n in [4_u32, 16] {
            let mut a = averager(AverageMode::Block, n, 1000, SIZE);
            let mut out = None;
            for _ in 0..n {
                noise_power(&mut seed, &mut frame);
                out = a.push(&frame, 0.1).map(|(db, _)| db.to_vec());
            }
            let linear: Vec<f32> = out
                .unwrap()
                .iter()
                .map(|&db| 10_f32.powf(db / 10.0))
                .collect();
            let reduced = variance(&linear);
            let expected = 1.0 / f64::from(n);
            assert!(
                (reduced - expected).abs() < expected * 0.15,
                "n={n}: {reduced} vs {expected}"
            );
        }
    }

    #[test]
    fn exponential_follows_a_step_with_the_time_constant() {
        // dt = 10 ms, tau = 100 ms: after one time constant (10 spectra) the average has covered
        // 1 - 1/e of the step.
        let mut a = averager(AverageMode::Exponential, 8, 100, 1);
        a.push(&[0.0], 0.01).unwrap();
        let mut level = 0.0;
        for _ in 0..10 {
            let (db, _) = a.push(&[1.0], 0.01).unwrap();
            level = 10_f32.powf(db[0] / 10.0);
        }
        let want = 1.0 - (-1.0_f32).exp();
        assert!((level - want).abs() < 0.01, "{level} vs {want}");
    }

    #[test]
    fn exponential_starts_from_the_first_spectrum_and_a_reset_restarts_it() {
        let mut a = averager(AverageMode::Exponential, 8, 1000, 1);
        let (db, _) = a.push(&[0.5], 0.0).unwrap();
        assert!((10_f32.powf(db[0] / 10.0) - 0.5).abs() < 1e-4);
        a.push(&[0.5], 0.1).unwrap();
        a.reset();
        let (db, _) = a.push(&[0.25], 0.1).unwrap();
        assert!((10_f32.powf(db[0] / 10.0) - 0.25).abs() < 1e-4);
    }

    #[test]
    fn noise_floor_ignores_tones_and_follows_the_noise() {
        let mut levels = vec![-70.0_f32; 1000];
        let mut scratch = vec![0.0; 1000];
        for tone in [100, 101, 102, 500, 501, 900] {
            levels[tone] = -10.0;
        }
        assert!((noise_floor_db(&levels, &mut scratch) + 70.0).abs() < 1e-4);
        // A wide signal covering 40 % of the bins still leaves the median in the noise.
        for level in levels.iter_mut().take(400) {
            *level = -30.0;
        }
        assert!((noise_floor_db(&levels, &mut scratch) + 70.0).abs() < 1e-4);
        assert_eq!(noise_floor_db(&[], &mut []), f32::NEG_INFINITY);
    }

    #[test]
    fn noise_floor_of_noise_is_within_documented_tolerance_of_the_mean_power() {
        const SIZE: usize = 8192;
        let mut seed = 99;
        let mut power = vec![0.0; SIZE];
        let mut scratch = vec![0.0; SIZE];
        // Unaveraged: the median of exponential power is ln 2 of the mean, 1.6 dB under.
        noise_power(&mut seed, &mut power);
        let levels: Vec<f32> = power.iter().map(|&p| 10.0 * p.log10()).collect();
        let single = noise_floor_db(&levels, &mut scratch);
        assert!((single + 1.6).abs() < 0.2, "{single}");
        // Averaged over 32 spectra: within 0.15 dB of the mean power.
        let mut a = averager(AverageMode::Block, 32, 1000, SIZE);
        let mut floor = f32::NAN;
        for _ in 0..32 {
            noise_power(&mut seed, &mut power);
            if let Some((_, f)) = a.push(&power, 0.1) {
                floor = f;
            }
        }
        assert!(floor.abs() < 0.15, "{floor}");
    }

    #[test]
    fn validation_names_the_parameter_out_of_range() {
        let ok = AverageConfig::default();
        assert!(ok.validate().is_ok());
        for (config, name) in [
            (AverageConfig { count: 1, ..ok }, "averageCount"),
            (AverageConfig { count: 257, ..ok }, "averageCount"),
            (
                AverageConfig {
                    time_constant_ms: 5,
                    ..ok
                },
                "averageTimeConstantMs",
            ),
            (
                AverageConfig {
                    time_constant_ms: 60_001,
                    ..ok
                },
                "averageTimeConstantMs",
            ),
        ] {
            assert!(matches!(
                config.validate(),
                Err(DspError::InvalidParameter { parameter, .. }) if parameter == name
            ));
        }
        assert_eq!(AverageMode::parse("block"), Some(AverageMode::Block));
        assert_eq!(AverageMode::parse("x"), None);
    }
}
