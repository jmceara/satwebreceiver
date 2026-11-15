// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the NCO mixer: a tone moved to 0 Hz (FFT check), continuity across blocks, offset change
//! at a block boundary, long-run phase, quantization and validation.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use super::*;
use crate::fft::{FftConfig, FftEngine, FftLimits, Window};

fn tone(amplitude: f64, frequency: f64, sample_rate: f64, len: usize) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let phase = TAU * frequency * n as f64 / sample_rate;
            Cf32::new(
                (amplitude * phase.cos()) as f32,
                (amplitude * phase.sin()) as f32,
            )
        })
        .collect()
}

fn max_error(a: &[Cf32], b: &[Cf32]) -> f32 {
    a.iter()
        .zip(b)
        .map(|(x, y)| ((x.re - y.re).powi(2) + (x.im - y.im).powi(2)).sqrt())
        .fold(0.0, f32::max)
}

/// Index and level (dBFS) of the strongest bin of a 4096-bin Blackman-Harris spectrum.
fn strongest(signal: &[Cf32], sample_rate: f64) -> (usize, f32) {
    let mut fft = FftEngine::new(
        FftConfig {
            size: 4096,
            window: Window::BlackmanHarris,
            overlap: 0.0,
            sample_rate: sample_rate as u64,
            frames_per_second: 1,
        },
        &FftLimits {
            max_size: 65_536,
            max_frames_per_second: 60,
        },
    )
    .unwrap();
    let mut found = (0, f32::MIN);
    fft.process(&signal[..4096], |s| {
        for (i, &db) in s.dbfs.iter().enumerate() {
            if db > found.1 {
                found = (i, db);
            }
        }
    });
    found
}

#[test]
fn a_tone_at_an_offset_is_moved_to_zero_hertz() {
    let fs = 3_000_000.0;
    for offset in [250_000.0, -731_445.0, 1_000.0, 1_499_000.0] {
        let input = tone(0.5, offset, fs, 8192);
        let before = strongest(&input, fs);
        assert_ne!(before.0, 2048, "{offset}");
        let mut mixer = Mixer::centering(fs, offset).unwrap();
        let mut output = vec![Cf32::default(); input.len()];
        mixer.process_into(&input, &mut output).unwrap();
        let (index, level) = strongest(&output, fs);
        assert_eq!(index, 2048, "{offset}: DC is the center bin");
        // A centered tone of amplitude 0.5 reads −6.02 dBFS.
        assert!(
            (f64::from(level) + 6.0206).abs() < 0.01,
            "{offset}: {level}"
        );
        // Matches the exact result sample by sample.
        let exact = tone(0.5, 0.0, fs, input.len());
        assert!(max_error(&output, &exact) < 2e-6, "{offset}");
    }
}

#[test]
fn the_output_is_continuous_across_blocks_of_any_size() {
    let fs = 2_500_000.0;
    let input = tone(1.0, 123_456.7, fs, 20_000);
    let mut whole = Mixer::new(fs, -123_456.7).unwrap();
    let mut reference = input.clone();
    whole.process(&mut reference);
    for block in [1, 3, 255, 256, 257, 1000, 4096] {
        let mut mixer = Mixer::new(fs, -123_456.7).unwrap();
        let mut output = vec![Cf32::default(); input.len()];
        for (src, dst) in input.chunks(block).zip(output.chunks_mut(block)) {
            mixer.process_into(src, dst).unwrap();
        }
        assert!(max_error(&output, &reference) < 2e-6, "blocks of {block}");
    }
    // The tone is now DC: every sample near 1 + 0j.
    assert!(
        reference
            .iter()
            .all(|x| (x.re - 1.0).abs() < 1e-5 && x.im.abs() < 1e-5)
    );
}

#[test]
fn a_shift_change_at_a_block_boundary_keeps_the_phase() {
    let fs = 1_000_000.0;
    let (a, b) = (10_000.0, -37_000.0);
    let mut mixer = Mixer::new(fs, a).unwrap();
    let mut first = vec![Cf32::new(1.0, 0.0); 1000];
    mixer.process(&mut first);
    mixer.set_shift(b).unwrap();
    assert!((mixer.shift_hz() - b).abs() < f64::EPSILON);
    let mut second = vec![Cf32::new(1.0, 0.0); 1000];
    mixer.process(&mut second);
    // Exact phase: a·n/fs for the first block, then continuing at b.
    for (n, x) in first.iter().chain(&second).enumerate() {
        let turns = if n < 1000 {
            a * n as f64 / fs
        } else {
            a * 1000.0 / fs + b * (n - 1000) as f64 / fs
        };
        let expected = Cf32::new((TAU * turns).cos() as f32, (TAU * turns).sin() as f32);
        assert!(max_error(&[*x], &[expected]) < 2e-6, "sample {n}");
    }
}

