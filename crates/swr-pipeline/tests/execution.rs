// SPDX-License-Identifier: GPL-3.0-or-later

//! Execution control (docs/modules/swr-pipeline.md#execution-control): a built instance runs on
//! worker threads fed by a processing queue, its units linked with backpressure, under the
//! commands of its supervisor. Synthetic source and test stages; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

mod support;

use std::future::Future;
use std::pin::pin;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use proptest::prelude::*;
use swr_core::{ErrorClass, Pushed, ThreadManager, ThreadRole, ThreadState};
use swr_pipeline::{
    Command, CommandError, CommandOutcome, ExecutionPlan, Pipeline, PipelineIo, Pipelines,
    Placement, PlacementPolicy, RunEvent, SetupError, StageValues,
};
use swr_plugin::{DataKind, ParameterValue};

use support::{
    BLOCK, Collect, Events, Feed, PATIENCE, Product, chain, instance, pipeline, platform,
    product_chain, registry, wait_for,
};

const TIMEOUT: Duration = Duration::from_secs(60);

fn policy(placement: Placement) -> PlacementPolicy {
    PlacementPolicy {
        placement,
        max_units: 8,
    }
}

fn io(
    feed: &Feed,
    opener: swr_pipeline::SourceOpener,
    sink: &Collect,
    events: &Events,
) -> PipelineIo {
    let _ = feed;
    PipelineIo {
        source: opener,
        sink: Some(sink.sink()),
        observer: Some(events.observer()),
    }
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

fn stop(pipeline: &Pipeline, deadline: Duration) -> swr_pipeline::StopReport {
    match pipeline
        .controller()
        .execute_blocking(Command::Stop { deadline }, deadline + TIMEOUT)
        .unwrap()
    {
        CommandOutcome::Stopped(report) => report,
        other => panic!("{other:?}"),
    }
}

/// Dedicated pipeline threads still running in `threads`.
fn dsp_threads(threads: &ThreadManager) -> usize {
    threads
        .threads()
        .iter()
        .filter(|t| t.role == ThreadRole::Dsp && t.state == ThreadState::Running)
        .count()
}

/// Runs `blocks` blocks through the product chain under `placement` and returns the products.
fn run_once(placement: Placement, blocks: u64, values: &StageValues) -> Vec<Product> {
    let feed = Feed::new(blocks as usize + 8);
    let sink = Collect::default();
    let events = Events::default();
    let threads = ThreadManager::new();
    let graph = product_chain();
    let pipeline = pipeline(
        &graph,
        &registry(Duration::ZERO, None),
        values,
        policy(placement),
        io(
            &feed,
            feed.opener(blocks as usize, blocks, true),
            &sink,
            &events,
        ),
        &threads,
    );
    start(&pipeline);
    let report = events.wait_ended(1);
    assert!(report.graceful, "{report:?}");
    assert_eq!(report.discarded, 0);
    assert_eq!(report.left_in_source, 0);
    assert!(report.fault.is_none());
    pipeline.shutdown(TIMEOUT).unwrap();
    assert_eq!(dsp_threads(&threads), 0);
    assert_eq!(feed.pool().available(), feed.pool().capacity());
    sink.take()
}

#[test]
fn every_unit_reaches_the_sink_in_order_and_the_run_ends_with_its_source() {
    let products = run_once(Placement::SignalDecode, 40, &StageValues::new());
    assert_eq!(products.len(), 40);
    for (n, product) in products.iter().enumerate() {
        assert_eq!(product.sequence, n as u64);
        assert!(!product.discontinuity);
        assert_eq!(product.content.len(), BLOCK * 8);
    }
}

#[test]
fn the_output_is_identical_under_every_placement() {
    let mut values = StageValues::new();
    values
        .entry("shift".to_owned())
        .or_default()
        .insert("shift_hz".to_owned(), ParameterValue::Float(12_345.0));
    let merged = run_once(Placement::Merged, 30, &values);
    assert_eq!(merged.len(), 30);
    assert_eq!(run_once(Placement::SignalDecode, 30, &values), merged);
    assert_eq!(run_once(Placement::PerStage, 30, &values), merged);
}

#[test]
fn placement_follows_the_profile_and_the_unit_limit() {
    let with = |pairs: &[(swr_core::Parameter, u32)]| {
        let mut overrides = swr_core::ProfileOverrides::new();
        for (parameter, value) in pairs {
            overrides.set(*parameter, *value).unwrap();
        }
        swr_core::Platform::from_description(
            swr_core::PlatformDescription::from_identification(
                swr_core::PlatformInfo::detect(),
                swr_core::OsFamily::Linux,
            ),
            &overrides,
        )
    };
    let graph = product_chain();
    // A computer with two DSP workers: a signal and a decode unit.
    // The segments are explicitly not merged: the detected profile of a board (a Raspberry Pi 3 or 4)
    // merges them by default, and this test must not depend on the machine it runs on.
    let platform = with(&[
        (swr_core::Parameter::MergePipelineSegments, 0),
        (swr_core::Parameter::DspWorkerCount, 2),
    ]);
    let from_profile = PlacementPolicy::from_profile(platform.profile());
    assert_eq!(from_profile.placement, Placement::SignalDecode);
    assert_eq!(from_profile.max_units, 2);
    let plan = ExecutionPlan::new(&graph, platform.profile(), from_profile);
    let ranges: Vec<_> = plan.units().iter().map(|u| u.stages.clone()).collect();
    assert_eq!(ranges, [0..5, 5..6]);
    assert_eq!(plan.units()[0].thread, "swr-sig-exec-test");
    assert_eq!(plan.units()[1].thread, "swr-dec-exec-test");
    // The link into `pass` is fixed at 3 units.
    assert_eq!(plan.units()[0].link_capacity, Some(3));
    assert_eq!(plan.units()[1].link_capacity, None);
    assert!(plan.has_sink());

    // The Raspberry Pi 3 merges the segments: one thread.
    let merged = with(&[
        (swr_core::Parameter::MergePipelineSegments, 1),
        (swr_core::Parameter::DspWorkerCount, 2),
    ]);
    let policy = PlacementPolicy::from_profile(merged.profile());
    assert_eq!(policy.placement, Placement::Merged);
    assert_eq!(
        ExecutionPlan::new(&graph, merged.profile(), policy)
            .units()
            .len(),
        1
    );
    // A single DSP worker caps the split: one thread whatever the placement.
    let single = with(&[(swr_core::Parameter::DspWorkerCount, 1)]);
    let policy = PlacementPolicy::from_profile(single.profile());
    assert_eq!(policy.units(&graph), vec![0..6_usize]);

    // One unit per stage, capped: the last unit takes the rest.
    let capped = PlacementPolicy {
        placement: Placement::PerStage,
        max_units: 3,
    };
    let ranges: Vec<_> = capped.units(&graph);
    assert_eq!(ranges, [0..1, 1..2, 2..6]);
    // A chain without decoded data has one unit under `SignalDecode`.
    let signal_only = chain(
        &[(
            "convert",
            "engine.convert",
            DataKind::Iq,
            DataKind::Complex,
            None,
        )],
        false,
    );
    assert_eq!(from_profile.units(&signal_only), vec![0..1_usize]);
}

#[test]
fn a_gap_of_the_processing_queue_reaches_the_next_unit_as_a_discontinuity() {
    let feed = Feed::new(16);
    let sink = Collect::default();
    let events = Events::default();
    let threads = ThreadManager::new();
    let graph = product_chain();
    let opener_feed = feed.clone();
    // Blocks 0 and 1 queued, 2 dropped (queue full), 0 taken by "another" consumer, 3 queued:
    // the pipeline receives 1, then 3 with one block lost before it.
    let opener: swr_pipeline::SourceOpener = Box::new(move || {
        let (mut tx, mut rx) = swr_core::bounded(2, swr_core::OverflowPolicy::DropNewest).unwrap();
        assert!(tx.push(opener_feed.block(0).unwrap()).is_queued());
        assert!(tx.push(opener_feed.block(1).unwrap()).is_queued());
        assert!(matches!(
            tx.push(opener_feed.block(2).unwrap()),
            Pushed::DroppedNewest
        ));
        assert_eq!(rx.try_pop().unwrap().item.metadata().sequence, 0);
        assert!(tx.push(opener_feed.block(3).unwrap()).is_queued());
        drop(tx);
        Ok(rx)
    });
    let pipeline = pipeline(
        &graph,
        &registry(Duration::ZERO, None),
        &StageValues::new(),
        policy(Placement::PerStage),
        io(&feed, opener, &sink, &events),
        &threads,
    );
    start(&pipeline);
    events.wait_ended(1);
    let products = sink.take();
    assert_eq!(products.len(), 2);
    assert!(!products[0].discontinuity);
    assert!(products[1].discontinuity, "{:?}", products[1].sequence);
    pipeline.shutdown(TIMEOUT).unwrap();
}

/// convert (unit 1) → slow (unit 2, `delay` per unit, input link of `link` units).
fn slow_chain(link: u32) -> swr_pipeline::PipelineGraph {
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
                "slow",
                "test.slow",
                DataKind::Complex,
                DataKind::Complex,
                Some(link),
            ),
        ],
        false,
    )
}

