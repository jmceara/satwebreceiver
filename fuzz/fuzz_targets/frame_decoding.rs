// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the transfer-frame parser and the virtual channel demultiplexer
//! (`swr_decoder::frame`, task 081): frames from the air are untrusted. The input is cut into
//! frames whose lengths and times the input chooses. Properties: no panic; the channel table never
//! exceeds its maximum; every frame is counted once (delivered, fill, rejected, duplicate or
//! overflow).
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/frame.rs`, `hostile_frames_never_panic`).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run frame_decoding`

#![no_main]

use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use swr_decoder::frame::{DemuxConfig, Demultiplexer};

fuzz_target!(|data: &[u8]| {
    let Some((&head, rest)) = data.split_first() else {
        return;
    };
    let max_channels = usize::from(head % 64) + 1;
    let Ok(mut demux) = Demultiplexer::new(&DemuxConfig {
        frame_octets: 32,
        version: 1,
        fill_channel: Some(63),
        max_channels,
        max_frame_rate: if head & 0x80 == 0 { 56.6 } else { 0.0 },
        reset_threshold: 1 << 23,
        accept_nonzero_spare: head & 0x40 != 0,
    }) else {
        return;
    };
    let mut at = 0usize;
    let mut time = 0u64;
    while at < rest.len() {
        let len = if rest[at] & 0x0F == 0 {
            usize::from(rest[at] >> 2)
        } else {
            32
        };
        time += u64::from(rest[at]);
        at += 1;
        let end = (at + len).min(rest.len());
        let _ = demux.push(&rest[at..end], Some(Duration::from_millis(time)));
        assert!(demux.channels().len() <= max_channels);
        at = end;
    }
    let c = demux.counters();
    assert_eq!(
        c.frames,
        c.data_frames + c.fill_frames + c.rejected + c.duplicates + c.overflow
    );
});
