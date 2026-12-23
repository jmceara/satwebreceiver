// SPDX-License-Identifier: GPL-3.0-or-later

//! The pass gate on a simulated clock (task 303): the time is an argument of `tick`, the passes
//! come from a fake planner, the instances are a fake that records the commands. The prediction
//! of the application ([`OrbitalPlanner`]) is checked against stored elements in a database.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::*;

fn at(second: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_800_000_000 + second)
}

fn pass(aos: u64, los: u64, max: f64) -> PlannedPass {
    PassMetadata {
        aos: at(aos),
        los: at(los),
        max_elevation_deg: max,
    }
}

#[derive(Default)]
struct World {
    /// The elements stored now, or the refusal.
    stamp: Option<Result<Stamp, Refusal>>,
    passes: Vec<PlannedPass>,
    /// How many predictions were made.
    predictions: usize,
    running: Vec<String>,
    commands: Vec<String>,
    refuse_start: bool,
    gated: Vec<Gated>,
    /// The instances whose IQ is being recorded.
    recording: Vec<String>,
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<World>>);

impl Shared {
    fn with<T>(&self, f: impl FnOnce(&mut World) -> T) -> T {
        f(&mut self.0.lock().unwrap())
    }
}

impl Planner for Shared {
    fn stamp(&self, _: &str, _: SystemTime) -> Result<Stamp, Refusal> {
        self.with(|w| w.stamp.unwrap_or(Err(Refusal::NoElements)))
    }

    fn passes(
        &self,
        _: &str,
        from: SystemTime,
        to: SystemTime,
        _: SystemTime,
    ) -> Result<Vec<PlannedPass>, Refusal> {
        self.with(|w| {
            w.predictions += 1;
            Ok(w.passes
                .iter()
                .copied()
                .filter(|p| p.los > from && p.aos < to)
                .collect())
        })
    }
}

impl Instances for Shared {
    fn gated(&self) -> Vec<Gated> {
        self.with(|w| w.gated.clone())
    }

    fn is_running(&self, instance: &str) -> bool {
        self.with(|w| w.running.iter().any(|r| r == instance))
    }

    fn start(&self, instance: &str) -> Result<(), String> {
        self.with(|w| {
            w.commands.push(format!("start {instance}"));
            if w.refuse_start {
                return Err("pipeline.source_not_ready".to_owned());
            }
            w.running.push(instance.to_owned());
            Ok(())
        })
    }

    fn stop(&self, instance: &str) {
        self.with(|w| {
            w.commands.push(format!("stop {instance}"));
            w.running.retain(|r| r != instance);
        });
    }

    fn start_recording(&self, instance: &str) {
        self.with(|w| {
            w.commands.push(format!("record {instance}"));
            w.recording.push(instance.to_owned());
        });
    }

    fn stop_recording(&self, instance: &str) {
        self.with(|w| {
            if w.recording.iter().any(|r| r == instance) {
                w.commands.push(format!("unrecord {instance}"));
                w.recording.retain(|r| r != instance);
            }
        });
    }
}

fn stamp(epoch: u64) -> Stamp {
    Stamp {
        epoch: at(epoch),
        fetched_at: at(epoch + 10),
    }
}

fn gated(start: u64, stop: u64) -> Gated {
    Gated {
        instance: "meteor".to_owned(),
        satellite: Some("meteor-m2-4".to_owned()),
        start_margin: Duration::from_secs(start),
        stop_margin: Duration::from_secs(stop),
        record_iq: false,
    }
}

fn gate(world: &Shared) -> (PassGate<Shared, Shared>, PassBoard) {
    let board = PassBoard::default();
    (
        PassGate::new(world.clone(), world.clone(), board.clone()),
        board,
    )
}

/// Ticks every second from `from` to `to` (inclusive) and returns the commands with the second
/// they were given at.
fn run(
    gate: &mut PassGate<Shared, Shared>,
    world: &Shared,
    from: u64,
    to: u64,
) -> Vec<(u64, String)> {
    let mut seen = Vec::new();
    for second in from..=to {
        gate.tick(at(second));
        for command in world.with(|w| std::mem::take(&mut w.commands)) {
            seen.push((second, command));
        }
    }
    seen
}

