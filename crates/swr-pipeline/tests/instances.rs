// SPDX-License-Identifier: GPL-3.0-or-later

//! The pipeline instance manager (task 074, docs/modules/swr-pipeline.md#instances): definitions
//! come from the plugin registry, an instance is built when it starts, a failure is recorded and
//! never aborts, a source is held by one instance at a time with the owner named, parameter
//! changes are checked before anything changes and handed to the persistence sink. Synthetic
//! source; no hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines,
    clippy::cast_possible_truncation
)]

mod support;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use swr_core::{ErrorClass, ThreadManager};
use swr_pipeline::{
    InstanceManager, InstanceSpec, Pipelines, StageRegistry, StageValues, StateKind, validate,
};
use swr_plugin::testing::TestPlugin;
use swr_plugin::{
    CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity, LinkDescriptor, NoActivity,
    ParameterValue, PipelineDescriptor, PlatformTarget, PortDescriptor, RegistryBuilder,
    StageDescriptor, Version,
};

use support::{Feed, RATE, platform, wait_for};

const DEVICE: &str = "file:sn:instance-test";
const OTHER_DEVICE: &str = "file:sn:instance-other";

/// A catalog chain without a sink: convert, DC block, shift, low-pass.
fn definition() -> PipelineDescriptor {
    let stage = |id: &str, kind: &str, input, last: bool| StageDescriptor {
        id: id.to_owned(),
        kind: kind.to_owned(),
        inputs: vec![PortDescriptor::new("in", input)],
        outputs: if last {
            Vec::new()
        } else {
            vec![PortDescriptor::new("out", DataKind::Complex)]
        },
    };
    let link = |from: Endpoint, to: &str| {
        LinkDescriptor::new(
            from,
            Endpoint::stage(to, "in"),
            LinkCapacity::Class(CapacityClass::Decode),
        )
    };
    PipelineDescriptor {
        id: "catalog-chain".to_owned(),
        name: "Catalog chain".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", "engine.convert", DataKind::Iq, false),
            stage("dc", "engine.dc_block", DataKind::Complex, false),
            stage("shift", "engine.frequency_shift", DataKind::Complex, false),
            stage("filter", "engine.lowpass", DataKind::Complex, true),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            link(Endpoint::stage("convert", "out"), "dc"),
            link(Endpoint::stage("dc", "out"), "shift"),
            link(Endpoint::stage("shift", "out"), "filter"),
        ],
    }
}

/// Builds the connector of a test over the list of the devices it sees as connected.
type Connector = fn(&Arc<Mutex<Vec<String>>>) -> swr_pipeline::SourceConnector;

struct Fixture {
    manager: InstanceManager,
    feeds: [Feed; 2],
    saved: Arc<Mutex<Vec<(String, StageValues)>>>,
    connected: Arc<Mutex<Vec<String>>>,
}

fn fixture() -> Fixture {
    fixture_with(RATE, None, None)
}

