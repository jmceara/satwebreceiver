// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the NCO mixer: in place and into a second buffer, on blocks of 65 536 samples.
//!
//! Run with `cargo bench -p swr-dsp --bench freq`. Plain timing loop (no benchmark framework);
//! results recorded in `docs/modules/swr-dsp.md#frequency-correction`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::Cf32;
use swr_dsp::freq::Mixer;

const BLOCK: usize = 65_536;
const ROUNDS: u32 = 2_000;

fn main() {
    let input = vec![Cf32::new(0.25, -0.5); BLOCK];
    let mut output = vec![Cf32::default(); BLOCK];
    let mut mixer = Mixer::new(10_000_000.0, -1_234_567.0).unwrap();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        mixer
            .process_into(black_box(&input), black_box(&mut output))
            .unwrap();
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (f64::from(ROUNDS) * BLOCK as f64);
    println!(
        "mixer into a buffer: {ns:.3} ns per sample ({:.0} MS/s)",
        1e3 / ns
    );
    let mut samples = input.clone();
    let start = Instant::now();
    for _ in 0..ROUNDS {
        mixer.process(black_box(&mut samples));
    }
    let ns = start.elapsed().as_secs_f64() * 1e9 / (f64::from(ROUNDS) * BLOCK as f64);
    println!(
        "mixer in place:      {ns:.3} ns per sample ({:.0} MS/s)",
        1e3 / ns
    );
}
