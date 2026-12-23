// SPDX-License-Identifier: GPL-3.0-or-later

//! The alerts at run time (task 313, ADR-039): the evaluator of `swr-alert` on a task of its own,
//! fed by bounded subscriptions to the event buses and by snapshots of the current states, and the
//! typed bus of alert records that the history, the API and the delivery channels receive.
//!
//! Alerts only inform. Nothing here runs on an acquisition or signal thread, and no publisher ever
//! waits for the evaluation: a full queue loses its oldest events, which are counted and shown, and
//! the states are then observed again from the snapshots.

mod delivery;
mod history;
mod metrics;
mod sampled;
mod sources;
mod zone;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_alert::delivery::{Channel, Retry};
use swr_alert::{
    AlertEvent, AlertRecord, AlertSource, Evaluator, Observation, RecordKind, STATION_SUBJECT,
};
use swr_auth::{SecretStore, SecurityEvent};
use swr_config::ConfigManager;
use swr_core::{
    ConfigurationChanged, DegradationState, EventBus, Priority, Service, ServiceError,
    ShutdownSignal, StandardState, StorageThresholdCrossed, Subscription, ThreadHandle,
    ThreadManager, ThreadRole, ThreadSpec, Treatment,
};
use swr_device::{ConnectionEvent, ConnectionManager};
use swr_pipeline::{State, Transition};
use swr_storage::ProductRemoved;
use swr_storage::alerts::Bounds;
use swr_storage::backup::BackupEvent;
use swr_storage::db::Database;
use swr_storage::receptions::{self, ReceptionEvent, Statistics};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

pub use delivery::{DELIVERY_QUEUE, Delivery};
pub use metrics::AlertSourceMetrics;
#[allow(unused_imports)] // the binary uses it; a test that includes this module does not
pub use sampled::numbers;
use sampled::{Measured, SAMPLE_EVERY, Sampled};
use sources::{Out, States};
use zone::{StationClock, ZoneSource, zone_of};

/// Events of each source waiting for the evaluation. The retention publishes one per removed
/// product, so a large run may lose some: the alert is raised by any of them.
const EVENT_QUEUE: usize = 256;
/// Records waiting for the history, and for each subscriber of the bus.
pub const RECORD_QUEUE: usize = 256;
/// The step of the evaluation: the passing of time is applied this often.
const STEP: Duration = Duration::from_secs(1);
/// Steps skipped between two evaluations of the time while the station is under high load.
const REDUCED_STEPS: u32 = 5;
/// The same under critical load.
const MINIMAL_STEPS: u32 = 15;
/// The interval at which the states are observed again without a lost event: some have no event
/// of their own, such as a pipeline that cannot be built or was removed.
const RESYNC: Duration = Duration::from_secs(30);
/// Receptions whose product counts are remembered.
const MAX_RECEPTIONS: usize = 64;
/// The time given to the writer of the history to store what is queued when the service stops.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// What the evaluation counts, for the monitor.
#[derive(Debug, Default)]
pub struct Counters {
    active: AtomicU64,
    raised: AtomicU64,
    events_lost: AtomicU64,
    records_lost: AtomicU64,
    records_failed: AtomicU64,
    subjects_dropped: AtomicU64,
    suppressed: AtomicU64,
}

/// Where the evaluation reads from. The subscriptions are made by [`Feeds::subscribe`] before the
/// publishers start, so nothing published during the start is missed.
pub struct Feeds {
    configuration: Arc<ConfigManager>,
    changes: Subscription<ConfigurationChanged>,
    connections: ConnectionManager,
    devices: Subscription<ConnectionEvent>,
    transitions: Subscription<Transition>,
    pipelines: PipelineStates,
    station: Box<dyn Fn() -> StandardState + Send>,
    storage: Subscription<StorageThresholdCrossed>,
    removed: Option<Subscription<ProductRemoved>>,
    receptions: Subscription<ReceptionEvent>,
    security: Option<Subscription<SecurityEvent>>,
    backups: Option<Subscription<BackupEvent>>,
    /// The failed deliveries of the channels; the service makes them.
    deliveries: Option<Subscription<Channel>>,
    measurements: Measurements,
    load: DegradationState,
}

