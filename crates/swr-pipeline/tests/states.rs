// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline states (docs/modules/swr-pipeline.md#states): the eight standard states, the
//! transition table, the aggregation of stage states, the transition events and the warning
//! conditions measured on a synthetic source. No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::too_many_lines)]

mod support;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

use proptest::prelude::*;
use swr_core::{EventBus, StandardState, StateReason, ThreadManager};
use swr_pipeline::{
    BuildRequest, Command, CommandError, CommandOutcome, ExecutionPlan, Hysteresis, Pipeline,
    PipelineGraph, PipelineIo, Placement, PlacementPolicy, Reason, StageRegistry, StageValues,
    State, StateKind, StatePolicy, SupervisorOptions, Transition, Unbuildable, aggregate, build,
    validate,
};
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor,
    PipelineDescriptor, PortDescriptor, StageDescriptor, Version,
};

use support::{Feed, chain, instance, lock_registry, platform, registry, wait_for};

const TIMEOUT: Duration = Duration::from_secs(60);

/// Short windows so that the conditions show within a test.
fn fast() -> StatePolicy {
    StatePolicy {
        window: Duration::from_millis(20),
        no_input: Hysteresis {
            raise_after: 3,
            clear_after: 2,
        },
        input_drops: Hysteresis {
            raise_after: 3,
            clear_after: 3,
        },
        lock_lost: Hysteresis {
            raise_after: 2,
            clear_after: 2,
        },
        ..StatePolicy::default()
    }
}

fn reason(code: &str) -> Reason {
    Reason::new(code.to_owned(), "pipelines.reason.test")
}

fn state_of(kind: StateKind) -> State {
    match kind {
        StateKind::Available => State::Available,
        StateKind::Initializing => State::Initializing,
        StateKind::Running => State::Running,
        StateKind::Warning => State::Warning(reason("w")),
        StateKind::Stopped => State::Stopped,
        StateKind::Error => State::Error(reason("e")),
        StateKind::NotImplemented => State::NotImplemented(reason("n")),
        StateKind::Unsupported => State::Unsupported(reason("u")),
    }
}

// ---------------------------------------------------------------------------------------------
// Names, table, aggregation

#[test]
fn the_eight_names_match_the_standard_list_character_by_character() {
    let _serial = support::serial();
    let expected = [
        "Available",
        "Initializing",
        "Running",
        "Warning",
        "Stopped",
        "Error",
        "Not Implemented",
        "Unsupported",
    ];
    let names: Vec<&str> = StateKind::ALL.iter().map(|k| k.name()).collect();
    assert_eq!(names, expected);
    for kind in StateKind::ALL {
        let state = state_of(kind);
        assert_eq!(state.name(), kind.name());
        assert_eq!(state.to_standard().name(), kind.name());
    }
    // The swr-core list is the same list.
    let core = [
        StandardState::Available,
        StandardState::Initializing,
        StandardState::Running,
        StandardState::Warning(StateReason::new("c", "m")),
        StandardState::Stopped,
        StandardState::Error(StateReason::new("c", "m")),
        StandardState::NotImplemented,
        StandardState::Unsupported,
    ];
    let core: Vec<&str> = core.iter().map(StandardState::name).collect();
    assert_eq!(core, expected);
}

/// The transition table as documented in `docs/architecture/pipelines.md#states`.
fn documented() -> BTreeMap<StateKind, Vec<StateKind>> {
    use StateKind::{
        Available, Error, Initializing, NotImplemented, Running, Stopped, Unsupported, Warning,
    };
    BTreeMap::from([
        (Available, vec![Initializing]),
        (
            Initializing,
            vec![Running, Warning, Error, Stopped, Available],
        ),
        (Running, vec![Warning, Error, Stopped, Available]),
        (
            Warning,
            vec![Running, Warning, Error, Stopped, Available, Initializing],
        ),
        (Stopped, vec![Initializing]),
        (Error, vec![Initializing]),
        (NotImplemented, vec![]),
        (Unsupported, vec![]),
    ])
}

#[test]
fn every_allowed_and_every_forbidden_transition_follows_the_table() {
    let _serial = support::serial();
    let table = documented();
    for from in StateKind::ALL {
        for to in StateKind::ALL {
            let allowed = table[&from].contains(&to);
            assert_eq!(from.allows(to), allowed, "{from} -> {to}");
        }
    }
}

