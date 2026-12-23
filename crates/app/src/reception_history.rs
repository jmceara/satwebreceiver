// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history recorder (task 170): opens a record when a pipeline instance reaches
//! `Running`, writes its statistics at a bounded interval, and closes it when the instance stops
//! or fails; at startup it closes the records a crash left open as `Interrupted`.
//!
//! The recorder only consumes: the instance manager publishes changes and transitions on buses
//! with bounded queues (a full queue drops the oldest notice and counts it), the recorder wakes on
//! them, and then asks what is true now (the state of each instance), so a dropped notice never
//! loses a reception, it only delays its detection to the next periodic look. Every write happens
//! on the recorder's own thread, outside the reception path; `swr-pipeline` and the plugins know
//! nothing of storage. The products of a reception are linked by the sink, which writes the
//! identifier of the reception in progress ([`ReceptionLinks`]) into the reference of every file.
//!
//! Since task 262 (ADR-029) the recorder also follows the settings applied to each device
//! (`ConnectionEvent::SettingsChanged`, on its own bounded subscription) and, while a reception of
//! that device is open, writes each change of the gain, the AGC or the Bias-T with the reception
//! (`swr_storage::setting_changes`); the values in effect when the reception opens are its first
//! rows. A dropped device event is counted and logged; the next change is recorded against the
//! last value known.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use crate::products::ReceptionLinks;
use swr_core::{
    EventBus, Service, ServiceError, ShutdownSignal, StopToken, Subscription, ThreadHandle,
    ThreadManager, ThreadRole, ThreadSpec,
};
use swr_device::ConnectionEvent;
use swr_pipeline::{InstanceChange, InstanceManager, State, Transition};
use swr_sdr_hal::contract::DeviceSettings;
use swr_storage::db::Database;
use swr_storage::receptions::{
    self, EndReason, NewReception, Quality, ReceptionEvent, SourceKind, Statistics,
};
use swr_storage::setting_changes::{self, NewChange, Setting};

/// How often the loop looks at the queues and the clock.
const LOOP_INTERVAL: Duration = Duration::from_millis(200);
/// How often the state of the instances is read without a notice (a notice may have been dropped).
const RECONCILE_INTERVAL: Duration = Duration::from_secs(2);
/// How often the signal indicator is sampled for the quality summary.
const SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
/// Notices of the instance manager waiting for the recorder; the oldest is dropped when full.
const NOTICE_QUEUE: usize = 64;
/// Events of the device manager waiting for the recorder (task 262); the oldest is dropped when
/// full. A hold-to-repeat gain button sends at most five changes a second.
const DEVICE_QUEUE: usize = 64;
/// The shortest and the longest checkpoint interval.
const CHECKPOINT_MIN: Duration = Duration::from_secs(10);
const CHECKPOINT_MAX: Duration = Duration::from_secs(120);

/// The checkpoint interval of a profile: ten monitoring intervals, kept between 10 and 120
/// seconds, so a profile that samples slowly (a small board) also writes less often.
#[must_use]
pub fn checkpoint_interval(profile: &swr_core::PerformanceProfile) -> Duration {
    profile
        .duration(swr_core::Parameter::MonitoringIntervalMs)
        .saturating_mul(10)
        .clamp(CHECKPOINT_MIN, CHECKPOINT_MAX)
}

/// What an instance is doing, as the recorder cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// Running (or running with a warning).
    Running,
    /// Ended: stopped, or failed with a code.
    Ended(EndReason, Option<String>),
    /// Not started yet, or starting.
    Idle,
}

/// One instance as observed now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Observed {
    /// The instance name.
    pub name: String,
    /// What it does.
    pub condition: Condition,
    /// Since when.
    pub since: SystemTime,
}

/// The counters of the pipeline of an instance.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Counters {
    /// The number of the run the counters belong to.
    pub run: Option<u64>,
    /// The well-known counters and nothing else (the acquisition and quality are separate).
    pub statistics: Statistics,
}

/// What the acquisition of the source has counted since it was connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Acquisition {
    /// Samples lost.
    pub lost: u64,
    /// Buffer overruns.
    pub overruns: u64,
}

/// Where the recorder reads the world from: the composition root implements it over the instance
/// manager, the pipelines, the device manager and the plugins; the tests with a fake.
pub trait Observer: Send + Sync + 'static {
    /// Every instance with what it does.
    fn instances(&self) -> Vec<Observed>;
    /// The identity of the reception of `instance`, with the given identifier and start.
    fn describe(&self, instance: &str, id: &str, started: SystemTime) -> Option<NewReception>;
    /// The counters of the pipeline of `instance`.
    fn counters(&self, instance: &str) -> Counters;
    /// The acquisition counters of the source of `instance`.
    fn acquisition(&self, instance: &str) -> Option<Acquisition>;
    /// The signal indicator of `instance` now: its identifier and value.
    fn quality(&self, instance: &str) -> Option<(String, f64)>;
    /// Takes one reading of the link of `instance` for its link summary (task 310), at each
    /// sample of the signal indicator. A pipeline that measures no link ignores it.
    fn sample_link(&self, _instance: &str) {}
    /// The link quality summary of the reception of `instance` so far, as JSON text; `None` when
    /// the pipeline measures no link (unavailable).
    fn link_summary(&self, _instance: &str) -> Option<String> {
        None
    }
    /// The device `instance` reads and the settings applied to it now (task 262); `None` for a
    /// source that is not a device, or a device that is not open or not configured.
    fn applied(&self, _instance: &str) -> Option<(String, DeviceSettings)> {
        None
    }
}

/// The live settings of ADR-029 in `settings`, each with its stored name and value.
fn live_values(settings: &DeviceSettings) -> Vec<(Setting, String)> {
    swr_api::live_setting_values(settings)
        .into_iter()
        .filter_map(|(name, value)| Setting::from_name(name).map(|setting| (setting, value)))
        .collect()
}

#[derive(Debug)]
struct Accumulator {
    indicator: String,
    samples: u64,
    min: f64,
    max: f64,
    sum: f64,
}

impl Accumulator {
    fn add(&mut self, value: f64) {
        self.samples += 1;
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += value;
    }

