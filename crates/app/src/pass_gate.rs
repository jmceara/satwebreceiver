// SPDX-License-Identifier: GPL-3.0-or-later

//! The pass gate (task 303): a pipeline instance with `passGate` is started before each predicted
//! pass of its satellite and stopped after it, without an operator, from the pass prediction of
//! task 208 (`swr_satellite::predict_passes`). One instance, one satellite, no priorities: the
//! scheduler of task 209 reuses [`PassGate`] and adds them.
//!
//! **Where it runs.** On its own thread ([`PassGateService`], role `Service`), never on the
//! acquisition or DSP threads: it looks at the clock every [`TICK`], reads the stored orbital
//! elements at most every [`RECHECK`], and predicts the passes of the next [`PLAN_AHEAD`] (a few
//! milliseconds of CPU). Starting or stopping an instance goes through the instance manager, as
//! from the Pipeline Manager. The reception path knows nothing of the gate.
//!
//! **Plan.** The passes are predicted from [`LOOKBACK`] before now (a pass already in progress is
//! found whole) to [`PLAN_AHEAD`] after it, and predicted again when the stored elements change
//! (a refresh of the orbital data: another epoch or another fetch time), when the plan ends within
//! [`REPLAN_BEFORE_END`], or when the configuration of the instance changes. The instance is
//! started at the rise minus `startMarginSeconds` and stopped at the set plus
//! `stopMarginSeconds`; a pass is handled once (started, skipped or failed), never retried.
//!
//! **Refusals.** No pass is started while the prediction cannot be trusted, and the reason is
//! logged once with a stable code ([`Refusal::code`]): no satellite, an unknown or geostationary
//! satellite, no station location, no stored elements, elements older than
//! `antenna.orbitalData.warnAfterDays` (`passgate.elements_stale`) or a prediction that failed. A
//! pass already started keeps its stop time. An instance already running when its pass begins
//! (started by hand) is left alone and not stopped by the gate.
//!
//! **History.** Before starting an instance the gate writes the pass on the [`PassBoard`]; the
//! reception recorder reads it when the reception opens (`NewReception::pass`), so each gated
//! reception keeps its predicted rise, set and maximum elevation.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_config::ConfigManager;
use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_pipeline::{InstanceManager, State};
use swr_satellite::{
    AgeState, ElementsFormat, HorizonMask, Orbit, OrbitalElements, PassOptions, Propagator,
    SatelliteManager, age_state, predict_passes,
};
use swr_storage::db::Database;
use swr_storage::receptions::PassMetadata;

/// How often the gate looks at the clock.
pub const TICK: Duration = Duration::from_secs(1);
/// How often the stored elements are read again to see whether they changed.
pub const RECHECK: Duration = Duration::from_secs(60);
/// How far ahead the passes are predicted.
pub const PLAN_AHEAD: Duration = Duration::from_hours(24);
/// How far back the prediction starts, so that a pass in progress is found from its rise.
pub const LOOKBACK: Duration = Duration::from_hours(1);
/// The plan is made again when it ends within this.
pub const REPLAN_BEFORE_END: Duration = Duration::from_hours(6);
/// Longest wait between two looks at the stop request.
const SLICE: Duration = Duration::from_millis(250);

/// A gated instance as configured.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gated {
    /// The instance name.
    pub instance: String,
    /// Its satellite profile.
    pub satellite: Option<String>,
    /// Started this long before the rise.
    pub start_margin: Duration,
    /// Stopped this long after the set.
    pub stop_margin: Duration,
    /// Record the IQ of the receiver while the pass runs (task 310).
    pub record_iq: bool,
}

/// What a prediction rests on: it changes when the orbital data is refreshed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The epoch of the elements.
    pub epoch: SystemTime,
    /// When the station got them.
    pub fetched_at: SystemTime,
}

/// Why the passes of a satellite are not gated now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The instance names no satellite.
    NoSatellite,
    /// No profile has that identifier.
    UnknownSatellite,
    /// A geostationary satellite has no passes.
    Geostationary,
    /// The station location is not registered.
    StationNotRegistered,
    /// No orbital elements are stored for the satellite (or the profile has no NORAD number).
    NoElements,
    /// The stored elements are older than `antenna.orbitalData.warnAfterDays`.
    ElementsStale,
    /// The elements could not be read or propagated.
    PredictionFailed,
}