/// Reads the numeric measurements of the monitor.
pub type Measurements = Box<dyn Fn() -> Vec<Measured> + Send>;

/// Reads the current state of every pipeline.
pub type PipelineStates = Box<dyn Fn() -> Vec<(String, State)> + Send>;

/// The buses and snapshots of the modules, as the composition root has them.
pub struct Modules<'a> {
    /// The configuration.
    pub configuration: &'a Arc<ConfigManager>,
    /// The receivers.
    pub connections: &'a ConnectionManager,
    /// The state changes of the pipelines.
    pub transitions: &'a EventBus<Transition>,
    /// The current state of every pipeline.
    pub pipelines: PipelineStates,
    /// The current state of the station.
    pub station: Box<dyn Fn() -> StandardState + Send>,
    /// The storage thresholds.
    pub storage: &'a EventBus<StorageThresholdCrossed>,
    /// The products the retention removes; `None` without a product store.
    pub removed: Option<&'a EventBus<ProductRemoved>>,
    /// The reception history.
    pub receptions: &'a EventBus<ReceptionEvent>,
    /// The failed sign-ins and lockouts; `None` without authentication.
    pub security: Option<&'a EventBus<SecurityEvent>>,
    /// The results of the backups; `None` without backups.
    pub backups: Option<&'a EventBus<BackupEvent>>,
    /// The numeric measurements of the monitor, read at a bounded rate.
    pub measurements: Measurements,
    /// The load of the station.
    pub load: DegradationState,
}

impl Feeds {
    /// Subscribes to every source.
    #[must_use]
    pub fn subscribe(modules: Modules<'_>) -> Self {
        Self {
            configuration: Arc::clone(modules.configuration),
            changes: modules.configuration.events().subscribe(EVENT_QUEUE),
            connections: modules.connections.clone(),
            devices: modules.connections.events().subscribe(EVENT_QUEUE),
            transitions: modules.transitions.subscribe(EVENT_QUEUE),
            pipelines: modules.pipelines,
            station: modules.station,
            storage: modules.storage.subscribe(EVENT_QUEUE),
            removed: modules.removed.map(|bus| bus.subscribe(EVENT_QUEUE)),
            receptions: modules.receptions.subscribe(EVENT_QUEUE),
            security: modules.security.map(|bus| bus.subscribe(EVENT_QUEUE)),
            backups: modules.backups.map(|bus| bus.subscribe(EVENT_QUEUE)),
            deliveries: None,
            measurements: modules.measurements,
            load: modules.load,
        }
    }

    /// Lost events of the sources whose current state can be read again.
    fn lost_states(&self) -> u64 {
        self.devices.dropped_total() + self.transitions.dropped_total()
    }

    /// Every lost event, except those of the receptions.
    fn lost(&self) -> u64 {
        self.lost_states()
            + self
                .security
                .as_ref()
                .map_or(0, Subscription::dropped_total)
            + self.backups.as_ref().map_or(0, Subscription::dropped_total)
            + self
                .deliveries
                .as_ref()
                .map_or(0, Subscription::dropped_total)
            + self.changes.dropped_total()
            + self.storage.dropped_total()
            + self.removed.as_ref().map_or(0, Subscription::dropped_total)
    }
}

/// The next event of a subscription; never completes for one that is closed or absent.
async fn next<T>(subscription: Option<&Subscription<T>>) -> T {
    if let Some(subscription) = subscription
        && let Some(delivery) = subscription.recv().await
    {
        return delivery.event;
    }
    std::future::pending().await
}

