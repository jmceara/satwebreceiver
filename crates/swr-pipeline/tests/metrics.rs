// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline metrics (docs/modules/swr-pipeline.md#metrics): throughput, processing time, link
//! occupancy and backpressure, end-to-end latency, processing ratio, absent values, the reset at
//! each start, the snapshot interval and its stretching under load. Synthetic source and test
//! stages with known rates and delays; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_possible_wrap
)]

mod support;

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    BlockMetadata, DegradationController, DegradationThresholds, EventBus, IqBlock, LoadSignal,
    Pushed, Sender, Subscription, ThreadManager, Unit,
};
use swr_pipeline::{
    Command, CommandOutcome, ExecutionPlan, MetricsPolicy, Pipeline, PipelineGraph, PipelineIo,
    PipelineMetrics, Placement, PlacementPolicy, RunMetrics, StageMetrics, StageRegistry,
    StageValues, SupervisorOptions,
};
use swr_plugin::testing::PassThrough;
use swr_plugin::{
    DataKind, KnownCounters, Outcome, Output, ParameterError, ParameterValue, Stage, StageCounters,
    StageInfo, WellKnown,
};

use support::{
    BLOCK, Events, FaultControl, Feed, TestFactory, chain, fault_registry, instance, platform,
    registry, wait_for,
};

const TIMEOUT: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------------------------
// Helpers

fn options(interval: Duration, bus: &EventBus<PipelineMetrics>) -> SupervisorOptions {
    SupervisorOptions {
        metrics: MetricsPolicy {
            enabled: true,
            interval,
        },
        metrics_bus: Some(bus.clone()),
        ..SupervisorOptions::default()
    }
}

fn spawn(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    placement: Placement,
    source: swr_pipeline::SourceOpener,
    options: SupervisorOptions,
) -> (Pipeline, Events) {
    let events = Events::default();
    let plan = ExecutionPlan::new(
        graph,
        platform().profile(),
        PlacementPolicy {
            placement,
            max_units: 8,
        },
    );
    let pipeline = Pipeline::spawn_with(
        instance(graph, registry, &StageValues::new()),
        plan,
        PipelineIo {
            source,
            sink: None,
            observer: Some(events.observer()),
        },
        &ThreadManager::new(),
        options,
    )
    .unwrap();
    (pipeline, events)
}

fn start(pipeline: &Pipeline) {
    assert_eq!(
        pipeline
            .controller()
            .execute_blocking(Command::Start, TIMEOUT)
            .unwrap(),
        CommandOutcome::Started
    );
}

/// `convert` (unit 1) → `second` of kind `kind` (unit 2 under `PerStage`, input link of `link`).
fn two_stages(kind: &str, link: u32) -> PipelineGraph {
    chain(
        &[
            (
                "convert",
                "engine.convert",
                DataKind::Iq,
                DataKind::Complex,
                None,
            ),
            (
                "second",
                kind,
                DataKind::Complex,
                DataKind::Complex,
                Some(link),
            ),
        ],
        false,
    )
}

/// Block `n` of the stream with the sample rate `rate` in its metadata, acquired at `time`.
fn block(feed: &Feed, n: u64, rate: f64, time: Option<Instant>) -> Option<IqBlock> {
    let mut block = feed.pool().try_acquire().ok()?;
    {
        let mut writer = block.write();
        for (i, s) in writer.buffer_mut().iter_mut().enumerate() {
            s.i = ((n as usize + i) % 512) as i16;
            s.q = -s.i;
        }
        writer.set_len(BLOCK).unwrap();
        *writer.metadata_mut() = BlockMetadata {
            sequence: n,
            sample_rate_hz: rate,
            monotonic_time: time,
            ..BlockMetadata::default()
        };
    }
    Some(IqBlock::from(block.freeze()))
}

/// Offers `count` blocks on schedule, one every `period` (a push late by a slow sleep does not
/// shift the next ones), each acquired `age` before it is offered. Never waits for the pipeline:
/// a full queue drops, like acquisition. Returns the blocks queued.
fn pace(
    sender: &mut Sender<IqBlock>,
    feed: &Feed,
    count: u64,
    period: Duration,
    rate: f64,
    age: Option<Duration>,
) -> (u64, Duration) {
    let begun = Instant::now();
    let mut queued = 0;
    let mut lag = Duration::ZERO;
    for n in 0..count {
        let due = begun + period * n as u32;
        if let Some(wait) = due.checked_duration_since(Instant::now()) {
            thread::sleep(wait);
        }
        lag = lag.max(Instant::now().saturating_duration_since(due));
        let time = age.and_then(|a| Instant::now().checked_sub(a));
        let Some(block) = block(feed, n, rate, time) else {
            continue;
        };
        if matches!(sender.push(block), Pushed::Accepted) {
            queued += 1;
        }
    }
    (queued, lag)
}