#[test]
fn a_slow_stage_holds_the_upstream_and_losses_stay_at_the_processing_queue() {
    const OFFERED: u64 = 200;
    let feed = Feed::new(64);
    let events = Events::default();
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &slow_chain(2),
        &registry(Duration::from_millis(10), None),
        &StageValues::new(),
        policy(Placement::PerStage),
        PipelineIo {
            source: feed.opener(4, 0, false),
            sink: None,
            observer: Some(events.observer()),
        },
        &threads,
    );
    start(&pipeline);
    let controller = pipeline.controller();
    // The "acquisition": offers a block every millisecond and never waits for the pipeline.
    let mut sender = feed.sender.lock().unwrap().take().unwrap();
    let mut outcomes = (0u64, 0u64);
    for n in 0..OFFERED {
        let Some(block) = feed.block(n) else {
            // Every pool block is held (queue, link, stages): acquisition counts it as lost.
            outcomes.1 += 1;
            continue;
        };
        match sender.push(block) {
            Pushed::Accepted => outcomes.0 += 1,
            Pushed::DroppedNewest => outcomes.1 += 1,
            other => panic!("{other:?}"),
        }
        thread::sleep(Duration::from_millis(1));
    }
    let status = controller.status();
    assert!(status.running);
    let source = status.source.unwrap();
    // The slow stage (10 ms per block) cannot keep up with a block per millisecond: the
    // processing queue dropped, and its counters say so.
    assert!(outcomes.1 > 0, "{outcomes:?}");
    assert!(source.dropped_newest > 0, "{source:?}");
    assert!(source.high_water <= 4);
    // The link held the upstream unit: within its capacity, nothing lost there.
    assert_eq!(status.links.len(), 1);
    let link = status.links[0];
    assert!(link.high_water <= 2, "{link:?}");
    assert_eq!(link.lost(), 0, "{link:?}");
    drop(sender);
    let report = events.wait_ended(1);
    assert_eq!(report.discarded, 0, "{report:?}");
    pipeline.shutdown(TIMEOUT).unwrap();
    assert_eq!(feed.pool().available(), feed.pool().capacity());
}

