// SPDX-License-Identifier: GPL-3.0-or-later

//! A running pipeline allocates nothing per batch in steady state
//! (docs/modules/swr-pipeline.md#execution-control): a counting global allocator counts the
//! allocations of the worker threads between the 300th and the 1300th block, with four units
//! linked by bounded queues (the return path of the links included). No hardware.
//!
//! Counting is enabled per thread by the stages themselves (each catalog stage is wrapped so that
//! its first call turns counting on for its thread), so the harness, the feeding thread and the
//! supervisor do not interfere. Its own binary: one global allocator per process.

#![allow(clippy::unwrap_used, clippy::panic, clippy::too_many_lines)]

mod support;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use swr_core::{Room, ThreadManager, Unit};
use swr_pipeline::catalog::factories;
use swr_pipeline::{
    Command, CommandOutcome, ExecutionPlan, MetricsPolicy, Pipeline, PipelineIo, Placement,
    PlacementPolicy, StageRegistry, StageValues, SupervisorOptions,
};
use swr_plugin::{
    BuildContext, BuildError, DataKind, Outcome, Output, ParameterDescriptor, ParameterError,
    ParameterSet, ParameterValue, Requirement, Stage, StageCounters, StageFactory, StageInfo,
};

use support::{Feed, chain, instance, platform, wait_for};

struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
}

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

// A test-only global allocator needs `unsafe` (the `GlobalAlloc` contract). It only forwards to
// `System` and counts; it is not part of any production binary.
#[allow(unsafe_code)]
// SAFETY: every method forwards its arguments unchanged to the system allocator, which upholds the
// `GlobalAlloc` contract; counting touches only a `const`-initialized thread local and a static
// atomic, which do not allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was returned by `System` for this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if COUNTING.with(Cell::get) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        // SAFETY: `ptr` was returned by `System` for `layout`; the caller upholds `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// A catalog stage that turns counting on for the thread that runs it.
struct Counted(Box<dyn Stage>);

impl Stage for Counted {
    fn info(&self) -> &StageInfo {
        self.0.info()
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        COUNTING.with(|c| c.set(true));
        self.0.process(input, output)
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.0.flush(output)
    }

    fn reset(&mut self) {
        self.0.reset();
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.0.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        self.0.counters()
    }
}

/// The catalog factory of the same kind, building counted stages.
struct CountedFactory(Arc<dyn StageFactory>);

impl StageFactory for CountedFactory {
    fn kind(&self) -> &str {
        self.0.kind()
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        self.0.parameters()
    }

    fn requirements(&self) -> &[Requirement] {
        self.0.requirements()
    }

    fn output_rate(&self, parameters: &ParameterSet, input_rate: f64) -> f64 {
        self.0.output_rate(parameters, input_rate)
    }

    fn build(
        &self,
        parameters: &ParameterSet,
        context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        Ok(Box::new(Counted(self.0.build(parameters, context)?)))
    }
}

#[test]
fn a_running_pipeline_allocates_nothing_per_batch() {
    let mut registry = StageRegistry::new();
    for factory in factories() {
        registry
            .register(Arc::new(CountedFactory(factory)))
            .unwrap();
    }
    let graph = chain(
        &[
            (
                "convert",
                "engine.convert",
                DataKind::Iq,
                DataKind::Complex,
                None,
            ),
            (
                "dc",
                "engine.dc_block",
                DataKind::Complex,
                DataKind::Complex,
                Some(2),
            ),
            (
                "shift",
                "engine.frequency_shift",
                DataKind::Complex,
                DataKind::Complex,
                Some(3),
            ),
            (
                "filter",
                "engine.lowpass",
                DataKind::Complex,
                DataKind::Complex,
                Some(2),
            ),
        ],
        false,
    );
    let feed = Feed::new(64);
    let threads = ThreadManager::new();
    let policy = PlacementPolicy {
        placement: Placement::PerStage,
        max_units: 4,
    };
    let plan = ExecutionPlan::new(&graph, platform().profile(), policy);
    assert_eq!(plan.units().len(), 4);
    // Metrics on (task 073), with a snapshot every 10 ms: collection adds nothing per batch.
    let pipeline = Pipeline::spawn_with(
        instance(&graph, &registry, &StageValues::new()),
        plan,
        PipelineIo {
            source: feed.opener(16, 0, false),
            sink: None,
            observer: None,
        },
        &threads,
        SupervisorOptions {
            metrics: MetricsPolicy {
                enabled: true,
                interval: Duration::from_millis(10),
            },
            ..SupervisorOptions::default()
        },
    )
    .unwrap();
    let controller = pipeline.controller();
    assert_eq!(
        controller
            .execute_blocking(Command::Start, Duration::from_secs(60))
            .unwrap(),
        CommandOutcome::Started
    );
    // The "acquisition": as fast as the pipeline takes the blocks, never losing one.
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let delivered = {
        let queue = feed.queue.lock().unwrap().clone().unwrap();
        move || queue.stats().delivered
    };
    let feeder = thread::spawn(move || {
        let mut n = 0;
        loop {
            match sender.wait_room(Duration::from_millis(50)) {
                Room::Available => {}
                Room::Timeout => continue,
                Room::Closed => return n,
            }
            let Some(block) = feed.block(n) else {
                thread::yield_now();
                continue;
            };
            assert!(sender.push(block).is_queued());
            n += 1;
            if n == 1_600 {
                return n;
            }
        }
    });
    wait_for("the warm-up", || delivered() >= 300);
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    // The units warmed up by allocating their first units: counting is on for their threads.
    assert!(before > 0, "counting never started on a worker thread");
    wait_for("the measured blocks", || delivered() >= 1_300);
    let during = ALLOCATIONS.load(Ordering::Relaxed) - before;
    assert_eq!(
        during, 0,
        "allocations on the worker threads in steady state"
    );
    let metrics = controller.metrics();
    let run = metrics.run.unwrap();
    assert!(run.collected && run.running);
    assert!(
        run.stages.iter().all(|s| s.units_in >= 1_000),
        "{:?}",
        run.stages
    );
    let status = controller.status();
    for link in &status.links {
        assert_eq!(link.lost(), 0, "{link:?}");
    }
    assert_eq!(status.source.unwrap().lost(), 0);
    assert_eq!(feeder.join().unwrap(), 1_600);
    pipeline.shutdown(Duration::from_secs(30)).unwrap();
}