impl Refusal {
    /// The stable code, as logged.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::NoSatellite => "passgate.no_satellite",
            Self::UnknownSatellite => "passgate.unknown_satellite",
            Self::Geostationary => "passgate.geostationary",
            Self::StationNotRegistered => "passgate.station_not_registered",
            Self::NoElements => "passgate.no_elements",
            Self::ElementsStale => "passgate.elements_stale",
            Self::PredictionFailed => "passgate.prediction_failed",
        }
    }

    /// What the operator reads in the log.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NoSatellite => "the instance names no satellite",
            Self::UnknownSatellite => "no satellite profile has that identifier",
            Self::Geostationary => "a geostationary satellite has no passes",
            Self::StationNotRegistered => "register the station location first",
            Self::NoElements => "no orbital elements are stored for the satellite",
            Self::ElementsStale => {
                "the orbital elements are older than antenna.orbitalData.warnAfterDays; refresh them"
            }
            Self::PredictionFailed => "the passes could not be predicted from the elements",
        }
    }
}

/// The predicted pass of a gated reception.
pub type PlannedPass = PassMetadata;

/// The pass each gated instance is running for, shared with the reception recorder.
#[derive(Clone, Debug, Default)]
pub struct PassBoard {
    passes: Arc<Mutex<HashMap<String, PassMetadata>>>,
}

impl PassBoard {
    /// The pass `instance` was started for by the gate, if it was.
    #[must_use]
    pub fn get(&self, instance: &str) -> Option<PassMetadata> {
        self.lock().get(instance).copied()
    }

    fn set(&self, instance: &str, pass: PassMetadata) {
        self.lock().insert(instance.to_owned(), pass);
    }

