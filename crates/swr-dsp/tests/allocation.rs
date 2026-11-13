// SPDX-License-Identifier: GPL-3.0-or-later

//! The FFT engine, the NCO mixer and the FIR filters allocate nothing after they are configured: a
//! counting global allocator observes steady-state processing (frames, rate decimation, history
//! wrap), resets, mixing with a shift change, the direct, decimating and overlap-save filters, and
//! the resamplers and their chain, and the demodulation blocks (gain control, carrier and timing
//! recovery, soft symbols).
//!
//! The allocator wraps the system allocator and only counts on the thread that enabled counting,
//! so allocations of the test harness and of the other tests, which run on other threads, do not
//! interfere.

#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_core::Cf32;
use swr_dsp::dc::{DcBlocker, ImbalanceEstimator};
use swr_dsp::demod::{
    Agc, AgcConfig, CostasConfig, CostasLoop, SoftConfig, SoftQuantizer, SymbolSync,
    SymbolSyncConfig,
};
use swr_dsp::fft::{FftConfig, FftEngine, FftLimits, Window};
use swr_dsp::filter::{DecimatingFir, FftFir, Fir, LowpassSpec, lowpass, root_raised_cosine};
use swr_dsp::freq::Mixer;
use swr_dsp::resample::{
    ArbitraryResampler, RationalResampler, ResamplerChain, ResamplerSpec, plan,
};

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

const LIMITS: FftLimits = FftLimits {
    max_size: 65_536,
    max_frames_per_second: 60,
};

#[test]
fn steady_state_processing_allocates_nothing() {
    for (size, window, overlap, block) in [
        (1024, Window::Hann, 0.75, 4096),
        (65_536, Window::BlackmanHarris, 0.5, 65_536),
        (256, Window::Rectangular, 0.0, 100),
    ] {
        let mut engine = FftEngine::new(
            FftConfig {
                size,
                window,
                overlap,
                sample_rate: 2_000_000,
                frames_per_second: 60,
            },
            &LIMITS,
        )
        .unwrap();
        let input: Vec<Cf32> = (0..block)
            .map(|n| Cf32::new((n as f32 * 0.01).cos(), (n as f32 * 0.01).sin()))
            .collect();
        // Warm-up outside the counted section (first frame, lazy state of the library).
        engine.process(&input, |_| {});
        let mut produced = 0;
        let mut level = 0.0f32;
        let count = allocations_during(|| {
            for _ in 0..(4_000_000 / block) {
                produced += engine.process(&input, |s| level += s.dbfs[0]);
            }
            engine.reset();
            engine.process(&input, |_| {});
        });
        assert_eq!(count, 0, "size {size}");
        assert!(produced > 10, "size {size}: {produced} spectra");
        assert!(level.is_finite());
    }
}

#[test]
fn dc_blocker_and_imbalance_estimator_allocate_nothing() {
    let mut blocker = DcBlocker::new(48_000.0, 0.01).unwrap();
    let mut estimator = ImbalanceEstimator::new();
    let input: Vec<Cf32> = (0..4096)
        .map(|n| Cf32::new(0.1 + (n as f32 * 0.05).cos(), (n as f32 * 0.05).sin()))
        .collect();
    let mut block = input.clone();
    let mut out = vec![Cf32::default(); 4096];
    blocker.process(&mut block);
    let count = allocations_during(|| {
        for round in 0..200 {
            blocker.process(&mut block);
            blocker.process_into(&input, &mut out).unwrap();
            blocker.process_flagged(&mut block, round % 50 == 0);
            blocker
                .set_time_constant(0.01 + f64::from(round) * 1e-4)
                .unwrap();
            estimator.update(&out);
        }
        blocker.reset();
        estimator.reset();
    });
    assert_eq!(count, 0);
    assert!(blocker.dc().magnitude().is_finite());
}

#[test]
fn the_counter_sees_allocations() {
    let count = allocations_during(|| {
        let engine = FftEngine::new(
            FftConfig {
                size: 1024,
                window: Window::Hann,
                overlap: 0.0,
                sample_rate: 1_000_000,
                frames_per_second: 10,
            },
            &LIMITS,
        )
        .unwrap();
        drop(engine);
    });
    assert!(count >= 5, "configuration allocates the plan and buffers");
}

#[test]
fn mixing_and_changing_the_shift_allocate_nothing() {
    let mut mixer = Mixer::new(3_000_000.0, 250_000.0).unwrap();
    let input = vec![Cf32::new(0.5, 0.25); 16_384];
    let mut output = vec![Cf32::default(); 16_384];
    let count = allocations_during(|| {
        for round in 0..200 {
            mixer.process_into(&input, &mut output).unwrap();
            mixer.process(&mut output);
            if round % 50 == 0 {
                mixer.set_shift(-100_000.0 - f64::from(round)).unwrap();
            }
        }
        mixer.reset();
    });
    assert_eq!(count, 0);
}