#[test]
fn a_predicted_pass_starts_and_stops_the_reception_at_its_margins() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0), pass(7_000, 7_500, 12.5)];
        w.gated = vec![gated(120, 60)];
    });
    let (mut gate, board) = gate(&world);
    let commands = run(&mut gate, &world, 0, 7_600);
    assert_eq!(
        commands,
        [
            (880, "start meteor".to_owned()),
            (1_660, "stop meteor".to_owned()),
            (6_880, "start meteor".to_owned()),
            (7_560, "stop meteor".to_owned()),
        ]
    );
    assert_eq!(board.get("meteor"), None, "cleared after the pass");
    // While a pass runs the board names it, for the reception history.
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![gated(120, 60)];
    });
    let (mut gate, board) = self::gate(&world);
    run(&mut gate, &world, 0, 900);
    assert_eq!(board.get("meteor"), Some(pass(1_000, 1_600, 45.0)));
    assert_eq!(
        gate.status("meteor").unwrap().active,
        Some(pass(1_000, 1_600, 45.0))
    );
}

#[test]
fn a_pass_in_progress_starts_at_once_and_one_already_running_is_left_alone() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0), pass(7_000, 7_500, 20.0)];
        w.gated = vec![gated(60, 60)];
    });
    let (mut gate, _) = gate(&world);
    // The application starts in the middle of the first pass.
    assert_eq!(
        run(&mut gate, &world, 1_300, 1_300),
        [(1_300, "start meteor".to_owned())]
    );
    run(&mut gate, &world, 1_301, 1_700);
    // The operator started it by hand before the second pass: the gate neither starts nor stops it.
    world.with(|w| w.running.push("meteor".to_owned()));
    assert_eq!(run(&mut gate, &world, 6_900, 7_600), []);
    assert!(world.with(|w| w.running.contains(&"meteor".to_owned())));
}

#[test]
fn a_failed_start_is_logged_and_not_retried_for_the_same_pass() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0), pass(7_000, 7_500, 20.0)];
        w.gated = vec![gated(0, 0)];
        w.refuse_start = true;
    });
    let (mut gate, board) = gate(&world);
    assert_eq!(
        run(&mut gate, &world, 900, 1_700),
        [(1_000, "start meteor".to_owned())]
    );
    assert_eq!(board.get("meteor"), None);
    world.with(|w| w.refuse_start = false);
    assert_eq!(
        run(&mut gate, &world, 6_990, 7_600),
        [
            (7_000, "start meteor".to_owned()),
            (7_500, "stop meteor".to_owned())
        ]
    );
}

#[test]
fn a_refresh_of_the_orbital_data_plans_the_passes_again() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(5_000, 5_600, 30.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, _) = gate(&world);
    run(&mut gate, &world, 0, 100);
    assert_eq!(world.with(|w| w.predictions), 1, "planned once");
    run(&mut gate, &world, 101, 1_000);
    assert_eq!(
        world.with(|w| w.predictions),
        1,
        "unchanged elements: no new plan"
    );
    // New elements arrive: the pass is predicted 200 s later.
    world.with(|w| {
        w.stamp = Some(Ok(stamp(1_000)));
        w.passes = vec![pass(5_200, 5_800, 31.0)];
    });
    let commands = run(&mut gate, &world, 1_001, 6_000);
    assert_eq!(
        world.with(|w| w.predictions),
        2,
        "planned again after the refresh"
    );
    assert_eq!(
        commands,
        [
            (5_200, "start meteor".to_owned()),
            (5_800, "stop meteor".to_owned())
        ]
    );
    assert_eq!(
        gate.status("meteor").unwrap().planned,
        [pass(5_200, 5_800, 31.0)]
    );
}

#[test]
fn stale_or_missing_orbital_data_is_refused_with_its_reason() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Err(Refusal::ElementsStale));
        w.passes = vec![pass(1_000, 1_600, 45.0), pass(7_000, 7_500, 20.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, _) = gate(&world);
    assert_eq!(run(&mut gate, &world, 900, 1_700), []);
    let status = gate.status("meteor").unwrap();
    assert_eq!(status.refusal, Some(Refusal::ElementsStale));
    assert_eq!(status.refusal.unwrap().code(), "passgate.elements_stale");
    assert!(status.planned.is_empty());
    assert_eq!(world.with(|w| w.predictions), 0, "nothing is predicted");
    // Fresh elements are stored: the next pass is gated again.
    world.with(|w| w.stamp = Some(Ok(stamp(2_000))));
    assert_eq!(
        run(&mut gate, &world, 1_701, 7_600),
        [
            (7_000, "start meteor".to_owned()),
            (7_500, "stop meteor".to_owned())
        ]
    );
    assert_eq!(gate.status("meteor").unwrap().refusal, None);
    // An instance without a satellite is refused too.
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.gated = vec![Gated {
            satellite: None,
            ..gated(0, 0)
        }];
    });
    let (mut gate, _) = self::gate(&world);
    gate.tick(at(0));
    assert_eq!(
        gate.status("meteor").unwrap().refusal,
        Some(Refusal::NoSatellite)
    );
}

