// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline error management (docs/modules/swr-pipeline.md#error-management): each failure class
//! leads to its state, counters and notices; failures stay inside the pipeline; the recovery is
//! bounded (mock clock); hostile input never crashes the process. Fault-injection test stages on
//! a synthetic source; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use proptest::prelude::*;
use swr_core::{BlockMetadata, Cs16, EventBus, IqBlock, ThreadManager};
use swr_pipeline::{
    Command, CommandError, CommandOutcome, ErrorNotice, ExecutionPlan, FailureClass, Hysteresis,
    ManualClock, Pipeline, PipelineGraph, PipelineIo, Placement, PlacementPolicy, ProductSink,
    Reason, RecoveryPolicy, StageRegistry, StageValues, State, StateKind, StatePolicy,
    SupervisorOptions,
};
use swr_plugin::DataKind;

use support::{
    BLOCK, FaultControl, Feed, RefusingSink, chain, fault_registry, instance, platform,
    product_chain, registry, wait_for,
};

const TIMEOUT: Duration = Duration::from_secs(60);

/// A push of the "acquisition" never waits for the pipeline: it takes microseconds. This bound
/// only tolerates the scheduling of a loaded test machine; a push that waited for a failed or
/// stalled pipeline would take as long as the failure (seconds).
const BLOCKED: Duration = Duration::from_millis(200);

fn states() -> StatePolicy {
    StatePolicy {
        window: Duration::from_millis(20),
        no_input: Hysteresis {
            raise_after: 50,
            clear_after: 2,
        },
        data_errors: Hysteresis {
            raise_after: 3,
            clear_after: 3,
        },
        sink_refused: Hysteresis {
            raise_after: 2,
            clear_after: 2,
        },
        ..StatePolicy::default()
    }
}

fn recovery() -> RecoveryPolicy {
    RecoveryPolicy {
        max_attempts: 3,
        initial_delay: Duration::from_secs(1),
        max_delay: Duration::from_secs(3),
        reset_window: Duration::from_secs(10),
        stall_after: Duration::from_millis(300),
        summary_interval: Duration::from_secs(60),
    }
}

/// `convert` → `fault`.
fn fault_chain() -> PipelineGraph {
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
                "fault",
                "test.fault",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
        ],
        false,
    )
}

struct Rig {
    feed: Feed,
    control: Arc<FaultControl>,
    pipeline: Pipeline,
    _threads: ThreadManager,
}

fn rig_with(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    sink: Option<Box<dyn ProductSink>>,
    options: SupervisorOptions,
    control: Arc<FaultControl>,
) -> Rig {
    let feed = Feed::new(64);
    let threads = ThreadManager::new();
    let platform = platform();
    let plan = ExecutionPlan::new(
        graph,
        platform.profile(),
        PlacementPolicy {
            placement: Placement::PerStage,
            max_units: 8,
        },
    );
    let pipeline = Pipeline::spawn_with(
        instance(graph, registry, &StageValues::new()),
        plan,
        PipelineIo {
            source: feed.opener(8, 0, false),
            sink,
            observer: None,
        },
        &threads,
        options,
    )
    .unwrap();
    Rig {
        feed,
        control,
        pipeline,
        _threads: threads,
    }
}

fn rig(options: SupervisorOptions) -> Rig {
    let control = Arc::new(FaultControl::default());
    let hostile = Arc::new(AtomicU64::new(0));
    let registry = fault_registry(&control, &hostile);
    rig_with(&fault_chain(), &registry, None, options, control)
}

fn options(clock: Option<&ManualClock>) -> SupervisorOptions {
    let mut options = SupervisorOptions {
        states: states(),
        recovery: recovery(),
        ..SupervisorOptions::default()
    };
    if let Some(clock) = clock {
        options.clock = Arc::new(clock.clone());
    }
    options
}

