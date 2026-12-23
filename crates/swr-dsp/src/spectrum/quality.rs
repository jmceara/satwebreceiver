// SPDX-License-Identifier: GPL-3.0-or-later

//! Spectrum-based signal quality (task 055, `docs/modules/swr-dsp.md#signal-quality`): the power,
//! the noise and the occupied bandwidth of a band of the (averaged) spectrum, and the indicator
//! derived from them.
//!
//! Everything here is **calculated from the spectrum**: no value is a hardware measurement and none
//! says whether a decoder will lock. The levels are those of the FFT engine (`P[k] = |X[k]|² /
//! (Σw)²`, full scale is the `cf32` amplitude 1.0): a complex tone of amplitude `A` reads `A²` in its
//! bin, the sum of all bins of a tone is `A²·ENBW` and white noise of total power `σ²` reads
//! `σ²·ENBW/N` per bin (`ENBW` is the equivalent noise bandwidth of the window, in bins). Hence:
//!
//! * channel power `C = Σ_band P / ENBW` (signal plus the noise inside the band);
//! * noise: the mean power `n̄` of the noise bins, taken from the spectrum **outside** the band
//!   (the whole spectrum when the band leaves too little), keeping only the bins no more than
//!   [`NOISE_CUT_DB`] above the median of the same bins, so carriers and signals do not count and
//!   the cut itself biases the mean of unaveraged noise by 0.03 dB; noise density
//!   `N₀ = n̄ / (ENBW · bin width)` per hertz; noise in the band `N = n_band · n̄ / ENBW`;
//! * `SNR = (C − N) / N`, the signal power over the noise power **in the band bandwidth**;
//! * occupied bandwidth: the width holding 99 % of the signal power (0.5 % left out on each edge),
//!   from the bins of the band that stand out of the noise.

use crate::error::DspError;

/// Fewest bins a band must cover to be measured.
pub const MIN_BAND_BINS: usize = 3;
/// Fewest noise bins an estimate needs.
const MIN_NOISE_BINS: usize = 16;
/// Most bins sampled to estimate the noise (the others are skipped at a regular stride).
const MAX_NOISE_SAMPLES: usize = 4096;
/// Bins more than this many dB above the median of the noise reference are not noise.
pub const NOISE_CUT_DB: f32 = 10.0;
/// Share of the signal power the occupied bandwidth holds.
pub const OCCUPIED_FRACTION: f64 = 0.99;
/// A bin enters the occupied bandwidth when it is at least twice (3 dB over) the noise mean.
const OCCUPIED_BIN_RATIO: f64 = 2.0;
/// The occupied bandwidth is reported from this SNR up (below it the noise decides the edges).
pub const OCCUPIED_MIN_SNR_DB: f32 = 3.0;
/// The SNR is reported within this range, decibels (a band without signal reads the lowest).
pub const SNR_MIN_DB: f32 = -40.0;
/// See [`SNR_MIN_DB`].
pub const SNR_MAX_DB: f32 = 99.0;

/// SNR from which the indicator is at least `weak`, decibels.
pub const WEAK_SNR_DB: f32 = 3.0;
/// SNR from which the indicator is at least `usable`, decibels.
pub const USABLE_SNR_DB: f32 = 8.0;
/// SNR from which the indicator is `good`, decibels.
pub const GOOD_SNR_DB: f32 = 15.0;

/// The band to measure: the frequencies the signal is expected to occupy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualityBand {
    /// Center of the band, hertz (absolute, so it follows a retune of the device).
    pub center_hz: f64,
    /// Width of the band, hertz.
    pub bandwidth_hz: f64,
}

impl QualityBand {
    /// Checks the band: finite, a positive center and a positive width.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` naming the field.
    pub fn validate(&self) -> Result<(), DspError> {
        if !self.center_hz.is_finite() || self.center_hz <= 0.0 {
            return Err(DspError::InvalidParameter {
                block: "spectrum",
                parameter: "centerHz",
            });
        }
        if !self.bandwidth_hz.is_finite() || self.bandwidth_hz <= 0.0 {
            return Err(DspError::InvalidParameter {
                block: "spectrum",
                parameter: "bandwidthHz",
            });
        }
        Ok(())
    }
}