#[test]
fn stop_during_backpressure_drains_within_the_deadline() {
    let feed = Feed::new(64);
    let events = Events::default();
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &slow_chain(2),
        &registry(Duration::from_millis(5), None),
        &StageValues::new(),
        policy(Placement::PerStage),
        PipelineIo {
            source: feed.opener(48, 48, false),
            sink: None,
            observer: Some(events.observer()),
        },
        &threads,
    );
    start(&pipeline);
    let controller = pipeline.controller();
    wait_for("the link is full", || {
        controller
            .status()
            .links
            .first()
            .is_some_and(|l| l.len == 2)
    });
    let deadline = Duration::from_secs(30);
    let begun = Instant::now();
    let report = stop(&pipeline, deadline);
    assert!(begun.elapsed() <= deadline + Duration::from_secs(5));
    assert!(report.graceful, "{report:?}");
    assert_eq!(report.discarded, 0);
    // The intake stopped: what was still in the processing queue went back to the pool.
    assert!(report.left_in_source > 0, "{report:?}");
    assert_eq!(report.stragglers, Vec::<String>::new());
    assert_eq!(dsp_threads(&threads), 0);
    feed.close();
    assert_eq!(feed.pool().available(), feed.pool().capacity());
    assert!(matches!(
        events.snapshot().last(),
        Some(RunEvent::Stopped(_))
    ));
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn a_forced_stop_returns_by_the_deadline_and_counts_what_it_discards() {
    let feed = Feed::new(64);
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &slow_chain(4),
        &registry(Duration::from_millis(100), None),
        &StageValues::new(),
        policy(Placement::PerStage),
        PipelineIo {
            source: feed.opener(48, 48, false),
            sink: None,
            observer: None,
        },
        &threads,
    );
    start(&pipeline);
    let controller = pipeline.controller();
    wait_for("the link is full", || {
        controller
            .status()
            .links
            .first()
            .is_some_and(|l| l.len == 4)
    });
    let deadline = Duration::from_millis(300);
    let begun = Instant::now();
    let report = stop(&pipeline, deadline);
    // The supervisor waits for the deadline, not for the stages.
    assert!(
        begun.elapsed() < deadline + Duration::from_secs(2),
        "{:?}",
        begun.elapsed()
    );
    assert!(!report.graceful, "{report:?}");
    assert!(
        report.discarded > 0 || !report.stragglers.is_empty(),
        "{report:?}"
    );
    // A unit still inside its stage call comes back on its own: the next start waits for it.
    let mut restarted = false;
    let deadline = Instant::now() + PATIENCE;
    while Instant::now() < deadline {
        match controller.execute_blocking(Command::Start, TIMEOUT) {
            Ok(CommandOutcome::Started) => {
                restarted = true;
                break;
            }
            Err(CommandError::StillStopping) => thread::sleep(Duration::from_millis(10)),
            other => panic!("{other:?}"),
        }
    }
    assert!(restarted);
    let report = stop(&pipeline, Duration::ZERO);
    assert!(!report.graceful || report.discarded == 0);
    pipeline.shutdown(TIMEOUT).unwrap();
    wait_for("every worker ended", || dsp_threads(&threads) == 0);
    feed.close();
    assert_eq!(feed.pool().available(), feed.pool().capacity());
}