/// The evaluation of one run.
struct Engine {
    evaluator: Evaluator<StationClock>,
    clock: StationClock,
    states: States,
    sampled: Sampled,
    /// When the run started: the sampled sources count seconds from it.
    started: Instant,
    /// The second of the next reading of the monitor.
    next_sample: u64,
    /// Sequence of the configuration in effect.
    revision: u64,
    /// Prefix of the identifiers of this run.
    run: String,
    records: Vec<AlertRecord>,
    bus: EventBus<AlertEvent>,
    counters: Arc<Counters>,
}

impl Engine {
    fn new(
        configuration: &ConfigManager,
        bus: EventBus<AlertEvent>,
        counters: Arc<Counters>,
    ) -> Self {
        let snapshot = configuration.snapshot();
        let clock = StationClock::new();
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis());
        let engine = Self {
            evaluator: Evaluator::new(clock.clone(), &snapshot.settings().alerts),
            clock,
            states: States::default(),
            sampled: Sampled::default(),
            started: Instant::now(),
            next_sample: 0,
            revision: snapshot.revision().sequence(),
            run: format!("{started:x}"),
            records: Vec::new(),
            bus,
            counters,
        };
        engine.use_zone(snapshot.settings());
        engine
    }

    fn use_zone(&self, settings: &swr_config::Settings) {
        let (zone, source) = zone_of(settings.antenna.station.time_zone.as_deref());
        self.clock.set_zone(zone);
        if settings.alerts.noise.quiet_periods.is_empty() {
            return;
        }
        // The name is part of the location of the station: it is not logged.
        match source {
            ZoneSource::Station => {}
            ZoneSource::NotSet => swr_logging::system!(
                warn,
                "the station has no time zone: the quiet periods of the alerts are read in UTC"
            ),
            ZoneSource::Unknown => swr_logging::system!(
                warn,
                "the time zone of the station is not known: the quiet periods of the alerts are read in UTC"
            ),
        }
    }

    /// Runs `work` with the states and the way into the evaluator.
    fn observe(&mut self, work: impl FnOnce(&mut States, &mut Out<'_>)) {
        let Self {
            evaluator,
            states,
            records,
            ..
        } = self;
        work(states, &mut |observation: &Observation<'_>| {
            evaluator.observe(observation, records);
        });
    }

    /// The seconds since the start of the run.
    fn seconds(&self) -> u64 {
        self.started.elapsed().as_secs()
    }

    fn event(&mut self, source: AlertSource, subject: &str) {
        self.observe(|_, out| sources::event(out, source, subject));
    }

    /// Observes every state again from the snapshots.
    fn resync(&mut self, feeds: &Feeds) {
        let pipelines = (feeds.pipelines)();
        self.observe(|states, out| {
            let mut ids = states.lost_devices();
            for entry in &feeds.connections.devices().list().devices {
                if !ids.contains(&entry.id) {
                    ids.push(entry.id.clone());
                }
            }
            for id in ids {
                let now = feeds
                    .connections
                    .state(&id)
                    .map_or(swr_device::Lifecycle::Detected, |state| state.lifecycle);
                states.device(&id, now, out);
            }
            states.all_pipelines(&pipelines, out);
            states.repeat_volumes(out);
        });
    }

    /// Takes a changed configuration. A rule that is new or changed knows nothing, so the states
    /// are observed again.
    fn reconfigure(&mut self, feeds: &Feeds) {
        let snapshot = feeds.configuration.snapshot();
        let sequence = snapshot.revision().sequence();
        if sequence == self.revision {
            return;
        }
        self.revision = sequence;
        // A new or changed rule knows nothing: the measurements are read at the next step.
        self.next_sample = 0;
        self.use_zone(snapshot.settings());
        self.evaluator
            .reload(&snapshot.settings().alerts, &mut self.records);
        self.resync(feeds);
    }

    /// Applies the passing of time.
    fn step(&mut self, feeds: &Feeds) {
        self.reconfigure(feeds);
        let station = (feeds.station)();
        self.observe(|states, out| {
            states.station(&station, out);
            states.arrivals(out);
        });
        let now = self.seconds();
        let measured = (now >= self.next_sample).then(|| {
            self.next_sample = now + SAMPLE_EVERY;
            (feeds.measurements)()
        });
        let Self {
            evaluator,
            sampled,
            records,
            ..
        } = self;
        let out = &mut |observation: &Observation<'_>| evaluator.observe(observation, records);
        if let Some(values) = measured {
            sampled.measurements(now, &values, out);
        }
        sampled.sign_ins(now, out);
        self.evaluator.tick(&mut self.records);
    }

    /// Publishes the records made since the last call and updates the counters.
    fn publish(&mut self) {
        for record in self.records.drain(..) {
            if record.kind == RecordKind::Raised {
                self.counters.raised.fetch_add(1, Ordering::Relaxed);
            }
            swr_logging::system!(
                info,
                rule = &*record.rule,
                source = record.source.name(),
                severity = record.severity.name(),
                subjects = record.subject_count,
                "alert {}",
                record.kind.name()
            );
            self.bus.publish(AlertEvent {
                id: Arc::from(format!("{}-{}", self.run, record.alert)),
                record,
            });
        }
        let counted = self.evaluator.counters();
        let active = u64::try_from(self.evaluator.active_alerts()).unwrap_or(u64::MAX);
        self.counters.active.store(active, Ordering::Relaxed);
        self.counters
            .subjects_dropped
            .store(counted.dropped_subjects, Ordering::Relaxed);
        self.counters
            .suppressed
            .store(counted.suppressed, Ordering::Relaxed);
    }
}