#[test]
fn the_phase_does_not_drift_over_a_long_run() {
    let fs = 10_000_000.0;
    let shift = 1_234_567.0;
    let mut mixer = Mixer::new(fs, shift).unwrap();
    let mut block = vec![Cf32::new(1.0, 0.0); 65_536];
    let blocks = 512u64; // 33.5 M samples, 3.4 s of signal
    for _ in 0..blocks {
        block.fill(Cf32::new(1.0, 0.0));
        mixer.process(&mut block);
    }
    let samples = blocks * 65_536;
    // Exact phase from integer arithmetic: shift/fs = 1234567/10^7 turns per sample.
    let numerator = (1_234_567u128 * u128::from(samples)) % 10_000_000;
    let exact_turns = numerator as f64 / 1e7;
    // The accumulation itself is exact: the phase is the increment times the sample count, modulo
    // one turn, with no rounding.
    assert_eq!(mixer.phase, mixer.increment.wrapping_mul(samples));
    // The only deviation from the ideal phase comes from setting shift/fs in double precision
    // (relative error ~1e-16): below 1e-9 turns after 33.5 M samples.
    let error = (mixer.phase_turns() - exact_turns).abs();
    assert!(error.min(1.0 - error) < 1e-9, "phase error {error} turns");
    let last = block[65_535];
    let turns = (exact_turns - shift / fs).rem_euclid(1.0);
    let expected = Cf32::new((TAU * turns).cos() as f32, (TAU * turns).sin() as f32);
    assert!(max_error(&[last], &[expected]) < 2e-6);
}

#[test]
fn quantization_is_below_a_micro_hertz() {
    for shift in [0.0, 1.0, -1.0, 999_999.5, -1_500_000.0, 1_500_000.0] {
        let mixer = Mixer::new(3_000_000.0, shift).unwrap();
        let applied = mixer.applied_shift_hz();
        // ±fs/2 are the same frequency.
        let error = (applied - shift)
            .abs()
            .min((applied.abs() - shift.abs()).abs());
        assert!(error < 1e-6, "{shift} → {applied}");
    }
}

#[test]
fn invalid_parameters_are_refused_and_the_mixer_is_unchanged() {
    assert!(Mixer::new(0.0, 0.0).is_err());
    assert!(Mixer::new(f64::NAN, 0.0).is_err());
    assert!(Mixer::new(1e6, 600_000.0).is_err());
    let mut mixer = Mixer::new(1e6, 1000.0).unwrap();
    assert_eq!(
        mixer.set_shift(f64::INFINITY),
        Err(DspError::InvalidParameter {
            block: "mixer",
            parameter: "shift_hz"
        })
    );
    assert!((mixer.shift_hz() - 1000.0).abs() < f64::EPSILON);
    let mut short = [Cf32::default(); 3];
    let before = mixer.phase_turns();
    assert!(matches!(
        mixer.process_into(&[Cf32::default(); 4], &mut short),
        Err(DspError::DestinationTooSmall {
            needed: 4,
            available: 3
        })
    ));
    assert!((mixer.phase_turns() - before).abs() < f64::EPSILON);
    mixer.process(&mut short);
    assert!(mixer.phase_turns() > 0.0);
    mixer.reset();
    assert!(mixer.phase_turns().abs() < f64::EPSILON);
}

#[test]
fn a_zero_shift_passes_the_samples_unchanged_until_a_phase_is_accumulated() {
    let input = tone(0.5, 12_345.0, 3e6, 4_000);
    let mut mixer = Mixer::new(3e6, 0.0).unwrap();
    let mut out = vec![Cf32::default(); input.len()];
    mixer.process_into(&input, &mut out).unwrap();
    assert_eq!(out, input);
    let mut in_place = input.clone();
    mixer.process(&mut in_place);
    assert_eq!(in_place, input);
    // After a shift, a return to 0 Hz keeps the accumulated phase: a constant rotation.
    mixer.set_shift(1_000.0).unwrap();
    mixer
        .process_into(&input[..1_001], &mut out[..1_001])
        .unwrap();
    mixer.set_shift(0.0).unwrap();
    mixer.process_into(&input, &mut out).unwrap();
    assert_ne!(out, input);
    for (y, x) in out.iter().zip(&input) {
        let (ny, nx) = (y.re.hypot(y.im), x.re.hypot(x.im));
        assert!((ny - nx).abs() < 1e-6);
    }
}
