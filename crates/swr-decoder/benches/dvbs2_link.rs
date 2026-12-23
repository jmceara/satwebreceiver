// SPDX-License-Identifier: GPL-3.0-or-later

//! The DVB-S2 receiver of `swr-dsp` with the decoder of this crate on synthetic carriers: frames
//! lost and time to the first frame against the noise, and the time of the receiver (without the
//! decoder), at 6 MS/s and 2 586 148 symbols per second.
//!
//! Run with `cargo bench -p swr-decoder --bench dvbs2_link -- [runs]`. Results recorded in
//! `docs/modules/swr-dsp.md#dvb-s2-receiver`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::time::{Duration, Instant};

use swr_decoder::dvbs2::testing::encode;
use swr_decoder::dvbs2::{DEFAULT_ITERATIONS, FRAME_OCTETS, FecDecoder};
use swr_dsp::demod::testing::Rng;
use swr_dsp::dvbs2::testing::{Channel, frame_symbols};
use swr_dsp::dvbs2::{Header, Receiver, ReceiverConfig};

const FRAMES: usize = 60;
const SAMPLE_RATE: f64 = 6e6;
const SYMBOL_RATE: f64 = 2_586_148.0;

fn main() {
    let runs: u64 = std::env::args().find_map(|a| a.parse().ok()).unwrap_or(4);
    let header = Header {
        modcod: 5,
        short_frames: false,
        pilots: true,
    };
    println!(
        "Es/N0 dB  runs  no lock  frames  lost  first frame ms (worst)  receiver ns/sample  one core"
    );
    for es_n0 in [2.0, 2.2, 2.3, 2.4, 2.5, 2.6, 2.8, 3.0, 5.0, 10.0] {
        let (mut frames, mut lost, mut no_lock, mut worst) = (0, 0, 0, 0.0_f64);
        let (mut time, mut count) = (Duration::ZERO, 0);
        for run in 0..runs {
            let mut random = Rng::new(run + 100);
            let sent: Vec<Vec<u8>> = (0..FRAMES)
                .map(|_| {
                    (0..FRAME_OCTETS)
                        .map(|_| (random.next_u64() >> 56) as u8)
                        .collect()
                })
                .collect();
            let symbols: Vec<_> = sent
                .iter()
                .flat_map(|f| frame_symbols(header, &encode(f)))
                .collect();
            let channel = Channel {
                samples_per_symbol: SAMPLE_RATE / SYMBOL_RATE,
                es_n0_db: Some(es_n0),
                offset: (random.uniform() - 0.5) * 0.7,
                phase: random.uniform() * 6.0,
                delay: random.uniform(),
                clock_error: (random.uniform() - 0.5) * 1e-4,
                phase_noise: 0.002,
                inverted: run % 2 == 1,
                seed: run + 1,
                ..Channel::default()
            };
            let samples = channel.samples(&symbols);
            let mut receiver = Receiver::new(ReceiverConfig {
                sample_rate: SAMPLE_RATE,
                symbol_rate: SYMBOL_RATE,
                roll_off: 0.2,
                max_offset_hz: 1e6,
            })
            .unwrap();
            let mut decoder = FecDecoder::new(header.modcod, false, DEFAULT_ITERATIONS).unwrap();
            let mut soft: Vec<Vec<i8>> = Vec::new();
            let mut first = None;
            for (i, block) in samples.chunks(16_384).enumerate() {
                let start = Instant::now();
                receiver.process(block, |f| soft.push(f.soft.to_vec()));
                time += start.elapsed();
                if first.is_none() && !soft.is_empty() {
                    first = Some((i + 1) as f64 * 16_384.0 / SAMPLE_RATE * 1e3);
                }
            }
            count += samples.len();
            match first {
                Some(first) => worst = worst.max(first),
                None => no_lock += 1,
            }
            for soft in &soft {
                frames += 1;
                let valid = decoder.decode(soft).unwrap().valid;
                assert!(!valid || sent.iter().any(|f| f == decoder.frame()));
                lost += u32::from(!valid);
            }
        }
        let each = time.as_secs_f64() / count as f64;
        println!(
            "{es_n0:8.1}  {runs:4}  {no_lock:7}  {frames:6}  {lost:4}  {worst:22.0}  {:18.1}  {:6.1} %",
            each * 1e9,
            each * SAMPLE_RATE * 100.0
        );
    }
}