/// How many steps pass between two evaluations of the time at the load of the station.
fn steps_between(load: &DegradationState) -> u32 {
    match load.treatment(Priority::OperationalInformation) {
        Treatment::Full => 1,
        Treatment::Reduced => REDUCED_STEPS,
        Treatment::Minimal => MINIMAL_STEPS,
    }
}

/// The evaluation task. `arrived` completes when products arrived.
async fn evaluate(
    mut engine: Engine,
    feeds: Feeds,
    arrived: Subscription<()>,
    arrivals_lost: Arc<AtomicU64>,
    shutdown: ShutdownSignal,
) {
    let mut interval = tokio::time::interval(STEP);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut skipped = 0;
    let mut lost = 0;
    let mut next_resync = Instant::now();
    loop {
        tokio::select! {
            () = shutdown.wait() => return,
            changed = next(Some(&feeds.changes)) => {
                engine.reconfigure(&feeds);
                for section in changed.sections() {
                    engine.event(AlertSource::ConfigurationChanged, section);
                }
            }
            event = next(feeds.security.as_ref()) => match event {
                SecurityEvent::SignInFailed { client, .. } => {
                    let now = engine.seconds();
                    engine.sampled.sign_in_failed(now, &client);
                }
                SecurityEvent::Lockout { client } => {
                    engine.event(AlertSource::SecurityLockout, &client);
                }
            },
            event = next(feeds.backups.as_ref()) => {
                if let BackupEvent::CreateFailed { kind, .. } = event {
                    engine.event(AlertSource::BackupFailed, kind.name());
                }
            }
            channel = next(feeds.deliveries.as_ref()) => {
                engine.event(AlertSource::AlertDeliveryFailed, channel.name());
            }
            event = next(Some(&feeds.devices)) => {
                if let ConnectionEvent::StateChanged { id, current, .. } = event {
                    engine.observe(|states, out| states.device(&id, current.lifecycle, out));
                }
            }
            transition = next(Some(&feeds.transitions)) => {
                // The state of the pipeline already is that of its stages together.
                if transition.stage.is_none() {
                    engine.observe(|states, out| {
                        states.pipeline(&transition.pipeline, &transition.next, out);
                    });
                }
            }
            crossed = next(Some(&feeds.storage)) => {
                engine.observe(|states, out| states.volume(crossed.volume(), crossed.to(), out));
            }
            _ = next(feeds.removed.as_ref()) => {
                engine.event(AlertSource::StorageRetentionExecuted, STATION_SUBJECT);
            }
            () = next(Some(&arrived)) => {
                engine.event(AlertSource::ProductsReceived, STATION_SUBJECT);
            }
            _ = interval.tick() => {
                skipped += 1;
                if skipped >= steps_between(&feeds.load) {
                    skipped = 0;
                    engine.step(&feeds);
                }
            }
        }
        // After a loss the states are read again soon, at most once in a step.
        let lost_now = feeds.lost_states();
        if lost_now > lost {
            next_resync = next_resync.min(Instant::now() + STEP);
        }
        lost = lost_now;
        if Instant::now() >= next_resync {
            next_resync = Instant::now() + RESYNC;
            engine.resync(&feeds);
        }
        let total =
            feeds.lost() + arrivals_lost.load(Ordering::Relaxed) + engine.sampled.forgotten();
        engine.counters.events_lost.store(total, Ordering::Relaxed);
        engine.publish();
    }
}

