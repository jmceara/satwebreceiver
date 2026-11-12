// SPDX-License-Identifier: GPL-3.0-or-later

//! The stage contract allocates nothing per unit in steady state: once the output has spares,
//! process, drain and recycle allocate nothing. A counting global allocator counts on this thread.

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_core::{Cf32, ComplexUnit, FrameUnit, PacketUnit, Unit};
use swr_plugin::testing::PassThrough;
use swr_plugin::{DataKind, Output, Stage};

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

fn steady_state_allocations(mut stage: PassThrough, input: &Unit) -> usize {
    let mut output = Output::with_capacity(1);
    for _ in 0..4 {
        stage.process(input, &mut output);
        let unit = output.drain().next().unwrap();
        output.recycle(unit);
    }
    let before = ALLOCATIONS.with(Cell::get);
    COUNTING.with(|c| c.set(true));
    for _ in 0..10_000 {
        let _ = stage.process(input, &mut output);
        let unit = output.drain().next().unwrap();
        output.recycle(unit);
    }
    COUNTING.with(|c| c.set(false));
    ALLOCATIONS.with(Cell::get) - before
}

#[test]
fn the_hand_off_allocates_nothing_in_steady_state() {
    let mut complex = ComplexUnit::with_bound(4096).unwrap();
    complex.extend(&vec![Cf32::new(1.0, 0.0); 4096]).unwrap();
    complex.header.discontinuity = true;
    assert_eq!(
        steady_state_allocations(
            PassThrough::new(DataKind::Complex, 4096),
            &Unit::Complex(complex)
        ),
        0
    );
    let mut frame = FrameUnit::with_bound(1024).unwrap();
    frame.set(&[7; 1024]).unwrap();
    assert_eq!(
        steady_state_allocations(
            PassThrough::new(DataKind::Frames, 1024),
            &Unit::Frame(frame)
        ),
        0
    );
    let mut packet = PacketUnit::with_bound(512).unwrap();
    packet.extend(&[1; 300]).unwrap();
    assert_eq!(
        steady_state_allocations(
            PassThrough::new(DataKind::Packets, 512),
            &Unit::Packet(packet)
        ),
        0
    );
}
