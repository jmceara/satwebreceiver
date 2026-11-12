// SPDX-License-Identifier: GPL-3.0-or-later

//! Signal generator of the simulated driver: complex tones from phase-accumulator oscillators, a
//! seeded Gaussian noise floor and an optional sweep, deterministic for a given seed.
//!
//! Levels are in dBFS (decibels relative to a full-scale complex sample of magnitude 1) at a gain
//! of 0 dB; the gain of the device adds to every level. Each component is clipped at full scale,
//! so an excessive gain clips. A tone is present only while it lies inside the passband, the open
//! interval `(-rate / 2, rate / 2)` around the center frequency.
//!
//! The generator writes into the caller's buffer and never allocates after construction.

use std::f64::consts::TAU;
use std::time::Duration;

use swr_core::{Cf32, Cs16, Cu8};

use crate::contract::{Hertz, SampleBuffer};

/// A complex tone at an absolute radio frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Radio frequency of the tone.
    pub frequency: Hertz,
    /// Level in dBFS at a gain of 0 dB.
    pub level_dbfs: f32,
}

/// A repeating linear sweep of every tone: from `-span / 2` to `+span / 2` around its frequency,
/// once per `period`, then back to the start (sawtooth).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    /// Total excursion.
    pub span: Hertz,
    /// Duration of one sweep; a zero period disables the sweep.
    pub period: Duration,
}

/// What a simulated unit transmits into its own receiver.
#[derive(Clone, Debug, PartialEq)]
pub struct SignalConfig {
    /// Tones.
    pub tones: Vec<Tone>,
    /// Total noise power per complex sample in dBFS at a gain of 0 dB; `None` for no noise.
    pub noise_dbfs: Option<f32>,
    /// Seed of the noise source; the same seed and settings give the same samples.
    pub seed: u64,
    /// Optional sweep of the tones.
    pub sweep: Option<Sweep>,
}

impl Default for SignalConfig {
    /// No tone, a noise floor at -60 dBFS, seed 1, no sweep.
    fn default() -> Self {
        Self {
            tones: Vec::new(),
            noise_dbfs: Some(-60.0),
            seed: 1,
            sweep: None,
        }
    }
}

/// Settings of the device that the generator follows, read once per block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Tuning {
    /// Effective center frequency in hertz (after frequency correction).
    pub center_hz: f64,
    /// Gain in decibels added to every level.
    pub gain_db: f32,
    /// Whether the noise floor is generated.
    pub noise: bool,
}

/// `SplitMix64`: a small, fast, well-distributed 64-bit generator; written here to avoid a
/// dependency (`docs/development/standards.md#dependencies`).
#[derive(Clone, Debug)]
struct SplitMix64(u64);

impl SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `(0, 1]`, 53 significant bits.
    #[allow(clippy::cast_precision_loss)] // 53-bit integers are exact in f64
    fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) + 1) as f64 / (1_u64 << 53) as f64
    }

    /// Two independent standard normal values (Box–Muller).
    fn normal_pair(&mut self) -> (f64, f64) {
        let radius = (-2.0 * self.unit().ln()).sqrt();
        let (sin, cos) = (TAU * self.unit()).sin_cos();
        (radius * cos, radius * sin)
    }
}

#[derive(Clone, Debug)]
struct Oscillator {
    frequency_hz: f64,
    level_dbfs: f32,
    phase: f64,
    /// Linear amplitude for the current block.
    amplitude: f64,
}

/// The generator of one stream.
#[derive(Clone, Debug)]
pub(crate) struct Generator {
    oscillators: Vec<Oscillator>,
    noise_dbfs: Option<f32>,
    rng: SplitMix64,
    rate: f64,
    /// Sweep span in hertz and period in samples.
    sweep: Option<(f64, f64)>,
    /// Samples generated or skipped since the start.
    index: u64,
}

