// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the hand-off of units through a stage in steady state: process into the output,
//! drain, recycle the unit as a spare. Pass-through stages copy their input, so the figures are
//! the cost of the contract plus one copy of the content.
//!
//! Run with `cargo bench -p swr-plugin --bench handoff`. Plain timing loop (no benchmark
//! framework); results recorded in `docs/modules/swr-plugin.md#stage-contract`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::{Cf32, ComplexUnit, FrameUnit, Unit};
use swr_plugin::testing::PassThrough;
use swr_plugin::{DataKind, Output, Stage};

const ROUNDS: u64 = 200_000;

fn measure(name: &str, mut stage: PassThrough, input: &Unit) {
    let mut output = Output::with_capacity(1);
    // Warm up: the first output allocates its unit, later ones reuse it.
    for _ in 0..16 {
        stage.process(input, &mut output);
        let unit = output.drain().next().unwrap();
        output.recycle(unit);
    }
    let start = Instant::now();
    for _ in 0..ROUNDS {
        black_box(stage.process(input, &mut output));
        let unit = output.drain().next().unwrap();
        output.recycle(black_box(unit));
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / ROUNDS as f64;
    println!("{name}: {ns:.0} ns per unit");
}

fn main() {
    let mut complex = ComplexUnit::with_bound(16_384).unwrap();
    complex.extend(&vec![Cf32::new(0.5, -0.5); 16_384]).unwrap();
    measure(
        "complex unit, 16 384 samples",
        PassThrough::new(DataKind::Complex, 16_384),
        &Unit::Complex(complex),
    );
    let mut frame = FrameUnit::with_bound(1024).unwrap();
    frame.set(&[0x55; 1024]).unwrap();
    measure(
        "frame, 1 024 bytes",
        PassThrough::new(DataKind::Frames, 1024),
        &Unit::Frame(frame),
    );
}