#[test]
fn stale_data_during_a_pass_keeps_its_stop_and_a_removed_gate_stops_what_it_started() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, _) = gate(&world);
    run(&mut gate, &world, 990, 1_000);
    world.with(|w| w.stamp = Some(Err(Refusal::ElementsStale)));
    assert_eq!(
        run(&mut gate, &world, 1_001, 1_700),
        [(1_600, "stop meteor".to_owned())]
    );
    // A gate removed from the configuration during a pass stops the reception it started.
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, board) = self::gate(&world);
    run(&mut gate, &world, 999, 1_100);
    world.with(|w| w.gated.clear());
    assert_eq!(
        run(&mut gate, &world, 1_101, 1_101),
        [(1_101, "stop meteor".to_owned())]
    );
    assert_eq!(board.get("meteor"), None);
    assert!(gate.status("meteor").is_none());
}

#[test]
fn the_plan_is_extended_before_it_runs_out() {
    let world = Shared::default();
    let day = PLAN_AHEAD.as_secs();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        // A pass beyond the first day's plan.
        w.passes = vec![pass(day + 3_600, day + 4_200, 60.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, _) = gate(&world);
    gate.tick(at(0));
    assert!(gate.status("meteor").unwrap().planned.is_empty());
    // Less than REPLAN_BEFORE_END before the end of the plan, it is made again.
    let later = day - REPLAN_BEFORE_END.as_secs() + 1;
    gate.tick(at(later));
    assert_eq!(gate.status("meteor").unwrap().planned.len(), 1);
}

#[test]
fn finishing_stops_the_reception_in_progress() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![gated(0, 0)];
    });
    let (mut gate, _) = gate(&world);
    run(&mut gate, &world, 1_000, 1_000);
    gate.finish();
    assert_eq!(world.with(|w| w.commands.clone()), ["stop meteor"]);
}

// ---- the prediction of the application --------------------------------------------------------

/// The elements of `swr-satellite`'s pass tests (a sun-synchronous orbit like NOAA's, epoch
/// 2026-11-16T12:00Z) under the catalog number of Meteor-M N2-4; never real Meteor elements.
const METEOR_LIKE: &str = "1 59051U 09005A   26320.50000000  .00000050  00000-0  50000-4 0  9996\n\
                           2 59051  99.1900 330.0000 0013000 200.0000 160.0000 14.13000000 90007";
/// The epoch of those elements, 2026-11-16T12:00:00Z.
const EPOCH: u64 = 1_794_830_400;

fn planner_with(stored: bool, station: bool) -> (OrbitalPlanner, tempfile::TempDir, ThreadManager) {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        swr_storage::db::DatabaseOptions::default(),
        &threads,
        swr_core::EventBus::new(),
    );
    if stored {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        rt.block_on(swr_storage::orbital::store(
            &database,
            swr_storage::orbital::Stored {
                norad_id: 59051,
                name: None,
                epoch: UNIX_EPOCH + Duration::from_secs(EPOCH),
                format: "tle".to_owned(),
                data: METEOR_LIKE.to_owned(),
                source: "upload".to_owned(),
                fetched_at: UNIX_EPOCH + Duration::from_secs(EPOCH + 600),
            },
        ))
        .unwrap();
    }
    let mut settings = swr_config::Settings::default();
    if station {
        settings.antenna.station.latitude = Some(swr_config::Real(-23.55));
        settings.antenna.station.longitude = Some(swr_config::Real(-46.63));
        settings.antenna.station.altitude_m = Some(swr_config::Real(760.0));
    }
    let configuration = Arc::new(ConfigManager::new(settings, swr_core::EventBus::new()));
    let satellites = Arc::new(SatelliteManager::new(swr_satellite::Catalog::builtin()));
    (
        OrbitalPlanner::new(satellites, configuration, database),
        dir,
        threads,
    )
}