/// Whether the run kept its schedule: no block was offered more than 20 ms after its due time.
/// The nominal comparisons below need a run that was really paced as planned, whatever the
/// machine did while it ran.
fn on_schedule(lag: Duration) -> bool {
    lag < Duration::from_millis(20)
}

/// Whether the pipeline took every block that was offered: the processing queue of the run dropped
/// nothing. A pipeline whose threads a saturated machine schedules late falls behind a feeder that is
/// on schedule, and then the rates and times it measures are those of the machine.
fn kept_up(feed: &Feed) -> bool {
    feed.queue
        .lock()
        .unwrap()
        .clone()
        .is_some_and(|queue| queue.stats().lost() == 0)
}

/// Every snapshot waiting in `subscription`.
fn drain(subscription: &Subscription<PipelineMetrics>) -> Vec<PipelineMetrics> {
    let mut out = Vec::new();
    while let Some(delivery) = subscription.try_recv() {
        out.push(delivery.event);
    }
    out
}

/// The runs of `snapshots` taken while running with a window (rates present).
fn windows(snapshots: &[PipelineMetrics]) -> Vec<RunMetrics> {
    snapshots
        .iter()
        .filter_map(|m| m.run.clone())
        .filter(|r| r.running && r.window.is_some())
        .collect()
}

fn stage<'a>(run: &'a RunMetrics, id: &str) -> &'a StageMetrics {
    run.stages.iter().find(|s| s.stage == id).unwrap()
}

fn median(mut values: Vec<f64>) -> f64 {
    assert!(!values.is_empty(), "no value");
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

/// Whether this machine is too loaded to schedule the injected real-time pattern. The pipelines
/// hand each unit from thread to thread; on a saturated machine every handoff waits for the
/// scheduler, so a block "every 10 ms" is not offered every 10 ms, a stage that sleeps 4 ms
/// is not ready 4 ms later, and the nominal rates, times and fill levels these tests compare the
/// measurements with are not what was injected. This measures what the pipelines depend on, the
/// round trip of a message between two threads (the 75th percentile of forty, over 3 ms here,
/// where an idle machine takes tens of microseconds): the comparison with the plan is skipped
/// when it is slow, the invariants that hold at any speed (every block counted once, stages and
/// links consistent, rates agreeing with the sample counts) are not. The arithmetic of the
/// metrics is covered without a clock by the unit tests of the crate.
fn saturated() -> bool {
    let (to_echo, at_echo) = std::sync::mpsc::channel::<()>();
    let (from_echo, at_caller) = std::sync::mpsc::channel::<()>();
    let echo = thread::spawn(move || {
        while at_echo.recv().is_ok() {
            if from_echo.send(()).is_err() {
                return;
            }
        }
    });
    let mut trips: Vec<Duration> = (0..40)
        .map(|_| {
            let begun = Instant::now();
            to_echo.send(()).unwrap();
            at_caller.recv().unwrap();
            begun.elapsed()
        })
        .collect();
    drop(to_echo);
    let _ = echo.join();
    trips.sort();
    trips[30] > Duration::from_millis(3)
}

fn near(value: f64, expected: f64, tolerance: f64) -> bool {
    (value - expected).abs() <= expected * tolerance
}

/// A complex pass-through that declares two well-known counters: packets received (each unit)
/// and decoding errors (always 0 here: declared, so zero, not absent).
struct Counting {
    inner: PassThrough,
    info: StageInfo,
}

impl Stage for Counting {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        self.inner.process(input, output)
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.inner.flush(output)
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.inner.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        self.inner.counters()
    }

    fn well_known(&self) -> &'static [WellKnown] {
        &[WellKnown::PacketsReceived, WellKnown::DecodingErrors]
    }

    fn known_counters(&self, out: &mut KnownCounters) {
        out.set(WellKnown::PacketsReceived, self.inner.counters().units_in);
        out.set(WellKnown::DecodingErrors, 0);
        // Not declared: ignored by the engine.
        out.set(WellKnown::ImagesReceived, 99);
    }
}

