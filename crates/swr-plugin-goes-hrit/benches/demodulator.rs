// SPDX-License-Identifier: GPL-3.0-or-later

//! Throughput of the demodulator stages against real time: a synthetic GOES-R HRIT-like BPSK
//! signal at 3 MS/s (the Airspy Mini rate of the reference recordings) through the six stages
//! (working rate, gain control, carrier, matched filter, timing, soft symbols), units of the
//! profile's block size.
//!
//! Run with `cargo bench -p swr-plugin-goes-hrit --features test-support --bench demodulator`.
//! Plain timing loop; results recorded in `docs/modules/swr-plugin-goes-hrit.md#demodulator`.

#![allow(clippy::unwrap_used, clippy::print_stdout, clippy::cast_precision_loss)]

use std::time::Instant;

use swr_core::{PerformanceProfile, ProfileId, SelectionReason};
use swr_dsp::demod::testing::{BpskSpec, Rng, bpsk_signal};
use swr_plugin_goes_hrit::demod::DemodStage;
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::protocol::SYMBOL_RATE;

const RATE: f64 = 3_000_000.0;

fn main() {
    let mut rng = Rng::new(1);
    let seconds = 1.5;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let symbols = rng.bpsk_symbols((seconds * SYMBOL_RATE) as usize);
    let spec = BpskSpec {
        samples_per_symbol: RATE / SYMBOL_RATE,
        frequency: 5_000.0 / RATE,
        timing_offset: 0.3,
        amplitude: 0.05,
        es_n0_db: Some(8.0),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    for id in [ProfileId::RaspberryPi3, ProfileId::WindowsComputer] {
        let profile = PerformanceProfile::catalog(id, SelectionReason::Board, Some(8));
        let mut chain = StageChain::new(RATE, &profile, &[]).unwrap();
        let mut produced = 0usize;
        // Warm-up (spares, caches), then two timed passes.
        chain.push(&signal[..signal.len() / 4], false, &mut |s| {
            produced += s.len();
        });
        chain.reset_times();
        let start = Instant::now();
        for _ in 0..2 {
            chain.push(&signal, false, &mut |s| produced += s.len());
        }
        let elapsed = start.elapsed().as_secs_f64();
        let samples = 2.0 * signal.len() as f64;
        let ns = elapsed * 1e9 / samples;
        let real_time = samples / RATE / elapsed;
        println!(
            "{}: {ns:.1} ns per input sample, {real_time:.1}x real time at 3 MS/s ({:.1} % of one core), {produced} soft symbols",
            id.name(),
            100.0 / real_time
        );
        for ((stage, time), built) in DemodStage::ALL
            .iter()
            .zip(chain.stage_times())
            .zip(chain.stages())
        {
            println!(
                "  {:<26} {:6.1} ns per input sample ({:?})",
                stage.kind(),
                time.as_secs_f64() * 1e9 / samples,
                built.status()
            );
        }
    }
}