    #[allow(clippy::cast_precision_loss)] // sample counts far below 2^52
    fn summary(&self) -> Quality {
        Quality {
            indicator: self.indicator.clone(),
            samples: self.samples,
            min: self.min,
            avg: self.sum / self.samples as f64,
            max: self.max,
        }
    }
}

struct Active {
    id: String,
    run: Option<u64>,
    /// The device the reception reads, and the last gain, AGC and Bias-T recorded for it.
    device: Option<String>,
    settings: Vec<(Setting, String)>,
    baseline: Option<Acquisition>,
    quality: Option<Accumulator>,
    last: Statistics,
    next_checkpoint: Instant,
    next_sample: Instant,
}

/// What the recorder counted, readable by the tests and the log.
#[derive(Debug, Default)]
pub struct RecorderStatus {
    /// Notices of the instance manager dropped because the queue was full.
    pub dropped_notices: AtomicU64,
    /// Writes to the history that failed.
    pub failed_writes: AtomicU64,
    /// Events of the device manager dropped because the queue was full (task 262): a setting
    /// change may be missing from the history.
    pub dropped_device_events: AtomicU64,
    /// Setting changes not stored because their reception holds its bound of rows.
    pub refused_setting_changes: AtomicU64,
}

/// The recorder: its state machine, with no thread of its own.
pub struct Recorder<O: Observer> {
    database: Database,
    observer: Arc<O>,
    links: Arc<ReceptionLinks>,
    events: EventBus<ReceptionEvent>,
    interval: Duration,
    active: HashMap<String, Active>,
    status: Arc<RecorderStatus>,
}

impl<O: Observer> Recorder<O> {
    /// A recorder that writes to `database` every `interval` while a reception runs.
    pub fn new(
        database: Database,
        observer: Arc<O>,
        links: Arc<ReceptionLinks>,
        events: EventBus<ReceptionEvent>,
        interval: Duration,
    ) -> Self {
        Self {
            database,
            observer,
            links,
            events,
            interval,
            active: HashMap::new(),
            status: Arc::new(RecorderStatus::default()),
        }
    }

    /// The counters of the recorder.
    #[must_use]
    pub fn status(&self) -> Arc<RecorderStatus> {
        Arc::clone(&self.status)
    }

    /// Whether a reception of `instance` is open.
    #[cfg(test)]
    #[must_use]
    pub fn is_open(&self, instance: &str) -> bool {
        self.active.contains_key(instance)
    }

    /// Closes the records a crash left open (run once, before anything is opened). Returns how
    /// many were closed.
    pub fn recover(&self) -> u64 {
        match receptions::recover_interrupted_blocking(&self.database) {
            Ok(closed) => closed,
            Err(error) => {
                self.failed(&error);
                0
            }
        }
    }

    fn failed(&self, error: &swr_storage::db::DbError) {
        let before = self.status.failed_writes.fetch_add(1, Ordering::Relaxed);
        // The first failure and then one in a hundred: a database that is down would flood the log.
        if before.is_multiple_of(100) {
            swr_logging::storage!(
                warn,
                %error,
                "the reception history could not be written; the reception continues"
            );
        }
    }

    /// Reads what the instances do now and opens or closes the records accordingly.
    pub fn reconcile(&mut self, now: Instant) {
        let observed = self.observer.instances();
        for item in &observed {
            let open = self.active.contains_key(&item.name);
            match (&item.condition, open) {
                (Condition::Running, false) => self.open(item, now),
                (Condition::Running, true) => {
                    // A new run of the same instance (a fast restart) is a new reception.
                    let counters = self.observer.counters(&item.name);
                    let changed = self.active.get(&item.name).is_some_and(
                        |a| matches!((a.run, counters.run), (Some(x), Some(y)) if x != y),
                    );
                    if changed {
                        self.close(&item.name, item.since, EndReason::Stopped, None);
                        self.open(item, now);
                    }
                }
                (Condition::Ended(reason, detail), true) => {
                    self.close(&item.name, item.since, *reason, detail.as_deref());
                }
                (Condition::Idle, true) => {
                    self.close(&item.name, item.since, EndReason::Stopped, None);
                }
                _ => {}
            }
        }
        // An instance that is gone (removed from the configuration) ended with its supervisor.
        let gone: Vec<String> = self
            .active
            .keys()
            .filter(|name| !observed.iter().any(|o| &o.name == *name))
            .cloned()
            .collect();
        for name in gone {
            self.close(&name, SystemTime::now(), EndReason::Stopped, None);
        }
    }

    fn open(&mut self, item: &Observed, now: Instant) {
        let id = self.links.current(&item.name);
        let Some(new) = self.observer.describe(&item.name, &id, item.since) else {
            return;
        };
        if let Err(error) = receptions::open_blocking(&self.database, &new) {
            self.failed(&error);
            // The reception is still followed: the final statistics are written when it closes,
            // which fails the same way while the database is down, and the record is then lost.
            return;
        }
        let counters = self.observer.counters(&item.name);
        let applied = self.observer.applied(&item.name);
        let settings = applied
            .as_ref()
            .map(|(_, settings)| live_values(settings))
            .unwrap_or_default();
        let start: Vec<NewChange> = settings
            .iter()
            .map(|(setting, value)| NewChange {
                reception: id.clone(),
                at: item.since,
                setting: *setting,
                previous: None,
                value: value.clone(),
                actor: None,
            })
            .collect();
        self.store_changes(&start);
        self.active.insert(
            item.name.clone(),
            Active {
                id: id.clone(),
                run: counters.run,
                device: applied.map(|(device, _)| device),
                settings,
                baseline: self.observer.acquisition(&item.name),
                quality: None,
                last: Statistics::default(),
                next_checkpoint: now + self.interval,
                next_sample: now,
            },
        );
        self.events.publish(ReceptionEvent::Opened { id });
    }