#[test]
fn restart_keeps_the_definition_and_parameters_and_resets_the_stages() {
    const BLOCKS: u64 = 12;
    let feed = Feed::new(32);
    let sink = Collect::default();
    let events = Events::default();
    let threads = ThreadManager::new();
    let graph = product_chain();
    let pipeline = pipeline(
        &graph,
        &registry(Duration::ZERO, None),
        &StageValues::new(),
        policy(Placement::SignalDecode),
        io(&feed, feed.opener(16, BLOCKS, false), &sink, &events),
        &threads,
    );
    let controller = pipeline.controller();
    start(&pipeline);
    wait_for("the first run", || sink.len() == BLOCKS as usize);
    let first = sink.take();
    // A live change, applied at a batch boundary; it stays across the restart.
    controller
        .parameters()
        .request("shift", "shift_hz", ParameterValue::Float(-25_000.0))
        .unwrap();
    // Restart-only parameters are refused while running.
    assert!(
        controller
            .parameters()
            .request("filter", "passband_hz", ParameterValue::Float(1e5))
            .is_err()
    );
    let restarted = controller
        .execute_blocking(
            Command::Restart {
                deadline: Duration::from_secs(30),
            },
            TIMEOUT,
        )
        .unwrap();
    assert!(
        matches!(&restarted, CommandOutcome::Restarted(Some(report)) if report.graceful),
        "{restarted:?}"
    );
    wait_for("the second run", || sink.len() == BLOCKS as usize);
    let second = sink.take();
    assert_eq!(feed.opened.load(Ordering::Relaxed), 2);
    // Reset: the second run starts like a new instance (same sequences, no history), with the
    // shift changed.
    assert_eq!(
        second.iter().map(|p| p.sequence).collect::<Vec<_>>(),
        (0..BLOCKS).collect::<Vec<_>>()
    );
    let mut values = StageValues::new();
    values
        .entry("shift".to_owned())
        .or_default()
        .insert("shift_hz".to_owned(), ParameterValue::Float(-25_000.0));
    assert_eq!(second, run_once(Placement::Merged, BLOCKS, &values));
    assert_ne!(first, second);
    assert_eq!(
        first,
        run_once(Placement::Merged, BLOCKS, &StageValues::new())
    );
    stop(&pipeline, Duration::from_secs(30));
    pipeline.shutdown(TIMEOUT).unwrap();
}

