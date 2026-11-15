// SPDX-License-Identifier: GPL-3.0-or-later

//! The symbol snapshot (task 228) allocates nothing on its writer side: a counting global
//! allocator observes `offer` without a request, with a request, within the interval and while a
//! reader holds the frame.
//!
//! The allocator only counts on the threads that enabled counting, so allocations of the test
//! harness and of the other tests do not interfere.

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::time::Duration;

use swr_core::{Cf32, SNAPSHOT_CAPACITY, SymbolSnapshot};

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
        // SAFETY: `ptr` was returned by `System` for `layout`; the caller upholds `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

fn allocations_during(work: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.with(Cell::get);
    COUNTING.with(|c| c.set(true));
    work();
    COUNTING.with(|c| c.set(false));
    ALLOCATIONS.with(Cell::get) - before
}

#[test]
fn offer_allocates_nothing() {
    let block = vec![Cf32::new(0.5, -0.25); 4 * SNAPSHOT_CAPACITY];
    let every_time = SymbolSnapshot::with_interval(Duration::ZERO);
    let rarely = SymbolSnapshot::with_interval(Duration::from_secs(3600));
    let mut copies = 0;
    let count = allocations_during(|| {
        for round in 0..10_000 {
            // Without a request, with one, and within the interval.
            if round % 3 == 0 {
                every_time.request();
                rarely.request();
            }
            copies += usize::from(every_time.offer(&block));
            copies += usize::from(rarely.offer(&block));
            // While a reader holds the frame.
            every_time.request();
            every_time.with_frame_locked(|| every_time.offer(&block));
        }
    });
    assert_eq!(count, 0);
    assert!(copies > 3_000, "{copies}");
    let mut out = Vec::new();
    assert!(every_time.take(&mut out));
    assert_eq!(out.len(), SNAPSHOT_CAPACITY);
}