#[test]
fn the_pipeline_state_is_the_most_severe_with_the_stage_named() {
    let _serial = support::serial();
    let order = [
        StateKind::Available,
        StateKind::Stopped,
        StateKind::Running,
        StateKind::Initializing,
        StateKind::Warning,
        StateKind::Error,
        StateKind::NotImplemented,
        StateKind::Unsupported,
    ];
    for pair in order.windows(2) {
        assert!(pair[0].severity() < pair[1].severity(), "{pair:?}");
    }
    // Every class: the pipeline's own state and one stage in each state.
    for own in [
        StateKind::Available,
        StateKind::Stopped,
        StateKind::Initializing,
        StateKind::Running,
        StateKind::Warning,
        StateKind::Error,
    ] {
        for stage in StateKind::ALL {
            let own_state = state_of(own);
            let stage_state = State::Warning(Reason::new("pipeline.lock_lost", "k"));
            let stage_state = if stage == StateKind::Warning {
                stage_state
            } else {
                state_of(stage)
            };
            let result = aggregate(&own_state, &[("a", &State::Running), ("b", &stage_state)]);
            let running = State::Running;
            let expected_kind = [own, stage, StateKind::Running]
                .into_iter()
                .max_by_key(|k| k.severity())
                .unwrap();
            assert_eq!(result.kind(), expected_kind, "{own} with {stage}");
            if stage.severity() > own.severity() && stage.severity() > running.kind().severity() {
                // The stage's reason, naming the stage.
                if let Some(r) = result.reason() {
                    assert_eq!(r.stage(), Some("b"), "{own} with {stage}");
                }
            } else if own.severity() >= stage.severity() {
                // Equal severity: the pipeline's own condition wins.
                assert_eq!(
                    result.reason().map(Reason::code),
                    own_state.reason().map(Reason::code)
                );
            }
        }
    }
    // Among stages of equal severity, the first in execution order.
    let first = State::Warning(Reason::new("x", "k"));
    let second = State::Warning(Reason::new("y", "k"));
    let result = aggregate(&State::Running, &[("s1", &first), ("s2", &second)]);
    assert_eq!(result.reason().map(Reason::code), Some("x"));
    assert_eq!(result.reason().and_then(Reason::stage), Some("s1"));
}

// ---------------------------------------------------------------------------------------------
// A running pipeline

/// `convert` → `lock`: the lock stage reports a lost lock while the flag is false.
fn lock_chain() -> PipelineGraph {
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
                "lock",
                "test.lock",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
        ],
        false,
    )
}

fn spawn(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    feed: &Feed,
    events: Option<EventBus<Transition>>,
    threads: &ThreadManager,
) -> Pipeline {
    spawn_with(graph, registry, feed, events, threads, fast())
}

fn spawn_with(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    feed: &Feed,
    events: Option<EventBus<Transition>>,
    threads: &ThreadManager,
    states: StatePolicy,
) -> Pipeline {
    let platform = platform();
    let plan = ExecutionPlan::new(
        graph,
        platform.profile(),
        PlacementPolicy {
            placement: Placement::Merged,
            max_units: 8,
        },
    );
    Pipeline::spawn_with(
        instance(graph, registry, &StageValues::new()),
        plan,
        PipelineIo {
            source: feed.opener(8, 0, false),
            sink: None,
            observer: None,
        },
        threads,
        SupervisorOptions {
            states,
            // A failure is `Error` at once here; the recovery is tested in `tests/errors.rs`.
            recovery: swr_pipeline::RecoveryPolicy::default().without_restart(),
            events,
            ..SupervisorOptions::default()
        },
    )
    .unwrap()
}

/// The "acquisition": offers a block every `interval` until `stop` is set; a block the pool
/// cannot give is skipped.
fn feeder(feed: &Feed, interval: Duration, stop: &Arc<AtomicBool>) -> JoinHandle<()> {
    let feed = feed.clone();
    let stop = Arc::clone(stop);
    thread::spawn(move || {
        let mut n = 0;
        while !stop.load(Ordering::Relaxed) {
            if let Some(sender) = feed.sender.lock().unwrap().as_mut()
                && let Some(block) = feed.block(n)
            {
                let _ = sender.push(block);
                n += 1;
            }
            thread::sleep(interval);
        }
    })
}