/// A fixture whose sources deliver `rate` samples per second, with an optional source preparer.
fn fixture_with(
    rate: f64,
    prepare: Option<swr_pipeline::SourcePreparer>,
    connect: Option<Connector>,
) -> Fixture {
    let mut builder = RegistryBuilder::new(
        Box::new(|d| {
            validate(d)
                .map(|_| ())
                .map_err(|e| format!("{} issues", e.issues().len()))
        }),
        PlatformTarget::current(),
    );
    let plugin =
        TestPlugin::new("catalog").with(|m| m.available_pipelines = Some(vec![definition()]));
    builder
        .register(&plugin)
        .unwrap_or_else(|e| panic!("{e:?}"));
    let plugins = Arc::new(builder.build(Arc::new(NoActivity)));
    let feeds = [Feed::new(16), Feed::new(16)];
    let sources = feeds.clone();
    let pipelines = Pipelines::new(
        ThreadManager::new(),
        Arc::new(move |device: &str| {
            let feed = if device == DEVICE {
                &sources[0]
            } else {
                &sources[1]
            };
            feed.opener(8, 0, false)
        }),
    );
    let connected = Arc::new(Mutex::new(vec![DEVICE.to_owned(), OTHER_DEVICE.to_owned()]));
    let probe = connected.clone();
    let saved = Arc::new(Mutex::new(Vec::new()));
    let sink = saved.clone();
    let manager = InstanceManager::new(
        plugins,
        StageRegistry::with_catalog(),
        platform().profile().clone(),
        pipelines,
        Arc::new(move |device: &str| {
            probe
                .lock()
                .unwrap()
                .iter()
                .any(|d| d == device)
                .then_some(rate)
        }),
    )
    .with_persistence(Arc::new(move |name: &str, values: &StageValues| {
        sink.lock().unwrap().push((name.to_owned(), values.clone()));
        Ok(())
    }));
    let manager = match prepare {
        Some(prepare) => manager.with_source_preparer(prepare),
        None => manager,
    };
    let manager = match connect {
        Some(connector) => manager.with_source_connector(connector(&connected)),
        None => manager,
    };
    Fixture {
        manager,
        feeds,
        saved,
        connected,
    }
}

fn spec(name: &str, source: &str) -> InstanceSpec {
    InstanceSpec {
        name: name.to_owned(),
        plugin: "catalog".to_owned(),
        pipeline: "catalog-chain".to_owned(),
        source: source.to_owned(),
        satellite: None,
        parameters: StageValues::new(),
        autostart: false,
    }
}

fn kind(fixture: &Fixture, name: &str) -> StateKind {
    fixture.manager.view(name).unwrap().state.kind()
}

#[test]
fn the_parameters_a_stage_accepts_are_known_before_any_instance_exists() {
    let fixture = fixture();
    // The descriptors of a registered factory are the ones an instance of it is checked against.
    let lowpass = fixture.manager.stage_parameters("engine.lowpass").unwrap();
    assert_ne!(lowpass.len(), 0);
    assert!(lowpass.iter().all(|p| !p.key.is_empty()));
    // A stage that takes no parameter has an empty list, a kind nobody registered has none at all.
    assert_eq!(
        fixture.manager.stage_parameters("engine.convert"),
        Some(&[][..])
    );
    assert!(fixture.manager.stage_parameters("test.unknown").is_none());
}

#[test]
fn a_valid_instance_is_available_and_a_wrong_definition_is_kept_in_error_with_its_reason() {
    let f = fixture();
    f.manager.add(spec("good", DEVICE)).unwrap();
    assert_eq!(kind(&f, "good"), StateKind::Available);
    let good = f.manager.view("good").unwrap();
    assert_eq!(good.stages.len(), 4);
    assert!(good.last_error.is_none());
    // Before a start the stage's own name and version are not known: nothing is invented.
    assert!(
        good.stages
            .iter()
            .all(|s| s.name.is_none() && s.version.is_none())
    );

    let mut unknown_plugin = spec("no-plugin", DEVICE);
    unknown_plugin.plugin = "absent".to_owned();
    let mut unknown_pipeline = spec("no-pipeline", DEVICE);
    unknown_pipeline.pipeline = "absent".to_owned();
    let mut unknown_stage = spec("no-stage", DEVICE);
    unknown_stage
        .parameters
        .entry("ghost".to_owned())
        .or_default()
        .insert("x".to_owned(), ParameterValue::Float(1.0));
    let mut bad_value = spec("bad-value", DEVICE);
    bad_value
        .parameters
        .entry("filter".to_owned())
        .or_default()
        .insert("passband_hz".to_owned(), ParameterValue::Float(-5.0));
    let mut unknown_key = spec("no-key", DEVICE);
    unknown_key
        .parameters
        .entry("filter".to_owned())
        .or_default()
        .insert("nothing".to_owned(), ParameterValue::Bool(true));
    for bad in [
        unknown_plugin,
        unknown_pipeline,
        unknown_stage,
        bad_value,
        unknown_key,
    ] {
        let name = bad.name.clone();
        f.manager.add(bad).unwrap();
        let view = f.manager.view(&name).unwrap();
        assert_eq!(view.state.kind(), StateKind::Error, "{name}");
        assert_eq!(
            view.last_error.as_ref().unwrap().code,
            "pipeline.instance_invalid",
            "{name}"
        );
        // Starting it is refused with the same reason; nothing runs.
        let error = f.manager.start(&name).unwrap_err();
        assert_eq!(error.code, "pipeline.instance_invalid", "{name}");
        assert_eq!(error.class, ErrorClass::InvalidInput);
    }
    assert_eq!(
        f.manager.add(spec("good", DEVICE)).unwrap_err().code,
        "pipeline.instance_exists"
    );
    assert_eq!(
        f.manager.view("absent").unwrap_err().code,
        "pipeline.unknown_instance"
    );
}

