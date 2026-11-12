// SPDX-License-Identifier: GPL-3.0-or-later

//! The bounded queues allocate nothing after construction: a counting global allocator observes
//! push, pop, each overflow policy, the fan-out and a blocking pop woken from another thread.
//!
//! The allocator only counts on the threads that enabled counting, so allocations of the test
//! harness and of the other tests do not interfere.

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use swr_core::{BlockPool, Cf32, OverflowPolicy, bounded, fan_out};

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
fn push_and_pop_allocate_nothing_with_every_policy() {
    let pool = BlockPool::<Cf32>::new(8, 64).unwrap();
    for policy in [
        OverflowPolicy::DropNewest,
        OverflowPolicy::DropOldest,
        OverflowPolicy::Reject,
    ] {
        let (mut tx, mut rx) = bounded(4, policy).unwrap();
        let count = allocations_during(|| {
            for round in 0..10_000u32 {
                for _ in 0..6 {
                    // More than the capacity: every policy acts.
                    if let Ok(block) = pool.try_acquire() {
                        let _ = tx.push(block.freeze());
                    }
                }
                if round % 2 == 0 {
                    while rx.try_pop().is_ok() {}
                }
            }
            let _ = rx.pop_timeout(Duration::from_millis(1));
        });
        assert_eq!(count, 0, "{policy:?}");
        assert!(tx.stats().lost() > 0);
    }
}

#[test]
fn fan_out_allocates_nothing() {
    let pool = BlockPool::<Cf32>::new(16, 64).unwrap();
    let (mut tx, mut rxs) = fan_out(&[
        (8, OverflowPolicy::DropNewest),
        (2, OverflowPolicy::DropOldest),
    ])
    .unwrap();
    let count = allocations_during(|| {
        for _ in 0..10_000 {
            if let Ok(block) = pool.try_acquire() {
                tx.push(&block.freeze());
            }
            while rxs[0].try_pop().is_ok() {}
        }
    });
    assert_eq!(count, 0);
    drop(rxs.pop());
}

#[test]
fn a_blocking_pop_woken_from_another_thread_allocates_nothing() {
    let (mut tx, mut rx) = bounded::<u64>(4, OverflowPolicy::DropNewest).unwrap();
    let (ready_tx, ready_rx) = mpsc::channel();
    let consumer = thread::spawn(move || {
        // Bind the thread and warm up before counting.
        let _ = rx.pop_timeout(Duration::from_millis(1));
        ready_tx.send(()).unwrap();
        let mut received = 0u64;
        let count = allocations_during(|| {
            while let Ok(r) = rx.pop_timeout(Duration::from_secs(10)) {
                received += 1 + r.lost;
            }
        });
        (count, received)
    });
    ready_rx.recv().unwrap();
    let count = allocations_during(|| {
        for n in 0..100_000 {
            let _ = tx.push(n);
            if n % 128 == 0 {
                thread::yield_now();
            }
        }
        tx.close();
    });
    let (consumer_count, received) = consumer.join().unwrap();
    assert_eq!(count, 0, "producer");
    assert_eq!(consumer_count, 0, "consumer");
    assert!(received > 0);
}