fn wait_state(pipeline: &Pipeline, what: &str, test: impl Fn(&State) -> bool) -> State {
    let controller = pipeline.controller();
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

#[test]
fn a_test_pipeline_shows_each_state_in_its_situation() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let locked = Arc::new(AtomicBool::new(true));
    let threads = ThreadManager::new();
    let pipeline = spawn(
        &lock_chain(),
        &lock_registry(&locked),
        &feed,
        None,
        &threads,
    );
    let controller = pipeline.controller();
    // Created: Available, as are its stages.
    let snapshot = controller.state();
    assert_eq!(snapshot.state, State::Available);
    assert!(snapshot.stages.iter().all(|s| s.state == State::Available));
    assert_eq!(snapshot.stages.len(), 2);

    // Started without data: Initializing, then Warning (no input).
    assert_eq!(
        controller
            .execute_blocking(Command::Start, TIMEOUT)
            .unwrap(),
        CommandOutcome::Started
    );
    let warning = wait_state(&pipeline, "no input", |s| {
        code(s) == Some("pipeline.no_input")
    });
    assert_eq!(warning.kind(), StateKind::Warning);
    assert_eq!(warning.reason().unwrap().key(), "pipelines.reason.noInput");
    assert!(warning.reason().unwrap().since() <= SystemTime::now());
    let history = controller.transitions();
    let pipeline_history: Vec<(StateKind, StateKind)> = history
        .iter()
        .filter(|t| t.stage.is_none())
        .map(|t| (t.previous.kind(), t.next.kind()))
        .collect();
    assert_eq!(
        pipeline_history,
        [
            (StateKind::Available, StateKind::Initializing),
            (StateKind::Initializing, StateKind::Warning)
        ]
    );

    // Data flowing: Running.
    let stop = Arc::new(AtomicBool::new(false));
    let feeding = feeder(&feed, Duration::from_millis(1), &stop);
    wait_state(&pipeline, "running", |s| *s == State::Running);
    let snapshot = controller.state();
    assert!(snapshot.stages.iter().all(|s| s.state == State::Running));

    // The stage loses its lock: Warning naming the stage; the lock back: Running.
    locked.store(false, Ordering::Relaxed);
    let warning = wait_state(&pipeline, "lock lost", |s| {
        code(s) == Some("pipeline.lock_lost")
    });
    assert_eq!(warning.reason().unwrap().stage(), Some("lock"));
    let snapshot = controller.state();
    assert_eq!(snapshot.stages[0].state, State::Running);
    assert_eq!(snapshot.stages[1].state.kind(), StateKind::Warning);
    locked.store(true, Ordering::Relaxed);
    wait_state(&pipeline, "lock back", |s| *s == State::Running);

    // Stopped by the operator.
    let outcome = controller
        .execute_blocking(
            Command::Stop {
                deadline: Duration::from_secs(5),
            },
            TIMEOUT,
        )
        .unwrap();
    assert!(matches!(outcome, CommandOutcome::Stopped(_)));
    assert_eq!(controller.state().state, State::Stopped);
    assert!(
        controller
            .state()
            .stages
            .iter()
            .all(|s| s.state == State::Stopped)
    );
    stop.store(true, Ordering::Relaxed);
    feeding.join().unwrap();
    assert_eq!(controller.refused_transitions(), 0);

    // A start that cannot open its source: Error with the command's code.
    drop(pipeline);
}

#[test]
fn a_failed_stage_is_an_error_naming_the_stage_and_a_restart_leaves_it() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let threads = ThreadManager::new();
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
                "fail",
                "test.failing",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
        ],
        false,
    );
    let pipeline = spawn(
        &graph,
        &registry(Duration::ZERO, Some(5)),
        &feed,
        None,
        &threads,
    );
    let controller = pipeline.controller();
    controller
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let feeding = feeder(&feed, Duration::from_millis(1), &stop);
    let error = wait_state(&pipeline, "error", |s| s.kind() == StateKind::Error);
    let reason = error.reason().unwrap();
    assert_eq!(reason.code(), "pipeline.stage_failed");
    assert_eq!(reason.key(), "pipelines.reason.stageFailed");
    assert_eq!(reason.stage(), Some("fail"));
    let snapshot = controller.state();
    assert_eq!(snapshot.stages[0].state, State::Available);
    assert_eq!(snapshot.stages[1].state.kind(), StateKind::Error);
    // A manual start leaves Error.
    controller
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap();
    let after = controller
        .transitions()
        .into_iter()
        .filter(|t| t.stage.is_none())
        .find(|t| t.previous.kind() == StateKind::Error)
        .unwrap();
    assert_eq!(after.next.kind(), StateKind::Initializing);
    stop.store(true, Ordering::Relaxed);
    feeding.join().unwrap();
    assert_eq!(controller.refused_transitions(), 0);
}

