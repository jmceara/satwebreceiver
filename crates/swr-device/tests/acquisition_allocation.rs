// SPDX-License-Identifier: GPL-3.0-or-later

//! The acquisition thread allocates nothing in steady state: a counting global allocator counts
//! the allocations made on that thread between its 100th and its 1100th published block, while
//! subscribers read, stall, lose blocks, attach and detach. No hardware.
//!
//! The allocator counts only on threads that enabled counting; the acquisition thread enables it
//! through the `test-support` hook, so the harness and the other threads do not interfere. Its own
//! binary: the hook can be installed once per process.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{EventBus, OverflowPolicy, SampleFormat};
use swr_device::{
    AcquisitionSettings, ConnectionManager, ConnectionSettings, DeviceId, DeviceManager,
    DiscoverySettings, DriverSource, ManualClock, SubscriberSpec, set_published_hook,
};
use swr_sdr_hal::contract::{AgcSetting, DeviceSettings, GainMode, Hertz, SamplesPerSecond};
use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};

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
const TO: u64 = 1_100;

/// Runs on the acquisition thread after each published block.
fn hook(blocks: u64) {
    if blocks == FROM {
        COUNTING.with(|c| c.set(true));
    } else if blocks == TO {
        COUNTING.with(|c| c.set(false));
        MEASURED.store(true, Ordering::Release);
    }
}

#[test]
fn the_acquisition_thread_allocates_nothing_in_steady_state() {
    set_published_hook(hook);
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::Unpaced,
        ..SimulatedUnit::new("acq-alloc", Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse("simulated:sn:SIM-acq-alloc").unwrap();
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    devices.scan_now();
    let manager = ConnectionManager::with_clock(
        devices,
        ConnectionSettings {
            acquisition: AcquisitionSettings {
                block_samples: 1024,
                pool_blocks: 16,
                read_timeout: Duration::from_millis(5),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
        Arc::new(ManualClock::new()),
    );
    manager.connect(&id).unwrap();
    manager
        .configure(
            &id,
            &DeviceSettings {
                frequency: Hertz(100_000_000),
                sample_rate: SamplesPerSecond(250_000),
                bandwidth: None,
                gain: GainMode::Stages(Vec::new()),
                agc: AgcSetting::Off,
                bias_tee: false,
                format: SampleFormat::Cu8,
                device_settings: Vec::new(),
            },
        )
        .ok();
    // A reader, a stalled tap that keeps dropping its oldest block, and subscribers that come and
    // go while the measurement runs.
    let mut reader = manager
        .subscribe(
            &id,
            &SubscriberSpec::new("reader", 8, OverflowPolicy::DropNewest),
        )
        .unwrap();
    let stalled = manager
        .subscribe(
            &id,
            &SubscriberSpec::new("stalled", 2, OverflowPolicy::DropOldest),
        )
        .unwrap();
    manager.start_stream(&id).unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut churn = 0u32;
    while !MEASURED.load(Ordering::Acquire) {
        assert!(Instant::now() < deadline, "the measurement did not finish");
        while reader.try_pop().is_ok() {}
        churn += 1;
        if churn.is_multiple_of(50) {
            let visitor = manager
                .subscribe(
                    &id,
                    &SubscriberSpec::new("visitor", 1, OverflowPolicy::DropNewest),
                )
                .unwrap();
            thread::sleep(Duration::from_millis(1));
            drop(visitor);
        }
        thread::sleep(Duration::from_micros(200));
    }
    let status = manager.acquisition(&id).unwrap();
    assert!(status.subscribers.iter().any(|s| s.queue.lost() > 0));
    drop(stalled);
    manager.shutdown(Duration::from_secs(10));
    simulated::uninstall(installed.descriptor());
    assert_eq!(
        ALLOCATIONS.load(Ordering::Relaxed),
        0,
        "allocations on the acquisition thread in steady state"
    );
}