/// The indicator: what the spectrum alone says about the signal in the band.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum QualityLevel {
    /// Nothing stands out of the noise in the band (SNR under [`WEAK_SNR_DB`]).
    None,
    /// A signal is there but weak (from [`WEAK_SNR_DB`]).
    Weak,
    /// Enough to try decoding (from [`USABLE_SNR_DB`]).
    Usable,
    /// A strong signal (from [`GOOD_SNR_DB`]).
    Good,
}

impl QualityLevel {
    /// Maps an SNR in decibels to the indicator. Not a number is `None`.
    #[must_use]
    pub fn from_snr_db(snr_db: f32) -> Self {
        if snr_db >= GOOD_SNR_DB {
            Self::Good
        } else if snr_db >= USABLE_SNR_DB {
            Self::Usable
        } else if snr_db >= WEAK_SNR_DB {
            Self::Weak
        } else {
            Self::None
        }
    }

    /// The identifier in the API and the interface.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Weak => "weak",
            Self::Usable => "usable",
            Self::Good => "good",
        }
    }

    /// The value in the binary frame.
    #[must_use]
    pub fn code(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Weak => 1,
            Self::Usable => 2,
            Self::Good => 3,
        }
    }

    /// Reads [`QualityLevel::code`] back.
    #[must_use]
    pub fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::None),
            1 => Some(Self::Weak),
            2 => Some(Self::Usable),
            3 => Some(Self::Good),
            _ => None,
        }
    }
}

/// One measurement of the band in one frame. Every value is calculated from the spectrum.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignalQuality {
    /// The band measured: the requested one cut to the span and to whole bins.
    pub band: QualityBand,
    /// Bins of the band.
    pub bins: u32,
    /// Power of everything in the band (signal and noise), dBFS.
    pub channel_power_dbfs: f32,
    /// Noise power in the band bandwidth, dBFS.
    pub noise_power_dbfs: f32,
    /// Noise power density, dBFS per hertz.
    pub noise_density_dbfs_hz: f32,
    /// Signal power over noise power in the band, decibels (see [`SNR_MIN_DB`]).
    pub snr_db: f32,
    /// Width holding 99 % of the signal power, hertz; `None` under [`OCCUPIED_MIN_SNR_DB`].
    pub occupied_bandwidth_hz: Option<f32>,
    /// The indicator.
    pub level: QualityLevel,
}

fn to_db(power: f64) -> f32 {
    #[allow(clippy::cast_possible_truncation)] // a level in dB
    let db = (10.0 * power.max(1e-30).log10()) as f32;
    db
}

/// Time constant of the smoothing of a band measurement over time, seconds: the band and noise
/// powers of each frame are averaged exponentially with it, so the SNR an operator reads while
/// turning an antenna follows a change within a few seconds instead of jumping with the noise of
/// every frame.
pub const QUALITY_SMOOTHING_S: f64 = 2.0;

/// Smooths the measurements of one band over time (exponential average of the linear channel
/// and noise powers, time constant [`QUALITY_SMOOTHING_S`]); the SNR, the indicator and the noise
/// density follow from the smoothed powers. A measurement of another band, or a break in the
/// samples ([`QualitySmoother::reset`]), starts it over. No allocation.
#[derive(Debug, Default, Clone, Copy)]
pub struct QualitySmoother {
    /// Linear channel power, linear noise power in the band, and the band they belong to.
    state: Option<(f64, f64, QualityBand)>,
}

impl QualitySmoother {
    /// Forgets the average: the next measurement is taken as it is.
    pub fn reset(&mut self) {
        self.state = None;
    }