#[test]
fn commands_are_idempotent_answered_and_coded() {
    let feed = Feed::new(16);
    let threads = ThreadManager::new();
    let graph = slow_chain(2);
    let reg = registry(Duration::ZERO, None);
    let pipeline = pipeline(
        &graph,
        &reg,
        &StageValues::new(),
        policy(Placement::Merged),
        PipelineIo {
            source: feed.opener(8, 0, false),
            sink: None,
            observer: None,
        },
        &threads,
    );
    let controller = pipeline.controller();
    assert_eq!(controller.id(), "exec-test");
    assert_eq!(
        controller
            .execute_blocking(
                Command::Stop {
                    deadline: Duration::ZERO
                },
                TIMEOUT
            )
            .unwrap(),
        CommandOutcome::AlreadyStopped
    );
    start(&pipeline);
    assert_eq!(
        controller
            .execute_blocking(Command::Start, TIMEOUT)
            .unwrap(),
        CommandOutcome::AlreadyRunning
    );
    assert!(controller.status().running);
    assert_eq!(controller.status().units.len(), 1);
    assert_eq!(controller.status().units[0].stages, ["convert", "slow"]);
    // A command that waited beyond its timeout is not executed.
    let expired = controller
        .execute_blocking(
            Command::Stop {
                deadline: Duration::ZERO,
            },
            Duration::ZERO,
        )
        .unwrap_err();
    assert!(matches!(expired, CommandError::TimedOut));
    assert_eq!(expired.code(), "pipeline.command_timeout");
    assert_eq!(expired.class(), ErrorClass::TemporarilyUnavailable);
    assert!(controller.status().running);
    // No data is not an error: the units wait on the empty queue.
    thread::sleep(Duration::from_millis(100));
    assert!(controller.status().running);
    stop(&pipeline, Duration::from_secs(10));
    // The source is opened again at the next start; refused when the device is gone.
    let failing = Pipeline::spawn(
        instance(&graph, &reg, &StageValues::new()),
        ExecutionPlan::new(&graph, platform().profile(), policy(Placement::Merged)),
        PipelineIo {
            source: Box::new(|| {
                Err(Box::new(swr_core::Error::new(
                    "device",
                    "device.not_connected",
                    ErrorClass::TemporarilyUnavailable,
                    "not connected",
                )))
            }),
            sink: None,
            observer: None,
        },
        &threads,
    )
    .unwrap();
    let refused = failing
        .controller()
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap_err();
    assert_eq!(refused.code(), "pipeline.source_unavailable");
    let closed = pipeline.controller();
    pipeline.shutdown(TIMEOUT).unwrap();
    assert!(matches!(
        closed.execute_blocking(Command::Start, TIMEOUT),
        Err(CommandError::Closed)
    ));
    drop(failing);
}

#[test]
fn a_fatal_stage_error_ends_the_run_and_is_reported() {
    let feed = Feed::new(32);
    let events = Events::default();
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &chain(
            &[
                (
                    "convert",
                    "engine.convert",
                    DataKind::Iq,
                    DataKind::Complex,
                    None,
                ),
                (
                    "failing",
                    "test.failing",
                    DataKind::Complex,
                    DataKind::Complex,
                    Some(2),
                ),
            ],
            false,
        ),
        &registry(Duration::ZERO, Some(5)),
        &StageValues::new(),
        policy(Placement::PerStage),
        PipelineIo {
            source: feed.opener(16, 16, false),
            sink: None,
            observer: Some(events.observer()),
        },
        &threads,
    );
    start(&pipeline);
    let report = events.wait_ended(1);
    let fault = report.fault.unwrap();
    assert_eq!(fault.stage, "failing");
    assert_eq!(fault.error.code, "pipeline.stage_failed");
    assert!(!pipeline.controller().status().running);
    wait_for("every worker ended", || dsp_threads(&threads) == 0);
    // The stages came back: the pipeline starts again (recovery policy: task 072).
    start(&pipeline);
    pipeline.shutdown(TIMEOUT).unwrap();
    feed.close();
    assert_eq!(feed.pool().available(), feed.pool().capacity());
}