#[test]
fn a_start_waits_for_the_source_then_runs_stops_and_runs_again() {
    let f = fixture();
    f.manager.add(spec("one", DEVICE)).unwrap();
    f.connected.lock().unwrap().clear();
    let error = f.manager.start("one").unwrap_err();
    assert_eq!(error.code, "pipeline.source_not_ready");
    let view = f.manager.view("one").unwrap();
    assert_eq!(view.state.kind(), StateKind::Error);
    assert_eq!(
        view.last_error.as_ref().unwrap().code,
        "pipeline.source_not_ready"
    );

    f.connected.lock().unwrap().push(DEVICE.to_owned());
    f.manager.start("one").unwrap();
    wait_for("the run opens its source", || {
        f.feeds[0].opened.load(std::sync::atomic::Ordering::Relaxed) == 1
    });
    let view = f.manager.view("one").unwrap();
    assert!(
        matches!(
            view.state.kind(),
            StateKind::Initializing | StateKind::Running
        ),
        "{:?}",
        view.state
    );
    // The stage's own identity is known once the instance is built.
    assert!(
        view.stages
            .iter()
            .all(|s| s.name.is_some() && s.version.is_some())
    );
    assert!(
        view.last_error.is_none(),
        "a started instance clears the last error"
    );
    // Starting what runs is a success.
    f.manager.start("one").unwrap();

    f.manager.stop("one").unwrap();
    let stopped = f.manager.view("one").unwrap();
    assert_eq!(stopped.state.kind(), StateKind::Stopped);
    assert!(!stopped.history.is_empty(), "the run's history is kept");
    f.manager.stop("one").unwrap();

    f.manager.restart("one").unwrap();
    wait_for("the second run opens its source", || {
        f.feeds[0].opened.load(std::sync::atomic::Ordering::Relaxed) == 2
    });
    f.manager.stop("one").unwrap();
}

#[test]
fn a_source_is_held_by_one_instance_and_the_owner_is_named() {
    let f = fixture();
    f.manager.add(spec("first", DEVICE)).unwrap();
    f.manager.add(spec("second", DEVICE)).unwrap();
    f.manager.add(spec("third", OTHER_DEVICE)).unwrap();
    f.manager.start("first").unwrap();
    let error = f.manager.start("second").unwrap_err();
    assert_eq!(error.code, "pipeline.source_in_use");
    assert_eq!(error.class, ErrorClass::Conflict);
    assert!(error.message.contains("`first`"), "{}", error.message);
    assert_eq!(kind(&f, "second"), StateKind::Error);
    // Another source is free.
    f.manager.start("third").unwrap();
    // Stopping the owner frees the device for the other instance.
    f.manager.stop("first").unwrap();
    f.manager.start("second").unwrap();
    assert!(f.manager.view("second").unwrap().last_error.is_none());
    f.manager.stop("second").unwrap();
    f.manager.stop("third").unwrap();
}

