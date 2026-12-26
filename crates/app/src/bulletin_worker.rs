// SPDX-License-Identifier: GPL-3.0-or-later

//! The weather bulletin retention at run time (task 212, ADR-019): the non-blocking hand-off of the
//! EMWIN text products from the reception stage, the worker thread that classifies, stores and
//! sweeps them (`swr_storage::bulletins`), the settings that feed the policy, and the statistics
//! published as monitor readings.
//!
//! Reception never waits for storage: the stage calls a sink that parses the bulletin and offers it
//! to a bounded queue; a full queue drops the bulletin and counts it. Everything that touches the
//! database or the files runs on the worker thread.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_config::{ConfigManager, Storage};
use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_plugin_goes_hrit::emwin::{BulletinSink, BulletinTap};
use swr_storage::bulletins::{
    BulletinPolicy, BulletinReceiver, BulletinSender, BulletinStats, BulletinStore, Inventory,
    Removal, RemovalReason, Tier, queue,
};
use swr_storage::db::Database;

use crate::bulletins::input_from;
use crate::text_index::TextIndexRuntime;

/// Bulletins processed per cycle before the worker looks at the clock and the stop request.
const BATCH: usize = 256;
/// The wait of an idle worker between two looks at the queue.
const IDLE: Duration = Duration::from_millis(500);
/// The interval of the sweep of expired bulletins and of the budget check.
const SWEEP: Duration = Duration::from_secs(600);
/// The shortest interval between two publications of the statistics (they also query the index).
const PUBLISH: Duration = Duration::from_secs(5);
/// The time given to the worker to finish what it is doing when the service stops.
const STOP_WAIT: Duration = Duration::from_secs(10);

/// Names of the readings (module status of the bulletin retention).
pub const RECEIVED: &str = "bulletins.received";
/// Bulletins stored now (tiers A, B and C).
pub const STORED: &str = "bulletins.stored";
/// Stored octets (compressed).
pub const STORED_BYTES: &str = "bulletins.stored_bytes";
/// Alert bulletins stored now (tier A).
pub const ALERTS_STORED: &str = "bulletins.alerts_stored";
/// Followed bulletins stored now (tier B).
pub const FOLLOWED_STORED: &str = "bulletins.followed_stored";
/// Latest-only bulletins stored now (tier C).
pub const LATEST_STORED: &str = "bulletins.latest_stored";
/// Bulletins counted and not stored (tier D).
pub const COUNTED_ONLY: &str = "bulletins.counted_only";
/// Stored bulletins replaced by a newer one.
pub const REPLACED: &str = "bulletins.replaced";
/// Duplicates dropped.
pub const DUPLICATES: &str = "bulletins.duplicates";
/// Bulletins dropped as older than the one that holds their keys.
pub const OLDER: &str = "bulletins.older";
/// Stored bulletins removed after their retention or by the budget.
pub const REMOVED: &str = "bulletins.removed";
/// Removals made to keep the budget.
pub const BUDGET_REMOVALS: &str = "bulletins.budget_removals";
/// Bulletins the intake queue dropped because it was full.
pub const QUEUE_DROPPED: &str = "bulletins.queue_dropped";
/// Bulletins waiting in the intake queue.
pub const QUEUED: &str = "bulletins.queued";
/// Failures to store a bulletin.
pub const FAILURES: &str = "bulletins.failures";
/// Received and stored bulletins per class.
pub const CLASSES: &str = "bulletins.classes";

const NAMES: [&str; 16] = [
    RECEIVED,
    STORED,
    STORED_BYTES,
    ALERTS_STORED,
    FOLLOWED_STORED,
    LATEST_STORED,
    COUNTED_ONLY,
    REPLACED,
    DUPLICATES,
    OLDER,
    REMOVED,
    BUDGET_REMOVALS,
    QUEUE_DROPPED,
    QUEUED,
    FAILURES,
    CLASSES,
];

