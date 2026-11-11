// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the format conversions into `cf32`, on blocks of 65 536 samples.
//!
//! Run with `cargo bench -p swr-dsp --bench conversion`. Plain timing loop (no benchmark
//! framework); results recorded in `docs/modules/swr-dsp.md`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::{Cf32, Cs16, Cu8};
use swr_dsp::ToCf32;

const BLOCK: usize = 65_536;
const ROUNDS: u32 = 2_000;

fn measure<S: ToCf32>(name: &str, src: &[S]) {
    let mut dst = vec![Cf32::default(); BLOCK];
    S::convert(src, &mut dst).unwrap();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        S::convert(black_box(src), black_box(&mut dst)).unwrap();
    }
    let seconds = start.elapsed().as_secs_f64();
    let per_sample_ns = seconds * 1e9 / (f64::from(ROUNDS) * BLOCK as f64);
    let msps = f64::from(ROUNDS) * BLOCK as f64 / seconds / 1e6;
    println!("{name}: {per_sample_ns:.3} ns per sample, {msps:.0} MS/s");
}

fn main() {
    let cu8: Vec<Cu8> = (0..BLOCK)
        .map(|n| Cu8 {
            i: n as u8,
            q: (n >> 3) as u8,
        })
        .collect();
    let cs16: Vec<Cs16> = (0..BLOCK)
        .map(|n| {
            let v = ((n % 65_536) as u16).cast_signed();
            Cs16 {
                i: v,
                q: v.wrapping_mul(7),
            }
        })
        .collect();
    let floats = vec![Cf32::new(0.25, -0.25); BLOCK];
    measure("cu8 -> cf32", &cu8);
    measure("cs16 -> cf32", &cs16);
    measure("cf32 -> cf32", &floats);
}