#[test]
fn setup_refuses_a_missing_sink_another_plan_and_a_second_pipeline_per_source() {
    let threads = ThreadManager::new();
    let graph = product_chain();
    let reg = registry(Duration::ZERO, None);
    let feed = Feed::new(8);
    let plan = ExecutionPlan::new(&graph, platform().profile(), policy(Placement::Merged));
    let missing = Pipeline::spawn(
        instance(&graph, &reg, &StageValues::new()),
        plan.clone(),
        PipelineIo {
            source: feed.opener(4, 0, false),
            sink: None,
            observer: None,
        },
        &threads,
    )
    .unwrap_err();
    assert_eq!(missing.code(), "pipeline.sink_missing");
    let other = slow_chain(2);
    let mismatch = Pipeline::spawn(
        instance(&other, &reg, &StageValues::new()),
        plan.clone(),
        PipelineIo {
            source: feed.opener(4, 0, false),
            sink: Some(Collect::default().sink()),
            observer: None,
        },
        &threads,
    )
    .unwrap_err();
    assert!(matches!(mismatch, SetupError::PlanMismatch));

    let opener_feed = feed.clone();
    let pipelines = Pipelines::new(
        threads.clone(),
        Arc::new(move |_device: &str| opener_feed.opener(4, 0, false)),
    );
    let controller = pipelines
        .create(
            "simulated:sn:A",
            instance(&graph, &reg, &StageValues::new()),
            plan.clone(),
            Some(Collect::default().sink()),
            None,
        )
        .unwrap();
    let second = pipelines
        .create(
            "simulated:sn:A",
            instance(&graph, &reg, &StageValues::new()),
            plan,
            Some(Collect::default().sink()),
            None,
        )
        .unwrap_err();
    assert_eq!(second.code(), "pipeline.source_in_use");
    assert_eq!(pipelines.devices(), ["simulated:sn:A"]);
    assert_eq!(
        controller
            .execute_blocking(Command::Start, TIMEOUT)
            .unwrap(),
        CommandOutcome::Started
    );
    assert!(pipelines.controller("simulated:sn:A").is_some());
    let stopped = pipelines.shutdown_all(Duration::from_secs(10));
    assert_eq!(stopped.len(), 1);
    assert!(matches!(&stopped[0].1, Ok(CommandOutcome::Stopped(r)) if r.graceful));
    assert_eq!(pipelines.devices(), Vec::<String>::new());
    assert_eq!(dsp_threads(&threads), 0);
}

/// A minimal executor: polls `future` on this thread, parking between wake-ups.
fn block_on<F: Future>(future: F) -> F::Output {
    struct Unpark(Thread);
    impl Wake for Unpark {
        fn wake(self: Arc<Self>) {
            self.0.unpark();
        }
    }
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut future = pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        thread::park_timeout(Duration::from_millis(100));
    }
}

#[test]
fn the_asynchronous_interface_answers_without_blocking_a_runtime() {
    let feed = Feed::new(16);
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &slow_chain(2),
        &registry(Duration::ZERO, None),
        &StageValues::new(),
        policy(Placement::Merged),
        PipelineIo {
            source: feed.opener(8, 4, false),
            sink: None,
            observer: None,
        },
        &threads,
    );
    let controller = pipeline.controller();
    assert_eq!(
        block_on(controller.execute(Command::Start, TIMEOUT)).unwrap(),
        CommandOutcome::Started
    );
    let ticket = controller
        .submit(
            Command::Restart {
                deadline: Duration::from_secs(10),
            },
            TIMEOUT,
        )
        .unwrap();
    assert!(matches!(
        block_on(ticket.outcome()).unwrap(),
        CommandOutcome::Restarted(Some(_))
    ));
    pipeline.shutdown(TIMEOUT).unwrap();
}

