// SPDX-License-Identifier: GPL-3.0-or-later

//! The block pool allocates nothing after it is created: a counting global allocator observes the
//! steady-state cycle (acquire, write, freeze, share, release) and the exhaustion path.
//!
//! The allocator wraps the system allocator and only counts on the thread that enabled counting,
//! so allocations of the test harness and of the other tests, which run on other threads, do not
//! interfere.

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_core::{BlockError, BlockPool, Cf32};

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
fn steady_state_cycles_allocate_nothing() {
    let pool = BlockPool::<Cf32>::new(4, 1024).unwrap();
    let source = vec![Cf32::new(0.5, -0.5); 1024];
    let count = allocations_during(|| {
        for sequence in 0..10_000u64 {
            let mut block = pool.try_acquire().unwrap();
            {
                let mut writer = block.write();
                writer.copy_from(&source).unwrap();
                writer.metadata_mut().sequence = sequence;
            }
            let shared = block.freeze();
            let consumers = [shared.clone(), shared.clone()];
            drop(shared);
            for consumer in &consumers {
                assert_eq!(consumer.read().samples().len(), 1024);
            }
        }
    });
    assert_eq!(count, 0);
    assert_eq!(pool.stats().acquired, 10_000);
    assert_eq!(pool.available(), 4);
}

#[test]
fn exhaustion_allocates_nothing() {
    let pool = BlockPool::<Cf32>::new(2, 16).unwrap();
    let held = [pool.try_acquire().unwrap(), pool.try_acquire().unwrap()];
    let count = allocations_during(|| {
        for _ in 0..1_000 {
            assert_eq!(pool.try_acquire().err(), Some(BlockError::Exhausted));
        }
    });
    assert_eq!(count, 0);
    assert_eq!(pool.stats().exhausted, 1_000);
    drop(held);
}

#[test]
fn the_counter_sees_allocations() {
    let count = allocations_during(|| {
        let pool = BlockPool::<Cf32>::new(2, 16).unwrap();
        drop(pool);
    });
    assert!(count >= 3, "pool creation allocates its slots and buffers");
}