    fn clear(&self, instance: &str) {
        self.lock().remove(instance);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, PassMetadata>> {
        self.passes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Where the gate reads the orbital data and predicts passes; the application implements it
/// over the stored elements ([`OrbitalPlanner`]), the tests with a fake.
pub trait Planner: Send + 'static {
    /// What the prediction of `satellite` would rest on now, or why it cannot be made.
    ///
    /// # Errors
    ///
    /// The refusal.
    fn stamp(&self, satellite: &str, now: SystemTime) -> Result<Stamp, Refusal>;

    /// The passes of `satellite` that rise between `from` and `to`, in rise order.
    ///
    /// # Errors
    ///
    /// The refusal.
    fn passes(
        &self,
        satellite: &str,
        from: SystemTime,
        to: SystemTime,
        now: SystemTime,
    ) -> Result<Vec<PlannedPass>, Refusal>;
}

/// Where the gate reads its instances and starts and stops them; the application implements it
/// over the configuration and the instance manager ([`ManagedInstances`]).
pub trait Instances: Send + 'static {
    /// The gated instances of the configuration now.
    fn gated(&self) -> Vec<Gated>;
    /// Whether `instance` is running or starting.
    fn is_running(&self, instance: &str) -> bool;
    /// Starts `instance`.
    ///
    /// # Errors
    ///
    /// The stable code of the refusal.
    fn start(&self, instance: &str) -> Result<(), String>;
    /// Stops `instance`.
    fn stop(&self, instance: &str);
    /// Starts the IQ recording of the receiver of `instance`, after [`Instances::start`] succeeded
    /// (task 310). A refusal is logged by the implementation and never stops the reception.
    fn start_recording(&self, _instance: &str) {}
    /// Stops the recording [`Instances::start_recording`] started for `instance`, before the
    /// instance stops, so that the recording is finalized. Does nothing when there is none.
    fn stop_recording(&self, _instance: &str) {}
}

#[derive(Clone, Debug)]
struct Plan {
    stamp: Stamp,
    until: SystemTime,
    passes: Vec<PlannedPass>,
}

#[derive(Clone, Copy, Debug)]
struct Active {
    pass: PlannedPass,
    stop_at: SystemTime,
}

#[derive(Debug)]
struct Track {
    gated: Gated,
    plan: Option<Plan>,
    checked: Option<SystemTime>,
    refusal: Option<Refusal>,
    active: Option<Active>,
    /// The rise of the last pass handled: a pass is started, skipped or failed once.
    handled: Option<SystemTime>,
}

impl Track {
    fn new(gated: Gated) -> Self {
        Self {
            gated,
            plan: None,
            checked: None,
            refusal: None,
            active: None,
            handled: None,
        }
    }
}

/// The state of one gated instance, for the tests and the log.
#[cfg_attr(
    not(test),
    allow(
        dead_code,
        reason = "read by the tests; the scheduler of task 209 will show it"
    )
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GateStatus {
    /// Why no pass is started now; `None` when the passes are planned.
    pub refusal: Option<Refusal>,
    /// The passes planned, in rise order.
    pub planned: Vec<PlannedPass>,
    /// The pass the instance is running for.
    pub active: Option<PlannedPass>,
}

/// The gate over every gated instance. [`PassGate::tick`] takes the time as an argument, so the
/// tests drive it with a simulated clock.
pub struct PassGate<P: Planner, I: Instances> {
    planner: P,
    instances: I,
    board: PassBoard,
    tracks: BTreeMap<String, Track>,
}

fn after(time: SystemTime, by: Duration) -> SystemTime {
    time.checked_add(by).unwrap_or(time)
}

fn before(time: SystemTime, by: Duration) -> SystemTime {
    time.checked_sub(by).unwrap_or(UNIX_EPOCH)
}

impl<P: Planner, I: Instances> PassGate<P, I> {
    /// A gate that writes the pass of each instance it starts on `board`.
    #[must_use]
    pub fn new(planner: P, instances: I, board: PassBoard) -> Self {
        Self {
            planner,
            instances,
            board,
            tracks: BTreeMap::new(),
        }
    }

    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "read by the tests; the scheduler of task 209 will show it"
        )
    )]
    /// The state of `instance`, when it is gated.
    #[must_use]
    pub fn status(&self, instance: &str) -> Option<GateStatus> {
        self.tracks.get(instance).map(|track| GateStatus {
            refusal: track.refusal,
            planned: track
                .plan
                .as_ref()
                .map(|plan| plan.passes.clone())
                .unwrap_or_default(),
            active: track.active.map(|active| active.pass),
        })
    }

    /// Looks at every gated instance at `now`: stops what ended, plans, starts what begins.
    pub fn tick(&mut self, now: SystemTime) {
        let configured = self.instances.gated();
        let removed: Vec<String> = self
            .tracks
            .keys()
            .filter(|name| !configured.iter().any(|g| &g.instance == *name))
            .cloned()
            .collect();
        for name in removed {
            if let Some(track) = self.tracks.remove(&name)
                && track.active.is_some()
            {
                self.end(&name, "the pass gate was removed from the instance");
            }
        }
        for gated in configured {
            let name = gated.instance.clone();
            let track = self
                .tracks
                .entry(name.clone())
                .or_insert_with(|| Track::new(gated.clone()));
            if track.gated != gated {
                // Another satellite or other margins: plan again; an active pass keeps its stop.
                track.gated = gated;
                track.plan = None;
                track.checked = None;
            }
            self.step(&name, now);
        }
    }

    fn step(&mut self, name: &str, now: SystemTime) {
        // 1. The end of the pass in progress.
        let active = self.tracks.get(name).and_then(|t| t.active);
        if let Some(active) = active {
            if now < active.stop_at {
                return;
            }
            self.end(name, "the pass ended");
            if let Some(track) = self.tracks.get_mut(name) {
                track.active = None;
                track.handled = Some(active.pass.aos);
            }
        }
        // 2. The plan.
        self.plan(name, now);
        // 3. The start of the next pass.
        let Some(track) = self.tracks.get(name) else {
            return;
        };
        if track.refusal.is_some() {
            return;
        }
        let Some(plan) = &track.plan else {
            return;
        };
        let start_margin = track.gated.start_margin;
        let stop_margin = track.gated.stop_margin;
        let handled = track.handled;
        let due = plan.passes.iter().copied().find(|pass| {
            handled.is_none_or(|h| pass.aos > h)
                && before(pass.aos, start_margin) <= now
                && now < after(pass.los, stop_margin)
        });
        let Some(pass) = due else {
            return;
        };
        self.begin(name, pass, after(pass.los, stop_margin));
    }

    fn plan(&mut self, name: &str, now: SystemTime) {
        let Some(track) = self.tracks.get_mut(name) else {
            return;
        };
        let due = track.plan.is_none()
            || track
                .checked
                .is_none_or(|checked| now.duration_since(checked).unwrap_or_default() >= RECHECK)
            || track
                .plan
                .as_ref()
                .is_some_and(|plan| plan.until <= after(now, REPLAN_BEFORE_END));
        if !due {
            return;
        }
        track.checked = Some(now);
        let Some(satellite) = track.gated.satellite.clone() else {
            Self::refuse(name, track, Refusal::NoSatellite);
            return;
        };
        let stamp = match self.planner.stamp(&satellite, now) {
            Ok(stamp) => stamp,
            Err(refusal) => {
                Self::refuse(name, track, refusal);
                return;
            }
        };
        let current = track
            .plan
            .as_ref()
            .is_some_and(|plan| plan.stamp == stamp && plan.until > after(now, REPLAN_BEFORE_END));
        if current {
            return;
        }
        let refreshed = track.plan.as_ref().is_some_and(|plan| plan.stamp != stamp);
        let until = after(now, PLAN_AHEAD);
        match self
            .planner
            .passes(&satellite, before(now, LOOKBACK), until, now)
        {
            Ok(passes) => {
                if track.refusal.take().is_some() {
                    swr_logging::pipeline!(
                        info,
                        instance = name,
                        satellite = satellite.as_str(),
                        "the pass gate accepts the orbital data again"
                    );
                }
                let next = passes
                    .iter()
                    .find(|pass| after(pass.los, track.gated.stop_margin) > now)
                    .map(|pass| utc(pass.aos));
                swr_logging::pipeline!(
                    info,
                    instance = name,
                    satellite = satellite.as_str(),
                    passes = passes.len(),
                    next = next.as_deref().unwrap_or("none"),
                    refreshed,
                    "pass gate planned the passes of the next day"
                );
                track.plan = Some(Plan {
                    stamp,
                    until,
                    passes,
                });
            }
            Err(refusal) => Self::refuse(name, track, refusal),
        }
    }

    fn refuse(name: &str, track: &mut Track, refusal: Refusal) {
        track.plan = None;
        if track.refusal != Some(refusal) {
            swr_logging::pipeline!(
                warn,
                instance = name,
                code = refusal.code(),
                "the pass gate starts no pass: {}",
                refusal.message()
            );
        }
        track.refusal = Some(refusal);
    }

    fn begin(&mut self, name: &str, pass: PlannedPass, stop_at: SystemTime) {
        if self.instances.is_running(name) {
            swr_logging::pipeline!(
                info,
                instance = name,
                aos = utc(pass.aos).as_str(),
                "the instance is already running: the pass gate leaves it alone for this pass"
            );
            if let Some(track) = self.tracks.get_mut(name) {
                track.handled = Some(pass.aos);
            }
            return;
        }
        self.board.set(name, pass);
        match self.instances.start(name) {
            Ok(()) => {
                swr_logging::pipeline!(
                    info,
                    instance = name,
                    aos = utc(pass.aos).as_str(),
                    los = utc(pass.los).as_str(),
                    max_elevation_deg = pass.max_elevation_deg,
                    "pass gate started the reception of a predicted pass"
                );
                let record = self.tracks.get(name).is_some_and(|t| t.gated.record_iq);
                if record {
                    self.instances.start_recording(name);
                }
                if let Some(track) = self.tracks.get_mut(name) {
                    track.active = Some(Active { pass, stop_at });
                }
            }
            Err(code) => {
                self.board.clear(name);
                swr_logging::pipeline!(
                    warn,
                    instance = name,
                    code = code.as_str(),
                    aos = utc(pass.aos).as_str(),
                    "the pass gate could not start the reception of a pass"
                );
                if let Some(track) = self.tracks.get_mut(name) {
                    track.handled = Some(pass.aos);
                }
            }
        }
    }

    fn end(&self, name: &str, why: &str) {
        // The recording ends first: it is finalized while the receiver still delivers.
        self.instances.stop_recording(name);
        if self.instances.is_running(name) {
            self.instances.stop(name);
        }
        self.board.clear(name);
        swr_logging::pipeline!(
            info,
            instance = name,
            "pass gate stopped the reception: {why}"
        );
    }

    /// Stops every reception the gate started (the application is stopping).
    pub fn finish(&mut self) {
        let active: Vec<String> = self
            .tracks
            .iter()
            .filter(|(_, track)| track.active.is_some())
            .map(|(name, _)| name.clone())
            .collect();
        for name in active {
            self.end(&name, "the application is stopping");
            if let Some(track) = self.tracks.get_mut(&name) {
                track.active = None;
            }
        }
    }
}

