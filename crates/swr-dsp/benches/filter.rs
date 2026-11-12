// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the FIR filters, and the estimate of FFT-based (overlap-save) filtering used to
//! decide whether to implement it: the cost per output of one forward and one inverse FFT of size
//! `L` plus `L` complex products, spread over the `L − N + 1` outputs of a block.
//!
//! Run with `cargo bench -p swr-dsp --bench filter`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-dsp.md#filtering`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::hint::black_box;
use std::time::Instant;

use rustfft::FftPlanner;
use rustfft::num_complex::Complex32;
use swr_core::Cf32;
use swr_dsp::filter::{DecimatingFir, FftFir, Fir};

const BLOCK: usize = 65_536;

fn input() -> Vec<Cf32> {
    (0..BLOCK)
        .map(|n| Cf32::new((n as f32 * 0.01).sin(), (n as f32 * 0.013).cos()))
        .collect()
}

fn direct_real(taps: usize) -> f64 {
    let coefficients: Vec<f32> = (0..taps).map(|k| 1.0 / (1.0 + k as f32)).collect();
    let mut fir = Fir::new(&coefficients).unwrap();
    let data = input();
    let mut out = vec![Cf32::default(); BLOCK];
    let rounds = (200_000_000 / (taps * BLOCK)).max(2);
    let start = Instant::now();
    for _ in 0..rounds {
        fir.process(black_box(&data), black_box(&mut out)).unwrap();
    }
    start.elapsed().as_secs_f64() * 1e9 / (rounds * BLOCK) as f64
}

fn direct_complex(taps: usize) -> f64 {
    let coefficients: Vec<Cf32> = (0..taps)
        .map(|k| Cf32::new(1.0 / (1.0 + k as f32), 0.1))
        .collect();
    let mut fir = Fir::new(&coefficients).unwrap();
    let data = input();
    let mut out = vec![Cf32::default(); BLOCK];
    let rounds = (100_000_000 / (taps * BLOCK)).max(2);
    let start = Instant::now();
    for _ in 0..rounds {
        fir.process(black_box(&data), black_box(&mut out)).unwrap();
    }
    start.elapsed().as_secs_f64() * 1e9 / (rounds * BLOCK) as f64
}

fn decimating(taps: usize, factor: usize) -> f64 {
    let coefficients: Vec<f32> = (0..taps).map(|k| 1.0 / (1.0 + k as f32)).collect();
    let mut fir = DecimatingFir::new(&coefficients, factor).unwrap();
    let data = input();
    let mut out = vec![Cf32::default(); BLOCK];
    let rounds = 50;
    let start = Instant::now();
    for _ in 0..rounds {
        fir.process(black_box(&data), black_box(&mut out)).unwrap();
    }
    // Per input sample.
    start.elapsed().as_secs_f64() * 1e9 / (rounds * BLOCK) as f64
}

fn fft_fir(taps: usize) -> f64 {
    let coefficients: Vec<f32> = (0..taps).map(|k| 1.0 / (1.0 + k as f32)).collect();
    let mut fir = FftFir::new(&coefficients).unwrap();
    let data = input();
    let mut out = vec![Cf32::default(); BLOCK];
    let rounds = 100;
    let start = Instant::now();
    for _ in 0..rounds {
        fir.process(black_box(&data), black_box(&mut out)).unwrap();
    }
    start.elapsed().as_secs_f64() * 1e9 / (rounds * BLOCK) as f64
}

/// Overlap-save cost per output sample for `taps` taps with an FFT of `size`.
fn overlap_save_estimate(taps: usize, size: usize) -> f64 {
    let mut planner = FftPlanner::<f32>::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let mut buffer = vec![Complex32::new(0.5, 0.25); size];
    let response = vec![Complex32::new(0.3, -0.1); size];
    let mut scratch = vec![
        Complex32::default();
        forward
            .get_inplace_scratch_len()
            .max(inverse.get_inplace_scratch_len())
    ];
    let rounds = 20_000_000 / size;
    let start = Instant::now();
    for _ in 0..rounds {
        forward.process_with_scratch(&mut buffer, &mut scratch);
        for (x, h) in buffer.iter_mut().zip(&response) {
            *x *= *h;
        }
        inverse.process_with_scratch(&mut buffer, &mut scratch);
        black_box(&buffer);
    }
    let per_block = start.elapsed().as_secs_f64() * 1e9 / rounds as f64;
    per_block / (size - taps + 1) as f64
}

fn main() {
    println!("direct FIR, real taps (ns per sample) / overlap-save estimate (best FFT size):");
    for taps in [31, 63, 127, 255, 511, 1023] {
        let direct = direct_real(taps);
        let (best_size, best) = [512, 1024, 2048, 4096, 8192]
            .into_iter()
            .filter(|&size| size > 2 * taps)
            .map(|size| (size, overlap_save_estimate(taps, size)))
            .fold((0, f64::MAX), |a, b| if b.1 < a.1 { b } else { a });
        println!(
            "  {taps:>5} taps: direct {direct:7.2} ns, overlap-save estimate {best:5.2} ns (FFT {best_size}), FftFir {:5.2} ns",
            fft_fir(taps)
        );
    }
    for taps in [31, 127] {
        println!(
            "direct FIR, complex taps, {taps} taps: {:.2} ns per sample",
            direct_complex(taps)
        );
    }
    for (taps, factor) in [(127, 4), (255, 8)] {
        println!(
            "decimating FIR, {taps} taps, factor {factor}: {:.2} ns per input sample",
            decimating(taps, factor)
        );
    }
}
