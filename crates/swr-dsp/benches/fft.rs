// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the FFT engine: time per spectrum for each profile size and window, and the cost
//! of feeding a 10 MS/s stream at the highest spectrum rate of the computer profile, and of the
//! spectrum tap of a watched 3 MS/s receiver: every sample converted first, or only those of a frame.
//!
//! Run with `cargo bench -p swr-dsp --bench fft`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-dsp.md#fft-engine`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::{Cf32, Cs16};
use swr_dsp::ToCf32;
use swr_dsp::fft::{FftConfig, FftEngine, FftLimits, Window};

const LIMITS: FftLimits = FftLimits {
    max_size: 65_536,
    max_frames_per_second: 60,
};

fn input(len: usize) -> Vec<Cf32> {
    (0..len)
        .map(|n| {
            let phase = n as f32 * 0.137;
            Cf32::new(phase.cos() * 0.5, phase.sin() * 0.5)
        })
        .collect()
}

/// Time per spectrum: every frame instant falls on one frame (stride = size).
fn per_spectrum(size: usize, window: Window) {
    let config = FftConfig {
        size,
        window,
        overlap: 0.0,
        sample_rate: size as u64,
        frames_per_second: 1,
    };
    let mut engine = FftEngine::new(config, &LIMITS).unwrap();
    let frames = (4_194_304 / size).max(16);
    let data = input(size);
    engine.process(&data, |_| {});
    let start = Instant::now();
    let mut produced = 0;
    for _ in 0..frames {
        produced += engine.process(black_box(&data), |s| {
            black_box(s.dbfs[0]);
        });
    }
    let seconds = start.elapsed().as_secs_f64();
    assert_eq!(produced, frames);
    println!(
        "size {size:>6} {:<16} {:>9.1} us per spectrum",
        window.as_str(),
        seconds * 1e6 / frames as f64
    );
}

/// A 10 MS/s stream in blocks of 65 536 samples, 65 536 bins at 30 spectra per second.
fn stream() {
    let config = FftConfig {
        size: 65_536,
        window: Window::BlackmanHarris,
        overlap: 0.5,
        sample_rate: 10_000_000,
        frames_per_second: 30,
    };
    let mut engine = FftEngine::new(config, &LIMITS).unwrap();
    let block = input(65_536);
    let blocks: usize = 10_000_000 * 5 / 65_536; // five seconds of signal
    let start = Instant::now();
    let mut produced = 0;
    for _ in 0..blocks {
        produced += engine.process(black_box(&block), |s| {
            black_box(s.dbfs[0]);
        });
    }
    let seconds = start.elapsed().as_secs_f64();
    let signal = (blocks * 65_536) as f64 / 10e6;
    println!(
        "stream 10 MS/s, 65536 bins, 30/s: {produced} spectra, {:.2} % of one core ({:.2} ns per input sample)",
        seconds / signal * 100.0,
        seconds * 1e9 / (blocks * 65_536) as f64
    );
}

/// The tap of a watched receiver: 3 MS/s of `cs16` in the blocks of the Raspberry Pi 4 (32 768), 2 048 bins, 15 spectra per second.
/// The blocks go round a pool larger than the caches, as those of a device do.
fn tap(whole: bool) {
    const BLOCK: usize = 32_768;
    const POOL: usize = 64;
    let config = FftConfig {
        size: 2048,
        window: Window::Hann,
        overlap: 0.5,
        sample_rate: 3_000_000,
        frames_per_second: 15,
    };
    let mut engine = FftEngine::new(config, &LIMITS).unwrap();
    let native: Vec<Cs16> = (0..BLOCK * POOL)
        .map(|n| Cs16 {
            i: (n as u16).cast_signed(),
            q: (n.wrapping_mul(7) as u16).cast_signed(),
        })
        .collect();
    let mut scratch = vec![Cf32::default(); BLOCK];
    let blocks: usize = 3_000_000 * 60 / BLOCK; // a minute of signal
    let mut produced = 0;
    let start = Instant::now();
    for block in native.as_chunks::<BLOCK>().0.iter().cycle().take(blocks) {
        if whole {
            Cs16::convert(black_box(block), &mut scratch).unwrap();
            produced += engine.process(&scratch, |s| {
                black_box(s.dbfs[0]);
            });
        } else {
            produced += engine.process(black_box(block), |s| {
                black_box(s.dbfs[0]);
            });
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "tap 3 MS/s cs16, 2048 bins, 15/s, {}: {produced} spectra, {:.3} % of one core",
        if whole {
            "whole blocks converted"
        } else {
            "frames converted"
        },
        seconds / 60.0 * 100.0
    );
}

fn main() {
    for size in [1024, 4096, 8192, 16_384, 65_536] {
        for window in Window::ALL {
            per_spectrum(size, window);
        }
    }
    stream();
    tap(true);
    tap(false);
}