/// A UTC time as text, for the log.
#[must_use]
pub fn utc(time: SystemTime) -> String {
    swr_api::format_time(time)
}

fn unix_of(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64())
}

fn time_of(unix: f64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs_f64(unix.max(0.0))
}

// ---- the application side -----------------------------------------------------------------------

/// The planner over the satellite profiles, the configuration and the stored orbital elements.
pub struct OrbitalPlanner {
    satellites: Arc<SatelliteManager>,
    configuration: Arc<ConfigManager>,
    database: Database,
}

impl OrbitalPlanner {
    /// A planner over the modules of the composition root.
    #[must_use]
    pub fn new(
        satellites: Arc<SatelliteManager>,
        configuration: Arc<ConfigManager>,
        database: Database,
    ) -> Self {
        Self {
            satellites,
            configuration,
            database,
        }
    }

    /// The stored elements of `satellite`, checked for age at `now`.
    fn elements(
        &self,
        satellite: &str,
        now: SystemTime,
    ) -> Result<(Stamp, OrbitalElements), Refusal> {
        let profile = self
            .satellites
            .catalog()
            .get(satellite)
            .ok_or(Refusal::UnknownSatellite)?;
        if matches!(profile.orbit, Orbit::Geostationary { .. }) {
            return Err(Refusal::Geostationary);
        }
        let norad = profile
            .norad_id
            .as_ref()
            .map(|n| u64::from(n.value))
            .ok_or(Refusal::NoElements)?;
        let snapshot = self.configuration.snapshot();
        let antenna = &snapshot.settings().antenna;
        if antenna.station_location().is_none() {
            return Err(Refusal::StationNotRegistered);
        }
        let stored = swr_storage::orbital::get_blocking(&self.database, norad)
            .map_err(|_| Refusal::PredictionFailed)?
            .ok_or(Refusal::NoElements)?;
        let elements = ElementsFormat::parse(&stored.format)
            .and_then(|format| OrbitalElements::from_stored(format, &stored.data, now).ok())
            .ok_or(Refusal::PredictionFailed)?;
        let age = now.duration_since(elements.epoch()).unwrap_or_default();
        if age_state(age, antenna.orbital_data.warn_days()) == AgeState::Warning {
            return Err(Refusal::ElementsStale);
        }
        Ok((
            Stamp {
                epoch: elements.epoch(),
                fetched_at: stored.fetched_at,
            },
            elements,
        ))
    }
}