fn decibels_to_amplitude(db: f64) -> f64 {
    10_f64.powf(db / 20.0)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // rounded and clamped first
fn to_cu8(x: f32) -> u8 {
    (x * 127.5 + 127.5).round().clamp(0.0, 255.0) as u8
}

#[allow(clippy::cast_possible_truncation)] // rounded and clamped first
fn to_cs16(x: f32) -> i16 {
    (x * 32_768.0).round().clamp(-32_768.0, 32_767.0) as i16
}

impl Generator {
    /// A generator for a stream at `rate` samples per second. Allocates its oscillators once.
    #[allow(clippy::cast_precision_loss)] // rates and frequencies are far below 2^53
    pub(crate) fn new(signal: &SignalConfig, rate: u64) -> Self {
        let rate = rate.max(1) as f64;
        let sweep = signal
            .sweep
            .filter(|s| !s.period.is_zero() && s.span.0 > 0)
            .map(|s| (s.span.0 as f64, s.period.as_secs_f64() * rate));
        Self {
            oscillators: signal
                .tones
                .iter()
                .map(|t| Oscillator {
                    frequency_hz: t.frequency.0 as f64,
                    level_dbfs: t.level_dbfs,
                    phase: 0.0,
                    amplitude: 0.0,
                })
                .collect(),
            noise_dbfs: signal.noise_dbfs,
            rng: SplitMix64(signal.seed),
            rate,
            sweep,
            index: 0,
        }
    }

    /// Frequency shift of the sweep at the current sample.
    #[allow(clippy::cast_precision_loss)] // the index is far below 2^53 in any real run
    fn sweep_shift(&self) -> f64 {
        self.sweep.map_or(0.0, |(span, period)| {
            span * ((self.index as f64 / period).fract() - 0.5)
        })
    }

    fn prepare(&mut self, tuning: Tuning) -> f64 {
        for osc in &mut self.oscillators {
            osc.amplitude = decibels_to_amplitude(f64::from(osc.level_dbfs + tuning.gain_db));
        }
        match self.noise_dbfs {
            Some(dbfs) if tuning.noise => {
                // Total power P split equally between I and Q: sigma = sqrt(P / 2).
                (10_f64.powf(f64::from(dbfs + tuning.gain_db) / 10.0) / 2.0).sqrt()
            }
            _ => 0.0,
        }
    }

    /// The next sample, unclipped.
    fn next(&mut self, center_hz: f64, sigma: f64) -> (f64, f64) {
        let shift = self.sweep_shift();
        let half = self.rate / 2.0;
        let (mut i, mut q) = (0.0, 0.0);
        for osc in &mut self.oscillators {
            let offset = osc.frequency_hz + shift - center_hz;
            if offset.abs() < half {
                let (sin, cos) = osc.phase.sin_cos();
                i += osc.amplitude * cos;
                q += osc.amplitude * sin;
            }
            osc.phase = (osc.phase + TAU * offset / self.rate).rem_euclid(TAU);
        }
        if sigma > 0.0 {
            let (ni, nq) = self.rng.normal_pair();
            i += sigma * ni;
            q += sigma * nq;
        }
        self.index += 1;
        (i, q)
    }

    /// Writes `count` samples at the start of `buffer` (which holds at least `count`).
    #[allow(clippy::cast_possible_truncation)] // f64 to f32 is the intended precision
    pub(crate) fn fill(&mut self, tuning: Tuning, buffer: SampleBuffer<'_>, count: usize) {
        let sigma = self.prepare(tuning);
        let sample = |g: &mut Self| {
            let (i, q) = g.next(tuning.center_hz, sigma);
            ((i as f32).clamp(-1.0, 1.0), (q as f32).clamp(-1.0, 1.0))
        };
        match buffer {
            SampleBuffer::Cu8(out) => {
                for s in out.iter_mut().take(count) {
                    let (i, q) = sample(self);
                    *s = Cu8 {
                        i: to_cu8(i),
                        q: to_cu8(q),
                    };
                }
            }
            SampleBuffer::Cs16(out) => {
                for s in out.iter_mut().take(count) {
                    let (i, q) = sample(self);
                    *s = Cs16 {
                        i: to_cs16(i),
                        q: to_cs16(q),
                    };
                }
            }
            SampleBuffer::Cf32(out) => {
                for s in out.iter_mut().take(count) {
                    let (i, q) = sample(self);
                    *s = Cf32::new(i, q);
                }
            }
        }
    }

    /// Skips `count` samples (lost samples): oscillator phases and the sweep advance as if the
    /// samples had been generated; the noise source does not.
    #[allow(clippy::cast_precision_loss)] // counts are far below 2^53
    pub(crate) fn skip(&mut self, tuning: Tuning, count: u64) {
        let shift = self.sweep_shift();
        for osc in &mut self.oscillators {
            let offset = osc.frequency_hz + shift - tuning.center_hz;
            let advance = (TAU * offset / self.rate) * count as f64;
            osc.phase = (osc.phase + advance.rem_euclid(TAU)).rem_euclid(TAU);
        }
        self.index = self.index.saturating_add(count);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::cast_precision_loss, clippy::float_cmp)] // clipping is exact

    use super::*;

    const RATE: u64 = 1_000_000;
    const CENTER: u64 = 100_000_000;

    fn tuning(gain_db: f32) -> Tuning {
        Tuning {
            center_hz: CENTER as f64,
            gain_db,
            noise: true,
        }
    }

    fn generate(signal: &SignalConfig, gain_db: f32, n: usize) -> Vec<Cf32> {
        let mut generator = Generator::new(signal, RATE);
        let mut out = vec![Cf32::default(); n];
        generator.fill(tuning(gain_db), SampleBuffer::from(&mut out[..]), n);
        out
    }

    /// Magnitude of the single-bin discrete Fourier transform at `offset_hz`, normalized so
    /// that a tone of amplitude A at that frequency gives A.
    fn dft_magnitude(samples: &[Cf32], offset_hz: f64) -> f64 {
        let (mut re, mut im) = (0.0, 0.0);
        for (n, s) in samples.iter().enumerate() {
            let angle = -TAU * offset_hz * n as f64 / RATE as f64;
            let (sin, cos) = angle.sin_cos();
            re += f64::from(s.re) * cos - f64::from(s.im) * sin;
            im += f64::from(s.re) * sin + f64::from(s.im) * cos;
        }
        (re * re + im * im).sqrt() / samples.len() as f64
    }

    fn tone(offset: i64, level_dbfs: f32) -> Tone {
        Tone {
            frequency: Hertz(CENTER.checked_add_signed(offset).unwrap()),
            level_dbfs,
        }
    }

    #[test]
    fn a_tone_appears_at_its_offset_with_its_level() {
        let signal = SignalConfig {
            tones: vec![tone(125_000, -20.0)],
            noise_dbfs: None,
            ..SignalConfig::default()
        };
        let samples = generate(&signal, 0.0, 8_000);
        let expected = decibels_to_amplitude(-20.0);
        let at_tone = dft_magnitude(&samples, 125_000.0);
        assert!((at_tone - expected).abs() < expected * 0.01, "{at_tone}");
        assert!(dft_magnitude(&samples, -125_000.0) < expected * 0.01);
        assert!(dft_magnitude(&samples, 250_000.0) < expected * 0.01);
    }

    #[test]
    fn gain_raises_the_level_and_tuning_moves_the_tone() {
        let signal = SignalConfig {
            tones: vec![tone(125_000, -40.0)],
            noise_dbfs: None,
            ..SignalConfig::default()
        };
        let samples = generate(&signal, 20.0, 8_000);
        let expected = decibels_to_amplitude(-20.0);
        assert!((dft_magnitude(&samples, 125_000.0) - expected).abs() < expected * 0.01);

        // Tuning 50 kHz up moves the tone 50 kHz down in baseband.
        let mut generator = Generator::new(&signal, RATE);
        let mut out = vec![Cf32::default(); 8_000];
        let moved = Tuning {
            center_hz: (CENTER + 50_000) as f64,
            ..tuning(0.0)
        };
        generator.fill(moved, SampleBuffer::from(&mut out[..]), 8_000);
        let level = decibels_to_amplitude(-40.0);
        assert!((dft_magnitude(&out, 75_000.0) - level).abs() < level * 0.01);
    }

    #[test]
    fn a_tone_outside_the_passband_is_absent() {
        let signal = SignalConfig {
            tones: vec![tone(600_000, 0.0)],
            noise_dbfs: None,
            ..SignalConfig::default()
        };
        let samples = generate(&signal, 0.0, 1_000);
        assert!(samples.iter().all(|s| s.re == 0.0 && s.im == 0.0));
    }

    #[test]
    fn noise_power_matches_the_floor() {
        let signal = SignalConfig {
            noise_dbfs: Some(-30.0),
            seed: 7,
            ..SignalConfig::default()
        };
        let samples = generate(&signal, 0.0, 100_000);
        let power = samples
            .iter()
            .map(|s| f64::from(s.re).powi(2) + f64::from(s.im).powi(2))
            .sum::<f64>()
            / samples.len() as f64;
        let db = 10.0 * power.log10();
        assert!((db + 30.0).abs() < 0.2, "{db} dBFS");
    }

    #[test]
    fn the_same_seed_gives_the_same_samples_whatever_the_block_size() {
        let signal = SignalConfig {
            tones: vec![tone(10_000, -10.0)],
            noise_dbfs: Some(-20.0),
            seed: 42,
            sweep: Some(Sweep {
                span: Hertz(100_000),
                period: Duration::from_millis(1),
            }),
        };
        let whole = generate(&signal, 0.0, 3_000);
        let mut generator = Generator::new(&signal, RATE);
        let mut parts = vec![Cf32::default(); 3_000];
        for chunk in parts.chunks_mut(700) {
            let n = chunk.len();
            generator.fill(tuning(0.0), SampleBuffer::from(chunk), n);
        }
        assert_eq!(whole, parts);
        let other = generate(
            &SignalConfig {
                seed: 43,
                ..signal.clone()
            },
            0.0,
            3_000,
        );
        assert_ne!(whole, other);
    }

    #[test]
    fn excessive_gain_clips_at_full_scale_in_every_format() {
        let signal = SignalConfig {
            tones: vec![tone(1_000, -6.0)],
            noise_dbfs: None,
            ..SignalConfig::default()
        };
        let clipped = generate(&signal, 30.0, 2_000);
        assert!(
            clipped
                .iter()
                .all(|s| s.re.abs() <= 1.0 && s.im.abs() <= 1.0)
        );
        assert!(clipped.iter().any(|s| s.re == 1.0));
        assert!(clipped.iter().any(|s| s.im == -1.0));

        let mut generator = Generator::new(&signal, RATE);
        let mut cu8 = vec![Cu8::default(); 2_000];
        generator.fill(tuning(30.0), SampleBuffer::from(&mut cu8[..]), 2_000);
        assert!(cu8.iter().any(|s| s.i == 255) && cu8.iter().any(|s| s.i == 0));
        let mut generator = Generator::new(&signal, RATE);
        let mut cs16 = vec![Cs16::default(); 2_000];
        generator.fill(tuning(30.0), SampleBuffer::from(&mut cs16[..]), 2_000);
        assert!(cs16.iter().any(|s| s.i == i16::MAX) && cs16.iter().any(|s| s.i == i16::MIN));
    }

    #[test]
    fn the_sweep_moves_the_tone_across_its_span() {
        let signal = SignalConfig {
            tones: vec![tone(0, -10.0)],
            noise_dbfs: None,
            seed: 1,
            sweep: Some(Sweep {
                span: Hertz(200_000),
                period: Duration::from_millis(10),
            }),
        };
        // 10 000 samples per sweep, from -100 kHz to +100 kHz around the center.
        let samples = generate(&signal, 0.0, 12_000);
        // Instantaneous frequency from the phase step between two samples.
        let frequency_at = |n: usize| {
            let (a, b) = (samples[n], samples[n + 1]);
            let re = f64::from(b.re) * f64::from(a.re) + f64::from(b.im) * f64::from(a.im);
            let im = f64::from(b.im) * f64::from(a.re) - f64::from(b.re) * f64::from(a.im);
            im.atan2(re) * RATE as f64 / TAU
        };
        for (n, expected) in [
            (0, -100_000.0),
            (2_500, -50_000.0),
            (5_000, 0.0),
            (7_500, 50_000.0),
            (10_000, -100_000.0),
        ] {
            let found = frequency_at(n);
            assert!((found - expected).abs() < 100.0, "{n}: {found} Hz");
        }
    }

    #[test]
    fn skipping_keeps_the_oscillator_phase() {
        let signal = SignalConfig {
            tones: vec![tone(12_345, -3.0)],
            noise_dbfs: None,
            ..SignalConfig::default()
        };
        let whole = generate(&signal, 0.0, 1_500);
        let mut generator = Generator::new(&signal, RATE);
        generator.skip(tuning(0.0), 1_000);
        let mut rest = vec![Cf32::default(); 500];
        generator.fill(tuning(0.0), SampleBuffer::from(&mut rest[..]), 500);
        for (a, b) in whole[1_000..].iter().zip(&rest) {
            assert!((a.re - b.re).abs() < 1e-4 && (a.im - b.im).abs() < 1e-4);
        }
    }

    #[test]
    fn format_conversion_maps_full_scale() {
        assert_eq!(to_cu8(-1.0), 0);
        assert_eq!(to_cu8(1.0), 255);
        assert_eq!(to_cs16(-1.0), i16::MIN);
        assert_eq!(to_cs16(1.0), i16::MAX);
        assert_eq!(to_cs16(0.0), 0);
    }
}
