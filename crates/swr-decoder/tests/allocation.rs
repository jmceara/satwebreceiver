// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame synchronizer allocates nothing after construction: a counting global allocator
//! observes it searching, confirming, tracking, slipping, losing and regaining the lock on a
//! **synthetic** stream (task 079; same allocator as `crates/swr-dsp/tests/allocation.rs`).

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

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
