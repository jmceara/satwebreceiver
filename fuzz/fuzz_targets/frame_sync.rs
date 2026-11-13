// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the frame synchronizer (`swr_decoder::sync`, task 079): soft symbols from the
//! air are untrusted. The first bytes choose a configuration (pattern, offset, frame length,
//! thresholds, counts, window); the rest is the stream, pushed in pieces whose lengths the data
//! also chooses, with gaps. Properties: no panic; every delivered frame has the frame length; no
//! push delivers more than `max_frames`.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/sync.rs`, `hostile_input_never_panics`).
//!
//! Run, from the repository root's `fuzz/` folder:
//! `cargo +nightly fuzz run frame_sync`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_decoder::sync::{FrameSync, FrameSyncConfig, SyncOutput, SyncPattern};

fuzz_target!(|data: &[u8]| {
    let Some((head, stream)) = data.split_at_checked(16) else {
        return;
    };
    let len = 1 + usize::from(head[0] % 64);
    let pattern: Vec<u8> = (0..len)
        .map(|k| (u64::from_le_bytes(head[8..16].try_into().unwrap_or([0; 8])) >> (k % 64)) as u8 & 1)
        .collect();
    let offset = usize::from(head[1] % 32);
    let frame_symbols = offset + len + 1 + usize::from(u16::from_le_bytes([head[2], head[3]]) % 4096);
    let search = u32::from(head[4]) % len as u32;
    let track = search + u32::from(head[5]) % (len as u32 - search);
    let Ok(pattern) = SyncPattern::new(&pattern, offset) else {
        return;
    };
    let config = FrameSyncConfig {
        pattern,
        frame_symbols,
        resolve_inversion: head[6] & 1 == 1,
        search_threshold: search,
        track_threshold: track,
        confirm: 1 + u32::from(head[6] >> 1) % 4,
        tolerate: u32::from(head[7] % 8),
        slip_window: usize::from(head[7] >> 3).min((frame_symbols - 1) / 2),
    };
    let Ok(mut sync) = FrameSync::new(&config) else {
        return;
    };
    let symbols: Vec<i8> = stream.iter().map(|&b| b as i8).collect();
    let mut rest = &symbols[..];
    let mut piece = 1 + usize::from(head[0]) * 37;
    while !rest.is_empty() {
        let (now, later) = rest.split_at(piece.min(rest.len()));
        let bound = sync.max_frames(now.len());
        let mut frames = 0usize;
        sync.push(now, &mut |o| {
            if let SyncOutput::Frame(_, f) = o {
                assert_eq!(f.len(), frame_symbols);
                frames += 1;
            }
        });
        assert!(frames <= bound);
        if now.first().is_some_and(|&b| b == i8::MIN) {
            sync.discontinuity(&mut |_| {});
        }
        rest = later;
        piece = 1 + (piece * 7 + 13) % 5000;
    }
});