    /// The measurement `raw`, taken `dt_s` seconds after the previous one, smoothed.
    #[must_use]
    pub fn smooth(&mut self, raw: SignalQuality, dt_s: f64) -> SignalQuality {
        let linear = |db: f32| 10.0_f64.powf(f64::from(db) / 10.0);
        let (channel, noise) = (linear(raw.channel_power_dbfs), linear(raw.noise_power_dbfs));
        let (channel, noise) = match self.state {
            Some((c, n, band)) if band == raw.band && dt_s.is_finite() && dt_s >= 0.0 => {
                let alpha = 1.0 - (-dt_s / QUALITY_SMOOTHING_S).exp();
                (c + alpha * (channel - c), n + alpha * (noise - n))
            }
            _ => (channel, noise),
        };
        self.state = Some((channel, noise, raw.band));
        let signal = channel - noise;
        let snr_db = if signal > 0.0 && noise > 0.0 {
            to_db(signal / noise).clamp(SNR_MIN_DB, SNR_MAX_DB)
        } else {
            SNR_MIN_DB
        };
        let noise_power_dbfs = to_db(noise);
        SignalQuality {
            channel_power_dbfs: to_db(channel),
            noise_density_dbfs_hz: raw.noise_density_dbfs_hz
                + (noise_power_dbfs - raw.noise_power_dbfs),
            noise_power_dbfs,
            snr_db,
            occupied_bandwidth_hz: raw
                .occupied_bandwidth_hz
                .filter(|_| snr_db >= OCCUPIED_MIN_SNR_DB),
            level: QualityLevel::from_snr_db(snr_db),
            ..raw
        }
    }
}

/// Measures bands of the spectra of one tap; keeps its scratch space between frames.
#[derive(Debug, Default)]
pub struct QualityMeter {
    scratch: Vec<f32>,
}

impl QualityMeter {
    /// A meter with no scratch yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The mean noise power per bin (linear) of `levels`, or `None` without enough noise bins.
    /// `inside` is the range of bin indices of the band.
    fn noise_mean(&mut self, levels: &[f32], inside: &std::ops::Range<usize>) -> Option<f64> {
        let stride = (levels.len() / MAX_NOISE_SAMPLES).max(1);
        for outside_only in [true, false] {
            self.scratch.clear();
            self.scratch.extend(
                levels
                    .iter()
                    .enumerate()
                    .step_by(stride)
                    .filter(|(i, level)| level.is_finite() && !(outside_only && inside.contains(i)))
                    .map(|(_, &level)| level),
            );
            if self.scratch.len() < MIN_NOISE_BINS {
                continue;
            }
            let middle = self.scratch.len() / 2;
            let (_, median, _) = self.scratch.select_nth_unstable_by(middle, f32::total_cmp);
            let limit = *median + NOISE_CUT_DB;
            let (sum, count) = self
                .scratch
                .iter()
                .filter(|&&level| level <= limit)
                .fold((0.0_f64, 0_usize), |(sum, count), &level| {
                    (sum + 10.0_f64.powf(f64::from(level) / 10.0), count + 1)
                });
            if count >= MIN_NOISE_BINS {
                #[allow(clippy::cast_precision_loss)] // at most 4 096
                return Some(sum / count as f64);
            }
        }
        None
    }