    fn statistics(&mut self, name: &str) -> Statistics {
        let counters = self.observer.counters(name).statistics;
        let acquisition = self.observer.acquisition(name);
        let Some(active) = self.active.get_mut(name) else {
            return counters;
        };
        let mut stats = counters;
        if let (Some(now), Some(base)) = (acquisition, active.baseline) {
            stats.sample_loss = Some(now.lost.saturating_sub(base.lost));
            stats.buffer_overruns = Some(now.overruns.saturating_sub(base.overruns));
        }
        stats.quality = active.quality.as_ref().map(Accumulator::summary);
        stats.link_summary = self.observer.link_summary(name);
        // A counter the pipeline stopped reporting keeps the last value it had: it was measured.
        let last = &active.last;
        stats.packets_received = stats.packets_received.or(last.packets_received);
        stats.packets_lost = stats.packets_lost.or(last.packets_lost);
        stats.decoding_errors = stats.decoding_errors.or(last.decoding_errors);
        stats.files_reconstructed = stats.files_reconstructed.or(last.files_reconstructed);
        stats.images_received = stats.images_received.or(last.images_received);
        stats.sample_loss = stats.sample_loss.or(last.sample_loss);
        stats.buffer_overruns = stats.buffer_overruns.or(last.buffer_overruns);
        stats.link_summary = stats.link_summary.or_else(|| last.link_summary.clone());
        active.last = stats.clone();
        stats
    }

    fn close(&mut self, name: &str, ended: SystemTime, reason: EndReason, detail: Option<&str>) {
        let stats = self.statistics(name);
        let Some(active) = self.active.remove(name) else {
            return;
        };
        match receptions::close_blocking(&self.database, &active.id, ended, reason, detail, &stats)
        {
            Ok(_) => self.events.publish(ReceptionEvent::Closed {
                id: active.id.clone(),
            }),
            Err(error) => self.failed(&error),
        }
        // The next run of the instance, and its products, get a new identifier.
        self.links.finish(name);
    }

    /// Samples the quality indicator and writes the checkpoints that are due.
    pub fn tick(&mut self, now: Instant, wall: SystemTime) {
        let names: Vec<String> = self.active.keys().cloned().collect();
        for name in names {
            let sample_due = self.active.get(&name).is_some_and(|a| now >= a.next_sample);
            if sample_due {
                let sample = self.observer.quality(&name);
                self.observer.sample_link(&name);
                if let Some(active) = self.active.get_mut(&name) {
                    active.next_sample = now + SAMPLE_INTERVAL;
                    if let Some((indicator, value)) = sample.filter(|(_, v)| v.is_finite()) {
                        match &mut active.quality {
                            Some(accumulator) if accumulator.indicator == indicator => {
                                accumulator.add(value);
                            }
                            slot => {
                                *slot = Some(Accumulator {
                                    indicator,
                                    samples: 1,
                                    min: value,
                                    max: value,
                                    sum: value,
                                });
                            }
                        }
                    }
                }
            }
            if self
                .active
                .get(&name)
                .is_some_and(|a| now >= a.next_checkpoint)
            {
                self.checkpoint(&name, wall);
                if let Some(active) = self.active.get_mut(&name) {
                    active.next_checkpoint = now + self.interval;
                }
            }
        }
    }

    /// Stores setting changes and counts the ones a reception's bound refused.
    fn store_changes(&self, changes: &[NewChange]) {
        match setting_changes::record_blocking(&self.database, changes) {
            Ok(stored) => {
                let refused = changes.len().saturating_sub(stored);
                if refused > 0 {
                    let before = self
                        .status
                        .refused_setting_changes
                        .fetch_add(refused as u64, Ordering::Relaxed);
                    if before == 0 {
                        swr_logging::storage!(
                            warn,
                            limit = setting_changes::MAX_PER_RECEPTION,
                            "a reception holds its most setting changes; later changes are not recorded"
                        );
                    }
                }
            }
            Err(error) => self.failed(&error),
        }
    }

    /// The settings applied to `device` changed (task 262): each open reception of that device
    /// records the gain, AGC and Bias-T that differ from the last ones it recorded, at `at`, with
    /// the value before. A device no open reception reads is ignored.
    pub fn settings_applied(&mut self, device: &str, settings: &DeviceSettings, at: SystemTime) {
        let values = live_values(settings);
        let mut changes = Vec::new();
        for active in self.active.values_mut() {
            if active.device.as_deref() != Some(device) {
                continue;
            }
            for (setting, value) in &values {
                let previous = active
                    .settings
                    .iter()
                    .find(|(s, _)| s == setting)
                    .map(|(_, v)| v.clone());
                if previous.as_ref() == Some(value) {
                    continue;
                }
                changes.push(NewChange {
                    reception: active.id.clone(),
                    at,
                    setting: *setting,
                    previous,
                    value: value.clone(),
                    actor: None,
                });
            }
            active.settings.clone_from(&values);
        }
        self.store_changes(&changes);
    }

    /// Writes the statistics of the reception of `name` now.
    pub fn checkpoint(&mut self, name: &str, wall: SystemTime) {
        let stats = self.statistics(name);
        let Some(id) = self.active.get(name).map(|a| a.id.clone()) else {
            return;
        };
        match receptions::checkpoint_blocking(&self.database, &id, wall, &stats) {
            Ok(_) => self.events.publish(ReceptionEvent::Checkpointed { id }),
            Err(error) => self.failed(&error),
        }
    }

    /// The application stops: the receptions still open get a last checkpoint and stay open (the
    /// next start closes them as interrupted, which is what they are when nobody stopped them).
    pub fn finish(&mut self, wall: SystemTime) {
        let names: Vec<String> = self.active.keys().cloned().collect();
        for name in names {
            self.checkpoint(&name, wall);
        }
    }
}

/// The service: a thread that runs the recorder.
pub struct ReceptionRecorderService {
    parts: Option<Parts>,
    threads: ThreadManager,
    handle: Option<ThreadHandle>,
}

struct Parts {
    recorder: Recorder<AppObserver>,
    changes: Subscription<InstanceChange>,
    transitions: Subscription<Transition>,
    devices: Subscription<ConnectionEvent>,
}