impl Planner for OrbitalPlanner {
    fn stamp(&self, satellite: &str, now: SystemTime) -> Result<Stamp, Refusal> {
        self.elements(satellite, now).map(|(stamp, _)| stamp)
    }

    fn passes(
        &self,
        satellite: &str,
        from: SystemTime,
        to: SystemTime,
        now: SystemTime,
    ) -> Result<Vec<PlannedPass>, Refusal> {
        let (_, elements) = self.elements(satellite, now)?;
        if elements.is_geosynchronous() {
            return Err(Refusal::Geostationary);
        }
        let snapshot = self.configuration.snapshot();
        let antenna = &snapshot.settings().antenna;
        let station = antenna
            .station_location()
            .ok_or(Refusal::StationNotRegistered)?;
        let pointing = &antenna.pointing;
        let mask = HorizonMask::new(
            pointing
                .horizon_mask
                .iter()
                .map(|point| (point.azimuth_deg.0, point.elevation_deg.0)),
        );
        let propagator = Propagator::new(&elements).map_err(|_| Refusal::PredictionFailed)?;
        let options = PassOptions {
            start_unix: unix_of(from),
            end_unix: unix_of(to),
            min_elevation_deg: pointing.pass_min_elevation(),
            horizon: (!mask.is_empty()).then_some(&mask),
            refraction: pointing.refraction_enabled(),
            path_points: 2,
            frequency_hz: None,
        };
        let passes = predict_passes(
            |unix| propagator.at(time_of(unix)).map(|state| state.ecef_km),
            &station,
            options,
        )
        .map_err(|_| Refusal::PredictionFailed)?;
        Ok(passes
            .iter()
            .map(|pass| PassMetadata {
                aos: time_of(pass.rise.unix),
                los: time_of(pass.set.unix),
                max_elevation_deg: pass.max_elevation_deg(),
            })
            .collect())
    }
}