/// The policy the `storage` settings describe, inside its limits. The size of the intake queue and
/// the largest bulletin are not settings: they keep their defaults.
#[must_use]
pub fn policy_from(storage: &Storage) -> BulletinPolicy {
    let days = |value: u64| u32::try_from(value).unwrap_or(u32::MAX);
    BulletinPolicy {
        alert_grace_days: days(storage.bulletin_alert_grace_days),
        max_event_days: days(storage.bulletin_max_event_days),
        follow_days: days(storage.bulletin_follow_days),
        follow: storage.bulletin_follow_entries(),
        drop_classes: storage.bulletin_drop_entries(),
        budget_bytes: storage.bulletin_budget_mib.saturating_mul(1 << 20),
        ..BulletinPolicy::default()
    }
    .clamped()
}

/// What the worker publishes for the monitor.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    /// Whether the worker is running (the store opened).
    pub running: bool,
    /// The counters of the store.
    pub stats: BulletinStats,
    /// What is stored now, tiers A, B and C.
    pub inventory: [Inventory; 3],
    /// Bulletins waiting in the intake queue.
    pub queued: usize,
}

/// The cell the worker publishes into and the monitor source reads.
#[derive(Clone, Default)]
pub struct Status(Arc<Mutex<Snapshot>>);

impl Status {
    fn set(&self, snapshot: Snapshot) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = snapshot;
    }

    /// The last published snapshot.
    #[must_use]
    pub fn get(&self) -> Snapshot {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// The sink the reception stage calls with each complete EMWIN text product: it parses the
/// bulletin and offers it to the queue, never waiting. A full queue drops it and counts it.
#[must_use]
pub fn sink(sender: BulletinSender) -> BulletinSink {
    Arc::new(move |name, bytes| {
        let _ = sender.try_submit(input_from(name, bytes, SystemTime::now()));
    })
}

/// The sink for the text products whose raw copy is not stored (task 386): the same queue, the
/// bulletin marked `index_only`, so the worker records it in the search database and files nothing.
#[must_use]
pub fn index_only_sink(sender: BulletinSender) -> BulletinSink {
    Arc::new(move |name, bytes| {
        let mut input = input_from(name, bytes, SystemTime::now());
        input.index_only = true;
        let _ = sender.try_submit(input);
    })
}

/// Starts the bulletin retention: connects the sink to `tap` and starts the worker thread.
/// Returns the service (it stops the worker before the database closes) and the status cell.
pub fn start(
    database: &Database,
    data_dir: std::path::PathBuf,
    configuration: &Arc<ConfigManager>,
    tap: &Arc<BulletinTap>,
    threads: &ThreadManager,
    text_index: Option<Arc<TextIndexRuntime>>,
) -> (BulletinService, Status) {
    let status = Status::default();
    let policy = policy_from(&configuration.snapshot().settings().storage);
    let (sender, receiver) = queue(policy.queue_capacity);
    if text_index.is_some() {
        tap.set_index_only(index_only_sink(sender.clone()));
    }
    tap.set(sink(sender));
    let service = BulletinService {
        parts: Some(Parts {
            database: database.clone(),
            data_dir,
            configuration: Arc::clone(configuration),
            receiver,
            status: status.clone(),
            text_index: text_index.clone(),
        }),
        threads: threads.clone(),
        handle: None,
        text_index,
    };
    (service, status)
}

struct Parts {
    database: Database,
    data_dir: std::path::PathBuf,
    configuration: Arc<ConfigManager>,
    receiver: BulletinReceiver,
    status: Status,
    text_index: Option<Arc<TextIndexRuntime>>,
}

/// The service that runs the worker thread. It also owns the search database of the received text
/// (task 376): the writer of that database starts with it and stops after the worker, so that the
/// last bulletins are offered before the final flush.
pub struct BulletinService {
    parts: Option<Parts>,
    threads: ThreadManager,
    handle: Option<ThreadHandle>,
    text_index: Option<Arc<TextIndexRuntime>>,
}

impl BulletinService {
    /// The search database of the received text, for the text search API (task 378); `None`
    /// when its store did not open.
    #[must_use]
    pub fn text_index(&self) -> Option<swr_storage::text_index::TextIndex> {
        self.text_index
            .as_ref()
            .map(|runtime| runtime.index().clone())
    }
}

impl Service for BulletinService {
    fn name(&self) -> &'static str {
        "bulletins"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let mut parts = Some(
            self.parts
                .take()
                .ok_or_else(|| ServiceError::new("the bulletin retention is already started"))?,
        );
        if let Some(text_index) = &self.text_index {
            text_index.start();
        }
        let handle = self
            .threads
            .spawn(
                ThreadSpec::new("swr-bulletins", ThreadRole::LowPriority),
                move |stop| {
                    if let Some(parts) = parts.take() {
                        work(parts, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the bulletin retention: {error}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop();
            if handle.join_timeout(STOP_WAIT).is_none() {
                swr_logging::storage!(warn, "the bulletin retention did not stop in time");
            }
        }
        // After the worker: nothing offers records any more; the writer flushes and the search
        // database closes.
        if let Some(text_index) = &self.text_index {
            text_index.stop();
        }
    }
}

/// The body of the worker thread: opens the store and runs the loop.
fn work(parts: Parts, stop: &StopToken) {
    let Parts {
        database,
        data_dir,
        configuration,
        receiver,
        status,
        text_index,
    } = parts;
    let policy = policy_from(&configuration.snapshot().settings().storage);
    match BulletinStore::open(database, &data_dir, policy) {
        Ok(mut store) => {
            if let Some(text_index) = &text_index {
                store.set_text_index(text_index.index().clone());
            }
            let settings = || {
                let snapshot = configuration.snapshot();
                (
                    snapshot.revision().sequence(),
                    policy_from(&snapshot.settings().storage),
                )
            };
            run(&mut store, &receiver, &status, &settings, stop);
        }
        Err(error) => swr_logging::storage!(
            warn,
            %error,
            "the weather bulletins are not retained: the store did not open"
        ),
    }
}

/// Logs what the store removed since the last call: each removal on its own line (the replaced
/// ones, which are the routine of tier C, at debug level).
pub fn log_removals(removals: &[Removal]) {
    for removal in removals {
        if removal.reason == RemovalReason::Replaced {
            swr_logging::storage!(
                debug,
                tier = %removal.tier.letter(),
                class = %removal.class,
                bytes = removal.size,
                "a weather bulletin was replaced by a newer one"
            );
        } else {
            swr_logging::storage!(
                info,
                tier = %removal.tier.letter(),
                class = %removal.class,
                bytes = removal.size,
                reason = removal.reason.name(),
                "a weather bulletin was removed ({})",
                removal.reason.name()
            );
        }
    }
}

fn publish(store: &mut BulletinStore, receiver: &BulletinReceiver, status: &Status, running: bool) {
    let counters = store.stats_with_queue(receiver).clone();
    let inventory = store.inventory().unwrap_or_default();
    status.set(Snapshot {
        running,
        stats: counters,
        inventory,
        queued: receiver.len(),
    });
}

/// The worker loop: applies the settings when their revision changes, processes what the queue
/// holds, sweeps and enforces the budget at intervals, logs the removals and publishes the
/// statistics. Returns after a stop request, once the queue is empty.
pub fn run(
    store: &mut BulletinStore,
    receiver: &BulletinReceiver,
    status: &Status,
    settings: &dyn Fn() -> (u64, BulletinPolicy),
    stop: &StopToken,
) {
    let mut revision = None;
    let mut next_sweep = Instant::now();
    let mut next_publish = Instant::now();
    publish(store, receiver, status, true);
    loop {
        let (sequence, policy) = settings();
        if revision != Some(sequence) {
            revision = Some(sequence);
            if policy != *store.policy() {
                store.set_policy(policy);
            }
        }
        let handled = store.drain(receiver, BATCH, SystemTime::now());
        if Instant::now() >= next_sweep {
            let now = SystemTime::now();
            let _ = store.sweep(now);
            let _ = store.enforce_budget(now);
            next_sweep = Instant::now() + SWEEP;
        }
        log_removals(&store.take_removals());
        let stopping = stop.is_stopped();
        if handled > 0 || stopping || Instant::now() >= next_publish {
            next_publish = Instant::now() + PUBLISH;
            publish(store, receiver, status, !stopping);
        }
        if stopping && receiver.is_empty() {
            return;
        }
        if handled == 0 && !stopping {
            let _ = stop.wait_timeout(IDLE);
        }
    }
}

/// The monitor source of the statistics.
pub struct BulletinSource {
    status: Status,
}

impl BulletinSource {
    /// A source reading `status`.
    #[must_use]
    pub fn new(status: Status) -> Self {
        Self { status }
    }
}

fn tier_items(inventory: &[Inventory; 3], tier: Tier) -> u64 {
    match tier {
        Tier::A => inventory[0].items,
        Tier::B => inventory[1].items,
        Tier::C => inventory[2].items,
        Tier::D => 0,
    }
}

/// The readings of a snapshot (all unavailable while the worker is not running).
#[must_use]
pub fn readings(snapshot: &Snapshot) -> Vec<Reading> {
    if !snapshot.running {
        return NAMES.into_iter().map(Reading::unavailable).collect();
    }
    let s = &snapshot.stats;
    let count = |name, value: u64| Reading::measured(name, Value::Integer(value));
    let inv = &snapshot.inventory;
    let classes = s
        .classes
        .iter()
        .map(|(name, c)| format!("{name}={}/{}", c.received, c.stored))
        .collect::<Vec<_>>()
        .join(" ");
    let received: u64 = s.classes.values().map(|c| c.received).sum();
    vec![
        count(RECEIVED, received),
        count(STORED, inv.iter().map(|i| i.items).sum()),
        count(STORED_BYTES, inv.iter().map(|i| i.bytes).sum()),
        count(ALERTS_STORED, tier_items(inv, Tier::A)),
        count(FOLLOWED_STORED, tier_items(inv, Tier::B)),
        count(LATEST_STORED, tier_items(inv, Tier::C)),
        count(COUNTED_ONLY, s.tiers[Tier::D as usize].received),
        count(REPLACED, s.tiers.iter().map(|c| c.replaced).sum()),
        count(DUPLICATES, s.duplicates),
        count(OLDER, s.older),
        count(REMOVED, s.tiers.iter().map(|c| c.removed).sum()),
        count(BUDGET_REMOVALS, s.budget_removals),
        count(QUEUE_DROPPED, s.queue_dropped),
        count(QUEUED, u64::try_from(snapshot.queued).unwrap_or(u64::MAX)),
        count(FAILURES, s.failures),
        Reading::measured(CLASSES, Value::Text(classes)),
    ]
}

impl MeasurementSource for BulletinSource {
    fn id(&self) -> &'static str {
        "bulletins"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(RECEIVED, "bulletins", false).counter(),
            MeasurementSpec::new(STORED, "bulletins", false),
            MeasurementSpec::new(STORED_BYTES, "bytes", true),
            MeasurementSpec::new(ALERTS_STORED, "bulletins", false).counter(),
            MeasurementSpec::new(FOLLOWED_STORED, "bulletins", false).counter(),
            MeasurementSpec::new(LATEST_STORED, "bulletins", false).counter(),
            MeasurementSpec::new(COUNTED_ONLY, "bulletins", false).counter(),
            MeasurementSpec::new(REPLACED, "bulletins", false).counter(),
            MeasurementSpec::new(DUPLICATES, "bulletins", false).counter(),
            MeasurementSpec::new(OLDER, "bulletins", false).counter(),
            MeasurementSpec::new(REMOVED, "bulletins", false).counter(),
            MeasurementSpec::new(BUDGET_REMOVALS, "bulletins", false).counter(),
            MeasurementSpec::new(QUEUE_DROPPED, "bulletins", false).counter(),
            MeasurementSpec::new(QUEUED, "bulletins", false),
            MeasurementSpec::new(FAILURES, "bulletins", false).counter(),
            MeasurementSpec::new(CLASSES, "text", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(readings(&self.status.get()))
    }
}

#[cfg(test)]
mod tests;