impl ReceptionRecorderService {
    /// A recorder over the instance manager and the device events of `connections`. It
    /// subscribes at once, so that nothing published before the thread starts is missed.
    #[must_use]
    #[allow(clippy::too_many_arguments)] // the modules the composition root wires together
    pub fn new(
        database: Database,
        instances: &InstanceManager,
        connections: &swr_device::ConnectionManager,
        observer: Arc<AppObserver>,
        links: Arc<ReceptionLinks>,
        events: EventBus<ReceptionEvent>,
        interval: Duration,
        threads: &ThreadManager,
    ) -> Self {
        Self {
            parts: Some(Parts {
                recorder: Recorder::new(database, observer, links, events, interval),
                changes: instances.changes().subscribe(NOTICE_QUEUE),
                transitions: instances.transitions().subscribe(NOTICE_QUEUE),
                devices: connections.events().subscribe(DEVICE_QUEUE),
            }),
            threads: threads.clone(),
            handle: None,
        }
    }
}

fn run(parts: Parts, stop: &StopToken) {
    let Parts {
        mut recorder,
        changes,
        transitions,
        devices,
    } = parts;
    let closed = recorder.recover();
    if closed > 0 {
        swr_logging::storage!(
            warn,
            receptions = closed,
            "receptions left open by an unexpected shutdown were closed as interrupted"
        );
    }
    let status = recorder.status();
    let mut seen_drops = 0;
    let mut seen_device_drops = 0;
    let mut last_reconcile = Instant::now()
        .checked_sub(RECONCILE_INTERVAL)
        .unwrap_or_else(Instant::now);
    loop {
        let stopping = stop.is_stopped();
        let mut woken = false;
        while changes.try_recv().is_some() {
            woken = true;
        }
        while transitions.try_recv().is_some() {
            woken = true;
        }
        let dropped = changes.dropped_total() + transitions.dropped_total();
        if dropped > seen_drops {
            status
                .dropped_notices
                .fetch_add(dropped - seen_drops, Ordering::Relaxed);
            seen_drops = dropped;
        }
        let now = Instant::now();
        if woken || now.duration_since(last_reconcile) >= RECONCILE_INTERVAL || stopping {
            recorder.reconcile(now);
            last_reconcile = now;
        }
        // After the reconciliation, so a reception that opened now records the changes that
        // follow its start values.
        while let Some(delivery) = devices.try_recv() {
            if let ConnectionEvent::SettingsChanged { id, settings } = &delivery.event {
                recorder.settings_applied(id.as_str(), settings.as_ref(), SystemTime::now());
            }
        }
        let device_drops = devices.dropped_total();
        if device_drops > seen_device_drops {
            let before = status
                .dropped_device_events
                .fetch_add(device_drops - seen_device_drops, Ordering::Relaxed);
            seen_device_drops = device_drops;
            if before == 0 {
                swr_logging::storage!(
                    warn,
                    "device events were dropped; a receiver setting change may be missing from the reception history"
                );
            }
        }
        recorder.tick(now, SystemTime::now());
        if stopping {
            recorder.finish(SystemTime::now());
            return;
        }
        let _ = stop.wait_timeout(LOOP_INTERVAL);
    }
}