#[test]
fn the_application_planner_predicts_from_the_stored_elements_and_refuses_stale_ones() {
    let (planner, _dir, _threads) = planner_with(true, true);
    let now = UNIX_EPOCH + Duration::from_secs(EPOCH + 3_600);
    let stamp = planner.stamp("meteor-m2-4", now).unwrap();
    assert_eq!(stamp.epoch, UNIX_EPOCH + Duration::from_secs(EPOCH));
    assert_eq!(
        stamp.fetched_at,
        UNIX_EPOCH + Duration::from_secs(EPOCH + 600)
    );
    let passes = planner
        .passes("meteor-m2-4", now, now + Duration::from_hours(24), now)
        .unwrap();
    // A sun-synchronous orbit is seen a few times a day from Sao Paulo.
    assert!((2..=8).contains(&passes.len()), "{passes:?}");
    for pass in &passes {
        let length = pass.los.duration_since(pass.aos).unwrap();
        assert!(length > Duration::from_secs(60) && length < Duration::from_mins(20));
        assert!((0.0..=90.0).contains(&pass.max_elevation_deg));
    }
    // Older than the warning threshold (14 days by default): refused.
    let late = UNIX_EPOCH + Duration::from_secs(EPOCH) + Duration::from_hours(24 * 30);
    assert_eq!(
        planner.stamp("meteor-m2-4", late),
        Err(Refusal::ElementsStale)
    );
    assert_eq!(planner.stamp("goes-19", now), Err(Refusal::Geostationary));
    assert_eq!(
        planner.stamp("nothing", now),
        Err(Refusal::UnknownSatellite)
    );
    assert_eq!(planner.stamp("meteor-m2-3", now), Err(Refusal::NoElements));
    let (planner, _dir, _threads) = planner_with(true, false);
    assert_eq!(
        planner.stamp("meteor-m2-4", now),
        Err(Refusal::StationNotRegistered)
    );
}

#[test]
fn the_gated_instances_come_from_the_configuration() {
    let instance =
        |satellite: &str, gate: Option<swr_config::PassGate>| swr_config::PipelineInstance {
            plugin: "p".to_owned(),
            pipeline: "q".to_owned(),
            source: swr_config::PipelineSource::Device("airspy:sn:A1".to_owned()),
            satellite: Some(satellite.to_owned()),
            parameters: std::collections::BTreeMap::new(),
            autostart: gate.is_none(),
            pass_gate: gate,
        };
    let mut settings = swr_config::Settings::default();
    settings.pipelines.instances.insert(
        "meteor".to_owned(),
        instance(
            "meteor-m2-4",
            Some(swr_config::PassGate {
                start_margin_seconds: 90,
                stop_margin_seconds: 60,
                record_iq: false,
            }),
        ),
    );
    settings
        .pipelines
        .instances
        .insert("goes".to_owned(), instance("goes-19", None));
    assert_eq!(
        gated_of(&settings),
        [Gated {
            instance: "meteor".to_owned(),
            satellite: Some("meteor-m2-4".to_owned()),
            start_margin: Duration::from_secs(90),
            stop_margin: Duration::from_secs(60),
            record_iq: false,
        }]
    );
}

#[test]
fn the_iq_of_a_pass_is_recorded_between_the_start_and_the_stop_of_the_reception() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![Gated {
            record_iq: true,
            ..gated(120, 60)
        }];
    });
    let (mut gate, _) = gate(&world);
    // The recording opens after the instance runs (the receiver is then streaming) and closes
    // before it stops, so that it is finalized while samples still arrive.
    assert_eq!(
        run(&mut gate, &world, 0, 1_700),
        [
            (880, "start meteor".to_owned()),
            (880, "record meteor".to_owned()),
            (1_660, "unrecord meteor".to_owned()),
            (1_660, "stop meteor".to_owned()),
        ]
    );
}

#[test]
fn without_the_switch_nothing_is_recorded_and_a_refused_start_records_nothing() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0), pass(7_000, 7_500, 20.0)];
        w.gated = vec![gated(60, 60)];
    });
    let (mut gate, _) = gate(&world);
    let commands = run(&mut gate, &world, 0, 1_700);
    assert!(
        commands.iter().all(|(_, c)| !c.contains("record")),
        "{commands:?}"
    );
    // A start the instance manager refuses leaves no recording behind, switch on or not.
    world.with(|w| {
        w.refuse_start = true;
        w.gated = vec![Gated {
            record_iq: true,
            ..gated(60, 60)
        }];
    });
    let commands = run(&mut gate, &world, 6_900, 7_600);
    assert!(
        commands.iter().all(|(_, c)| !c.contains("record")),
        "{commands:?}"
    );
}

#[test]
fn finishing_closes_the_recording_before_stopping_the_reception() {
    let world = Shared::default();
    world.with(|w| {
        w.stamp = Some(Ok(stamp(0)));
        w.passes = vec![pass(1_000, 1_600, 45.0)];
        w.gated = vec![Gated {
            record_iq: true,
            ..gated(0, 0)
        }];
    });
    let (mut gate, _) = gate(&world);
    let started = run(&mut gate, &world, 900, 1_200);
    assert_eq!(
        started,
        [
            (1_000, "start meteor".to_owned()),
            (1_000, "record meteor".to_owned())
        ]
    );
    gate.finish();
    let commands = world.with(|w| w.commands.clone());
    assert_eq!(commands, ["unrecord meteor", "stop meteor"]);
}