#[test]
fn parameters_are_checked_first_applied_live_or_at_the_next_start_and_stored() {
    let f = fixture();
    f.manager.add(spec("p", DEVICE)).unwrap();
    let change = |stage: &str, key: &str, value| (stage.to_owned(), key.to_owned(), value);

    // Stopped: any valid value, stored.
    f.manager
        .set_parameters(
            "p",
            &[change(
                "filter",
                "passband_hz",
                ParameterValue::Float(40_000.0),
            )],
        )
        .unwrap();
    let saved = f.saved.lock().unwrap().clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].0, "p");
    assert_eq!(
        saved[0].1["filter"]["passband_hz"],
        ParameterValue::Float(40_000.0)
    );
    let view = f.manager.view("p").unwrap();
    let filter = view.stages.iter().find(|s| s.id == "filter").unwrap();
    let passband = filter
        .parameters
        .iter()
        .find(|p| p.descriptor.key == "passband_hz")
        .unwrap();
    assert_eq!(passband.value, ParameterValue::Float(40_000.0));

    // Refused changes change nothing and store nothing: unknown stage, unknown key, bad value.
    for (bad, code) in [
        (
            change("ghost", "x", ParameterValue::Bool(true)),
            "pipeline.unknown_stage",
        ),
        (
            change("filter", "nothing", ParameterValue::Bool(true)),
            "pipeline.unknown_parameter",
        ),
        (
            change("filter", "passband_hz", ParameterValue::Float(-1.0)),
            "pipeline.parameter_range",
        ),
    ] {
        let good = change("shift", "shift_hz", ParameterValue::Float(1_000.0));
        let error = f.manager.set_parameters("p", &[good, bad]).unwrap_err();
        assert_eq!(error.code, code);
    }
    assert_eq!(f.saved.lock().unwrap().len(), 1);
    assert_eq!(
        f.manager.view("p").unwrap().spec.parameters.get("shift"),
        None,
        "a refused set changes nothing"
    );

    // Running: a live parameter is handed to the stage, a restart-only one is refused.
    f.manager.start("p").unwrap();
    f.manager
        .set_parameters(
            "p",
            &[change("shift", "shift_hz", ParameterValue::Float(2_500.0))],
        )
        .unwrap();
    let error = f
        .manager
        .set_parameters(
            "p",
            &[change(
                "filter",
                "passband_hz",
                ParameterValue::Float(30_000.0),
            )],
        )
        .unwrap_err();
    assert_eq!(error.code, "pipeline.restart_required");
    assert_eq!(error.class, ErrorClass::Conflict);
    assert_eq!(f.saved.lock().unwrap().len(), 2);
    f.manager.stop("p").unwrap();

    // The next start builds with the stored values.
    f.manager.start("p").unwrap();
    let view = f.manager.view("p").unwrap();
    let filter = view.stages.iter().find(|s| s.id == "filter").unwrap();
    let passband = filter
        .parameters
        .iter()
        .find(|p| p.descriptor.key == "passband_hz")
        .unwrap();
    assert_eq!(passband.value, ParameterValue::Float(40_000.0));
    f.manager.stop("p").unwrap();
    assert_eq!(
        f.manager.set_parameters("absent", &[]).unwrap_err().code,
        "pipeline.unknown_instance"
    );
}

#[test]
fn changes_and_transitions_are_published() {
    let f = fixture();
    let changes = f.manager.changes().subscribe(16);
    let transitions = f.manager.transitions().subscribe(64);
    f.manager.add(spec("bus", DEVICE)).unwrap();
    f.manager.start("bus").unwrap();
    f.manager.stop("bus").unwrap();
    wait_for("a transition of the instance", || {
        transitions.try_recv().is_some()
    });
    let mut names = Vec::new();
    while let Some(delivery) = changes.try_recv() {
        names.push(delivery.event.name);
    }
    assert_eq!(names, ["bus", "bus"]);
    let _ = Duration::ZERO;
}

#[test]
fn the_autostart_list_names_the_marked_instances() {
    let f = fixture();
    let mut marked = spec("marked", DEVICE);
    marked.autostart = true;
    f.manager.add(marked).unwrap();
    f.manager.add(spec("plain", OTHER_DEVICE)).unwrap();
    assert_eq!(f.manager.autostart(), ["marked"]);
    assert_eq!(f.manager.names(), ["marked", "plain"]);
}