/// The "acquisition": offers a block every `interval` until `stop` is set (a block the pool
/// cannot give is lost, as acquisition counts it); returns the offers made and the longest time
/// one took (it must never wait for the pipeline).
fn feeder(
    feed: &Feed,
    interval: Duration,
    stop: &Arc<AtomicBool>,
    count: &Arc<AtomicU64>,
) -> JoinHandle<(u64, Duration)> {
    let feed = feed.clone();
    let stop = Arc::clone(stop);
    let count = Arc::clone(count);
    thread::spawn(move || {
        let mut n = 0;
        let mut offers = 0;
        let mut longest = Duration::ZERO;
        while !stop.load(Ordering::Relaxed) {
            if let Some(block) = feed.block(n)
                && let Some(sender) = feed.sender.lock().unwrap().as_mut()
            {
                let begun = Instant::now();
                let _ = sender.push(block);
                longest = longest.max(begun.elapsed());
                n += 1;
            }
            offers += 1;
            count.store(offers, Ordering::Relaxed);
            thread::sleep(interval);
        }
        (offers, longest)
    })
}

struct Feeding {
    stop: Arc<AtomicBool>,
    offers: Arc<AtomicU64>,
    handle: Option<JoinHandle<(u64, Duration)>>,
}

impl Feeding {
    fn start(feed: &Feed) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let offers = Arc::new(AtomicU64::new(0));
        let handle = Some(feeder(feed, Duration::from_millis(1), &stop, &offers));
        Self {
            stop,
            offers,
            handle,
        }
    }

    /// Waits until the acquisition made `n` offers: how many a loaded machine manages in a given
    /// time is not the property under test, so the tests wait for the count, not for the time.
    fn wait_offers(&self, n: u64) {
        wait_for("offers of the acquisition", || {
            self.offers.load(Ordering::Relaxed) >= n
        });
    }

    /// Stops feeding; the blocks offered and the longest push.
    fn end(mut self) -> (u64, Duration) {
        self.stop.store(true, Ordering::Relaxed);
        self.handle.take().unwrap().join().unwrap()
    }
}

