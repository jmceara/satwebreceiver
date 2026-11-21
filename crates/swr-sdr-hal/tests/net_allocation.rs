// SPDX-License-Identifier: GPL-3.0-or-later

//! The reader thread of the network transport allocates nothing in steady state (task 279): a
//! counting global allocator counts the allocations made on that thread between its 100th and its
//! 2100th chunk, while a slow consumer lets the ring fill, so blocks are both queued and dropped.
//! Loopback only.
//!
//! The allocator counts only on threads that enabled counting; the reader thread enables it
//! through the `test-support` chunk hook. Its own binary: the hook is installed once per process.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::Cu8;
use swr_sdr_hal::contract::{SampleBuffer, StreamReader};
use swr_sdr_hal::testing::net::{Endpoint, Resolver, StreamSlot, connect, set_chunk_hook};
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};

struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);
static MEASURED: AtomicBool = AtomicBool::new(false);

fn note_allocation() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// A test-only global allocator needs `unsafe` (the `GlobalAlloc` contract). It only forwards to
// `System` and counts; it is not part of any production binary.
#[allow(unsafe_code)]
// SAFETY: every method forwards its arguments unchanged to the system allocator, which upholds the
// `GlobalAlloc` contract; counting touches only a `const`-initialized thread local and a static
// atomic, which do not allocate.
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

const FROM: u64 = 100;
const TO: u64 = 2_100;

/// Runs on the reader thread after each chunk.
fn hook(chunks: u64) {
    if chunks == FROM {
        COUNTING.with(|c| c.set(true));
    } else if chunks == TO {
        COUNTING.with(|c| c.set(false));
        MEASURED.store(true, Ordering::Release);
    }
}

#[test]
fn the_reader_thread_allocates_nothing_with_a_slow_consumer() {
    set_chunk_hook(hook);
    let server = TestServer::start(ServerScript {
        rate: None,
        chunk_bytes: 8192,
        ..ServerScript::default()
    })
    .unwrap();
    let endpoint = Endpoint::new("alloc", "127.0.0.1", server.port());
    let link = connect(&endpoint, &Resolver::SYSTEM).unwrap();
    let slot = StreamSlot::<Cu8>::new(4, 512);
    let connection = link.start(slot.sink(), 1024).unwrap();
    let mut reader = slot.start().unwrap();

    // A slow consumer: one small read every millisecond.
    let mut out = [Cu8::default(); 100];
    let deadline = Instant::now() + Duration::from_secs(60);
    while !MEASURED.load(Ordering::Acquire) {
        assert!(
            Instant::now() < deadline,
            "the reader thread never reached its chunk {TO}"
        );
        let _ = reader.read(SampleBuffer::from(&mut out[..]), Duration::from_millis(1));
        thread::sleep(Duration::from_millis(1));
    }
    assert!(connection.is_reading());
    assert!(
        slot.loss_counter().events.unwrap_or(0) > 0,
        "the ring was full at times"
    );
    assert_eq!(ALLOCATIONS.load(Ordering::Relaxed), 0);
}