#[test]
fn a_source_that_cannot_open_is_an_error_with_the_command_code() {
    let _serial = support::serial();
    let threads = ThreadManager::new();
    let graph = lock_chain();
    let locked = Arc::new(AtomicBool::new(true));
    let platform = platform();
    let plan = ExecutionPlan::new(
        &graph,
        platform.profile(),
        PlacementPolicy {
            placement: Placement::Merged,
            max_units: 8,
        },
    );
    let pipeline = Pipeline::spawn_with(
        instance(&graph, &lock_registry(&locked), &StageValues::new()),
        plan,
        PipelineIo {
            source: Box::new(|| {
                Err(Box::new(swr_core::Error::new(
                    "device",
                    "device.not_connected",
                    swr_core::ErrorClass::TemporarilyUnavailable,
                    "not connected",
                )))
            }),
            sink: None,
            observer: None,
        },
        &threads,
        SupervisorOptions::default(),
    )
    .unwrap();
    let controller = pipeline.controller();
    let error = controller
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap_err();
    assert!(matches!(error, CommandError::Source(_)));
    let state = controller.state().state;
    assert_eq!(code(&state), Some("pipeline.source_unavailable"));
    assert_eq!(
        state.reason().unwrap().key(),
        "pipelines.reason.startFailed"
    );
    let kinds: Vec<StateKind> = controller
        .transitions()
        .iter()
        .filter(|t| t.stage.is_none())
        .map(|t| t.next.kind())
        .collect();
    assert_eq!(kinds, [StateKind::Initializing, StateKind::Error]);
}

#[test]
fn sustained_drops_at_the_processing_queue_raise_a_warning() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let threads = ThreadManager::new();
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
                "slow",
                "test.slow",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
        ],
        false,
    );
    let pipeline = spawn(
        &graph,
        &registry(Duration::from_millis(5), None),
        &feed,
        None,
        &threads,
    );
    pipeline
        .controller()
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    // Bursts of sixteen blocks against 5 ms per block: the processing queue (8) overflows at every
    // burst, however rarely the machine schedules the "acquisition" (a block every 0.2 ms would
    // depend on a timer finer than a loaded scheduler grants, and a window without a drop would
    // break the streak).
    let feeding = {
        let feed = feed.clone();
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            let mut n = 0;
            while !stop.load(Ordering::Relaxed) {
                for _ in 0..16 {
                    if let Some(sender) = feed.sender.lock().unwrap().as_mut()
                        && let Some(block) = feed.block(n)
                    {
                        let _ = sender.push(block);
                        n += 1;
                    }
                }
                thread::sleep(Duration::from_millis(1));
            }
        })
    };
    let warning = wait_state(&pipeline, "drops", |s| {
        code(s) == Some("pipeline.input_drops")
    });
    assert_eq!(
        warning.reason().unwrap().key(),
        "pipelines.reason.inputDrops"
    );
    assert_eq!(warning.reason().unwrap().stage(), None);
    stop.store(true, Ordering::Relaxed);
    feeding.join().unwrap();
    assert_eq!(pipeline.controller().refused_transitions(), 0);
}

