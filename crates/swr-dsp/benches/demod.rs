// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark of the demodulation blocks on a synthetic BPSK signal at 2 samples per symbol
//! (1.854 MS/s, 927 000 symbols/s), blocks of 16 384 samples.
//!
//! Run with `cargo bench -p swr-dsp --features test-support --bench demod`. Plain timing loop (no
//! benchmark framework); results recorded in `docs/modules/swr-dsp.md#demodulation`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::hint::black_box;
use std::time::Instant;

use swr_core::Cf32;
use swr_dsp::demod::testing::{BpskSpec, Rng, bpsk_signal};
use swr_dsp::demod::{
    Agc, AgcConfig, CostasConfig, CostasLoop, SoftConfig, SoftQuantizer, SymbolSync,
    SymbolSyncConfig,
};
use swr_dsp::filter::{Fir, root_raised_cosine};

const FS: f64 = 1_854_000.0;
const BLOCK: usize = 16_384;
const ROUNDS: usize = 3;

fn report(name: &str, ns_per_sample: f64) {
    // Share of one core at the working rate.
    let load = ns_per_sample * FS / 1e9 * 100.0;
    println!("{name}: {ns_per_sample:.2} ns per sample, {load:.1} % of one core at 1.854 MS/s");
}

fn time<F: FnMut(&[Cf32])>(signal: &[Cf32], mut f: F) -> f64 {
    let start = Instant::now();
    for _ in 0..ROUNDS {
        for block in signal.chunks(BLOCK) {
            f(black_box(block));
        }
    }
    start.elapsed().as_secs_f64() * 1e9 / (ROUNDS * signal.len()) as f64
}

fn main() {
    let mut rng = Rng::new(1);
    let symbols = rng.bpsk_symbols(1_000_000);
    let spec = BpskSpec {
        frequency: 5_000.0 / FS,
        timing_offset: 0.3,
        amplitude: 0.05,
        es_n0_db: Some(8.0),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let costas_config = CostasConfig {
        loop_bandwidth: 0.004,
        damping: std::f64::consts::FRAC_1_SQRT_2,
        max_offset_hz: 150_000.0,
        lock_window: 4096,
        lock_on: 0.25,
        lock_off: 0.15,
    };
    let sync_config = SymbolSyncConfig {
        samples_per_symbol: 2.0,
        loop_bandwidth: 0.001,
        damping: std::f64::consts::FRAC_1_SQRT_2,
        max_deviation: 0.002,
        interpolator_taps: 8,
        interpolator_phases: 128,
        interpolator_bandwidth: 0.4,
        lock_window: 8192,
        lock_on: 0.82,
        lock_off: 0.80,
    };
    let soft_config = SoftConfig {
        target_mean_abs: 44.0,
        time_constant_symbols: 4096.0,
    };
    let taps = root_raised_cosine(2, 0.3, 16).unwrap();
    let mut work = vec![Cf32::default(); BLOCK];
    let mut filtered = vec![Cf32::default(); BLOCK];

    let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
    report(
        "agc",
        time(&signal, |b| agc.process_into(b, &mut work).unwrap()),
    );
    let mut costas = CostasLoop::new(FS, &costas_config).unwrap();
    report(
        "costas",
        time(&signal, |b| costas.process_into(b, &mut work).unwrap()),
    );
    let mut rrc = Fir::new(&taps).unwrap();
    report(
        "rrc (33 taps)",
        time(&signal, |b| rrc.process(b, &mut work[..b.len()]).unwrap()),
    );
    let mut sync = SymbolSync::new(&sync_config, BLOCK).unwrap();
    let mut symbols_out = vec![Cf32::default(); sync.max_outputs(BLOCK)];
    report(
        "symbol sync",
        time(&signal, |b| {
            black_box(sync.process(b, &mut symbols_out).unwrap());
        }),
    );
    let mut soft = SoftQuantizer::new(&soft_config).unwrap();
    let mut soft_out = vec![0i8; BLOCK];
    report(
        "soft quantizer (per symbol)",
        time(&signal, |b| soft.process(b, &mut soft_out).unwrap()),
    );

    let mut agc = Agc::new(FS, &AgcConfig::default()).unwrap();
    let mut costas = CostasLoop::new(FS, &costas_config).unwrap();
    let mut rrc = Fir::new(&taps).unwrap();
    let mut sync = SymbolSync::new(&sync_config, BLOCK).unwrap();
    let mut soft = SoftQuantizer::new(&soft_config).unwrap();
    report(
        "chain",
        time(&signal, |b| {
            let w = &mut work[..b.len()];
            agc.process_into(b, w).unwrap();
            costas.process(w);
            let f = &mut filtered[..b.len()];
            rrc.process(w, f).unwrap();
            let n = sync.process(f, &mut symbols_out).unwrap();
            soft.process(&symbols_out[..n], &mut soft_out).unwrap();
        }),
    );
}
