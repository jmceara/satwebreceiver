// SPDX-License-Identifier: GPL-3.0-or-later

//! The demodulator stages allocate nothing in steady state: once each stage has its spares, a
//! counting global allocator observes the six stages processing more blocks of a **synthetic**
//! signal (task 078; same allocator as `crates/swr-dsp/tests/allocation.rs`).

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_core::{PerformanceProfile, ProfileId, SelectionReason};
use swr_dsp::demod::testing::{BpskSpec, Rng, bpsk_signal};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::protocol::SYMBOL_RATE;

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
fn the_stages_allocate_nothing_in_steady_state() {
    let rate = 3_000_000.0;
    let mut rng = Rng::new(2);
    let symbols = rng.bpsk_symbols(150_000);
    let spec = BpskSpec {
        samples_per_symbol: rate / SYMBOL_RATE,
        frequency: 10_000.0 / rate,
        amplitude: 0.05,
        es_n0_db: Some(8.0),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    let mut chain = StageChain::new(rate, &profile, &[]).unwrap();
    let mut produced = 0usize;
    // Warm-up: the first units of each stage are allocated, then recycled as spares.
    let (warm, steady) = signal.split_at(100_000);
    chain.push(warm, false, &mut |s| produced += s.len());
    let allocations = count(|| {
        chain.push(steady, false, &mut |s| produced += s.len());
        // A discontinuity resets histories without allocating either.
        chain.push(&steady[..50_000], true, &mut |s| produced += s.len());
    });
    assert_eq!(allocations, 0, "allocations in steady state");
    assert!(produced > 140_000);
    assert_eq!(chain.data_errors(), 0);
}