/// The products counted in the statistics of a reception.
fn products_of(statistics: &Statistics, stored: u64) -> u64 {
    [
        statistics.files_reconstructed,
        statistics.images_received,
        Some(stored),
    ]
    .into_iter()
    .flatten()
    .fold(0, u64::saturating_add)
}

/// Tells the evaluation when the products of a reception increased. The event carries only the
/// identifier, so the counts are read from the database, on a task of its own: a slow database
/// delays only this.
async fn watch_arrivals(
    database: Database,
    receptions: Subscription<ReceptionEvent>,
    arrived: EventBus<()>,
    lost: Arc<AtomicU64>,
    shutdown: ShutdownSignal,
) {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    loop {
        let event = tokio::select! {
            () = shutdown.wait() => return,
            event = next(Some(&receptions)) => event,
        };
        lost.store(receptions.dropped_total(), Ordering::Relaxed);
        let (id, closed) = match event {
            ReceptionEvent::Opened { .. } => continue,
            ReceptionEvent::Checkpointed { id } => (id, false),
            ReceptionEvent::Closed { id } => (id, true),
        };
        // A reception that cannot be read now is read at its next checkpoint.
        let Ok(Some(reception)) = receptions::get(&database, &id).await else {
            continue;
        };
        let count = products_of(&reception.statistics, reception.products);
        if count > counts.get(&id).copied().unwrap_or(0) {
            arrived.publish(());
        }
        if closed {
            counts.remove(&id);
        } else {
            counts.insert(id, count);
            while counts.len() > MAX_RECEPTIONS {
                counts.pop_first();
            }
        }
    }
}

/// The service: the evaluation, the watch of the arrivals, the writer of the history and the
/// delivery channels.
pub struct AlertService {
    parts: Option<Feeds>,
    database: Database,
    bus: EventBus<AlertEvent>,
    /// The queue of the history, made with the service so that no record is missed.
    history: Option<Subscription<AlertEvent>>,
    bounds: Bounds,
    counters: Arc<Counters>,
    threads: ThreadManager,
    tasks: Option<(Handle, Vec<JoinHandle<()>>)>,
    writer: Option<ThreadHandle>,
    delivery: Delivery,
    /// The queue of each channel, made with the service as that of the history.
    outgoing: Vec<(Channel, Subscription<AlertEvent>)>,
    senders: Vec<ThreadHandle>,
}

