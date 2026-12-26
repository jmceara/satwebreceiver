// SPDX-License-Identifier: GPL-3.0-or-later

//! Cost of the constellation feed of the LRPT demodulator (task 413): the demodulator over
//! synthetic noise at the sample rate of the 72 kbit/s mode, without a constellation, with the
//! snapshot attached and nobody asking, and with a reader that takes a frame and asks for the next
//! one after every block (an upper bound: the application asks at most five times a second, here it
//! is once per block of 10 000 samples, about every 55 ms of signal).
//!
//! Run with `cargo bench -p swr-plugin-meteor-lrpt --bench constellation`. Plain timing loop;
//! results in `docs/modules/swr-plugin-meteor-lrpt.md#constellation`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{Cf32, SymbolSnapshot};
use swr_plugin_meteor_lrpt::demod::{DemodConfig, Demodulator};
use swr_plugin_meteor_lrpt::protocol::LrptMode;

const RATE: f64 = 180_000.0;
const BLOCK: usize = 10_000;
/// Seconds of signal per run.
const SECONDS: usize = 20;

fn noise(n: usize) -> Vec<Cf32> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        (state >> 40) as f32 / (1u64 << 24) as f32 - 0.5
    };
    (0..n).map(|_| Cf32::new(next(), next())).collect()
}

fn run(input: &[Cf32], snapshot: Option<&Arc<SymbolSnapshot>>, ask: bool) -> Duration {
    let mode = LrptMode::OQPSK_72K;
    let mut demod = Demodulator::new(&mode, &DemodConfig::new(RATE)).unwrap();
    if let Some(snapshot) = snapshot {
        demod.set_constellation(Arc::clone(snapshot));
    }
    let mut out = vec![0i8; demod.max_outputs(BLOCK)];
    let mut points = Vec::with_capacity(swr_core::SNAPSHOT_CAPACITY);
    let started = Instant::now();
    let mut sink = 0i64;
    for chunk in input.chunks(BLOCK) {
        let n = demod.process(chunk, &mut out).unwrap();
        sink += i64::from(out[..n].iter().fold(0i8, |a, &b| a.wrapping_add(b)));
        if ask && let Some(snapshot) = snapshot {
            snapshot.take(&mut points);
            snapshot.request();
        }
    }
    let elapsed = started.elapsed();
    std::hint::black_box(sink);
    elapsed
}

fn main() {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a positive constant"
    )]
    let rate = RATE as usize;
    let input = noise(SECONDS * rate);
    let signal = Duration::from_secs(SECONDS as u64);
    let always = Arc::new(SymbolSnapshot::with_interval(Duration::ZERO));
    let idle = Arc::new(SymbolSnapshot::new());
    // Warm-up, then the three cases interleaved (so that a drift of the clock or of the
    // temperature of the machine touches each of them alike); the best of each is kept.
    let _ = run(&input, None, false);
    let mut best = [Duration::MAX; 3];
    for _ in 0..7 {
        best[0] = best[0].min(run(&input, None, false));
        best[1] = best[1].min(run(&input, Some(&idle), false));
        best[2] = best[2].min(run(&input, Some(&always), true));
    }
    let cases: [(&str, Duration); 3] = [
        ("no constellation", best[0]),
        ("attached, nobody asks", best[1]),
        ("a reader after every block (upper bound)", best[2]),
    ];
    let base = cases[0].1.as_secs_f64();
    for (name, time) in cases {
        let t = time.as_secs_f64();
        println!(
            "{name:<44} {:>8.1} ms for {SECONDS} s of signal: {:>6.2} % of a core, {:+.2} % against none",
            t * 1000.0,
            100.0 * t / signal.as_secs_f64(),
            100.0 * (t - base) / base,
        );
    }
}