#[test]
fn every_transition_is_published_once_in_order() {
    let _serial = support::serial();
    let feed = Feed::new(64);
    let locked = Arc::new(AtomicBool::new(true));
    let threads = ThreadManager::new();
    let bus = EventBus::new();
    let subscription = bus.subscribe(1024);
    // The order of the transitions is what is checked, not the warnings a loaded machine adds:
    // a block that arrives late (no input) or a queue that overflows (drops) would put a warning
    // of their own in the history, and the lock is the only condition wanted here.
    let patient = StatePolicy {
        no_input: Hysteresis {
            raise_after: 1_000_000,
            clear_after: 1,
        },
        input_drops: Hysteresis {
            raise_after: 1_000_000,
            clear_after: 1,
        },
        ..fast()
    };
    let pipeline = spawn_with(
        &lock_chain(),
        &lock_registry(&locked),
        &feed,
        Some(bus),
        &threads,
        patient,
    );
    let controller = pipeline.controller();
    controller
        .execute_blocking(Command::Start, TIMEOUT)
        .unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let feeding = feeder(&feed, Duration::from_millis(1), &stop);
    wait_state(&pipeline, "running", |s| *s == State::Running);
    locked.store(false, Ordering::Relaxed);
    wait_state(&pipeline, "lock lost", |s| s.kind() == StateKind::Warning);
    locked.store(true, Ordering::Relaxed);
    wait_state(&pipeline, "lock back", |s| *s == State::Running);
    controller
        .execute_blocking(
            Command::Restart {
                deadline: Duration::from_secs(5),
            },
            TIMEOUT,
        )
        .unwrap();
    wait_state(&pipeline, "running again", |s| *s == State::Running);
    controller
        .execute_blocking(
            Command::Stop {
                deadline: Duration::from_secs(5),
            },
            TIMEOUT,
        )
        .unwrap();
    stop.store(true, Ordering::Relaxed);
    feeding.join().unwrap();

    let mut received = Vec::new();
    while let Some(delivery) = subscription.try_recv() {
        assert_eq!(delivery.dropped, 0);
        received.push(delivery.event);
    }
    // Exactly the history, in the same order, numbered without a gap.
    assert_eq!(received, controller.transitions());
    for (n, t) in received.iter().enumerate() {
        assert_eq!(t.sequence, n as u64 + 1);
        assert_eq!(&*t.pipeline, "exec-test");
    }
    check_chains(&received);
    let kinds: Vec<(StateKind, StateKind)> = received
        .iter()
        .filter(|t| t.stage.is_none())
        .map(|t| (t.previous.kind(), t.next.kind()))
        .collect();
    let (available, initializing, running, stopped, warning) = (
        StateKind::Available,
        StateKind::Initializing,
        StateKind::Running,
        StateKind::Stopped,
        StateKind::Warning,
    );
    assert_eq!(
        kinds,
        [
            (available, initializing),
            (initializing, running),
            (running, warning),
            (warning, running),
            (running, stopped),
            (stopped, initializing),
            (initializing, running),
            (running, stopped),
        ]
    );
}

/// For the pipeline and for each stage: each transition starts where the previous one ended, and
/// every `Warning` or `Error` has a reason with a code and a key.
fn check_chains(transitions: &[Transition]) {
    let mut last: BTreeMap<Option<String>, State> = BTreeMap::new();
    for t in transitions {
        let subject = t.stage.as_deref().map(str::to_owned);
        if let Some(previous) = last.get(&subject) {
            assert!(previous.same_as(&t.previous), "{t:?}");
        }
        assert!(t.previous.kind().allows(t.next.kind()), "{t:?}");
        if matches!(t.next.kind(), StateKind::Warning | StateKind::Error) {
            let reason = t.next.reason().unwrap();
            assert!(
                !reason.code().is_empty() && !reason.key().is_empty(),
                "{t:?}"
            );
        }
        last.insert(subject, t.next.clone());
    }
}

// ---------------------------------------------------------------------------------------------
// Unbuildable definitions