impl AlertService {
    /// The service over `feeds`, writing to `database`. The channels read their secrets from
    /// `secrets` and try a failed message again as `retry` says.
    #[must_use]
    pub fn new(
        mut feeds: Feeds,
        database: Database,
        secrets: SecretStore,
        retry: Retry,
        threads: ThreadManager,
    ) -> Self {
        let bus = EventBus::new();
        let delivery = Delivery::new(
            Arc::clone(&feeds.configuration),
            secrets,
            retry,
            feeds.load.clone(),
        );
        feeds.deliveries = Some(delivery.failures().subscribe(EVENT_QUEUE));
        let outgoing = Channel::ALL
            .map(|channel| (channel, bus.subscribe(DELIVERY_QUEUE)))
            .into();
        Self {
            parts: Some(feeds),
            database,
            history: Some(bus.subscribe(RECORD_QUEUE)),
            bus,
            bounds: Bounds::default(),
            counters: Arc::new(Counters::default()),
            threads,
            tasks: None,
            writer: None,
            delivery,
            outgoing,
            senders: Vec::new(),
        }
    }

    /// The measurements of the evaluation.
    #[must_use]
    pub fn metrics(&self) -> AlertSourceMetrics {
        AlertSourceMetrics(Arc::clone(&self.counters), self.delivery.clone())
    }

    /// The delivery channels, for the API.
    #[must_use]
    pub fn delivery(&self) -> Delivery {
        self.delivery.clone()
    }

    /// The bus of the alert records, for the API.
    #[must_use]
    pub fn events(&self) -> EventBus<AlertEvent> {
        self.bus.clone()
    }
}

impl Service for AlertService {
    fn name(&self) -> &'static str {
        "alerts"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let started = || ServiceError::new("the alerts are already started");
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the alerts must start inside the runtime"))?;
        let mut feeds = self.parts.take().ok_or_else(started)?;
        let records = self.history.take().ok_or_else(started)?;

        let database = self.database.clone();
        let counters = Arc::clone(&self.counters);
        let bounds = self.bounds;
        let writer = self
            .threads
            .spawn(
                ThreadSpec::new("swr-alerts", ThreadRole::LowPriority),
                move |stop| {
                    history::run(&database, &records, &counters, bounds, stop);
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the alert history: {error}")))?;
        self.writer = Some(writer);
        for (channel, records) in self.outgoing.drain(..) {
            let delivery = self.delivery.clone();
            let sender = self
                .threads
                .spawn(
                    ThreadSpec::new(
                        format!("swr-alerts-{}", channel.name()),
                        ThreadRole::LowPriority,
                    ),
                    move |stop| {
                        delivery.run(channel, &records, stop);
                        Ok(())
                    },
                )
                .map_err(|error| ServiceError::new(format!("the alert delivery: {error}")))?;
            self.senders.push(sender);
        }

        // The arrivals have their own queue of one: several between two looks are one.
        let arrived = EventBus::new();
        let arrivals = arrived.subscribe(1);
        let arrivals_lost = Arc::new(AtomicU64::new(0));
        let closed = EventBus::new().subscribe(1);
        let receptions = std::mem::replace(&mut feeds.receptions, closed);
        let watch = runtime.spawn(watch_arrivals(
            self.database.clone(),
            receptions,
            arrived,
            Arc::clone(&arrivals_lost),
            shutdown.clone(),
        ));
        let engine = Engine::new(
            &feeds.configuration,
            self.bus.clone(),
            Arc::clone(&self.counters),
        );
        let evaluation = runtime.spawn(evaluate(engine, feeds, arrivals, arrivals_lost, shutdown));
        self.tasks = Some((runtime, vec![watch, evaluation]));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((runtime, tasks)) = self.tasks.take() {
            runtime.block_on(async {
                for task in tasks {
                    let _ = task.await;
                }
            });
        }
        for sender in &self.senders {
            sender.stop();
        }
        for sender in self.senders.drain(..) {
            // A request in progress ends by its own deadline.
            if sender.join_timeout(STOP_WAIT).is_none() {
                swr_logging::system!(warn, "an alert channel did not stop in time");
            }
        }
        if let Some(writer) = self.writer.take() {
            writer.stop();
            if writer.join_timeout(STOP_WAIT).is_none() {
                swr_logging::system!(warn, "the alert history did not stop in time");
            }
        }
    }
}