#[test]
fn filtering_allocates_nothing() {
    let taps = lowpass(&LowpassSpec {
        sample_rate: 1_000_000.0,
        passband_hz: 100_000.0,
        transition_hz: 50_000.0,
        attenuation_db: 60.0,
    })
    .unwrap();
    let rrc = root_raised_cosine(4, 0.3, 16).unwrap();
    let complex: Vec<Cf32> = rrc.iter().map(|&h| Cf32::new(h, 0.0)).collect();
    let mut fir = Fir::new(&taps).unwrap();
    let mut complex_fir = Fir::new(&complex).unwrap();
    let mut decimator = DecimatingFir::new(&taps, 4).unwrap();
    let mut fast = FftFir::new(&rrc).unwrap();
    let input = vec![Cf32::new(0.5, -0.25); 4099];
    let mut output = vec![Cf32::default(); 4099];
    let count = allocations_during(|| {
        for _ in 0..20 {
            fir.process(&input, &mut output).unwrap();
            fir.process_in_place(&mut output);
            complex_fir.process(&input, &mut output).unwrap();
            decimator.process(&input, &mut output).unwrap();
            fast.process(&input, &mut output).unwrap();
        }
        fir.reset();
        decimator.reset();
        fast.reset();
    });
    assert_eq!(count, 0);
}

#[test]
fn resampling_allocates_nothing() {
    let spec = ResamplerSpec::default();
    let mut rational = RationalResampler::new(4, 5, &spec).unwrap();
    let mut arbitrary = ArbitraryResampler::new(0.618, &spec).unwrap();
    let mut chain =
        ResamplerChain::new(&plan(10_000_000, 1_854_000, &spec).unwrap(), 8192).unwrap();
    let input = vec![Cf32::new(0.5, -0.25); 20_000];
    let mut output = vec![Cf32::default(); 20_000];
    let count = allocations_during(|| {
        for _ in 0..5 {
            rational.process(&input, &mut output).unwrap();
            arbitrary.process(&input, &mut output).unwrap();
            chain.process(&input, &mut output).unwrap();
        }
        rational.reset();
        arbitrary.reset();
        chain.reset();
    });
    assert_eq!(count, 0);
}

#[test]
fn demodulation_blocks_allocate_nothing() {
    let rate = 1_854_000.0;
    let mut agc = Agc::new(rate, &AgcConfig::default()).unwrap();
    let mut costas = CostasLoop::new(
        rate,
        &CostasConfig {
            loop_bandwidth: 0.004,
            damping: 0.707,
            max_offset_hz: 120_000.0,
            lock_window: 4096,
            lock_on: 0.25,
            lock_off: 0.15,
        },
    )
    .unwrap();
    let mut sync = SymbolSync::new(
        &SymbolSyncConfig {
            samples_per_symbol: 2.0,
            loop_bandwidth: 0.001,
            damping: 0.707,
            max_deviation: 0.002,
            interpolator_taps: 8,
            interpolator_phases: 128,
            interpolator_bandwidth: 0.4,
            lock_window: 8192,
            lock_on: 0.82,
            lock_off: 0.80,
        },
        4096,
    )
    .unwrap();
    let mut soft = SoftQuantizer::new(&SoftConfig {
        target_mean_abs: 44.0,
        time_constant_symbols: 4096.0,
    })
    .unwrap();
    // A BPSK-like square wave of period 4 samples with a small carrier offset.
    let input: Vec<Cf32> = (0..4096)
        .map(|n| {
            let a = if (n / 2) % 2 == 0 { 0.1 } else { -0.1 };
            let p = n as f32 * 0.003;
            Cf32::new(a * p.cos(), a * p.sin())
        })
        .collect();
    let mut work = vec![Cf32::default(); 4096];
    let mut symbols = vec![Cf32::default(); sync.max_outputs(4096)];
    let mut bits = vec![0i8; symbols.len()];
    let mut produced = 0;
    let count = allocations_during(|| {
        for round in 0..200 {
            agc.process_into(&input, &mut work).unwrap();
            costas.process(&mut work);
            let n = sync.process(&work, &mut symbols).unwrap();
            soft.process(&symbols[..n], &mut bits).unwrap();
            produced += n;
            if round == 100 {
                sync.reset_history(false);
                agc.reset();
                costas.reset();
                soft.reset();
            }
        }
    });
    assert_eq!(count, 0);
    assert!(produced > 300_000);
}