/// What the stress test does.
#[derive(Clone, Copy, Debug)]
enum Step {
    Start,
    Stop(u64),
    Restart(u64),
    Feed(u8),
    Wait(u8),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        Just(Step::Start),
        (0u64..200).prop_map(Step::Stop),
        (0u64..200).prop_map(Step::Restart),
        (1u8..20).prop_map(Step::Feed),
        (0u8..10).prop_map(Step::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Random delays and commands: every command is answered in time, nothing deadlocks, and at
    /// the end no thread and no block are left behind.
    #[test]
    fn random_commands_and_delays_never_deadlock_or_leak(
        steps in proptest::collection::vec(step(), 1..12),
        delay_us in 0u64..3_000,
        placement in prop_oneof![
            Just(Placement::Merged),
            Just(Placement::SignalDecode),
            Just(Placement::PerStage),
        ],
    ) {
        let feed = Feed::new(48);
        let threads = ThreadManager::new();
        let pipeline = pipeline(
            &chain(
                &[
                    ("convert", "engine.convert", DataKind::Iq, DataKind::Complex, None),
                    ("slow", "test.slow", DataKind::Complex, DataKind::Complex, Some(2)),
                    ("product", "test.to_product", DataKind::Complex, DataKind::Products, Some(1)),
                    ("pass", "test.pass_through", DataKind::Products, DataKind::Products, Some(2)),
                ],
                true,
            ),
            &registry(Duration::from_micros(delay_us), None),
            &StageValues::new(),
            policy(placement),
            PipelineIo {
                source: feed.opener(8, 0, false),
                sink: Some(Collect::default().sink()),
                observer: None,
            },
            &threads,
        );
        let controller = pipeline.controller();
        let mut sequence = 0u64;
        for step in steps {
            let begun = Instant::now();
            let bound = match step {
                Step::Start => {
                    let outcome = controller.execute_blocking(Command::Start, TIMEOUT);
                    prop_assert!(
                        matches!(outcome, Ok(CommandOutcome::Started | CommandOutcome::AlreadyRunning)
                            | Err(CommandError::StillStopping)),
                        "{outcome:?}"
                    );
                    TIMEOUT
                }
                Step::Stop(ms) | Step::Restart(ms) => {
                    let deadline = Duration::from_millis(ms);
                    let command = if matches!(step, Step::Stop(_)) {
                        Command::Stop { deadline }
                    } else {
                        Command::Restart { deadline }
                    };
                    let outcome = controller.execute_blocking(command, TIMEOUT);
                    prop_assert!(
                        matches!(outcome, Ok(_) | Err(CommandError::StillStopping)),
                        "{outcome:?}"
                    );
                    deadline + Duration::from_secs(10)
                }
                Step::Feed(count) => {
                    if let Some(sender) = feed.sender.lock().unwrap().as_mut() {
                        for _ in 0..count {
                            if let Some(block) = feed.block(sequence) {
                                let _ = sender.push(block);
                            }
                            sequence += 1;
                        }
                    }
                    Duration::from_secs(10)
                }
                Step::Wait(ms) => {
                    thread::sleep(Duration::from_millis(u64::from(ms)));
                    Duration::from_secs(10)
                }
            };
            prop_assert!(begun.elapsed() <= bound, "{step:?} took {:?}", begun.elapsed());
        }
        let outcome = pipeline.shutdown(Duration::from_secs(10));
        prop_assert!(outcome.is_ok(), "{outcome:?}");
        feed.close();
        wait_for("every worker ended", || dsp_threads(&threads) == 0);
        wait_for("every block returned", || feed.pool().available() == feed.pool().capacity());
    }
}

#[test]
fn the_parameter_running_flag_follows_the_run() {
    let feed = Feed::new(16);
    let threads = ThreadManager::new();
    let pipeline = pipeline(
        &product_chain(),
        &registry(Duration::ZERO, None),
        &StageValues::new(),
        policy(Placement::Merged),
        PipelineIo {
            source: feed.opener(8, 0, false),
            sink: Some(Collect::default().sink()),
            observer: None,
        },
        &threads,
    );
    let parameters = pipeline.controller().parameters();
    // Stopped: a restart-only parameter may be queued.
    parameters
        .request("filter", "passband_hz", ParameterValue::Float(2e5))
        .unwrap();
    start(&pipeline);
    assert!(
        parameters
            .request("filter", "passband_hz", ParameterValue::Float(2e5))
            .is_err()
    );
    let _ = stop(&pipeline, Duration::from_secs(10));
    parameters
        .request("filter", "passband_hz", ParameterValue::Float(2e5))
        .unwrap();
    pipeline.shutdown(TIMEOUT).unwrap();
    let _ = Mutex::new(());
}
