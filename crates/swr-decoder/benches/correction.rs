// SPDX-License-Identifier: GPL-3.0-or-later

//! Throughput of error correction: the Viterbi decoder alone and the concatenated decoder (Viterbi,
//! NRZ-M, de-randomization, RS(255,223) interleaved to 4, dual basis) on 16 384-symbol frames of a
//! rate-1/2 K = 7 code at about 2.7 % channel symbol errors (synthetic, Gaussian noise).
//!
//! Run with `cargo bench -p swr-decoder --bench correction`. Plain timing loop; results recorded
//! in `docs/modules/swr-decoder.md#error-correction`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::hint::black_box;
use std::time::Instant;

use swr_decoder::code::{ConvolutionalCode, nrzm_encode};
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionConfig};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{GaloisField, InterleavedRs, ReedSolomon, RsParameters};
use swr_decoder::viterbi::{Boundary, ViterbiDecoder};

/// Symbols per second of the link the figures are compared with (GOES-R HRIT).
const SYMBOL_RATE: f64 = 927_000.0;

fn main() {
    let mut x = 0x1234_5678_9ABC_DEF0u64;
    let mut next = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    let field = GaloisField::new(0x187).unwrap();
    let rs = ReedSolomon::new(&RsParameters {
        field_polynomial: 0x187,
        n: 255,
        k: 223,
        first_root: 112,
        root_spacing: 11,
        dual_basis: Some((0..8).map(|i| field.power(117 * i)).collect()),
    })
    .unwrap();
    let interleaved = InterleavedRs::new(rs, 4).unwrap();
    let code = ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).unwrap();
    let marker: Vec<u8> = (0..32)
        .map(|i| u8::from((0x1ACF_FC1Du32 >> (31 - i)) & 1 == 1))
        .collect();
    let pn = PnSequence::new(0x1A9, 0xFF, 1020).unwrap();
    let frames: Vec<Vec<i8>> = (0..16)
        .map(|_| {
            let mut block: Vec<u8> = (0..1020).map(|_| (next() >> 56) as u8).collect();
            interleaved.encode(&mut block).unwrap();
            pn.apply(&mut block);
            let mut bits = marker.clone();
            bits.extend((0..8160).map(|i| (block[i / 8] >> (7 - i % 8)) & 1));
            code.encode(&nrzm_encode(&bits, 0), 0)
                .iter()
                .map(|&b| {
                    // Amplitude 44, noise sigma 23: about 2.7 % hard-decision errors.
                    let g: f64 = (0..12)
                        .map(|_| (next() >> 11) as f64 / (1u64 << 53) as f64)
                        .sum::<f64>()
                        - 6.0;
                    let v = if b == 1 { -44.0 } else { 44.0 } + 23.0 * g;
                    v.round().clamp(-127.0, 127.0) as i8
                })
                .collect()
        })
        .collect();
    let config = CorrectionConfig {
        code: code.clone(),
        marker,
        differential: true,
        block_octets: 1020,
        randomizer: Some(pn),
        reed_solomon: Some(interleaved),
    };
    let rounds = 40;
    let mut viterbi = ViterbiDecoder::new(&code, 8160).unwrap();
    let mut out = vec![0u8; 1020];
    let start = Instant::now();
    for _ in 0..rounds {
        for frame in &frames {
            viterbi
                .decode(
                    black_box(&frame[64..]),
                    Boundary::Known(0),
                    Boundary::Unknown,
                    &mut out,
                )
                .unwrap();
        }
    }
    report(
        "Viterbi",
        start.elapsed().as_secs_f64(),
        rounds * frames.len(),
    );
    let mut decoder = ConcatenatedDecoder::new(&config).unwrap();
    let start = Instant::now();
    let mut valid = 0usize;
    for _ in 0..rounds {
        for frame in &frames {
            valid += usize::from(decoder.decode(black_box(frame)).unwrap().valid);
        }
    }
    report(
        "concatenated",
        start.elapsed().as_secs_f64(),
        rounds * frames.len(),
    );
    let c = decoder.counters();
    println!(
        "  valid {valid} of {}; channel symbol errors {:.2} %, RS octets per frame {:.1}",
        rounds * frames.len(),
        100.0 * c.viterbi_corrected as f64 / c.channel_symbols as f64,
        c.rs_corrected as f64 / c.frames as f64
    );
}

fn report(name: &str, seconds: f64, frames: usize) {
    let per_frame = seconds / frames as f64;
    let per_symbol = per_frame / 16_384.0;
    let real_time = 1.0 / (per_symbol * SYMBOL_RATE);
    println!(
        "{name}: {:.0} µs per frame, {:.1} ns per symbol, {:.1}× real time at 927 000 symbols/s ({:.1} % of one core)",
        per_frame * 1e6,
        per_symbol * 1e9,
        real_time,
        100.0 / real_time
    );
}