    /// Measures `band` in a spectrum of `levels` dBFS (full FFT resolution, ascending frequency,
    /// DC-centered: bin `i` of `N` is at `center + (i − N/2)·span/N`) of a window whose equivalent
    /// noise bandwidth is `enbw_bins`. `None` when the band covers fewer than [`MIN_BAND_BINS`]
    /// bins of the span, when there is no noise to compare with or when the arguments are not
    /// valid.
    pub fn measure(
        &mut self,
        levels: &[f32],
        center_hz: f64,
        span_hz: f64,
        enbw_bins: f64,
        band: QualityBand,
    ) -> Option<SignalQuality> {
        let n = levels.len();
        if n < MIN_NOISE_BINS
            || span_hz.is_nan()
            || span_hz <= 0.0
            || enbw_bins.is_nan()
            || enbw_bins <= 0.0
            || band.validate().is_err()
        {
            return None;
        }
        #[allow(clippy::cast_precision_loss)] // at most 65 536 bins
        let (count, bin_hz) = (n as f64, span_hz / n as f64);
        // Bin `i` covers [first + i·bin, first + (i+1)·bin); the band takes the bins whose
        // center lies inside it.
        let first_center = center_hz - span_hz / 2.0 + bin_hz / 2.0;
        let (low, high) = (
            band.center_hz - band.bandwidth_hz / 2.0,
            band.center_hz + band.bandwidth_hz / 2.0,
        );
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // clamped to the bins
        let index = |frequency: f64| {
            ((frequency - first_center) / bin_hz)
                .ceil()
                .clamp(0.0, count) as usize
        };
        let inside = index(low)..index(high);
        if inside.len() < MIN_BAND_BINS {
            return None;
        }
        let noise_mean = self.noise_mean(levels, &inside)?;
        let linear = |level: f32| 10.0_f64.powf(f64::from(level) / 10.0);
        let band_power: f64 = levels[inside.clone()].iter().map(|&l| linear(l)).sum();
        #[allow(clippy::cast_precision_loss)] // at most 65 536 bins
        let bins = inside.len() as f64;
        let noise_in_band = noise_mean * bins;
        let signal = band_power - noise_in_band;
        let snr_db = if signal > 0.0 {
            to_db(signal / noise_in_band).clamp(SNR_MIN_DB, SNR_MAX_DB)
        } else {
            SNR_MIN_DB
        };
        let occupied_bandwidth_hz = (snr_db >= OCCUPIED_MIN_SNR_DB)
            .then(|| occupied_bins(&levels[inside.clone()], noise_mean, signal))
            .flatten()
            .map(|width| {
                #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
                let hz = (width as f64 * bin_hz) as f32;
                hz
            });
        #[allow(clippy::cast_precision_loss)] // an index below 65 536
        let measured = QualityBand {
            center_hz: first_center + (inside.start + inside.end - 1) as f64 / 2.0 * bin_hz,
            bandwidth_hz: bins * bin_hz,
        };
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // at most 65 536
        let bin_count = inside.len() as u32;
        Some(SignalQuality {
            band: measured,
            bins: bin_count,
            channel_power_dbfs: to_db(band_power / enbw_bins),
            noise_power_dbfs: to_db(noise_in_band / enbw_bins),
            noise_density_dbfs_hz: to_db(noise_mean / (enbw_bins * bin_hz)),
            snr_db,
            occupied_bandwidth_hz,
            level: QualityLevel::from_snr_db(snr_db),
        })
    }
}

/// Bins that hold [`OCCUPIED_FRACTION`] of the signal power of `band_levels`: the bins that stand
/// out of the noise (at least [`OCCUPIED_BIN_RATIO`] times its mean) count with their excess over
/// it, and the same share of power is left out on each edge. `None` without such bins.
fn occupied_bins(band_levels: &[f32], noise_mean: f64, signal: f64) -> Option<usize> {
    // The excess over the noise of a bin that stands out of it; the other bins count as zero.
    let excess = |level: f32| {
        let p = 10.0_f64.powf(f64::from(level) / 10.0);
        if p >= noise_mean * OCCUPIED_BIN_RATIO {
            p - noise_mean
        } else {
            0.0
        }
    };
    // The excess of the bins that stand out is the signal; the measured signal power (which counts
    // every bin) is only the reference for "no signal".
    let total: f64 = band_levels.iter().map(|&level| excess(level)).sum();
    if total <= 0.0 || signal <= 0.0 {
        return None;
    }
    let tail = total * (1.0 - OCCUPIED_FRACTION) / 2.0;
    let (mut low, mut taken) = (0_usize, 0.0_f64);
    while low < band_levels.len() && taken + excess(band_levels[low]) <= tail {
        taken += excess(band_levels[low]);
        low += 1;
    }
    let (mut high, mut taken) = (band_levels.len(), 0.0_f64);
    while high > low && taken + excess(band_levels[high - 1]) <= tail {
        taken += excess(band_levels[high - 1]);
        high -= 1;
    }
    (high > low).then_some(high - low)
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss)] // small test sizes
mod tests {
    use super::*;

    const N: usize = 4096;
    const SPAN: f64 = 2_400_000.0;
    const CENTER: f64 = 1_690_000_000.0;
    const ENBW: f64 = 1.5;

    fn reading(snr_db: f32, center_hz: f64) -> SignalQuality {
        // Noise of -60 dBFS in the band; the channel holds the signal and the noise.
        let noise = 10.0_f64.powf(-6.0);
        let channel = noise * (1.0 + 10.0_f64.powf(f64::from(snr_db) / 10.0));
        SignalQuality {
            band: QualityBand {
                center_hz,
                bandwidth_hz: 1000.0,
            },
            bins: 10,
            channel_power_dbfs: to_db(channel),
            noise_power_dbfs: to_db(noise),
            noise_density_dbfs_hz: -90.0,
            snr_db,
            occupied_bandwidth_hz: Some(500.0),
            level: QualityLevel::from_snr_db(snr_db),
        }
    }

