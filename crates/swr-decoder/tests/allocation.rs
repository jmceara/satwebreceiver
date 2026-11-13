// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame synchronizer and the concatenated error-correction decoder allocate nothing after
//! construction: a counting global allocator observes the synchronizer searching, confirming,
//! tracking, slipping, losing and regaining the lock (task 079), and the decoder correcting clean,
//! corrected and uncorrectable frames (task 080), on **synthetic** streams (same allocator as
//! `crates/swr-dsp/tests/allocation.rs`).

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_decoder::code::ConvolutionalCode;
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionConfig};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{GaloisField, InterleavedRs, ReedSolomon, RsParameters};
use swr_decoder::sync::{FrameSync, FrameSyncConfig, SyncOutput, SyncPattern};

struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn note_allocation() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
    }
}

// A test-only global allocator needs `unsafe` (the `GlobalAlloc` contract). It only forwards to
// `System` and counts; it is not part of any production binary.
#[allow(unsafe_code)]
// SAFETY: every method forwards its arguments unchanged to the system allocator, which upholds the
// `GlobalAlloc` contract; counting touches only `const`-initialized thread locals, which do not
// allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was returned by `System` for this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        // SAFETY: `ptr` and `layout` come from this allocator; same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn count<F: FnOnce()>(f: F) -> usize {
    ALLOCATIONS.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    ALLOCATIONS.with(Cell::get)
}

#[test]
fn synchronizing_allocates_nothing() {
    const FRAME: usize = 4096;
    let marker: Vec<u8> = (0..52u32).map(|k| u8::from((k * 7 + 3) % 5 < 2)).collect();
    let config = FrameSyncConfig {
        pattern: SyncPattern::new(&marker, 12).unwrap(),
        frame_symbols: FRAME,
        resolve_inversion: true,
        search_threshold: 8,
        track_threshold: 16,
        confirm: 3,
        tolerate: 2,
        slip_window: 2,
    };
    // Frames with markers in alternating polarity, a slip, a stretch without markers, then
    // frames again; random-looking data from a fixed recurrence.
    let mut x = 0x2545_F491u64;
    let mut stream = Vec::new();
    for f in 0..40 {
        let mut frame: Vec<i8> = (0..FRAME)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 56) as i8
            })
            .collect();
        if !(20..26).contains(&f) {
            for (k, &b) in marker.iter().enumerate() {
                frame[12 + k] = if b == 1 { -50 } else { 50 };
            }
        }
        if f % 2 == 1 {
            for s in &mut frame {
                *s = s.saturating_neg();
            }
        }
        if f == 10 {
            frame.insert(100, 7);
        }
        stream.extend(frame);
    }
    let mut sync = FrameSync::new(&config).unwrap();
    let mut frames = 0usize;
    let mut events = 0usize;
    // Warm-up outside the count is not needed: the buffer is allocated at construction.
    let allocations = count(|| {
        for piece in stream.chunks(3000) {
            sync.push(piece, &mut |o| match o {
                SyncOutput::Frame(..) => frames += 1,
                SyncOutput::Transition(_) => events += 1,
            });
        }
        sync.discontinuity(&mut |_| {});
        sync.push(&stream, &mut |_| {});
        sync.reset();
    });
    assert_eq!(allocations, 0);
    assert!(frames > 30, "{frames}");
    assert!(events >= 3, "{events}");
}

#[test]
fn error_correction_allocates_nothing() {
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
    let code = ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).unwrap();
    let config = CorrectionConfig {
        code: code.clone(),
        marker: (0..32)
            .map(|i| u8::from((0x1ACF_FC1Du32 >> (31 - i)) & 1 == 1))
            .collect(),
        differential: false,
        block_octets: 1020,
        randomizer: Some(PnSequence::new(0x1A9, 0xFF, 1020).unwrap()),
        reed_solomon: Some(InterleavedRs::new(rs, 4).unwrap()),
    };
    // A clean frame of zeros (zero data, zero parity, no randomizer effect needed: the decoder
    // is exercised the same), the same with a few octet errors, and noise.
    let mut block = vec![0u8; 1020];
    PnSequence::new(0x1A9, 0xFF, 1020)
        .unwrap()
        .apply(&mut block);
    let mut bits: Vec<u8> = config.marker.clone();
    bits.extend((0..8160).map(|i| (block[i / 8] >> (7 - i % 8)) & 1));
    let clean: Vec<i8> = code
        .encode(&bits, 0)
        .iter()
        .map(|&b| if b == 1 { -40 } else { 40 })
        .collect();
    let mut damaged = clean.clone();
    for p in [400, 3000, 9000, 15_000] {
        for s in &mut damaged[p..p + 24] {
            *s = s.saturating_neg();
        }
    }
    let mut x = 0x1234_5678u64;
    let noise: Vec<i8> = (0..16_384)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 56) as i8
        })
        .collect();
    let short = clean[1..].to_owned();
    let frames = [&clean, &damaged, &noise, &short];
    let mut decoder = ConcatenatedDecoder::new(&config).unwrap();
    let mut valid = 0;
    let allocations = count(|| {
        for frame in frames {
            if let Ok(r) = decoder.decode(frame) {
                valid += usize::from(r.valid);
            }
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(valid, 2);
    let c = decoder.counters();
    assert_eq!(
        (c.frames, c.frames_uncorrectable, c.frames_refused),
        (3, 1, 1)
    );
    assert!(c.rs_corrected > 0);
}
