// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the DC blocker and the imbalance estimator, on blocks of 65 536 samples.
//!
//! Run with `cargo bench -p swr-dsp --bench dc`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-dsp.md#dc-offset-removal`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::Cf32;
use swr_dsp::dc::{DcBlocker, ImbalanceEstimator};

const BLOCK: usize = 65_536;
const ROUNDS: u32 = 1_000;

fn main() {
    let mut samples = vec![Cf32::new(0.25, -0.5); BLOCK];
    let mut blocker = DcBlocker::new(10_000_000.0, 0.001).unwrap();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        blocker.process(black_box(&mut samples));
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (f64::from(ROUNDS) * BLOCK as f64);
    println!("dc blocker: {ns:.3} ns per sample ({:.0} MS/s)", 1e3 / ns);
    let mut estimator = ImbalanceEstimator::new();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        estimator.update(black_box(&samples));
        black_box(estimator.estimate());
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (f64::from(ROUNDS) * BLOCK as f64);
    println!(
        "imbalance estimator: {ns:.3} ns per sample ({:.0} MS/s)",
        1e3 / ns
    );
}
