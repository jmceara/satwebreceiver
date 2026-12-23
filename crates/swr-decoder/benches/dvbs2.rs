// SPDX-License-Identifier: GPL-3.0-or-later

//! Time of the DVB-S2 frame decoder (rate 3/5, 64 800 bits) at several noise levels, and frames
//! lost, against the 77.7 frames per second of the service it was written for (synthetic,
//! Gaussian noise).
//!
//! Run with `cargo bench -p swr-decoder --bench dvbs2 -- [frames]`. Results recorded in
//! `docs/modules/swr-decoder.md#dvb-s2`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::time::{Duration, Instant};

use swr_decoder::dvbs2::testing::encode;
use swr_decoder::dvbs2::{DEFAULT_ITERATIONS, FRAME_OCTETS, FecDecoder, MODCOD_QPSK_3_5};

/// 2 586 148 symbols per second in frames of 33 282.
const FRAMES_PER_SECOND: f64 = 2_586_148.0 / 33_282.0;

fn main() {
    let frames: u32 = std::env::args().find_map(|a| a.parse().ok()).unwrap_or(100);
    let mut x = 0x1234_5678_9ABC_DEF0_u64;
    let mut uniform = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        ((x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    };
    let mut decoder = FecDecoder::new(MODCOD_QPSK_3_5, false, DEFAULT_ITERATIONS).unwrap();
    println!(
        "Es/N0 dB  frames  lost  iterations  BCH bits  ms/frame  one core at the service rate"
    );
    for es_n0 in [2.0, 2.1, 2.2, 2.3, 2.4, 2.5, 2.7, 3.0, 4.0, 6.0] {
        let n0 = 10_f64.powf(-es_n0 / 10.0);
        let amplitude = std::f64::consts::FRAC_1_SQRT_2;
        let (mut lost, mut iterations, mut bch, mut time) = (0, 0, 0, Duration::ZERO);
        for _ in 0..frames {
            let data: Vec<u8> = (0..FRAME_OCTETS)
                .map(|_| (uniform() * 256.0) as u8)
                .collect();
            let soft: Vec<i8> = encode(&data)
                .iter()
                .map(|&b| {
                    let sent = if b == 0 { amplitude } else { -amplitude };
                    let noise =
                        (-n0 * uniform().ln()).sqrt() * (std::f64::consts::TAU * uniform()).cos();
                    let soft = (sent + noise) * 8.0 * 4.0 * amplitude / n0;
                    soft.round().clamp(-127.0, 127.0) as i8
                })
                .collect();
            let start = Instant::now();
            let outcome = decoder.decode(&soft).unwrap();
            time += start.elapsed();
            assert!(!outcome.valid || decoder.frame() == data);
            lost += u32::from(!outcome.valid);
            iterations += outcome.iterations;
            bch += outcome.bch_corrected.unwrap_or(0);
        }
        let each = time.as_secs_f64() / f64::from(frames);
        println!(
            "{es_n0:8.1}  {frames:6}  {lost:4}  {:10.1}  {bch:8}  {:8.2}  {:4.1} %",
            f64::from(iterations) / f64::from(frames),
            each * 1e3,
            each * FRAMES_PER_SECOND * 100.0
        );
    }
}
