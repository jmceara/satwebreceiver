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

#[test]
fn the_frame_sync_stage_allocates_nothing_in_steady_state() {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use swr_core::{SoftBitsUnit, Unit};
    use swr_plugin::{BuildContext, Output, StageFactory, resolve};
    use swr_plugin_goes_hrit::frame_sync::{FrameSyncFactory, SyncReport};
    use swr_plugin_goes_hrit::protocol::HritSignal;

    // goesrecv's soft symbols of 40 frames (kept in the repository), played twice.
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/goes-hrit/goes19-hrit-softbits-nominal/input/softbits-1340-40.s8");
    let bytes = std::fs::read(path).unwrap();
    // Drop the 64 symbols after the last frame so that the replay continues frame by frame.
    let soft: Vec<i8> = bytes[1024..bytes.len() - 64]
        .iter()
        .map(|&b| b.cast_signed())
        .collect();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    let report = Arc::new(SyncReport::default());
    let factory = FrameSyncFactory::new(&HritSignal::GOES_R, Arc::clone(&report));
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let mut stage = factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap();
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut input = Unit::SoftBits(SoftBitsUnit::with_bound(16_448).unwrap());
    let mut frames = 0usize;
    let mut play =
        |stage: &mut Box<dyn swr_plugin::Stage>, output: &mut Output, input: &mut Unit| {
            for piece in soft.chunks(16_384) {
                if let Unit::SoftBits(unit) = input {
                    unit.clear();
                    unit.extend(piece).unwrap();
                }
                stage.process(input, output);
                loop {
                    let next = output.drain().next();
                    let Some(frame) = next else { break };
                    frames += 1;
                    output.recycle(frame);
                }
            }
        };
    play(&mut stage, &mut output, &mut input);
    let allocations = count(|| play(&mut stage, &mut output, &mut input));
    assert_eq!(allocations, 0);
    assert!(frames >= 79, "{frames}");
}
