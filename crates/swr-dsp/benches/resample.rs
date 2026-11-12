// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the resampling chains planned for the priority device rates to a working rate of
//! 1.854 MS/s, and of the two resamplers alone.
//!
//! Run with `cargo bench -p swr-dsp --bench resample`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-dsp.md#resampling`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::Cf32;
use swr_dsp::resample::{
    ArbitraryResampler, RationalResampler, ResamplerChain, ResamplerSpec, Stage, plan,
};

const BLOCK: usize = 65_536;

fn input() -> Vec<Cf32> {
    (0..BLOCK)
        .map(|n| Cf32::new((n as f32 * 0.01).sin(), (n as f32 * 0.013).cos()))
        .collect()
}

fn describe(stages: &[Stage]) -> String {
    stages
        .iter()
        .map(|s| match s {
            Stage::Decimate { factor, taps, .. } => format!("decimate {factor} ({taps} taps)"),
            Stage::Rational {
                interpolation,
                decimation,
                taps_per_branch,
            } => format!("rational {interpolation}/{decimation} ({taps_per_branch} taps/branch)"),
            Stage::Arbitrary {
                ratio,
                taps_per_branch,
            } => format!("arbitrary {ratio:.6} ({taps_per_branch} taps/branch)"),
        })
        .collect::<Vec<_>>()
        .join(" + ")
}

fn main() {
    let spec = ResamplerSpec::default();
    let data = input();
    let mut out = vec![Cf32::default(); 4 * BLOCK];
    for rate in [10_000_000u64, 6_000_000, 3_000_000, 2_400_000, 2_048_000] {
        let p = plan(rate, 1_854_000, &spec).unwrap();
        let mut chain = ResamplerChain::new(&p, BLOCK).unwrap();
        let rounds = 60;
        let start = Instant::now();
        for _ in 0..rounds {
            chain
                .process(black_box(&data), black_box(&mut out))
                .unwrap();
        }
        let ns = start.elapsed().as_secs_f64() * 1e9 / (rounds * BLOCK) as f64;
        let core = ns * rate as f64 / 1e9 * 100.0;
        println!(
            "{:>5.2} MS/s -> 1.854 MS/s: {ns:.2} ns per input sample, {core:.1} % of one core; {} ; plan {:.0} MMAC/s",
            rate as f64 / 1e6,
            describe(&p.stages),
            p.macs_per_second() / 1e6
        );
    }
    let mut rational = RationalResampler::new(4, 5, &spec).unwrap();
    let start = Instant::now();
    for _ in 0..60 {
        rational
            .process(black_box(&data), black_box(&mut out))
            .unwrap();
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (60 * BLOCK) as f64;
    println!("rational 4/5 alone: {ns:.2} ns per input sample");
    let mut arbitrary = ArbitraryResampler::new(0.618, &spec).unwrap();
    let start = Instant::now();
    for _ in 0..60 {
        arbitrary
            .process(black_box(&data), black_box(&mut out))
            .unwrap();
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (60 * BLOCK) as f64;
    println!("arbitrary 0.618 alone: {ns:.2} ns per input sample");
}