/// Task 168: the hardware requirements of the plugin are checked before anything is built. The
/// test plugin needs 2 MS/s.
#[test]
fn a_source_below_the_plugin_requirements_is_refused_as_unsupported() {
    let f = fixture_with(RATE / 2.0, None, None);
    f.manager.add(spec("slow", DEVICE)).unwrap();
    let error = f.manager.start("slow").unwrap_err();
    assert_eq!(error.code, "pipeline.hardware_insufficient");
    assert_eq!(error.class, swr_core::ErrorClass::Unsupported);
    assert!(error.message.contains("1000000") && error.message.contains("2000000"));
    let view = f.manager.view("slow").unwrap();
    assert_eq!(view.state.kind(), StateKind::Unsupported);
    assert_eq!(
        view.last_error.as_ref().unwrap().code,
        "pipeline.hardware_insufficient"
    );
    // Nothing was built and the source stays free.
    assert_eq!(view.stage_states, []);
    f.manager.add(spec("other", DEVICE)).unwrap();
    assert_eq!(
        f.manager.start("other").unwrap_err().code,
        "pipeline.hardware_insufficient"
    );
}

/// Task 168: the composition root prepares the source (requirements of the receiver, tuning)
/// before the build; its refusal is the instance's failure, and nothing is built.
#[test]
fn the_source_preparer_runs_before_the_build_and_its_refusal_is_recorded() {
    let allow = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (gate, calls) = (allow.clone(), seen.clone());
    let f = fixture_with(
        RATE,
        Some(Arc::new(move |spec, plugin| {
            calls
                .lock()
                .unwrap()
                .push((spec.name.clone(), plugin.id.clone()));
            if gate.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(())
            } else {
                Err(swr_pipeline::InstanceError::new(
                    "pipeline.hardware_insufficient",
                    swr_core::ErrorClass::Unsupported,
                    "The receiver cannot tune to the frequency of the satellite.",
                ))
            }
        })),
        None,
    );
    f.manager.add(spec("one", DEVICE)).unwrap();
    let error = f.manager.start("one").unwrap_err();
    assert_eq!(error.code, "pipeline.hardware_insufficient");
    let view = f.manager.view("one").unwrap();
    assert_eq!(view.state.kind(), StateKind::Unsupported);
    assert_eq!(view.stage_states, []);

    allow.store(true, std::sync::atomic::Ordering::SeqCst);
    f.manager.start("one").unwrap();
    assert!(f.manager.view("one").unwrap().last_error.is_none());
    assert_eq!(
        *seen.lock().unwrap(),
        [
            ("one".to_owned(), "catalog".to_owned()),
            ("one".to_owned(), "catalog".to_owned())
        ]
    );
    f.manager.stop("one").unwrap();
}

fn with_passband(mut spec: InstanceSpec, hertz: f64) -> InstanceSpec {
    spec.parameters
        .entry("filter".to_owned())
        .or_default()
        .insert("passband_hz".to_owned(), ParameterValue::Float(hertz));
    spec
}

fn passband(fixture: &Fixture, name: &str) -> ParameterValue {
    let view = fixture.manager.view(name).unwrap();
    let filter = view.stages.iter().find(|s| s.id == "filter").unwrap();
    filter
        .parameters
        .iter()
        .find(|p| p.descriptor.key == "passband_hz")
        .unwrap()
        .value
        .clone()
}

fn opened(fixture: &Fixture, feed: usize) -> u64 {
    fixture.feeds[feed]
        .opened
        .load(std::sync::atomic::Ordering::Relaxed)
}

fn is_active(fixture: &Fixture, name: &str) -> bool {
    matches!(
        kind(fixture, name),
        StateKind::Initializing | StateKind::Running | StateKind::Warning
    )
}

