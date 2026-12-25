// SPDX-License-Identifier: GPL-3.0-or-later

//! Unit tests of the FFT engine: tone level and bin, noise floor per window, DC centering, output
//! rate decimation, independence from the input block size, validation and plan reuse.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::f64::consts::TAU;

use super::*;

const LIMITS: FftLimits = FftLimits {
    max_size: 65_536,
    max_frames_per_second: 60,
};

fn config(size: usize, window: Window) -> FftConfig {
    FftConfig {
        size,
        window,
        overlap: 0.0,
        sample_rate: 1_000_000,
        frames_per_second: 10,
    }
}

/// Complex tone `A·e^{j2π·bin·n/N}` (bin may be negative or fractional).
fn tone(amplitude: f64, bin: f64, size: usize, len: usize) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let phase = TAU * bin * n as f64 / size as f64;
            Cf32::new(
                (amplitude * phase.cos()) as f32,
                (amplitude * phase.sin()) as f32,
            )
        })
        .collect()
}

/// Deterministic complex Gaussian noise of total power `power` (xorshift64 and Box-Muller).
fn noise(power: f64, len: usize, seed: u64) -> Vec<Cf32> {
    let mut state = seed.max(1);
    let mut uniform = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        ((state >> 11) as f64 + 0.5) / (1u64 << 53) as f64
    };
    let sigma = (power / 2.0).sqrt();
    (0..len)
        .map(|_| {
            let radius = (-2.0 * uniform().ln()).sqrt() * sigma;
            let angle = TAU * uniform();
            Cf32::new((radius * angle.cos()) as f32, (radius * angle.sin()) as f32)
        })
        .collect()
}

/// Every spectrum of `input` fed at once, as (sequence, end sample, power).
fn spectra(engine: &mut FftEngine, input: &[Cf32]) -> Vec<(u64, u64, Vec<f32>)> {
    let mut out = Vec::new();
    engine.process(input, |s| {
        out.push((s.sequence, s.end_sample, s.power.to_vec()));
    });
    out
}

fn peak(power: &[f32]) -> usize {
    power
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i)
}

#[test]
fn a_bin_centered_tone_lands_in_its_bin_at_its_level_with_every_window() {
    let size = 1024;
    for window in Window::ALL {
        for (amplitude, bin) in [(1.0, 100.0), (0.5, -37.0), (0.01, 511.0)] {
            let mut engine = FftEngine::new(config(size, window), &LIMITS).unwrap();
            let mut level = None;
            engine.process(&tone(amplitude, bin, size, size), |s| {
                let index = peak(s.power);
                assert_eq!(index as f64, bin + (size / 2) as f64, "{window:?}");
                level = Some(s.dbfs[index]);
                let expected_hz = bin * 1_000_000.0 / size as f64;
                assert!((s.offset_hz(index) - expected_hz).abs() < 1e-6);
            });
            let expected = 20.0 * amplitude.log10();
            let level = f64::from(level.unwrap());
            assert!(
                (level - expected).abs() < 0.01,
                "{window:?} A={amplitude}: {level} dBFS, expected {expected}"
            );
        }
    }
}

#[test]
fn the_rectangular_window_has_no_leakage_for_a_bin_centered_tone() {
    let size = 256;
    let mut engine = FftEngine::new(config(size, Window::Rectangular), &LIMITS).unwrap();
    engine.process(&tone(1.0, 20.0, size, size), |s| {
        for (index, &db) in s.dbfs.iter().enumerate() {
            if index != 20 + size / 2 {
                assert!(db < -100.0, "bin {index}: {db} dBFS");
            }
        }
    });
}

#[test]
fn the_white_noise_floor_matches_the_theory_for_each_window() {
    let size = 512;
    let frames = 400;
    let power = 0.01;
    let input = noise(power, size * frames, 0x5EED);
    for window in Window::ALL {
        let mut engine = FftEngine::new(
            FftConfig {
                sample_rate: size as u64,
                frames_per_second: 1,
                ..config(size, window)
            },
            &LIMITS,
        )
        .unwrap();
        let mut sum = 0.0f64;
        let mut count = 0usize;
        engine.process(&input, |s| {
            sum += s.power.iter().map(|&p| f64::from(p)).sum::<f64>();
            count += s.power.len();
        });
        assert_eq!(count, size * frames);
        let measured = sum / count as f64;
        let theory = power * window.enbw_bins() / size as f64;
        let error_db = 10.0 * (measured / theory).log10();
        assert!(
            error_db.abs() < 0.1,
            "{window:?}: {measured:e} vs {theory:e} ({error_db:.3} dB)"
        );
    }
}

