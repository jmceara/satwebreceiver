// SPDX-License-Identifier: GPL-3.0-or-later

//! Property tests of the FFT engine over every allowed size (`proptest`; regression seeds, if any
//! case ever fails, are committed under `proptest-regressions/`).
//!
//! For any power-of-two size, window, bin and amplitude: a bin-centered tone peaks in its
//! DC-centered bin at `20·log10(A)` dBFS, and the total power of the spectrum equals the tone power
//! times the window's ENBW (Parseval with the window), all within single-precision tolerances.

#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::f64::consts::TAU;

use proptest::prelude::*;
use swr_core::Cf32;
use swr_dsp::fft::{FftConfig, FftEngine, FftLimits, MIN_SIZE, Window};

const LIMITS: FftLimits = FftLimits {
    max_size: 65_536,
    max_frames_per_second: 60,
};

fn window() -> impl Strategy<Value = Window> {
    prop_oneof![
        Just(Window::Rectangular),
        Just(Window::Hann),
        Just(Window::BlackmanHarris)
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn a_tone_peaks_in_its_bin_at_its_level_for_every_size(
        exponent in MIN_SIZE.trailing_zeros()..=16u32,
        window in window(),
        bin_fraction in -0.5f64..0.5,
        amplitude_db in -60.0f64..0.0,
    ) {
        let size = 1usize << exponent;
        let half = (size / 2) as i64;
        let bin = ((bin_fraction * size as f64).round() as i64).clamp(-half, half - 1);
        let amplitude = 10f64.powf(amplitude_db / 20.0);
        let input: Vec<Cf32> = (0..size)
            .map(|n| {
                let phase = TAU * bin as f64 * n as f64 / size as f64;
                Cf32::new((amplitude * phase.cos()) as f32, (amplitude * phase.sin()) as f32)
            })
            .collect();
        let mut engine = FftEngine::new(
            FftConfig { size, window, overlap: 0.0, sample_rate: 1_000_000, frames_per_second: 1 },
            &LIMITS,
        )
        .unwrap();
        let mut seen = 0;
        engine.process(&input, |s| {
            seen += 1;
            let expected_index = (bin + half) as usize;
            let peak = s
                .power
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .map(|(i, _)| i)
                .unwrap();
            assert_eq!(peak, expected_index);
            let level = f64::from(s.dbfs[peak]);
            assert!((level - amplitude_db).abs() < 0.02, "{level} vs {amplitude_db}");
            let total: f64 = s.power.iter().map(|&p| f64::from(p)).sum();
            let expected_total = amplitude * amplitude * window.enbw_bins();
            assert!(
                (total / expected_total - 1.0).abs() < 1e-3,
                "total {total:e} vs {expected_total:e}"
            );
        });
        prop_assert_eq!(seen, 1);
    }
}