impl Drop for Feeding {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn start(rig: &Rig) {
    assert_eq!(
        rig.pipeline
            .controller()
            .execute_blocking(Command::Start, TIMEOUT)
            .unwrap(),
        CommandOutcome::Started
    );
}

fn wait_state(rig: &Rig, what: &str, test: impl Fn(&State) -> bool) -> State {
    let controller = rig.pipeline.controller();
    let mut last = State::Available;
    wait_for(what, || {
        last = controller.state().state;
        test(&last)
    });
    last
}

fn code(state: &State) -> Option<&str> {
    state.reason().map(Reason::code)
}

/// The pipeline never left `Running` for `Error` or a recovery.
fn never_failed(rig: &Rig) {
    for t in rig.pipeline.controller().transitions() {
        assert_ne!(t.next.kind(), StateKind::Error, "{t:?}");
        if let State::Warning(reason) = &t.next {
            assert_eq!(reason.attempt(), None, "{t:?}");
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Each class

#[test]
fn data_errors_are_counters_and_only_a_sustained_rate_warns() {
    let _serial = support::serial();
    let rig = rig(options(None));
    // One unit in ten invalid: counted, no state change.
    rig.control.data_error_every.store(10, Ordering::Relaxed);
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    wait_for("data errors counted", || {
        controller.errors().stages[1].data_errors >= 20
    });
    assert_eq!(controller.state().state, State::Running);
    // Every unit invalid: Warning naming the stage.
    rig.control.data_error_every.store(1, Ordering::Relaxed);
    let warning = wait_state(&rig, "data error rate", |s| {
        code(s) == Some("pipeline.data_errors")
    });
    assert_eq!(warning.reason().unwrap().stage(), Some("fault"));
    assert_eq!(
        warning.reason().unwrap().key(),
        "pipelines.reason.dataErrors"
    );
    // Back to a low rate: Running again.
    rig.control.data_error_every.store(0, Ordering::Relaxed);
    wait_state(&rig, "rate back to normal", |s| *s == State::Running);
    let (_, longest) = feeding.end();
    assert!(longest < BLOCKED, "{longest:?}");
    never_failed(&rig);
    let errors = controller.errors();
    assert_eq!(errors.stages[1].recoverable + errors.stages[1].fatal, 0);
    assert_eq!(controller.refused_transitions(), 0);
}

#[test]
fn a_recoverable_failure_resets_the_stage_and_the_pipeline_continues() {
    let _serial = support::serial();
    let rig = rig(options(None));
    rig.control.recoverable_every.store(7, Ordering::Relaxed);
    start(&rig);
    let resets_at_start = rig.control.resets.load(Ordering::Relaxed);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    wait_for("recoverable failures", || {
        controller.errors().stages[1].recoverable >= 10
    });
    let errors = controller.errors();
    let stage = &errors.stages[1];
    assert_eq!(stage.stage, "fault");
    let last = stage.last.as_ref().unwrap();
    assert_eq!(last.class, FailureClass::Recoverable);
    assert_eq!(last.code, "test.injected_recoverable");
    assert_eq!(last.message, "the test stage lost its state as asked");
    // Each one reset the stage, and the stream went on.
    assert!(rig.control.resets.load(Ordering::Relaxed) - resets_at_start >= 10);
    let seen = rig.control.seen.load(Ordering::Relaxed);
    wait_for("still processing", || {
        rig.control.seen.load(Ordering::Relaxed) > seen + 20
    });
    assert_eq!(controller.state().state, State::Running);
    drop(feeding);
    never_failed(&rig);
}

#[test]
fn a_fatal_failure_recovers_with_bounded_attempts_and_increasing_delays() {
    let _serial = support::serial();
    let clock = ManualClock::new();
    let rig = rig(options(Some(&clock)));
    // Every run fails at its fifth unit.
    rig.control.fatal_after.store(5, Ordering::Relaxed);
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    let attempt = |n: u32| {
        let state = wait_state(&rig, "recovering", |s| {
            s.reason().and_then(Reason::attempt) == Some(n) && s.kind() == StateKind::Warning
        });
        let reason = state.reason().unwrap();
        assert_eq!(reason.code(), "test.injected_fatal");
        assert_eq!(reason.key(), "pipelines.reason.recovering");
        assert_eq!(reason.stage(), Some("fault"));
    };
    let delays = [1, 2, 3];
    for (n, delay) in (1..=3).zip(delays) {
        attempt(n);
        // The delay doubles, capped at three seconds; nothing happens until it passed.
        let mut next = None;
        wait_for("the next attempt is planned", || {
            let recovery = controller.errors().recovery;
            next = recovery.next_attempt_in.filter(|_| recovery.attempt == n);
            next.is_some()
        });
        let next = next.unwrap();
        assert!(next <= Duration::from_secs(delay), "{n}: {next:?}");
        assert!(
            next > Duration::from_millis(delay * 1000 - 500),
            "{n}: {next:?}"
        );
        let opened = rig.feed.opened.load(Ordering::Relaxed);
        thread::sleep(Duration::from_millis(150));
        assert_eq!(rig.feed.opened.load(Ordering::Relaxed), opened);
        clock.advance(Duration::from_secs(delay));
        // The restart is a normal start: a new source subscription.
        wait_for("restarted", || {
            rig.feed.opened.load(Ordering::Relaxed) > opened
        });
    }
    // The third restart failed too: Error, never a retry loop.
    let error = wait_state(&rig, "exhausted", |s| s.kind() == StateKind::Error);
    let reason = error.reason().unwrap();
    assert_eq!(reason.code(), "test.injected_fatal");
    assert_eq!(reason.key(), "pipelines.reason.recoveryExhausted");
    assert_eq!(reason.attempt(), Some(3));
    let opened = rig.feed.opened.load(Ordering::Relaxed);
    clock.advance(Duration::from_secs(600));
    thread::sleep(Duration::from_millis(200));
    assert_eq!(rig.feed.opened.load(Ordering::Relaxed), opened);
    let errors = controller.errors();
    assert_eq!(errors.recovery.restarts, 3);
    assert_eq!(errors.recovery.exhausted, 1);
    assert_eq!(errors.stages[1].fatal, 4);
    assert_eq!(errors.stages[0].fatal, 0);
    // The operator can always restart.
    rig.control.fatal_after.store(0, Ordering::Relaxed);
    start(&rig);
    wait_state(&rig, "running after a manual start", |s| {
        *s == State::Running
    });
    let (_, longest) = feeding.end();
    assert!(longest < BLOCKED, "{longest:?}");
    assert_eq!(controller.refused_transitions(), 0);
}

#[test]
fn a_recovery_that_succeeds_returns_to_running_and_resets_the_attempts() {
    let _serial = support::serial();
    let clock = ManualClock::new();
    let rig = rig(options(Some(&clock)));
    start(&rig);
    let _feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    wait_state(&rig, "running", |s| *s == State::Running);
    // Fail a few units from now (the stage counts the units of its run).
    let seen = rig.control.seen.load(Ordering::Relaxed);
    rig.control.fatal_after.store(seen + 5, Ordering::Relaxed);
    wait_state(&rig, "recovering", |s| s.kind() == StateKind::Warning);
    rig.control.fatal_after.store(0, Ordering::Relaxed);
    clock.advance(Duration::from_secs(1));
    wait_state(&rig, "running", |s| *s == State::Running);
    let pipeline: Vec<(StateKind, StateKind)> = controller
        .transitions()
        .iter()
        .filter(|t| t.stage.is_none())
        .map(|t| (t.previous.kind(), t.next.kind()))
        .collect();
    assert_eq!(
        pipeline,
        [
            (StateKind::Available, StateKind::Initializing),
            (StateKind::Initializing, StateKind::Running),
            (StateKind::Running, StateKind::Warning),
            (StateKind::Warning, StateKind::Running),
        ]
    );
    wait_for("one attempt made", || {
        controller.errors().recovery.attempt == 1
    });
    // Running for the reset window: the next failure starts again from attempt 1.
    clock.advance(Duration::from_secs(10));
    wait_for("attempts reset", || {
        controller.errors().recovery.attempt == 0
    });
    assert_eq!(controller.refused_transitions(), 0);
}

#[test]
fn a_panic_is_contained_as_a_fatal_failure_and_the_stages_are_kept() {
    let _serial = support::serial();
    let clock = ManualClock::new();
    let rig = rig(options(Some(&clock)));
    rig.control.panic_after.store(3, Ordering::Relaxed);
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    let state = wait_state(&rig, "panic contained", |s| s.kind() == StateKind::Warning);
    let reason = state.reason().unwrap();
    assert_eq!(reason.code(), "pipeline.stage_panicked");
    assert_eq!(reason.stage(), Some("fault"));
    assert_eq!(reason.attempt(), Some(1));
    let errors = controller.errors();
    assert_eq!(errors.stages[1].panics, 1);
    let last = errors.stages[1].last.as_ref().unwrap();
    // A safe message, never the panic payload.
    assert_eq!(last.message, "the stage stopped on an internal defect");
    // The supervisor answers, and the stages were not lost: the restart runs them again.
    rig.control.panic_after.store(0, Ordering::Relaxed);
    clock.advance(Duration::from_secs(1));
    wait_state(&rig, "running after the restart", |s| *s == State::Running);
    let seen = rig.control.seen.load(Ordering::Relaxed);
    wait_for("processing", || {
        rig.control.seen.load(Ordering::Relaxed) > seen + 10
    });
    let (_, longest) = feeding.end();
    assert!(longest < BLOCKED, "{longest:?}");
}

#[test]
fn a_stalled_stage_is_abandoned_and_the_instance_is_in_error() {
    let _serial = support::serial();
    let rig = rig(options(None));
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    wait_state(&rig, "running", |s| *s == State::Running);
    rig.control.stall.store(true, Ordering::Relaxed);
    let error = wait_state(&rig, "unresponsive", |s| s.kind() == StateKind::Error);
    let reason = error.reason().unwrap();
    assert_eq!(reason.code(), "pipeline.stage_unresponsive");
    assert_eq!(reason.key(), "pipelines.reason.stageUnresponsive");
    assert_eq!(reason.stage(), Some("fault"));
    let errors = controller.errors();
    assert_eq!(errors.abandoned_threads, 1);
    assert_eq!(errors.stages[1].stalls, 1);
    // The "acquisition" never waited, during the stall or after it.
    thread::sleep(Duration::from_millis(100));
    // Its stages are inside the abandoned call: a start waits for them.
    assert!(matches!(
        controller.execute_blocking(Command::Start, TIMEOUT),
        Err(CommandError::StillStopping)
    ));
    // The call returns at last: the stages come back and the operator can start again.
    rig.control.stall.store(false, Ordering::Relaxed);
    wait_for("start after the stall", || {
        controller.execute_blocking(Command::Start, TIMEOUT).is_ok()
    });
    wait_state(&rig, "running again", |s| *s == State::Running);
    feeding.wait_offers(100);
    let (_, longest) = feeding.end();
    assert!(longest < BLOCKED, "{longest:?}");
    assert_eq!(controller.refused_transitions(), 0);
}

#[test]
fn a_refusing_sink_holds_the_pipeline_and_warns() {
    let _serial = support::serial();
    let sink = RefusingSink::default();
    let control = Arc::new(FaultControl::default());
    let rig = rig_with(
        &product_chain(),
        &registry(Duration::ZERO, None),
        Some(Box::new(sink.clone())),
        options(None),
        control,
    );
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    let controller = rig.pipeline.controller();
    wait_for("products", || sink.taken.load(Ordering::Relaxed) > 10);
    sink.refuse.store(true, Ordering::Relaxed);
    let warning = wait_state(&rig, "sink refused", |s| {
        code(s) == Some("pipeline.sink_refused")
    });
    assert_eq!(warning.reason().unwrap().stage(), None);
    // Held, not lost: the drops are at the processing queue only.
    wait_for("the processing queue drops", || {
        controller
            .status()
            .source
            .is_some_and(|s| s.dropped_newest > 0)
    });
    let status = controller.status();
    assert!(status.links.iter().all(|l| l.lost() == 0), "{status:?}");
    assert!(controller.errors().sink_refusals > 0);
    let taken = sink.taken.load(Ordering::Relaxed);
    sink.refuse.store(false, Ordering::Relaxed);
    wait_state(&rig, "running", |s| *s == State::Running);
    wait_for("delivering again", || {
        sink.taken.load(Ordering::Relaxed) > taken + 5
    });
    let (_, longest) = feeding.end();
    assert!(longest < BLOCKED, "{longest:?}");
    never_failed(&rig);
}

// ---------------------------------------------------------------------------------------------
// Notices

#[test]
fn a_burst_of_identical_errors_gives_a_bounded_number_of_notices() {
    let _serial = support::serial();
    let clock = ManualClock::new();
    let bus = EventBus::new();
    let notices = bus.subscribe(1024);
    let mut options = options(Some(&clock));
    options.errors = Some(bus);
    options.recovery.summary_interval = Duration::from_secs(60);
    // The mock clock jumps ten seconds per window, far more than `stall_after`: a unit that is
    // merely descheduled on a loaded machine for the time of one window would be taken for a
    // stalled stage and abandoned. Stalls are not what this test measures.
    options.recovery.stall_after = Duration::from_secs(1 << 32);
    let rig = rig(options);
    // Every unit fails and is recovered: dozens of identical errors, far more than the notices.
    rig.control.recoverable_every.store(1, Ordering::Relaxed);
    start(&rig);
    let feeding = Feeding::start(&rig.feed);
    // The mock clock runs in windows of ten seconds until the errors are in: how many units a
    // saturated machine processes per window is not the property under test, and the clock must
    // keep moving while it waits (a stopped clock holds the summaries, and the count it waits
    // for may come after the last window). At least ten minutes pass.
    let controller = rig.pipeline.controller();
    let mut windows: u64 = 0;
    wait_for("many errors", || {
        thread::sleep(Duration::from_millis(5));
        clock.advance(Duration::from_secs(10));
        windows += 1;
        windows >= 60 && controller.errors().stages[1].recoverable > 60
    });
    drop(feeding);
    // Let the last window be observed.
    thread::sleep(Duration::from_millis(100));
    let mut firsts = 0;
    let mut summaries = 0;
    while let Some(delivery) = notices.try_recv() {
        match delivery.event {
            ErrorNotice::First {
                class, stage, code, ..
            } => {
                assert_eq!(class, FailureClass::Recoverable);
                assert_eq!(stage.as_deref(), Some("fault"));
                assert_eq!(code.as_deref(), Some("test.injected_recoverable"));
                firsts += 1;
            }
            ErrorNotice::Summary { class, count, .. } => {
                assert_eq!(class, FailureClass::Recoverable);
                assert!(count > 0);
                summaries += 1;
            }
        }
    }
    // One first occurrence, then at most one summary per minute of the clock that passed (the
    // last window may be observed after the loop).
    assert_eq!(firsts, 1);
    let minutes = windows / 6;
    assert!(summaries <= minutes + 1, "{summaries} in {minutes} minutes");
}

// ---------------------------------------------------------------------------------------------
// Isolation regression guard

#[test]
fn no_failure_mode_blocks_the_acquisition() {
    type Arm = fn(&FaultControl);
    let _serial = support::serial();
    let modes: [(&str, Arm); 5] = [
        ("fatal", |c| c.fatal_after.store(20, Ordering::Relaxed)),
        ("panic", |c| c.panic_after.store(20, Ordering::Relaxed)),
        ("recoverable", |c| {
            c.recoverable_every.store(2, Ordering::Relaxed);
        }),
        ("data", |c| c.data_error_every.store(1, Ordering::Relaxed)),
        ("stall", |c| c.stall.store(true, Ordering::Relaxed)),
    ];
    for (name, arm) in modes {
        let rig = rig(options(None));
        arm(&rig.control);
        start(&rig);
        let feeding = Feeding::start(&rig.feed);
        thread::sleep(Duration::from_millis(600));
        // A block every millisecond or so (the timer granularity of the system), whatever the
        // pipeline does: the count of offers is waited for, not assumed for the 600 ms, so that a
        // saturated machine that schedules the acquisition rarely is not a failure.
        feeding.wait_offers(100);
        rig.control.stall.store(false, Ordering::Relaxed);
        let (offered, longest) = feeding.end();
        assert!(offered >= 100, "{name}: {offered}");
        assert!(longest < BLOCKED, "{name}: {longest:?}");
        // The supervisor still answers.
        let answer = rig.pipeline.controller().execute_blocking(
            Command::Stop {
                deadline: Duration::from_secs(2),
            },
            TIMEOUT,
        );
        assert!(answer.is_ok(), "{name}: {answer:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Fuzz target: hostile units

/// `split` (the hostile parser) → `packets` (256-byte packets).
fn hostile_chain() -> PipelineGraph {
    chain(
        &[
            ("split", "test.split", DataKind::Iq, DataKind::Packets, None),
            (
                "packets",
                "test.packets",
                DataKind::Packets,
                DataKind::Packets,
                None,
            ),
        ],
        false,
    )
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 24,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_byte_units_never_crash_and_stay_within_their_bounds(
        blocks in prop::collection::vec(
            (prop::collection::vec(any::<(i16, i16)>(), 1..64), 1usize..=BLOCK),
            1..40,
        )
    ) {
        let _serial = support::serial();
        let control = Arc::new(FaultControl::default());
        let hostile = Arc::new(AtomicU64::new(0));
        let registry = fault_registry(&control, &hostile);
        let rig = rig_with(&hostile_chain(), &registry, None, options(None), control);
        start(&rig);
        let mut sender = rig.feed.sender.lock().unwrap().take().unwrap();
        let mut pushed = 0u64;
        for (n, (samples, length)) in blocks.iter().enumerate() {
            let mut block = loop {
                if let Ok(block) = rig.feed.pool().try_acquire() {
                    break block;
                }
                thread::sleep(Duration::from_millis(1));
            };
            {
                let mut writer = block.write();
                for (i, s) in writer.buffer_mut().iter_mut().enumerate().take(*length) {
                    let (a, b) = samples[i % samples.len()];
                    *s = Cs16 { i: a, q: b };
                }
                writer.set_len(*length).unwrap();
                *writer.metadata_mut() = BlockMetadata {
                    sequence: n as u64,
                    sample_rate_hz: support::RATE,
                    ..BlockMetadata::default()
                };
            }
            // Never more than the queue holds: every block reaches the pipeline.
            wait_for("room in the processing queue", || {
                rig.feed
                    .queue
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|q| q.stats().len < 8)
            });
            prop_assert!(sender.push(IqBlock::from(block.freeze())).is_queued());
            pushed += 1;
        }
        drop(sender);
        let controller = rig.pipeline.controller();
        wait_for("the stream ended", || controller.state().state == State::Available);
        let errors = controller.errors();
        // Every packet beyond the declared bound was refused before the next stage.
        prop_assert_eq!(errors.stages[1].oversized, hostile.load(Ordering::Relaxed));
        prop_assert_eq!(errors.stages[1].panics + errors.stages[1].fatal, 0);
        prop_assert_eq!(errors.stages[0].panics + errors.stages[0].fatal, 0);
        prop_assert!(pushed > 0);
        prop_assert_eq!(controller.refused_transitions(), 0);
    }
}