    #[test]
    fn the_smoother_takes_the_first_reading_and_damps_the_jumps_of_the_next() {
        let mut smoother = QualitySmoother::default();
        let first = smoother.smooth(reading(10.0, 0.0), 0.25);
        assert!((first.snr_db - 10.0).abs() < 0.01, "{}", first.snr_db);
        // Noise of one frame: +6 dB for a quarter of a second moves the value by far less.
        let jump = smoother.smooth(reading(16.0, 0.0), 0.25);
        assert!(jump.snr_db > 10.0 && jump.snr_db < 12.0, "{}", jump.snr_db);
        // A lasting change is followed within a few time constants.
        let mut last = jump;
        for _ in 0..40 {
            last = smoother.smooth(reading(16.0, 0.0), 0.25);
        }
        assert!((last.snr_db - 16.0).abs() < 0.2, "{}", last.snr_db);
        assert_eq!(last.level, QualityLevel::from_snr_db(last.snr_db));
    }

    #[test]
    fn another_band_or_a_reset_starts_the_average_over() {
        let mut smoother = QualitySmoother::default();
        let _ = smoother.smooth(reading(20.0, 0.0), 0.25);
        let other = smoother.smooth(reading(5.0, 1000.0), 0.25);
        assert!((other.snr_db - 5.0).abs() < 0.01, "{}", other.snr_db);
        smoother.reset();
        let after = smoother.smooth(reading(12.0, 1000.0), 0.25);
        assert!((after.snr_db - 12.0).abs() < 0.01, "{}", after.snr_db);
    }

