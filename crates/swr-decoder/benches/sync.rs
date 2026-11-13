// SPDX-License-Identifier: GPL-3.0-or-later

//! Throughput of the frame synchronizer: searching through noise (every position tested) and
//! locked on a stream of 16 384-symbol frames with a 52-symbol marker (synthetic).
//!
//! Run with `cargo bench -p swr-decoder --bench sync`. Plain timing loop; results recorded in
//! `docs/modules/swr-decoder.md#frame-synchronization`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::hint::black_box;
use std::time::Instant;

use swr_decoder::sync::{FrameSync, FrameSyncConfig, SyncOutput, SyncPattern};

const FRAME: usize = 16_384;

fn main() {
    let mut x = 0x1234_5678_9ABC_DEF0u64;
    let mut next = move || {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    };
    let marker: Vec<u8> = (0..52).map(|_| (next() >> 63) as u8).collect();
    let config = FrameSyncConfig {
        pattern: SyncPattern::new(&marker, 12).unwrap(),
        frame_symbols: FRAME,
        resolve_inversion: true,
        search_threshold: 8,
        track_threshold: 16,
        confirm: 2,
        tolerate: 3,
        slip_window: 2,
    };
    let noise: Vec<i8> = (0..8 * FRAME).map(|_| (next() >> 56) as i8).collect();
    let mut with_markers = noise.clone();
    for f in 0..8 {
        for (k, &b) in marker.iter().enumerate() {
            with_markers[f * FRAME + 12 + k] = if b == 1 { -40 } else { 40 };
        }
    }
    for (name, data) in [("searching (noise)", &noise), ("locked", &with_markers)] {
        let mut sync = FrameSync::new(&config).unwrap();
        let mut frames = 0usize;
        let rounds = 40;
        let start = Instant::now();
        for _ in 0..rounds {
            for block in data.chunks(16_384) {
                sync.push(black_box(block), &mut |o| {
                    if let SyncOutput::Frame(..) = o {
                        frames += 1;
                    }
                });
            }
        }
        let ns = start.elapsed().as_secs_f64() * 1e9 / (rounds * data.len()) as f64;
        println!(
            "{name}: {ns:.2} ns per symbol ({:.2} % of one core at 927 000 symbols/s), {frames} frames",
            ns * 927_000.0 / 1e7
        );
    }
}