/// Task 232 (ADR-023): a saved list is applied without a restart. Idle instances are registered,
/// replaced and removed; a running one is never touched, only marked, and the saved definition
/// applies when it restarts or stops.
#[test]
fn a_saved_list_applies_to_idle_instances_and_marks_a_running_one() {
    let f = fixture();
    let changes = f.manager.changes().subscribe(64);
    f.manager.add(spec("idle", DEVICE)).unwrap();
    f.manager.add(spec("gone", DEVICE)).unwrap();
    f.manager.add(spec("running", OTHER_DEVICE)).unwrap();
    f.manager.start("running").unwrap();
    wait_for("the run opens its source", || opened(&f, 1) == 1);
    while changes.try_recv().is_some() {}

    // Saved: `idle` changed, `running` changed, `gone` removed, `fresh` added with autostart.
    let mut fresh = spec("fresh", DEVICE);
    fresh.autostart = true;
    let report = f.manager.reconcile(vec![
        with_passband(spec("idle", DEVICE), 40_000.0),
        with_passband(spec("running", OTHER_DEVICE), 40_000.0),
        fresh,
    ]);
    assert_eq!(report.diff.added, ["fresh"]);
    assert_eq!(report.diff.changed, ["idle", "running"]);
    assert_eq!(report.diff.removed, ["gone"]);
    assert_eq!(report.diff.unchanged, Vec::<String>::new());
    assert_eq!(report.deferred, ["running"]);
    assert_eq!(report.autostart, ["fresh"]);
    assert_eq!(report.refused.len(), 0);
    assert_eq!(f.manager.names(), ["fresh", "idle", "running"]);
    // Nothing was started by the save.
    assert_eq!(kind(&f, "fresh"), StateKind::Available);
    assert_eq!(opened(&f, 0), 0);
    // The idle instance took the saved definition at once.
    assert_eq!(passband(&f, "idle"), ParameterValue::Float(40_000.0));
    assert!(!f.manager.view("idle").unwrap().restart_needed);
    // The running one keeps running with the definition in effect and is marked.
    let running = f.manager.view("running").unwrap();
    assert!(running.restart_needed);
    assert!(running.spec.parameters.is_empty());
    assert!(is_active(&f, "running"), "{:?}", running.state);
    assert_eq!(opened(&f, 1), 1, "the running instance was never stopped");
    let mut published = Vec::new();
    while let Some(delivery) = changes.try_recv() {
        published.push(delivery.event.name);
    }
    published.sort();
    assert_eq!(published, ["fresh", "gone", "idle", "running"]);

    // The same list again changes nothing; saving the definition in effect clears the mark.
    let again = f.manager.reconcile(vec![
        with_passband(spec("idle", DEVICE), 40_000.0),
        with_passband(spec("running", OTHER_DEVICE), 40_000.0),
        spec("fresh", DEVICE),
    ]);
    assert_eq!(again.diff.changed, ["fresh", "running"]);
    assert_eq!(again.deferred, ["running"]);
    let reverted = f.manager.reconcile(vec![
        with_passband(spec("idle", DEVICE), 40_000.0),
        spec("running", OTHER_DEVICE),
        spec("fresh", DEVICE),
    ]);
    assert_eq!(reverted.diff.unchanged, ["fresh", "idle", "running"]);
    assert!(!f.manager.view("running").unwrap().restart_needed);
    assert_eq!(opened(&f, 1), 1);

    // Saved again with a change, the restart from the manager uses it.
    let _ = f.manager.reconcile(vec![
        with_passband(spec("idle", DEVICE), 40_000.0),
        with_passband(spec("running", OTHER_DEVICE), 30_000.0),
        spec("fresh", DEVICE),
    ]);
    assert!(f.manager.view("running").unwrap().restart_needed);
    f.manager.restart("running").unwrap();
    wait_for("the restart opens the source again", || opened(&f, 1) == 2);
    let restarted = f.manager.view("running").unwrap();
    assert!(!restarted.restart_needed);
    assert_eq!(passband(&f, "running"), ParameterValue::Float(30_000.0));
    assert!(restarted.stages.iter().all(|s| s.version.is_some()));

    // Removed while running: it stays until it stops, then it is unregistered.
    let removal = f.manager.reconcile(vec![
        with_passband(spec("idle", DEVICE), 40_000.0),
        spec("fresh", DEVICE),
    ]);
    assert_eq!(removal.diff.removed, ["running"]);
    assert_eq!(removal.deferred, ["running"]);
    assert!(f.manager.view("running").unwrap().restart_needed);
    assert!(is_active(&f, "running"));
    f.manager.stop("running").unwrap();
    assert_eq!(f.manager.names(), ["fresh", "idle"]);
    assert_eq!(
        f.manager.view("running").unwrap_err().code,
        "pipeline.unknown_instance"
    );
}