#[test]
fn unbuildable_definitions_are_not_implemented_or_unsupported_and_refuse_to_start() {
    let _serial = support::serial();
    // A stage kind that does not exist in this version.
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
                "missing",
                "test.missing",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
        ],
        false,
    );
    let platform = platform();
    let failure = build(
        &BuildRequest {
            graph: &graph,
            values: &StageValues::new(),
            profile: platform.profile(),
            source_rate: support::RATE,
        },
        &registry(Duration::ZERO, None),
    )
    .unwrap_err();
    let stages: Vec<String> = graph
        .stages()
        .iter()
        .map(|s| s.id.as_str().to_owned())
        .collect();
    let pipeline = Unbuildable::from_build_failure(graph.id().as_str(), &stages, &failure);
    let snapshot = pipeline.state();
    assert_eq!(snapshot.state.name(), "Not Implemented");
    let reason = snapshot.state.reason().unwrap();
    assert_eq!(reason.code(), "pipeline.stage_not_implemented");
    assert_eq!(reason.stage(), Some("missing"));
    assert_eq!(snapshot.stages[0].state, State::Available);
    assert_eq!(snapshot.stages[1].state.name(), "Not Implemented");
    assert_eq!(pipeline.transitions(), Vec::new());
    let refused = pipeline.execute(Command::Start, TIMEOUT).unwrap_err();
    assert_eq!(refused.code(), "pipeline.not_implemented");
    assert_eq!(refused.class(), swr_core::ErrorClass::NotImplemented);
    assert!(
        refused
            .to_string()
            .contains("pipeline.stage_not_implemented")
    );
    assert_eq!(
        pipeline
            .execute(Command::Stop { deadline: TIMEOUT }, TIMEOUT)
            .unwrap(),
        CommandOutcome::AlreadyStopped
    );

    // A shape this contract version does not execute (two chains from the source).
    let descriptor = PipelineDescriptor {
        id: "fan-out".to_owned(),
        name: "Fan-out".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: ["a", "b"]
            .iter()
            .map(|id| StageDescriptor {
                id: (*id).to_owned(),
                kind: "engine.convert".to_owned(),
                inputs: vec![PortDescriptor::new("in", DataKind::Iq)],
                outputs: Vec::new(),
            })
            .collect(),
        links: ["a", "b"]
            .iter()
            .map(|id| {
                LinkDescriptor::new(
                    Endpoint::Source,
                    Endpoint::stage(*id, "in"),
                    LinkCapacity::Class(CapacityClass::Processing),
                )
            })
            .collect(),
    };
    let error = validate(&descriptor).unwrap_err();
    let pipeline = Unbuildable::from_definition_error("fan-out", &error);
    assert_eq!(pipeline.state().state.name(), "Unsupported");
    let refused = pipeline.execute(Command::Start, TIMEOUT).unwrap_err();
    assert_eq!(refused.code(), "pipeline.unsupported");
    assert_eq!(refused.class(), swr_core::ErrorClass::Unsupported);
}

// ---------------------------------------------------------------------------------------------
// Property: random commands and stage reports

#[derive(Clone, Debug)]
enum Op {
    Start,
    Stop,
    Restart,
    Feed(u8),
    Lock(bool),
    CloseSource,
    Wait(u8),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        Just(Op::Start),
        Just(Op::Stop),
        Just(Op::Restart),
        (1u8..20).prop_map(Op::Feed),
        any::<bool>().prop_map(Op::Lock),
        Just(Op::CloseSource),
        (1u8..60).prop_map(Op::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 16,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn random_commands_and_reports_never_give_an_undefined_state(ops in prop::collection::vec(op(), 1..14)) {
        let _serial = support::serial();
        let feed = Feed::new(64);
        let locked = Arc::new(AtomicBool::new(true));
        let threads = ThreadManager::new();
        let bus = EventBus::new();
        let subscription = bus.subscribe(4096);
        let pipeline = spawn(&lock_chain(), &lock_registry(&locked), &feed, Some(bus), &threads);
        let controller = pipeline.controller();
        let mut n = 0;
        let deadline = Duration::from_secs(2);
        for op in ops {
            match op {
                Op::Start => { let _ = controller.execute_blocking(Command::Start, TIMEOUT); }
                Op::Stop => { let _ = controller.execute_blocking(Command::Stop { deadline }, TIMEOUT); }
                Op::Restart => { let _ = controller.execute_blocking(Command::Restart { deadline }, TIMEOUT); }
                Op::Feed(count) => {
                    for _ in 0..count {
                        if let Some(sender) = feed.sender.lock().unwrap().as_mut()
                            && let Some(block) = feed.block(n)
                        {
                            let _ = sender.push(block);
                            n += 1;
                        }
                    }
                }
                Op::Lock(value) => locked.store(value, Ordering::Relaxed),
                Op::CloseSource => feed.close(),
                Op::Wait(ms) => thread::sleep(Duration::from_millis(u64::from(ms))),
            }
            let snapshot = controller.state();
            prop_assert!(StateKind::ALL.contains(&snapshot.state.kind()));
            for stage in &snapshot.stages {
                prop_assert!(StateKind::ALL.contains(&stage.state.kind()));
            }
        }
        drop(pipeline);
        prop_assert_eq!(controller.refused_transitions(), 0);
        let mut received = Vec::new();
        while let Some(delivery) = subscription.try_recv() {
            prop_assert_eq!(delivery.dropped, 0);
            received.push(delivery.event);
        }
        for (k, t) in received.iter().enumerate() {
            prop_assert_eq!(t.sequence, k as u64 + 1);
        }
        check_chains(&received);
    }
}