/// The instances of the configuration, started and stopped through the instance manager.
pub struct ManagedInstances {
    manager: InstanceManager,
    configuration: Arc<ConfigManager>,
    recorder: Option<Arc<dyn PassRecorder>>,
    /// The recording each gated instance started, by instance name.
    recordings: Mutex<HashMap<String, String>>,
}

/// Where the IQ of a gated pass is recorded: the recorder of the application
/// ([`swr_dsp::recording::Recordings`]), a fake in the tests.
pub trait PassRecorder: Send + Sync + 'static {
    /// Starts recording `device`; the identifier of the recording, or the stable code of the
    /// refusal.
    ///
    /// # Errors
    ///
    /// The code (`recording.low_space`, `device.not_connected`, ...).
    fn start(&self, device: &str) -> Result<String, String>;
    /// Stops the recording `id`; its figures as text for the log, when it was found.
    fn stop(&self, id: &str) -> Option<String>;
}

impl PassRecorder for swr_dsp::recording::Recordings {
    fn start(&self, device: &str) -> Result<String, String> {
        swr_dsp::recording::Recordings::start(self, device, None)
            .map(|summary| summary.id)
            .map_err(|error| error.code().to_owned())
    }

    fn stop(&self, id: &str) -> Option<String> {
        swr_dsp::recording::Recordings::stop(self, id)
            .ok()
            .map(|summary| {
                format!(
                    "{} bytes, {} samples, {} loss annotations, {}",
                    summary.bytes,
                    summary.samples,
                    summary.losses,
                    summary.stop_reason.as_deref().unwrap_or("stopped")
                )
            })
    }
}

impl ManagedInstances {
    /// Over the instance manager and the configuration of the composition root.
    #[must_use]
    pub fn new(manager: InstanceManager, configuration: Arc<ConfigManager>) -> Self {
        Self {
            manager,
            configuration,
            recorder: None,
            recordings: Mutex::new(HashMap::new()),
        }
    }

    /// Lets the gate record the IQ of the passes of the instances with `recordIq` (task 310).
    #[must_use]
    pub fn with_recorder(mut self, recorder: Arc<dyn PassRecorder>) -> Self {
        self.recorder = Some(recorder);
        self
    }

    fn recordings(&self) -> std::sync::MutexGuard<'_, HashMap<String, String>> {
        self.recordings
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// The gated instances of a configuration.
#[must_use]
pub fn gated_of(settings: &swr_config::Settings) -> Vec<Gated> {
    settings
        .pipelines
        .instances
        .iter()
        .filter_map(|(name, instance)| {
            instance.pass_gate.map(|gate| Gated {
                instance: name.clone(),
                satellite: instance.satellite.clone(),
                start_margin: Duration::from_secs(gate.start_margin_seconds),
                stop_margin: Duration::from_secs(gate.stop_margin_seconds),
                record_iq: gate.record_iq,
            })
        })
        .collect()
}

impl Instances for ManagedInstances {
    fn gated(&self) -> Vec<Gated> {
        gated_of(self.configuration.snapshot().settings())
    }