/// Task 232: a renamed instance is a removal and an addition. While the old name runs, the new
/// one is registered and cannot take the source; the old one goes when it stops.
#[test]
fn a_running_instance_renamed_keeps_its_source_until_it_stops() {
    let f = fixture();
    f.manager.add(spec("old-name", DEVICE)).unwrap();
    f.manager.start("old-name").unwrap();
    let report = f.manager.reconcile(vec![spec("new-name", DEVICE)]);
    assert_eq!(report.diff.removed, ["old-name"]);
    assert_eq!(report.diff.added, ["new-name"]);
    assert_eq!(report.deferred, ["old-name"]);
    assert_eq!(f.manager.names(), ["new-name", "old-name"]);
    assert!(is_active(&f, "old-name"));
    let error = f.manager.start("new-name").unwrap_err();
    assert_eq!(error.code, "pipeline.source_in_use");
    assert!(error.message.contains("`old-name`"), "{}", error.message);

    f.manager.stop("old-name").unwrap();
    assert_eq!(f.manager.names(), ["new-name"]);
    f.manager.start("new-name").unwrap();
    assert!(f.manager.view("new-name").unwrap().last_error.is_none());
    f.manager.stop("new-name").unwrap();
}

/// Task 232: a saved list beyond the limit registers what fits and reports the rest.
#[test]
fn a_saved_list_beyond_the_limit_reports_what_was_not_registered() {
    let f = fixture();
    let saved: Vec<InstanceSpec> = (0..=swr_pipeline::MAX_INSTANCES)
        .map(|n| spec(&format!("i{n:02}"), DEVICE))
        .collect();
    let report = f.manager.reconcile(saved);
    assert_eq!(report.diff.added.len(), swr_pipeline::MAX_INSTANCES + 1);
    assert_eq!(report.refused.len(), 1);
    assert_eq!(report.refused[0].1.code, "pipeline.too_many_instances");
    assert_eq!(f.manager.names().len(), swr_pipeline::MAX_INSTANCES);
}

/// Task 234: a start that finds its source listed but not connected asks the connector of the
/// composition root to open it, so that a reception saved from the interface starts without a
/// restart. A source the connector cannot open is still "not connected and configured".
#[test]
fn a_start_connects_a_source_that_is_listed_and_not_connected() {
    let f = fixture_with(
        RATE,
        None,
        Some(|connected| {
            let connected = connected.clone();
            Arc::new(move |device: &str| {
                if device == DEVICE {
                    connected.lock().unwrap().push(device.to_owned());
                }
                true
            })
        }),
    );
    f.connected.lock().unwrap().clear();
    f.manager.add(spec("one", DEVICE)).unwrap();
    f.manager.add(spec("two", OTHER_DEVICE)).unwrap();
    assert!(!f.manager.source_ready("one"));
    assert!(f.manager.connect_source("one"));
    f.manager.start("one").unwrap();
    assert!(f.manager.view("one").unwrap().last_error.is_none());
    f.manager.stop("one").unwrap();
    // The connector did not open this one: the start says the source is not ready.
    let error = f.manager.start("two").unwrap_err();
    assert_eq!(error.code, "pipeline.source_not_ready");
    assert!(!f.manager.connect_source("two"));
    assert!(!f.manager.connect_source("unknown"));
}