#[test]
fn dc_is_centered_and_negative_frequencies_come_first() {
    let size = 64;
    let mut engine = FftEngine::new(config(size, Window::Hann), &LIMITS).unwrap();
    let dc = vec![Cf32::new(0.25, 0.0); size];
    let frames = spectra(&mut engine, &dc);
    assert_eq!(peak(&frames[0].2), size / 2);
    let mut engine = FftEngine::new(config(size, Window::Hann), &LIMITS).unwrap();
    let frames = spectra(&mut engine, &tone(1.0, -16.0, size, size));
    assert_eq!(peak(&frames[0].2), size / 4);
    let mut engine = FftEngine::new(config(size, Window::Hann), &LIMITS).unwrap();
    let frames = spectra(&mut engine, &tone(1.0, 31.0, size, size));
    assert_eq!(peak(&frames[0].2), size - 1);
    // The Nyquist bin (−fs/2) is the first index.
    let mut engine = FftEngine::new(config(size, Window::Hann), &LIMITS).unwrap();
    let frames = spectra(&mut engine, &tone(1.0, 32.0, size, size));
    assert_eq!(peak(&frames[0].2), 0);
}

#[test]
fn spectra_are_produced_at_the_configured_rate_not_per_block() {
    let mut engine = FftEngine::new(
        FftConfig {
            size: 1024,
            window: Window::Hann,
            overlap: 0.5,
            sample_rate: 1_000_000,
            frames_per_second: 10,
        },
        &LIMITS,
    )
    .unwrap();
    assert_eq!(engine.stride(), 100_000);
    assert!((engine.effective_frames_per_second() - 10.0).abs() < 1e-9);
    let block = vec![Cf32::default(); 4096];
    let mut ends = Vec::new();
    let mut calls = 0;
    for _ in 0..244 {
        // 244 blocks of 4096 = 999 424 samples: just under one second.
        calls += 1;
        engine.process(&block, |s| ends.push((s.sequence, s.end_sample)));
    }
    assert_eq!(calls, 244);
    let expected: Vec<(u64, u64)> = (0..10).map(|k| (k, 1024 + k * 100_000)).collect();
    assert_eq!(ends, expected);
}

#[test]
fn the_overlap_bounds_the_frame_rate_of_large_frames() {
    let wide = FftConfig {
        size: 65_536,
        window: Window::BlackmanHarris,
        overlap: 0.5,
        sample_rate: 1_000_000,
        frames_per_second: 60,
    };
    assert_eq!(wide.stride(), 32_768);
    let none = FftConfig {
        overlap: 0.0,
        ..wide
    };
    assert_eq!(none.stride(), 65_536);
    let most = FftConfig {
        overlap: MAX_OVERLAP,
        sample_rate: 100_000,
        ..wide
    };
    assert_eq!(most.stride(), 65_536 - 58_982);
    // Low rate: the rate interval wins, rounded up.
    let slow = FftConfig {
        size: 1024,
        sample_rate: 2_500_000,
        frames_per_second: 3,
        ..wide
    };
    assert_eq!(slow.stride(), 833_334);
}

#[test]
fn the_output_does_not_depend_on_how_the_input_is_split() {
    let size = 256;
    let cfg = FftConfig {
        size,
        window: Window::Hann,
        overlap: 0.75,
        sample_rate: 10_000,
        frames_per_second: 60,
    };
    let input = noise(0.5, 20_000, 7);
    let mut whole = FftEngine::new(cfg, &LIMITS).unwrap();
    let reference = spectra(&mut whole, &input);
    assert_eq!(reference.len(), (20_000 - size) / cfg.stride() + 1);
    for chunk in [1, 7, 100, 255, 256, 257, 5000] {
        let mut engine = FftEngine::new(cfg, &LIMITS).unwrap();
        let mut got = Vec::new();
        for piece in input.chunks(chunk) {
            got.extend(spectra(&mut engine, piece));
        }
        assert_eq!(got, reference, "chunks of {chunk}");
    }
}