    fn is_running(&self, instance: &str) -> bool {
        self.manager.view(instance).is_ok_and(|view| {
            matches!(
                view.state,
                State::Running | State::Warning(_) | State::Initializing
            )
        })
    }

    fn start(&self, instance: &str) -> Result<(), String> {
        self.manager
            .start(instance)
            .map_err(|error| error.code.to_owned())
    }

    fn stop(&self, instance: &str) {
        if let Err(error) = self.manager.stop(instance) {
            swr_logging::pipeline!(
                warn,
                instance,
                code = error.code,
                "the pass gate could not stop the reception"
            );
        }
    }

    fn start_recording(&self, instance: &str) {
        let Some(recorder) = &self.recorder else {
            swr_logging::pipeline!(
                warn,
                instance,
                "the pass gate has no IQ recorder: the pass is received but not recorded"
            );
            return;
        };
        let snapshot = self.configuration.snapshot();
        let device = snapshot
            .settings()
            .pipelines
            .instances
            .get(instance)
            .and_then(|entry| match &entry.source {
                swr_config::PipelineSource::Device(id) => Some(id.clone()),
                swr_config::PipelineSource::File(_) => None,
            });
        let Some(device) = device else {
            swr_logging::pipeline!(
                warn,
                instance,
                "the pass gate records the IQ of a receiver: this instance reads a file"
            );
            return;
        };
        match recorder.start(&device) {
            Ok(id) => {
                swr_logging::pipeline!(
                    info,
                    instance,
                    recording = id.as_str(),
                    "pass gate started the IQ recording of the pass"
                );
                self.recordings().insert(instance.to_owned(), id);
            }
            Err(code) => swr_logging::pipeline!(
                warn,
                instance,
                code = code.as_str(),
                "the pass gate could not record the IQ of the pass; the reception goes on"
            ),
        }
    }

    fn stop_recording(&self, instance: &str) {
        let Some(id) = self.recordings().remove(instance) else {
            return;
        };
        let Some(recorder) = &self.recorder else {
            return;
        };
        if let Some(detail) = recorder.stop(&id) {
            swr_logging::pipeline!(
                info,
                instance,
                recording = id.as_str(),
                "pass gate stopped the IQ recording: {detail}"
            );
        } else {
            swr_logging::pipeline!(
                warn,
                instance,
                recording = id.as_str(),
                "the IQ recording of the pass had already ended"
            );
        }
    }
}

/// The gate as a service, on its own thread.
pub struct PassGateService<P: Planner, I: Instances> {
    gate: Option<PassGate<P, I>>,
    threads: ThreadManager,
    handle: Option<ThreadHandle>,
}

impl<P: Planner, I: Instances> PassGateService<P, I> {
    /// The service of `gate`, on a thread of `threads`.
    #[must_use]
    pub fn new(gate: PassGate<P, I>, threads: ThreadManager) -> Self {
        Self {
            gate: Some(gate),
            threads,
            handle: None,
        }
    }
}

fn run<P: Planner, I: Instances>(mut gate: PassGate<P, I>, stop: &StopToken) {
    'outer: loop {
        gate.tick(SystemTime::now());
        let mut left = TICK;
        while !left.is_zero() {
            if stop.is_stopped() {
                break 'outer;
            }
            let slice = left.min(SLICE);
            std::thread::sleep(slice);
            left -= slice;
        }
    }
    gate.finish();
}

impl<P: Planner, I: Instances> Service for PassGateService<P, I> {
    fn name(&self) -> &'static str {
        "pass-gate"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let Some(gate) = self.gate.take() else {
            return Ok(());
        };
        let mut gate = Some(gate);
        let handle = self
            .threads
            .spawn(
                ThreadSpec::new("swr-pass-gate", ThreadRole::Service),
                move |stop| {
                    if let Some(gate) = gate.take() {
                        run(gate, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the pass gate: {error}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop();
            if handle.join_timeout(Duration::from_secs(10)).is_none() {
                swr_logging::pipeline!(warn, "the pass gate did not stop in time");
            }
        }
    }
}

#[cfg(test)]
#[path = "pass_gate_tests.rs"]
mod tests;