fn counting_registry() -> StageRegistry {
    let mut registry = registry(Duration::ZERO, None);
    registry
        .register(TestFactory::new("test.counting", || {
            let inner = PassThrough::new(DataKind::Complex, BLOCK * 4);
            let mut info = inner.info().clone();
            "test.counting".clone_into(&mut info.kind);
            Box::new(Counting { inner, info })
        }))
        .unwrap();
    registry
}

// ---------------------------------------------------------------------------------------------
// Tests

#[test]
fn throughput_and_processing_time_match_the_injected_rate_and_delay() {
    // One block of 1 024 samples every 10 ms: 100 units and 102 400 samples per second, which
    // is also the sample rate the blocks declare (processing ratio 1). The second stage sleeps
    // 4 ms per unit: its time per batch (one unit) is at least 4 ms, about 40 % of a core.
    const PERIOD: Duration = Duration::from_millis(10);
    const DELAY: Duration = Duration::from_millis(4);
    const RATE: f64 = 102_400.0;
    let _serial = support::serial();
    let timed = !saturated();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let subscription = bus.subscribe(256);
    let (pipeline, events) = spawn(
        &two_stages("test.slow", 4),
        &registry(DELAY, None),
        Placement::PerStage,
        feed.opener(16, 0, false),
        options(Duration::from_millis(250), &bus),
    );
    start(&pipeline);
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let (queued, lag) = pace(&mut sender, &feed, 300, PERIOD, RATE, None);
    let timed = timed && on_schedule(lag);
    let snapshots = drain(&subscription);
    drop(sender);
    events.wait_ended(1);
    let timed = timed && kept_up(&feed);
    let runs = windows(&snapshots);
    assert!(runs.len() >= 4, "{} windows", runs.len());
    if timed {
        let of =
            |f: &dyn Fn(&RunMetrics) -> Option<f64>| median(runs.iter().filter_map(f).collect());
        let units = of(&|r| stage(r, "second").units_in_per_second);
        assert!(near(units, 100.0, 0.35), "units per second {units}");
        let samples = of(&|r| stage(r, "convert").items_in_per_second);
        assert!(near(samples, RATE, 0.35), "samples per second {samples}");
        let input = of(&|r| r.input_samples_per_second);
        assert!(near(input, RATE, 0.35), "input samples per second {input}");
        let ratio = of(&|r| r.processing_ratio);
        assert!(near(ratio, 1.0, 0.35), "processing ratio {ratio}");
        let mean = of(&|r| stage(r, "second").batch_time_mean.map(|d| d.as_secs_f64()));
        assert!(
            mean >= DELAY.as_secs_f64() && mean <= DELAY.as_secs_f64() + 0.025,
            "time per batch {mean}"
        );
        let busy = of(&|r| stage(r, "second").busy_percent);
        assert!((20.0..=80.0).contains(&busy), "busy {busy} %");
    }
    for run in &runs {
        let second = stage(run, "second");
        let max = second.batch_time_max.unwrap();
        assert!(
            max >= second.batch_time_mean.unwrap() && max >= DELAY,
            "{second:?}"
        );
        let convert = stage(run, "convert");
        if timed {
            assert!(convert.batch_time_mean.unwrap() < second.batch_time_mean.unwrap());
        }
        assert_eq!(convert.items_in_unit, Some("samples"));
        assert_eq!(second.items_out_unit, Some("samples"));
        assert_eq!(run.sample_rate, Some(RATE));
        let link = &run.links[0];
        assert!(
            link.occupancy <= link.capacity && link.high_water <= 4,
            "{link:?}"
        );
        assert!(link.from.starts_with("swr-u") && link.to.starts_with("swr-u"));
    }
    // The final snapshot: every block the queue delivered went through both stages.
    let last = pipeline.controller().metrics();
    let run = last.run.unwrap();
    assert!(!run.running);
    assert_eq!(run.window, None, "no rate once the run ended");
    let delivered = feed
        .queue
        .lock()
        .unwrap()
        .clone()
        .unwrap()
        .stats()
        .delivered;
    assert!(delivered <= queued);
    assert_eq!(stage(&run, "convert").units_in, delivered);
    assert_eq!(stage(&run, "convert").items_in, delivered * BLOCK as u64);
    assert_eq!(run.input_samples, Some(delivered * BLOCK as u64));
    assert_eq!(stage(&run, "second").units_in, delivered);
    assert_eq!(stage(&run, "second").units_out, delivered);
    assert_eq!(run.outputs, Some(delivered));
    assert!(stage(&run, "second").busy >= DELAY * delivered as u32);
    assert!(last.errors.stages.iter().all(|s| s.data_errors == 0));
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn a_slow_stage_fills_its_link_and_holds_the_producer() {
    // The second stage takes 10 ms per unit while blocks are offered every millisecond: its
    // input link stays full and the first unit spends most of its time held by backpressure.
    const LINK: u32 = 3;
    let _serial = support::serial();
    let timed = !saturated();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let subscription = bus.subscribe(256);
    let (pipeline, events) = spawn(
        &two_stages("test.slow", LINK),
        &registry(Duration::from_millis(10), None),
        Placement::PerStage,
        feed.opener(8, 0, false),
        options(Duration::from_millis(200), &bus),
    );
    start(&pipeline);
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let (_, lag) = pace(
        &mut sender,
        &feed,
        1_500,
        Duration::from_millis(1),
        2e6,
        None,
    );
    let timed = timed && on_schedule(lag);
    let snapshots = drain(&subscription);
    drop(sender);
    events.wait_ended(1);
    let runs = windows(&snapshots);
    assert!(runs.len() >= 4, "{} windows", runs.len());
    if timed {
        let held = median(
            runs.iter()
                .filter_map(|r| r.links[0].held_percent)
                .collect(),
        );
        assert!(held > 50.0, "producer held {held} % of the time");
        let busy = median(
            runs.iter()
                .filter_map(|r| stage(r, "second").busy_percent)
                .collect(),
        );
        assert!(busy > 70.0, "slow stage busy {busy} %");
    }
    for run in &runs {
        let link = &run.links[0];
        assert_eq!(link.capacity, LINK as usize);
        assert!(link.occupancy <= link.capacity, "{link:?}");
        if timed {
            assert_eq!(link.high_water, LINK as usize, "{link:?}");
            // The processing rate cannot follow a block per millisecond.
            assert!(
                run.processing_ratio.unwrap() < 0.5,
                "{:?}",
                run.processing_ratio
            );
        }
    }
    let last = pipeline.controller().metrics().run.unwrap();
    if timed {
        assert!(
            last.links[0].held > Duration::from_millis(500),
            "{:?}",
            last.links[0]
        );
    }
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn end_to_end_latency_follows_the_acquisition_time() {
    // Each block is acquired 100 ms before it is offered; the chain adds about 2 ms. The blocks
    // declare twice the rate they are offered at: the processing ratio is about 0.5.
    const AGE: Duration = Duration::from_millis(100);
    let _serial = support::serial();
    let timed = !saturated();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let subscription = bus.subscribe(256);
    let (pipeline, events) = spawn(
        &two_stages("test.slow", 4),
        &registry(Duration::from_millis(2), None),
        Placement::PerStage,
        feed.opener(16, 0, false),
        options(Duration::from_millis(250), &bus),
    );
    start(&pipeline);
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let begun = SystemTime::now();
    let (_, lag) = pace(
        &mut sender,
        &feed,
        200,
        Duration::from_millis(10),
        204_800.0,
        Some(AGE),
    );
    let timed = timed && on_schedule(lag);
    let snapshots = drain(&subscription);
    drop(sender);
    events.wait_ended(1);
    let timed = timed && kept_up(&feed);
    let runs = windows(&snapshots);
    assert!(runs.len() >= 4, "{} windows", runs.len());
    // The ratio is the input sample rate over the declared rate, at any speed.
    for run in &runs {
        if let (Some(ratio), Some(input)) = (run.processing_ratio, run.input_samples_per_second) {
            assert!(near(ratio, input / 204_800.0, 0.01), "{ratio} {input}");
        }
    }
    let mean = median(
        runs.iter()
            .filter_map(|r| r.latency.map(|l| l.mean.as_secs_f64()))
            .collect(),
    );
    assert!(mean >= AGE.as_secs_f64(), "latency {mean}");
    if timed {
        let ratio = median(runs.iter().filter_map(|r| r.processing_ratio).collect());
        assert!(near(ratio, 0.5, 0.35), "processing ratio {ratio}");
        assert!(mean < AGE.as_secs_f64() + 0.15, "latency {mean}");
    }
    for run in &runs {
        let latency = run.latency.unwrap();
        assert!(latency.count > 0);
        assert!(
            latency.max >= latency.mean && latency.mean >= AGE,
            "{latency:?}"
        );
        assert!(latency.p95 >= AGE, "{latency:?}");
        let last = run.last_output.unwrap();
        assert!(last >= begun && last <= SystemTime::now(), "{last:?}");
    }
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn a_value_that_does_not_exist_is_absent_not_zero() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let subscription = bus.subscribe(64);
    // Never ran: no run metrics, no well-known counter.
    let (pipeline, events) = spawn(
        &two_stages("test.counting", 4),
        &counting_registry(),
        Placement::Merged,
        feed.opener(32, 20, true),
        options(Duration::from_millis(50), &bus),
    );
    let never = pipeline.controller().metrics();
    assert!(never.sequence >= 1);
    assert!(never.run.is_none());
    assert!(never.known.is_empty());
    assert_eq!((never.runs, never.recoveries, never.discarded), (0, 0, 0));
    // A run of 20 blocks without acquisition time: no latency, but 20 outputs.
    let _ = drain(&subscription);
    start(&pipeline);
    events.wait_ended(1);
    let first = drain(&subscription)
        .into_iter()
        .find_map(|m| m.run.filter(|r| r.number == 1))
        .unwrap();
    // The first snapshot of a run has no window: no rate yet.
    assert_eq!(first.window, None);
    assert_eq!(first.input_samples_per_second, None);
    assert_eq!(stage(&first, "convert").units_in_per_second, None);
    let metrics = pipeline.controller().metrics();
    let run = metrics.run.unwrap();
    assert_eq!(run.outputs, Some(20));
    assert_eq!(run.latency, None);
    // Declared counters are present (zero included); undeclared ones are absent, even when the
    // stage writes them.
    for known in [metrics.known, stage(&run, "second").known] {
        assert_eq!(known.get(WellKnown::PacketsReceived), Some(20));
        assert_eq!(known.get(WellKnown::DecodingErrors), Some(0));
        assert_eq!(known.get(WellKnown::PacketsLost), None);
        assert_eq!(known.get(WellKnown::FilesReconstructed), None);
        assert_eq!(known.get(WellKnown::ImagesReceived), None);
    }
    assert!(stage(&run, "convert").known.is_empty());
    pipeline.shutdown(TIMEOUT).unwrap();
    // A pipeline without a declaring stage has no well-known counter at all.
    let (pipeline, events) = spawn(
        &two_stages("test.slow", 4),
        &registry(Duration::ZERO, None),
        Placement::Merged,
        feed.opener(32, 20, true),
        options(Duration::from_millis(50), &bus),
    );
    start(&pipeline);
    events.wait_ended(1);
    let metrics = pipeline.controller().metrics();
    assert_eq!(metrics.run.unwrap().outputs, Some(20));
    assert!(metrics.known.is_empty());
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn counters_reset_at_each_start_and_the_reset_is_visible() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let (pipeline, events) = spawn(
        &two_stages("test.slow", 4),
        &registry(Duration::ZERO, None),
        Placement::PerStage,
        feed.opener(32, 20, true),
        options(Duration::from_millis(50), &bus),
    );
    start(&pipeline);
    events.wait_ended(1);
    let first = pipeline.controller().metrics();
    let first_run = first.run.clone().unwrap();
    assert_eq!((first_run.number, first.runs), (1, 1));
    assert_eq!(stage(&first_run, "convert").units_in, 20);
    thread::sleep(Duration::from_millis(20));
    start(&pipeline);
    events.wait_ended(2);
    let second = pipeline.controller().metrics();
    let second_run = second.run.clone().unwrap();
    // Counted from 0 again (not 40), and the new run says so.
    assert_eq!((second_run.number, second.runs), (2, 2));
    assert!(second_run.started > first_run.started);
    assert_eq!(stage(&second_run, "convert").units_in, 20);
    assert_eq!(stage(&second_run, "second").units_out, 20);
    // One reset per start for every stage.
    assert!(second_run.stages.iter().all(|s| s.resets == 2));
    assert!(second.sequence > first.sequence);
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn data_errors_reach_the_snapshot() {
    let _serial = support::serial();
    let control = Arc::new(FaultControl::default());
    control.data_error_every.store(2, Ordering::Relaxed);
    let hostile = Arc::new(std::sync::atomic::AtomicU64::new(0));
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let (pipeline, events) = spawn(
        &two_stages("test.fault", 4),
        &fault_registry(&control, &hostile),
        Placement::Merged,
        feed.opener(48, 40, true),
        options(Duration::from_millis(50), &bus),
    );
    start(&pipeline);
    events.wait_ended(1);
    let metrics = pipeline.controller().metrics();
    let run = metrics.run.unwrap();
    assert_eq!(stage(&run, "second").units_in, 40);
    assert_eq!(stage(&run, "second").units_out, 20);
    let errors = metrics
        .errors
        .stages
        .iter()
        .find(|s| s.stage == "second")
        .unwrap();
    assert_eq!(errors.data_errors, 20);
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn snapshots_follow_the_interval_and_stretch_under_load() {
    const INTERVAL: Duration = Duration::from_millis(100);
    const SLACK: Duration = Duration::from_millis(5);
    let _serial = support::serial();
    let mut load = DegradationController::new(DegradationThresholds {
        elevated: 50,
        high: 70,
        critical: 90,
    });
    let feed = Feed::new(16);
    let bus = EventBus::new();
    let subscription = bus.subscribe(256);
    let mut options = options(INTERVAL, &bus);
    options.load = Some(load.state());
    let (pipeline, _events) = spawn(
        &two_stages("test.slow", 4),
        &registry(Duration::ZERO, None),
        Placement::Merged,
        feed.opener(8, 0, false),
        options,
    );
    let collect = |until: &dyn Fn(&[PipelineMetrics]) -> bool| {
        let mut seen = Vec::new();
        wait_for("the snapshots", || {
            while let Some(d) = subscription.try_recv() {
                seen.push(d.event);
            }
            until(&seen)
        });
        seen
    };
    let spacing = |seen: &[PipelineMetrics]| -> Vec<Duration> {
        seen.windows(2)
            .map(|w| w[1].time.duration_since(w[0].time).unwrap_or_default())
            .collect()
    };
    // Full rate: never more often than the interval.
    let seen = collect(&|s| s.len() >= 6);
    assert!(
        seen.iter()
            .all(|m| m.stretch == 1 && m.interval == INTERVAL)
    );
    assert!(seen.windows(2).all(|w| w[1].sequence == w[0].sequence + 1));
    for gap in spacing(&seen) {
        assert!(gap + SLACK >= INTERVAL, "{gap:?}");
    }
    // Operational information reduced (level High): the interval is stretched four times, and
    // the snapshot says so.
    assert_eq!(
        load.update(LoadSignal {
            cpu_percent: Some(80),
            ..LoadSignal::default()
        }),
        swr_core::DegradationLevel::High
    );
    let seen = collect(&|s| s.iter().filter(|m| m.stretch == 4).count() >= 3);
    let stretched: Vec<PipelineMetrics> = seen.into_iter().filter(|m| m.stretch == 4).collect();
    for gap in spacing(&stretched) {
        assert!(gap + SLACK >= INTERVAL * 4, "{gap:?}");
    }
    // Back to normal.
    load.update(LoadSignal {
        cpu_percent: Some(10),
        ..LoadSignal::default()
    });
    let _ = collect(&|s| s.iter().any(|m| m.stretch == 1));
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn collection_can_be_turned_off() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let bus = EventBus::new();
    let mut options = options(Duration::from_millis(50), &bus);
    options.metrics.enabled = false;
    let (pipeline, events) = spawn(
        &two_stages("test.slow", 4),
        &registry(Duration::ZERO, None),
        Placement::PerStage,
        feed.opener(32, 20, true),
        options,
    );
    start(&pipeline);
    events.wait_ended(1);
    let run = pipeline.controller().metrics().run.unwrap();
    // Not measured: absent, never zero; the run itself is known.
    assert!(!run.collected);
    assert_eq!(run.number, 1);
    assert!(run.stages.is_empty() && run.links.is_empty());
    assert_eq!((run.outputs, run.input_samples), (None, None));
    assert_eq!(run.sample_rate, None);
    pipeline.shutdown(TIMEOUT).unwrap();
}