impl Service for ReceptionRecorderService {
    fn name(&self) -> &'static str {
        "reception-history"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let parts = self
            .parts
            .take()
            .ok_or_else(|| ServiceError::new("the reception recorder is already started"))?;
        let mut parts = Some(parts);
        let handle = self
            .threads
            .spawn(
                ThreadSpec::new("swr-receptions", ThreadRole::Storage),
                move |stop| {
                    if let Some(parts) = parts.take() {
                        run(parts, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the reception recorder: {error}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop();
            if handle.join_timeout(Duration::from_secs(5)).is_none() {
                swr_logging::storage!(warn, "the reception recorder did not stop in time");
            }
        }
    }
}

// ---- the observer of the application -----------------------------------------------------------

/// The predicted pass an instance was started for by the pass gate (task 303), if it was.
pub type PassLookup =
    Arc<dyn Fn(&str) -> Option<swr_storage::receptions::PassMetadata> + Send + Sync>;

/// The observer over the real modules.
pub struct AppObserver {
    instances: InstanceManager,
    pipelines: swr_pipeline::Pipelines,
    connections: swr_device::ConnectionManager,
    plugins: Arc<swr_plugin::PluginRegistry>,
    satellites: Arc<swr_satellite::SatelliteManager>,
    configuration: Arc<swr_config::ConfigManager>,
    constellation: Arc<crate::constellation::Constellation>,
    /// The controller of the pipeline of each instance, kept while it is seen: it still reports
    /// the metrics of the run after the pipeline left the registry (a stopped pipeline does).
    controllers: std::sync::Mutex<HashMap<String, swr_pipeline::Controller>>,
    /// The pass of a gated reception (task 303).
    passes: Option<PassLookup>,
    /// The report cells of the Meteor LRPT stages and the tracker of each Meteor reception
    /// (task 310): the start of the reception and what its link showed.
    meteor: Option<MeteorLink>,
}

/// The Meteor LRPT link of the observer: the cells the stages publish into, and one tracker for
/// each instance that is receiving.
struct MeteorLink {
    reports: swr_plugin_meteor_lrpt::Reports,
    trackers: std::sync::Mutex<HashMap<String, (Instant, crate::meteor_link::LinkTracker)>>,
}

impl AppObserver {
    /// An observer over the modules the composition root holds.
    #[must_use]
    pub fn new(
        instances: InstanceManager,
        pipelines: swr_pipeline::Pipelines,
        connections: swr_device::ConnectionManager,
        plugins: Arc<swr_plugin::PluginRegistry>,
        satellites: Arc<swr_satellite::SatelliteManager>,
        configuration: Arc<swr_config::ConfigManager>,
        constellation: Arc<crate::constellation::Constellation>,
    ) -> Self {
        Self {
            instances,
            pipelines,
            connections,
            plugins,
            satellites,
            configuration,
            constellation,
            controllers: std::sync::Mutex::new(HashMap::new()),
            passes: None,
            meteor: None,
        }
    }

    /// Keeps the link summary of each Meteor LRPT reception, read from the report cells the stages
    /// publish into (task 310).
    #[must_use]
    pub fn with_meteor_reports(mut self, reports: swr_plugin_meteor_lrpt::Reports) -> Self {
        self.meteor = Some(MeteorLink {
            reports,
            trackers: std::sync::Mutex::new(HashMap::new()),
        });
        self
    }

    /// The Meteor link of `instance`, when the observer has the cells and the instance runs the
    /// Meteor LRPT plugin.
    fn meteor_of(&self, instance: &str) -> Option<&MeteorLink> {
        let meteor = self.meteor.as_ref()?;
        let view = self.view(instance)?;
        (view.spec.plugin == swr_plugin_meteor_lrpt::plugin::PROTOCOL).then_some(meteor)
    }

    /// Records with each reception the pass the pass gate started it for.
    #[must_use]
    pub fn with_passes(mut self, passes: PassLookup) -> Self {
        self.passes = Some(passes);
        self
    }

    fn view(&self, name: &str) -> Option<swr_pipeline::InstanceView> {
        self.instances.view(name).ok()
    }

    /// The latest metrics of the pipeline of `view`: of the one running, else of the last one seen
    /// for this instance.
    fn metrics(&self, view: &swr_pipeline::InstanceView) -> Option<swr_pipeline::PipelineMetrics> {
        let mut controllers = self
            .controllers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(controller) = self.pipelines.controller(&view.spec.source)
            && controller.id() == view.spec.pipeline
        {
            controllers.insert(view.spec.name.clone(), controller);
        }
        controllers
            .get(&view.spec.name)
            .map(swr_pipeline::Controller::metrics)
    }
}

/// The condition of a state.
#[must_use]
pub fn condition_of(state: &State) -> Condition {
    match state {
        State::Running | State::Warning(_) => Condition::Running,
        State::Stopped => Condition::Ended(EndReason::Stopped, None),
        State::Error(reason) => Condition::Ended(EndReason::Error, Some(reason.code().to_owned())),
        State::Available
        | State::Initializing
        | State::NotImplemented(_)
        | State::Unsupported(_) => Condition::Idle,
    }
}

impl Observer for AppObserver {
    fn instances(&self) -> Vec<Observed> {
        self.instances
            .views()
            .into_iter()
            .map(|view| Observed {
                condition: condition_of(&view.state),
                name: view.spec.name,
                since: view.since,
            })
            .collect()
    }

    fn describe(&self, instance: &str, id: &str, started: SystemTime) -> Option<NewReception> {
        let view = self.view(instance)?;
        let spec = &view.spec;
        let info = self
            .plugins
            .get(&spec.plugin)
            .and_then(swr_plugin::PluginEntry::info);
        let pipeline_version = info
            .and_then(|i| i.available_pipelines.iter().find(|p| p.id == spec.pipeline))
            .map(|p| p.version.to_string());
        let satellite_version = spec.satellite.as_deref().and_then(|satellite| {
            self.satellites
                .detail(
                    &self.configuration.snapshot().settings().satellites,
                    satellite,
                )
                .ok()
                .map(|v| v.profile.profile_version)
        });
        let playback = spec.source.starts_with("file:");
        let device = swr_device::DeviceId::parse(&spec.source);
        let entry = device
            .as_ref()
            .and_then(|id| self.connections.devices().list().device(id).cloned());
        let settings = device
            .as_ref()
            .and_then(|id| self.connections.status(id))
            .and_then(|status| status.settings);
        let metrics = self.metrics(&view);
        if let Some(meteor) = self.meteor_of(instance) {
            // A new reception starts a new summary, whatever the cells still hold of the last pass.
            meteor
                .trackers
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .insert(
                    instance.to_owned(),
                    (Instant::now(), crate::meteor_link::LinkTracker::new()),
                );
        }
        Some(NewReception {
            id: id.to_owned(),
            instance: instance.to_owned(),
            started,
            satellite: spec.satellite.clone(),
            satellite_version,
            plugin: spec.plugin.clone(),
            plugin_version: info.map(|i| i.version.to_string()),
            pipeline: spec.pipeline.clone(),
            pipeline_version,
            source_kind: if playback {
                SourceKind::Playback
            } else {
                SourceKind::Device
            },
            source_id: spec.source.clone(),
            source_model: entry.as_ref().map(|e| e.descriptor.model.clone()),
            source_serial: entry.as_ref().and_then(|e| e.descriptor.serial.clone()),
            frequency_hz: settings.as_ref().map(|s| s.frequency.0),
            sample_rate_hz: settings.as_ref().map(|s| s.sample_rate.0).or_else(|| {
                metrics
                    .and_then(|m| m.run)
                    .and_then(|r| r.sample_rate)
                    .and_then(round_rate)
            }),
            pass: self.passes.as_ref().and_then(|lookup| lookup(instance)),
        })
    }

    fn counters(&self, instance: &str) -> Counters {
        use swr_plugin::WellKnown;
        let Some(view) = self.view(instance) else {
            return Counters::default();
        };
        let Some(metrics) = self.metrics(&view) else {
            return Counters::default();
        };
        let get = |key| metrics.known.get(key);
        Counters {
            run: metrics.run.as_ref().map(|r| r.number),
            statistics: Statistics {
                packets_received: get(WellKnown::PacketsReceived),
                packets_lost: get(WellKnown::PacketsLost),
                decoding_errors: get(WellKnown::DecodingErrors),
                files_reconstructed: get(WellKnown::FilesReconstructed),
                images_received: get(WellKnown::ImagesReceived),
                ..Statistics::default()
            },
        }
    }

    fn acquisition(&self, instance: &str) -> Option<Acquisition> {
        let view = self.view(instance)?;
        let id = swr_device::DeviceId::parse(&view.spec.source)?;
        let status = self.connections.acquisition(&id)?;
        let stream = &status.stream;
        let mut overruns = stream.exhausted_blocks;
        for subscriber in &status.subscribers {
            if subscriber.class.is_lossless() {
                overruns = overruns.saturating_add(subscriber.queue.lost());
            }
        }
        Some(Acquisition {
            lost: stream.total_lost(),
            overruns,
        })
    }

    fn quality(&self, instance: &str) -> Option<(String, f64)> {
        let frame = self.constellation.poll()?;
        // The constellation names the instance, or its source when the instance is not known.
        let view = self.view(instance)?;
        if frame.instance != view.spec.name && frame.instance != view.spec.source {
            return None;
        }
        frame.mer_db.map(|mer| ("mer_db".to_owned(), mer))
    }

    fn sample_link(&self, instance: &str) {
        let Some(meteor) = self.meteor_of(instance) else {
            return;
        };
        let reading = crate::meteor_link::Reading::of(&meteor.reports);
        let mut trackers = meteor
            .trackers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some((started, tracker)) = trackers.get_mut(instance) {
            tracker.observe(started.elapsed(), &reading);
        }
    }

    fn link_summary(&self, instance: &str) -> Option<String> {
        let meteor = self.meteor_of(instance)?;
        // One more reading, so that the counts of the last seconds are in the summary.
        self.sample_link(instance);
        meteor
            .trackers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(instance)
            .and_then(|(_, tracker)| tracker.summary())
    }

    fn applied(&self, instance: &str) -> Option<(String, DeviceSettings)> {
        let view = self.view(instance)?;
        let id = swr_device::DeviceId::parse(&view.spec.source)?;
        let settings = self.connections.status(&id)?.settings?;
        Some((view.spec.source, settings))
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // a sample rate is positive and far below 2^63
fn round_rate(rate: f64) -> Option<u64> {
    (rate.is_finite() && rate > 0.0).then(|| rate.round() as u64)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::time::{Duration, UNIX_EPOCH};

    use swr_core::{EventBus, StandardState, ThreadManager};
    use swr_storage::db::{Database, DatabaseOptions};

    use super::*;

    /// A world the tests change by hand.
    #[derive(Default)]
    struct World {
        instances: Mutex<Vec<Observed>>,
        counters: Mutex<Counters>,
        acquisition: Mutex<Option<Acquisition>>,
        quality: Mutex<Option<(String, f64)>>,
        /// The link summary the world reports, and how many times it was sampled.
        link: Mutex<Option<String>>,
        link_samples: Mutex<u32>,
        applied: Mutex<Option<(String, DeviceSettings)>>,
    }

    impl Observer for World {
        fn instances(&self) -> Vec<Observed> {
            self.instances.lock().unwrap().clone()
        }
        fn describe(&self, instance: &str, id: &str, started: SystemTime) -> Option<NewReception> {
            Some(NewReception {
                id: id.to_owned(),
                instance: instance.to_owned(),
                started,
                satellite: Some("goes-19".to_owned()),
                satellite_version: Some(1),
                plugin: "goes-hrit".to_owned(),
                plugin_version: Some("0.1.0".to_owned()),
                pipeline: "goes-hrit-lrit".to_owned(),
                pipeline_version: Some("1.0.0".to_owned()),
                source_kind: if instance == "replay" {
                    SourceKind::Playback
                } else {
                    SourceKind::Device
                },
                source_id: "rtlsdr:sn:1".to_owned(),
                source_model: None,
                source_serial: None,
                frequency_hz: Some(1_694_100_000),
                sample_rate_hz: None,
                pass: None,
            })
        }
        fn counters(&self, _: &str) -> Counters {
            self.counters.lock().unwrap().clone()
        }
        fn acquisition(&self, _: &str) -> Option<Acquisition> {
            *self.acquisition.lock().unwrap()
        }
        fn quality(&self, _: &str) -> Option<(String, f64)> {
            self.quality.lock().unwrap().clone()
        }
        fn sample_link(&self, _: &str) {
            *self.link_samples.lock().unwrap() += 1;
        }
        fn link_summary(&self, _: &str) -> Option<String> {
            self.link.lock().unwrap().clone()
        }
        fn applied(&self, _: &str) -> Option<(String, DeviceSettings)> {
            self.applied.lock().unwrap().clone()
        }
    }

    impl World {
        fn set(&self, name: &str, condition: Condition, second: u64) {
            let mut instances = self.instances.lock().unwrap();
            instances.retain(|o| o.name != name);
            instances.push(Observed {
                name: name.to_owned(),
                condition,
                since: at(second),
            });
        }
    }

    fn at(second: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second)
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        threads: ThreadManager,
        database: Database,
        world: Arc<World>,
        links: Arc<ReceptionLinks>,
        events: EventBus<ReceptionEvent>,
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        assert_eq!(database.state(), StandardState::Running);
        Fixture {
            _dir: dir,
            threads,
            database,
            world: Arc::new(World::default()),
            links: Arc::new(ReceptionLinks::new()),
            events: EventBus::new(),
        }
    }

    fn recorder(f: &Fixture) -> Recorder<World> {
        Recorder::new(
            f.database.clone(),
            Arc::clone(&f.world),
            Arc::clone(&f.links),
            f.events.clone(),
            Duration::from_secs(30),
        )
    }

    fn record(f: &Fixture, id: &str) -> receptions::Reception {
        receptions::get_blocking(&f.database, id).unwrap().unwrap()
    }

    fn counters(received: u64) -> Counters {
        Counters {
            run: Some(1),
            statistics: Statistics {
                packets_received: Some(received),
                packets_lost: Some(1),
                ..Statistics::default()
            },
        }
    }

    fn device_settings(gain_db: f32, agc: bool, bias_tee: bool) -> DeviceSettings {
        use swr_sdr_hal::contract::{
            AgcSetting, Decibels, GainMode, Hertz, SampleFormat, SamplesPerSecond,
        };
        DeviceSettings {
            frequency: Hertz(1_694_100_000),
            sample_rate: SamplesPerSecond(2_048_000),
            bandwidth: None,
            gain: GainMode::Overall(Decibels(gain_db)),
            agc: if agc {
                AgcSetting::Mode("auto".to_owned())
            } else {
                AgcSetting::Off
            },
            bias_tee,
            format: SampleFormat::Cu8,
            device_settings: Vec::new(),
        }
    }

    fn changes_of(
        f: &Fixture,
        reception: &str,
    ) -> Vec<(Setting, Option<String>, String, SystemTime)> {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(setting_changes::list(
                &f.database,
                &setting_changes::ChangeQuery {
                    from: UNIX_EPOCH,
                    to: at(1_000_000),
                    reception: Some(reception.to_owned()),
                    limit: 100,
                    offset: 0,
                },
            ))
            .unwrap()
            .items
            .into_iter()
            .map(|row| {
                let c = row.change;
                (c.setting, c.previous, c.value, c.at)
            })
            .collect()
    }

    #[test]
    fn a_reception_records_its_start_settings_and_each_live_change_of_its_device() {
        let f = fixture();
        let mut recorder = recorder(&f);
        let origin = Instant::now();
        *f.world.counters.lock().unwrap() = counters(1);
        *f.world.applied.lock().unwrap() = Some((
            "rtlsdr:sn:1".to_owned(),
            device_settings(20.0, false, false),
        ));
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(origin);
        let id = f.links.current("main");
        // The values at the start, with no previous value, at the start of the reception.
        assert_eq!(
            changes_of(&f, &id),
            [
                (
                    Setting::Gain,
                    None,
                    r#"{"overallDb":20.0}"#.to_owned(),
                    at(10)
                ),
                (Setting::Agc, None, r#"{"mode":null}"#.to_owned(), at(10)),
                (Setting::BiasTee, None, "false".to_owned(), at(10)),
            ]
        );

        // A gain change of the device: one row with the value before.
        recorder.settings_applied("rtlsdr:sn:1", &device_settings(30.0, false, false), at(20));
        // The same settings again (a reconnection re-applies them), and another device: nothing.
        recorder.settings_applied("rtlsdr:sn:1", &device_settings(30.0, false, false), at(21));
        recorder.settings_applied("airspy:sn:2", &device_settings(5.0, true, true), at(22));
        // The AGC and the Bias-T in one application: two rows.
        recorder.settings_applied("rtlsdr:sn:1", &device_settings(30.0, true, true), at(30));
        let rows = changes_of(&f, &id);
        assert_eq!(rows.len(), 6, "{rows:?}");
        assert_eq!(
            rows[3],
            (
                Setting::Gain,
                Some(r#"{"overallDb":20.0}"#.to_owned()),
                r#"{"overallDb":30.0}"#.to_owned(),
                at(20)
            )
        );
        assert_eq!(
            rows[4],
            (
                Setting::Agc,
                Some(r#"{"mode":null}"#.to_owned()),
                r#"{"mode":"auto"}"#.to_owned(),
                at(30)
            )
        );
        assert_eq!(
            rows[5],
            (
                Setting::BiasTee,
                Some("false".to_owned()),
                "true".to_owned(),
                at(30)
            )
        );

        // Once the reception closed, a change of the device is no longer recorded with it.
        f.world
            .set("main", Condition::Ended(EndReason::Stopped, None), 40);
        recorder.reconcile(origin);
        recorder.settings_applied("rtlsdr:sn:1", &device_settings(10.0, false, false), at(50));
        assert_eq!(changes_of(&f, &id).len(), 6);
        assert_eq!(
            recorder
                .status()
                .refused_setting_changes
                .load(Ordering::Relaxed),
            0
        );
    }

    #[test]
    fn the_link_summary_is_sampled_with_the_indicator_and_kept_at_each_write() {
        let f = fixture();
        let mut recorder = recorder(&f);
        let origin = Instant::now();
        *f.world.counters.lock().unwrap() = counters(1);
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(origin);
        let id = f.links.current("main");
        // A sample of the indicator is a reading of the link; a pipeline without a link has no
        // summary, and the record says so.
        recorder.tick(origin + Duration::from_secs(1), at(11));
        assert!(*f.world.link_samples.lock().unwrap() >= 1);
        recorder.tick(origin + Duration::from_secs(31), at(41));
        assert_eq!(record(&f, &id).statistics.link_summary, None, "unavailable");
        // A pipeline that measures one: the checkpoint carries it and the end keeps the last.
        *f.world.link.lock().unwrap() = Some(r#"{"version":1,"observations":3}"#.to_owned());
        recorder.tick(origin + Duration::from_secs(62), at(72));
        assert_eq!(
            record(&f, &id).statistics.link_summary.as_deref(),
            Some(r#"{"version":1,"observations":3}"#)
        );
        *f.world.link.lock().unwrap() = Some(r#"{"version":1,"observations":9}"#.to_owned());
        f.world
            .set("main", Condition::Ended(EndReason::Stopped, None), 80);
        recorder.reconcile(origin + Duration::from_secs(70));
        let closed = record(&f, &id);
        assert_eq!(
            closed.statistics.link_summary.as_deref(),
            Some(r#"{"version":1,"observations":9}"#)
        );
        drop(f.threads);
    }

    #[test]
    fn a_source_that_is_not_a_device_records_no_setting() {
        let f = fixture();
        let mut recorder = recorder(&f);
        *f.world.counters.lock().unwrap() = counters(1);
        f.world.set("replay", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        let id = f.links.current("replay");
        recorder.settings_applied("rtlsdr:sn:1", &device_settings(30.0, false, false), at(20));
        assert!(changes_of(&f, &id).is_empty());
    }

    #[test]
    fn a_run_opens_one_record_checkpoints_it_and_closes_it_as_stopped() {
        let f = fixture();
        let events = f.events.subscribe(16);
        let mut recorder = recorder(&f);
        let origin = Instant::now();
        *f.world.counters.lock().unwrap() = counters(10);
        *f.world.acquisition.lock().unwrap() = Some(Acquisition {
            lost: 5,
            overruns: 1,
        });
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(origin);
        recorder.reconcile(origin);
        let id = f.links.current("main");
        assert!(recorder.is_open("main"));
        let opened = record(&f, &id);
        assert_eq!(opened.open.started, at(10));
        assert!(opened.in_progress());

        // Not due: nothing is written. Due: the statistics are, taken from the counters, and the
        // acquisition counts only what happened during the reception.
        *f.world.counters.lock().unwrap() = counters(40);
        *f.world.acquisition.lock().unwrap() = Some(Acquisition {
            lost: 9,
            overruns: 1,
        });
        *f.world.quality.lock().unwrap() = Some(("mer_db".to_owned(), 8.0));
        recorder.tick(origin + Duration::from_secs(1), at(11));
        assert_eq!(record(&f, &id).last_checkpoint, None);
        *f.world.quality.lock().unwrap() = Some(("mer_db".to_owned(), 10.0));
        recorder.tick(origin + Duration::from_secs(31), at(41));
        let checkpoint = record(&f, &id);
        assert_eq!(checkpoint.last_checkpoint, Some(at(41)));
        assert_eq!(checkpoint.statistics.packets_received, Some(40));
        assert_eq!(checkpoint.statistics.sample_loss, Some(4));
        assert_eq!(checkpoint.statistics.buffer_overruns, Some(0));
        assert_eq!(checkpoint.statistics.images_received, None, "unavailable");
        let quality = checkpoint.statistics.quality.unwrap();
        assert_eq!((quality.min, quality.max, quality.samples), (8.0, 10.0, 2));
        assert!((quality.avg - 9.0).abs() < 1e-9);

        *f.world.counters.lock().unwrap() = counters(55);
        f.world
            .set("main", Condition::Ended(EndReason::Stopped, None), 50);
        recorder.reconcile(origin + Duration::from_secs(40));
        assert!(!recorder.is_open("main"));
        let closed = record(&f, &id);
        assert_eq!(closed.end_reason, Some(EndReason::Stopped));
        assert_eq!(closed.ended, Some(at(50)));
        assert_eq!(closed.statistics.packets_received, Some(55));
        // Exactly one record for the run, and the next run has its own identifier.
        assert_ne!(f.links.current("main"), id);
        let kinds: Vec<_> = std::iter::from_fn(|| events.try_recv().map(|d| d.event)).collect();
        assert_eq!(
            kinds,
            [
                ReceptionEvent::Opened { id: id.clone() },
                ReceptionEvent::Checkpointed { id: id.clone() },
                ReceptionEvent::Closed { id },
            ]
        );
        drop(f.threads);
    }

    #[test]
    fn a_failure_closes_the_record_with_its_reason() {
        let f = fixture();
        let mut recorder = recorder(&f);
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        let id = f.links.current("main");
        f.world.set(
            "main",
            Condition::Ended(EndReason::Error, Some("pipeline.source_lost".to_owned())),
            20,
        );
        recorder.reconcile(Instant::now());
        let record = record(&f, &id);
        assert_eq!(record.end_reason, Some(EndReason::Error));
        assert_eq!(record.end_detail.as_deref(), Some("pipeline.source_lost"));
        assert_eq!(record.ended, Some(at(20)));
    }

    #[test]
    fn a_new_run_of_the_same_instance_is_a_new_record() {
        let f = fixture();
        let mut recorder = recorder(&f);
        *f.world.counters.lock().unwrap() = counters(1);
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        let first = f.links.current("main");
        // The run number changed while the state still reads `Running`: a restart.
        *f.world.counters.lock().unwrap() = Counters {
            run: Some(2),
            ..counters(1)
        };
        f.world.set("main", Condition::Running, 30);
        recorder.reconcile(Instant::now());
        let second = f.links.current("main");
        assert_ne!(first, second);
        assert_eq!(record(&f, &first).end_reason, Some(EndReason::Stopped));
        assert!(record(&f, &second).in_progress());
    }

    #[test]
    fn products_carry_the_identifier_of_the_reception_in_progress() {
        let f = fixture();
        let mut recorder = recorder(&f);
        // The sink asks for the identifier before the recorder has seen the state.
        let before = f.links.current("main");
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        assert_eq!(f.links.current("main"), before);
        assert_eq!(record(&f, &before).open.instance, "main");
        // Another instance has another identifier.
        assert_ne!(f.links.current("other"), before);
    }

    #[test]
    fn a_playback_source_is_flagged() {
        let f = fixture();
        let mut recorder = recorder(&f);
        f.world.set("replay", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        let record = record(&f, &f.links.current("replay"));
        assert_eq!(record.open.source_kind, SourceKind::Playback);
    }

    #[test]
    fn a_crash_leaves_a_record_that_the_next_start_closes_as_interrupted() {
        let f = fixture();
        let mut recorder = recorder(&f);
        *f.world.counters.lock().unwrap() = counters(7);
        f.world.set("main", Condition::Running, 10);
        recorder.reconcile(Instant::now());
        let id = f.links.current("main");
        recorder.checkpoint("main", at(25));
        // The process dies here: nothing else is written. The next start recovers.
        let next = recorder_over(&f);
        assert_eq!(next.recover(), 1);
        let record = record(&f, &id);
        assert_eq!(record.end_reason, Some(EndReason::Interrupted));
        assert_eq!(record.ended, Some(at(25)));
        assert!(record.end_is_checkpoint);
        assert_eq!(record.statistics.packets_received, Some(7));
    }

    fn recorder_over(f: &Fixture) -> Recorder<World> {
        recorder(f)
    }

    #[test]
    fn a_full_notice_queue_drops_the_oldest_and_never_blocks_the_publisher() {
        let bus = EventBus::<InstanceChange>::new();
        let subscription = bus.subscribe(2);
        for n in 0..10 {
            bus.publish(InstanceChange {
                name: format!("i{n}"),
            });
        }
        assert_eq!(subscription.len(), 2);
        assert_eq!(subscription.dropped_total(), 8);
    }

    #[test]
    fn the_checkpoint_interval_follows_the_profile_within_its_limits() {
        for id in [
            swr_core::ProfileId::RaspberryPi3,
            swr_core::ProfileId::RaspberryPi5,
            swr_core::ProfileId::WindowsComputer,
        ] {
            let profile = swr_core::PerformanceProfile::catalog(
                id,
                swr_core::SelectionReason::Board,
                Some(4),
            );
            let interval = checkpoint_interval(&profile);
            assert!(
                (CHECKPOINT_MIN..=CHECKPOINT_MAX).contains(&interval),
                "{interval:?}"
            );
        }
    }
}