    /// Deterministic uniform numbers in (0, 1).
    fn uniform(seed: &mut u64) -> f64 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        #[allow(clippy::cast_precision_loss)]
        let u = ((*seed >> 11) as f64 + 0.5) / (1_u64 << 53) as f64;
        u
    }

    /// Per-bin noise power of mean `mean`: the mean of `average` exponential variables, the power of
    /// a bin of noise averaged over that many spectra.
    fn noise_bin(seed: &mut u64, mean: f64, average: usize) -> f64 {
        let sum: f64 = (0..average).map(|_| -uniform(seed).ln()).sum();
        #[allow(clippy::cast_precision_loss)]
        let value = mean * sum / average as f64;
        value
    }

    /// A spectrum of noise of total power `sigma2` (so `sigma2·ENBW/N` per bin) averaged over
    /// `average` spectra, plus a flat-topped signal of total power `signal` centered `offset_hz`
    /// from the center of the span and `width_hz` wide (its power spread evenly over its bins).
    fn spectrum(
        sigma2: f64,
        average: usize,
        signal: f64,
        offset_hz: f64,
        width_hz: f64,
        seed: u64,
    ) -> Vec<f32> {
        let mut seed = seed;
        let bin_hz = SPAN / N as f64;
        let mean = sigma2 * ENBW / N as f64;
        let low = offset_hz - width_hz / 2.0;
        let high = offset_hz + width_hz / 2.0;
        let in_signal = |i: usize| {
            let f = (i as f64 - N as f64 / 2.0) * bin_hz;
            f >= low && f < high
        };
        let signal_bins = (0..N).filter(|&i| in_signal(i)).count().max(1);
        let per_bin = signal * ENBW / signal_bins as f64;
        (0..N)
            .map(|i| {
                let mut p = noise_bin(&mut seed, mean, average);
                if in_signal(i) {
                    p += per_bin;
                }
                to_db(p)
            })
            .collect()
    }

    fn band(offset_hz: f64, width_hz: f64) -> QualityBand {
        QualityBand {
            center_hz: CENTER + offset_hz,
            bandwidth_hz: width_hz,
        }
    }

    fn db(x: f64) -> f64 {
        10.0 * x.log10()
    }

    #[test]
    fn snr_and_channel_power_of_a_known_signal_are_within_one_decibel() {
        // Noise of power 1e-4 over the 2.4 MHz span; a 200 kHz signal of power 1e-2 inside a band
        // of 300 kHz. Noise in the band: 1e-4 · 300/2400 = 1.25e-5; SNR = 1e-2 / 1.25e-5 = 29 dB.
        let sigma2 = 1e-4;
        let signal = 1e-2;
        let noise_in_band = sigma2 * 300_000.0 / SPAN;
        let expected_snr = db(signal / noise_in_band);
        let expected_channel = db(signal + noise_in_band);
        for average in [1_usize, 8, 32] {
            let levels = spectrum(sigma2, average, signal, 100_000.0, 200_000.0, 7);
            let q = QualityMeter::new()
                .measure(&levels, CENTER, SPAN, ENBW, band(100_000.0, 300_000.0))
                .unwrap();
            assert!(
                (f64::from(q.snr_db) - expected_snr).abs() < 1.0,
                "average {average}: snr {} vs {expected_snr}",
                q.snr_db
            );
            assert!(
                (f64::from(q.channel_power_dbfs) - expected_channel).abs() < 0.5,
                "average {average}: channel {} vs {expected_channel}",
                q.channel_power_dbfs
            );
            assert_eq!(q.level, QualityLevel::Good);
        }
    }

    #[test]
    fn noise_density_and_noise_power_match_the_noise_of_the_spectrum() {
        let sigma2 = 4e-4;
        let levels = spectrum(sigma2, 16, 1e-3, -300_000.0, 100_000.0, 11);
        let q = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(-300_000.0, 200_000.0))
            .unwrap();
        let density = db(sigma2 / SPAN);
        assert!(
            (f64::from(q.noise_density_dbfs_hz) - density).abs() < 0.3,
            "{} vs {density}",
            q.noise_density_dbfs_hz
        );
        let in_band = db(sigma2 * 200_000.0 / SPAN);
        assert!(
            (f64::from(q.noise_power_dbfs) - in_band).abs() < 0.5,
            "{} vs {in_band}",
            q.noise_power_dbfs
        );
    }

    #[test]
    fn snr_is_right_over_a_range_of_values_and_the_levels_follow() {
        let sigma2 = 1e-4;
        let noise_in_band = sigma2 * 200_000.0 / SPAN;
        for (snr, level) in [
            (0.0, QualityLevel::None),
            (5.0, QualityLevel::Weak),
            (10.0, QualityLevel::Usable),
            (20.0, QualityLevel::Good),
        ] {
            let signal = noise_in_band * 10_f64.powf(snr / 10.0);
            let levels = spectrum(sigma2, 16, signal, 0.0, 100_000.0, 21);
            let q = QualityMeter::new()
                .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 200_000.0))
                .unwrap();
            // A band with no signal reads the noise of its own bins (a fraction of a dB around 0).
            let tolerance = if snr == 0.0 { 1.0 } else { 0.8 };
            assert!(
                (f64::from(q.snr_db) - snr).abs() < tolerance,
                "expected {snr}, measured {}",
                q.snr_db
            );
            assert_eq!(q.level, level, "snr {snr} measured {}", q.snr_db);
        }
    }

    #[test]
    fn a_band_without_signal_reads_no_signal_and_reports_no_bandwidth() {
        let levels = spectrum(1e-4, 8, 0.0, 0.0, 1.0, 3);
        let q = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 200_000.0))
            .unwrap();
        // Noise alone leaves a signal estimate around zero, so the SNR reads far below the
        // thresholds (the sign of the estimate is not meaningful).
        assert!(q.snr_db < WEAK_SNR_DB - 3.0, "{}", q.snr_db);
        assert_eq!(q.level, QualityLevel::None);
        assert_eq!(q.occupied_bandwidth_hz, None);
    }

    #[test]
    fn occupied_bandwidth_is_the_width_of_the_signal() {
        let sigma2 = 1e-4;
        for width in [50_000.0, 150_000.0, 400_000.0] {
            let levels = spectrum(sigma2, 16, 0.1, 50_000.0, width, 5);
            let q = QualityMeter::new()
                .measure(&levels, CENTER, SPAN, ENBW, band(50_000.0, 800_000.0))
                .unwrap();
            let obw = f64::from(q.occupied_bandwidth_hz.expect("a signal is there"));
            let bin = SPAN / N as f64;
            // 99 % of a flat top is 99 % of its width, to within a bin on each edge.
            assert!(
                (obw - 0.99 * width).abs() <= 2.0 * bin,
                "width {width}: occupied {obw}"
            );
        }
    }

    #[test]
    fn the_band_is_cut_to_the_span_and_to_whole_bins() {
        let levels = spectrum(1e-4, 8, 1e-2, 1_100_000.0, 150_000.0, 9);
        // Half of this band lies beyond the upper edge of the span (1.2 MHz).
        let q = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(1_150_000.0, 200_000.0))
            .unwrap();
        let bin = SPAN / N as f64;
        assert!(
            (q.band.bandwidth_hz - 150_000.0).abs() <= bin,
            "{}",
            q.band.bandwidth_hz
        );
        assert!((q.band.bandwidth_hz / bin).fract().abs() < 1e-6);
        assert!(q.band.center_hz + q.band.bandwidth_hz / 2.0 <= CENTER + SPAN / 2.0 + 1.0);
        // Wholly outside, or narrower than three bins: nothing to measure.
        let mut meter = QualityMeter::new();
        assert!(
            meter
                .measure(&levels, CENTER, SPAN, ENBW, band(5_000_000.0, 100_000.0))
                .is_none()
        );
        assert!(
            meter
                .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 2.0 * bin))
                .is_none()
        );
        assert!(
            meter
                .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 0.0))
                .is_none()
        );
    }

    #[test]
    fn a_carrier_outside_the_band_does_not_raise_the_noise() {
        let mut levels = spectrum(1e-4, 8, 1e-2, 0.0, 100_000.0, 13);
        let reference = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 200_000.0))
            .unwrap();
        for level in &mut levels[100..110] {
            *level = -20.0;
        }
        let with_carrier = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(0.0, 200_000.0))
            .unwrap();
        assert!(
            (with_carrier.noise_density_dbfs_hz - reference.noise_density_dbfs_hz).abs() < 0.05
        );
        assert!((with_carrier.snr_db - reference.snr_db).abs() < 0.1);
    }

    #[test]
    fn a_band_covering_the_whole_span_still_finds_the_noise_in_its_own_bins() {
        let levels = spectrum(1e-4, 16, 1e-2, 0.0, 100_000.0, 17);
        let q = QualityMeter::new()
            .measure(&levels, CENTER, SPAN, ENBW, band(0.0, SPAN * 2.0))
            .unwrap();
        let expected = db(1e-2 / 1e-4);
        assert!(
            (f64::from(q.snr_db) - expected).abs() < 1.0,
            "{} vs {expected}",
            q.snr_db
        );
    }

    #[test]
    fn the_indicator_follows_the_documented_thresholds() {
        let cases = [
            (f32::NEG_INFINITY, QualityLevel::None),
            (-5.0, QualityLevel::None),
            (2.99, QualityLevel::None),
            (3.0, QualityLevel::Weak),
            (7.99, QualityLevel::Weak),
            (8.0, QualityLevel::Usable),
            (14.99, QualityLevel::Usable),
            (15.0, QualityLevel::Good),
            (60.0, QualityLevel::Good),
        ];
        for (snr, level) in cases {
            assert_eq!(QualityLevel::from_snr_db(snr), level, "{snr}");
        }
        assert_eq!(QualityLevel::from_snr_db(f32::NAN), QualityLevel::None);
        for level in [
            QualityLevel::None,
            QualityLevel::Weak,
            QualityLevel::Usable,
            QualityLevel::Good,
        ] {
            assert_eq!(QualityLevel::from_code(level.code()), Some(level));
        }
        assert_eq!(QualityLevel::from_code(9), None);
        assert!(QualityLevel::Good > QualityLevel::Usable);
    }

    #[test]
    fn a_band_is_validated() {
        assert!(band(0.0, 1.0).validate().is_ok());
        for bad in [
            QualityBand {
                center_hz: f64::NAN,
                bandwidth_hz: 1.0,
            },
            QualityBand {
                center_hz: -1.0,
                bandwidth_hz: 1.0,
            },
            QualityBand {
                center_hz: 1.0,
                bandwidth_hz: 0.0,
            },
            QualityBand {
                center_hz: 1.0,
                bandwidth_hz: f64::INFINITY,
            },
        ] {
            assert!(bad.validate().is_err(), "{bad:?}");
        }
    }
}