#[test]
fn native_samples_give_the_spectra_of_the_converted_ones() {
    use swr_core::{Cs16, Cu8};
    fn check<S: ToCf32>(native: &[S], cfg: FftConfig) {
        let mut converted = vec![Cf32::default(); native.len()];
        S::convert(native, &mut converted).unwrap();
        let mut engine = FftEngine::new(cfg, &LIMITS).unwrap();
        let reference = spectra(&mut engine, &converted);
        assert!(reference.len() > 3, "{} spectra", reference.len());
        for chunk in [1, 200, 256, 257, 5000] {
            let mut engine = FftEngine::new(cfg, &LIMITS).unwrap();
            let mut got = Vec::new();
            for piece in native.chunks(chunk) {
                engine.process(piece, |s| {
                    got.push((s.sequence, s.end_sample, s.power.to_vec()));
                });
            }
            assert_eq!(got, reference, "chunks of {chunk}");
        }
    }
    // Sparse frames (most samples are skipped) and overlapping ones.
    for (sample_rate, overlap) in [(100_000, 0.0), (10_000, 0.75)] {
        let cfg = FftConfig {
            size: 256,
            window: Window::Hann,
            overlap,
            sample_rate,
            frames_per_second: 20,
        };
        #[allow(clippy::cast_possible_truncation)]
        let cs16: Vec<Cs16> = (0..20_000_u32)
            .map(|n| Cs16 {
                i: (n.wrapping_mul(7919) as u16).cast_signed(),
                q: (n.wrapping_mul(104_729) as u16).cast_signed(),
            })
            .collect();
        #[allow(clippy::cast_possible_truncation)]
        let cu8: Vec<Cu8> = (0..20_000_u32)
            .map(|n| Cu8 {
                i: n.wrapping_mul(7919) as u8,
                q: n.wrapping_mul(1_047) as u8,
            })
            .collect();
        check(&cs16, cfg);
        check(&cu8, cfg);
    }
}

#[test]
fn nothing_is_produced_before_a_full_frame() {
    let mut engine = FftEngine::new(config(1024, Window::Hann), &LIMITS).unwrap();
    assert_eq!(engine.process(&vec![Cf32::default(); 1023], |_| {}), 0);
    assert_eq!(engine.process(&[Cf32::default()], |_| {}), 1);
    engine.reset();
    assert_eq!(engine.process(&vec![Cf32::default(); 1023], |_| {}), 0);
}

#[test]
fn silence_reads_the_floor() {
    let mut engine = FftEngine::new(config(64, Window::Hann), &LIMITS).unwrap();
    engine.process(&[Cf32::default(); 64], |s| {
        assert!(
            s.dbfs
                .iter()
                .all(|&db| (db - DBFS_FLOOR).abs() < f32::EPSILON)
        );
        assert!(s.power.iter().all(|&p| p == 0.0));
    });
}

#[test]
fn configurations_outside_the_limits_are_refused() {
    let small = FftLimits {
        max_size: 4096,
        max_frames_per_second: 10,
    };
    let ok = config(4096, Window::Hann);
    assert_eq!(ok.validate(&small), Ok(()));
    for size in [0, 8, 1000, 8192] {
        assert!(matches!(
            FftEngine::new(FftConfig { size, ..ok }, &small),
            Err(DspError::FftSizeNotAllowed { max: 4096, .. })
        ));
    }
    for frames_per_second in [0, 11] {
        assert!(matches!(
            FftConfig {
                frames_per_second,
                ..ok
            }
            .validate(&small),
            Err(DspError::FftRateNotAllowed { max: 10, .. })
        ));
    }
    for overlap in [-0.1, 0.95, f32::NAN] {
        assert_eq!(
            FftConfig { overlap, ..ok }.validate(&small),
            Err(DspError::FftParameterInvalid {
                parameter: "overlap"
            })
        );
    }
    assert_eq!(
        FftConfig {
            sample_rate: 0,
            ..ok
        }
        .validate(&small),
        Err(DspError::FftParameterInvalid {
            parameter: "sample_rate"
        })
    );
}

#[test]
fn reconfiguration_reuses_the_plan_of_a_size_used_before() {
    let mut engine = FftEngine::new(config(1024, Window::Hann), &LIMITS).unwrap();
    let first = Arc::clone(&engine.plan);
    engine
        .reconfigure(config(2048, Window::BlackmanHarris), &LIMITS)
        .unwrap();
    assert!(!engine.plan_is(&first));
    assert_eq!(engine.config().size, 2048);
    engine
        .reconfigure(config(1024, Window::Rectangular), &LIMITS)
        .unwrap();
    assert!(engine.plan_is(&first));
    // A refused configuration leaves the engine as it was.
    assert!(
        engine
            .reconfigure(config(3000, Window::Hann), &LIMITS)
            .is_err()
    );
    assert_eq!(engine.config().size, 1024);
    assert_eq!(engine.config().window, Window::Rectangular);
    let frames = spectra(&mut engine, &tone(1.0, 3.0, 1024, 1024));
    assert_eq!(peak(&frames[0].2), 515);
}

#[test]
fn the_limits_come_from_the_performance_profile() {
    use swr_core::{ProfileId, SelectionReason};
    let pi3 = PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    let limits = FftLimits::from_profile(&pi3);
    assert_eq!(limits.max_size, 4096);
    assert_eq!(limits.max_frames_per_second, 10);
}
