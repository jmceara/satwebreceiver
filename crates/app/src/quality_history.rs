// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history recorder (tasks 226 and 423): every fast monitoring period it
//! reads the monitor snapshot and folds the numeric measurements whose name starts with a
//! configured prefix into the aggregate of the current UTC minute (minimum, maximum, sum, count,
//! last value, and the samples that were unavailable); at each minute boundary the finished
//! minute goes to the quality store of `swr-monitor`, in RAM. A writer thread writes what waits
//! there only after `monitoring.metricsHistory.flushMinutes` and at an orderly stop, and once a
//! day deletes what is older than `monitoring.qualityHistory.keepDays`.
//!
//! The recorder only reads the monitor through its public API (`snapshot`, `next_period`); it
//! never blocks sampling nor the reception path: with a disk that refuses, the minutes stay in
//! RAM up to a bound and beyond it the oldest are dropped and counted (storage yields first,
//! `docs/architecture/data-flow.md`). The accumulators are allocated when a name first appears and
//! reused afterwards. This module is self-contained (the tests include it from `tests/`).

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Monitor, QualityMinute, QualityPoint,
    QualityStore, Reading, Snapshot, SourceFailure, Value,
};

/// How often the oldest minutes are deleted.
pub const PRUNE_INTERVAL: Duration = Duration::from_hours(24);
/// How long after the start the first deletion runs.
pub const FIRST_PRUNE_DELAY: Duration = Duration::from_mins(2);
/// How long the writer waits before looking at the clock again; a stop request ends the wait.
const WRITER_WAIT: Duration = Duration::from_secs(1);
/// Longest wait of the sampler between two looks at the stop request.
const SAMPLER_SLICE: Duration = Duration::from_millis(500);

/// Rows written since the start (monitor measurement).
pub const ROWS_WRITTEN: &str = "quality_history.rows_written";
/// Minutes dropped because too many waited for the disk (monitor measurement).
pub const DROPPED_MINUTES: &str = "quality_history.dropped_minutes";
/// Duration of the last write to the disk, in milliseconds (monitor measurement).
pub const WRITE_MS: &str = "quality_history.write_ms";

/// The recorder settings in force.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecorderSettings {
    /// `monitoring.qualityHistory`.
    pub history: swr_config::QualityHistory,
    /// Time between two writes to the disk (`monitoring.metricsHistory.flushMinutes`).
    pub flush_interval: Duration,
}

/// Where the settings come from, read at each period so a saved change applies at once.
pub type SettingsSource = Arc<dyn Fn() -> RecorderSettings + Send + Sync>;

/// Whole minutes since the Unix epoch of a time (UTC); times before the epoch are minute 0.
#[must_use]
pub fn minute_of(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |after| {
        i64::try_from(after.as_secs() / 60).unwrap_or(i64::MAX)
    })
}

// ---- the counters ------------------------------------------------------------------------------

/// What the recorder counted; read by the monitor source and the tests.
#[derive(Debug)]
pub struct Status {
    /// Rows written since the start.
    pub rows_written: AtomicU64,
    /// Minutes dropped because too many waited for the disk.
    pub dropped_minutes: AtomicU64,
    /// Duration of the last write to the disk, in milliseconds; [`Status::NO_WRITE`] before the
    /// first.
    pub write_ms: AtomicU64,
    /// Writes the disk refused.
    pub failed_writes: AtomicU64,
}

impl Status {
    /// The value of `write_ms` before any write.
    pub const NO_WRITE: u64 = u64::MAX;
}

impl Default for Status {
    fn default() -> Self {
        Self {
            rows_written: AtomicU64::new(0),
            dropped_minutes: AtomicU64::new(0),
            write_ms: AtomicU64::new(Self::NO_WRITE),
            failed_writes: AtomicU64::new(0),
        }
    }
}

/// The counters of the recorder as monitor measurements (`quality_history.*`).
pub struct QualityHistorySource {
    status: Arc<Status>,
}

impl QualityHistorySource {
    /// A source over the counters of a recorder.
    #[must_use]
    pub fn new(status: Arc<Status>) -> Self {
        Self { status }
    }
}

impl MeasurementSource for QualityHistorySource {
    fn id(&self) -> &'static str {
        "quality_history"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(ROWS_WRITTEN, "rows", true).counter(),
            MeasurementSpec::new(DROPPED_MINUTES, "minutes", true).counter(),
            MeasurementSpec::new(WRITE_MS, "ms", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let write = self.status.write_ms.load(Ordering::Relaxed);
        Ok(vec![
            Reading::measured(
                ROWS_WRITTEN,
                Value::Integer(self.status.rows_written.load(Ordering::Relaxed)),
            ),
            Reading::measured(
                DROPPED_MINUTES,
                Value::Integer(self.status.dropped_minutes.load(Ordering::Relaxed)),
            ),
            if write == Status::NO_WRITE {
                Reading::unavailable(WRITE_MS)
            } else {
                Reading::measured(WRITE_MS, Value::Integer(write))
            },
        ])
    }
}

// ---- the folding -------------------------------------------------------------------------------

/// The aggregate of one measurement in the current minute. Allocated when the name first appears,
/// reset (not freed) at each minute boundary.
#[derive(Debug)]
struct Accumulator {
    count: u64,
    unavailable: u64,
    min: f64,
    max: f64,
    sum: f64,
    last: Option<f64>,
    /// The sample of the monitor folded last: the same sample is never folded twice (a
    /// measurement of a slower group does not change at every fast period).
    seen: Option<SystemTime>,
}

impl Accumulator {
    fn new() -> Self {
        Self {
            count: 0,
            unavailable: 0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
            sum: 0.0,
            last: None,
            seen: None,
        }
    }

    fn reset(&mut self) {
        self.count = 0;
        self.unavailable = 0;
        self.min = f64::INFINITY;
        self.max = f64::NEG_INFINITY;
        self.sum = 0.0;
        self.last = None;
    }

    fn add(&mut self, value: f64) {
        self.count += 1;
        self.min = self.min.min(value);
        self.max = self.max.max(value);
        self.sum += value;
        self.last = Some(value);
    }

    fn is_empty(&self) -> bool {
        self.count == 0 && self.unavailable == 0
    }

    #[allow(clippy::cast_precision_loss)] // counts far below 2^52
    fn row(&self, name: &'static str, minute: i64) -> QualityMinute {
        let has_values = self.count > 0;
        QualityMinute {
            name,
            point: QualityPoint {
                minute,
                min: has_values.then_some(self.min),
                max: has_values.then_some(self.max),
                mean: has_values.then(|| self.sum / self.count as f64),
                last: self.last,
                samples: self.count,
                unavailable: self.unavailable,
            },
        }
    }
}

/// Folds the snapshots of the monitor into per-minute aggregates.
#[derive(Debug, Default)]
pub struct Folder {
    prefixes: Vec<String>,
    minute: Option<i64>,
    entries: HashMap<&'static str, Accumulator>,
}

impl Folder {
    /// A folder that keeps the measurements whose name starts with one of `prefixes`.
    #[must_use]
    pub fn new(prefixes: Vec<String>) -> Self {
        Self {
            prefixes,
            minute: None,
            entries: HashMap::new(),
        }
    }

    /// The prefixes in force.
    #[cfg(test)]
    #[allow(dead_code)] // Used by tests/quality_history.rs, which includes this module.
    #[must_use]
    pub fn prefixes(&self) -> &[String] {
        &self.prefixes
    }

    /// Replaces the prefixes; the minute in progress keeps what it folded.
    pub fn set_prefixes(&mut self, prefixes: &[String]) {
        if self.prefixes != prefixes {
            self.prefixes = prefixes.to_vec();
        }
    }

    fn wanted(&self, name: &str) -> bool {
        self.prefixes
            .iter()
            .any(|prefix| name.starts_with(prefix.as_str()))
    }

    /// The finished minute, all names, when `minute` is not the one in progress; the folder then
    /// starts `minute`.
    fn advance(&mut self, minute: i64) -> Option<Vec<QualityMinute>> {
        match self.minute {
            Some(current) if current == minute => None,
            Some(current) => {
                let rows = self.take(current);
                self.minute = Some(minute);
                Some(rows)
            }
            None => {
                self.minute = Some(minute);
                None
            }
        }
    }

    fn take(&mut self, minute: i64) -> Vec<QualityMinute> {
        let mut rows: Vec<QualityMinute> = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.is_empty())
            .map(|(name, entry)| entry.row(name, minute))
            .collect();
        rows.sort_unstable_by_key(|row| row.name);
        for entry in self.entries.values_mut() {
            entry.reset();
        }
        rows
    }

    /// Folds `snapshot` into the minute of `now`. Returns the minute that finished when `now` is
    /// in a later minute than the one in progress (the snapshot then belongs to the new one).
    /// A numeric value is folded; a flag (published as the integer 0 or 1) is a number like any
    /// other; an unavailable value increments `unavailable` and is not folded; a text is
    /// ignored; a sample already folded is not folded again.
    pub fn fold(&mut self, snapshot: &Snapshot, now: SystemTime) -> Option<Vec<QualityMinute>> {
        let finished = self.advance(minute_of(now));
        for measurement in &snapshot.measurements {
            let Some(sampled_at) = measurement.sampled_at else {
                continue;
            };
            if !self.wanted(measurement.name) {
                continue;
            }
            let value = match &measurement.value {
                Some(value) => match value.as_f64() {
                    Some(number) if number.is_finite() => Some(number),
                    // A text, or a number that is not finite: not a measurement of this history.
                    _ => continue,
                },
                None => None,
            };
            let entry = self
                .entries
                .entry(measurement.name)
                .or_insert_with(Accumulator::new);
            if entry.seen == Some(sampled_at) {
                continue;
            }
            entry.seen = Some(sampled_at);
            match value {
                Some(number) => entry.add(number),
                None => entry.unavailable += 1,
            }
        }
        finished
    }

    /// The minute in progress, as it is now (the application stops, or the history is turned
    /// off); the folder starts again at the next [`Folder::fold`].
    pub fn flush(&mut self) -> Vec<QualityMinute> {
        match self.minute.take() {
            Some(minute) => self.take(minute),
            None => Vec::new(),
        }
    }
}

// ---- the writer --------------------------------------------------------------------------------

/// The rows of the history of task 226 that are still in the database: nothing is added to them,
/// the resources serve them until they expire. Returns how many rows were deleted.
pub type PruneOldRows = Box<dyn Fn(i64) -> u64 + Send>;

/// When the writer deletes the old minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// How long after the start the first deletion runs.
    pub first_prune: Duration,
    /// How often it runs afterwards.
    pub prune_interval: Duration,
    /// How often the writer looks at the clock.
    pub wait: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            first_prune: FIRST_PRUNE_DELAY,
            prune_interval: PRUNE_INTERVAL,
            wait: WRITER_WAIT,
        }
    }
}

/// Writes what waits in `store` and counts it.
pub fn flush(store: &QualityStore, status: &Status) {
    if store.pending_minutes() == 0 {
        return;
    }
    let started = Instant::now();
    match store.flush() {
        Ok(rows) => {
            status.rows_written.fetch_add(rows, Ordering::Relaxed);
            status.write_ms.store(
                u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX - 1),
                Ordering::Relaxed,
            );
        }
        Err(error) => {
            status.failed_writes.fetch_add(1, Ordering::Relaxed);
            swr_logging::storage!(
                warn,
                "the reception quality history could not be written ({}); the minutes stay in \
                 memory until the next write",
                error.kind()
            );
        }
    }
}

/// Writes the minutes of `store` each time the interval of the settings passes, and when `stop`
/// is requested; deletes the old minutes once a day.
pub fn run_writer(
    store: &QualityStore,
    prune_old_rows: &PruneOldRows,
    status: &Status,
    settings: &SettingsSource,
    schedule: Schedule,
    stop: &StopToken,
) {
    store.open(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |after| after.as_secs()),
    );
    let mut next_prune = Instant::now() + schedule.first_prune;
    let mut last_write = Instant::now();
    while !stop.wait_timeout(schedule.wait) && !stop.is_stopped() {
        if last_write.elapsed() >= settings().flush_interval {
            last_write = Instant::now();
            flush(store, status);
        }
        if Instant::now() >= next_prune {
            next_prune = Instant::now() + schedule.prune_interval;
            let keep_days = settings().history.keep_days;
            let cutoff = minute_of(SystemTime::now()) - i64::from(keep_days) * 24 * 60;
            let files = store.prune(cutoff);
            let rows = prune_old_rows(cutoff);
            if files > 0 || rows > 0 {
                swr_logging::storage!(
                    info,
                    files,
                    rows,
                    "the reception quality history deleted the minutes older than {keep_days} days"
                );
            }
        }
    }
    flush(store, status);
}

// ---- the recorder ------------------------------------------------------------------------------

/// The sampling side: folds snapshots, gives the finished minutes to the store.
pub struct Recorder {
    folder: Folder,
    store: QualityStore,
    status: Arc<Status>,
    settings: SettingsSource,
    enabled: bool,
}

impl Recorder {
    /// A recorder that pushes into `store` and counts in `status` what the store drops.
    #[must_use]
    pub fn new(store: QualityStore, status: Arc<Status>, settings: SettingsSource) -> Self {
        let current = settings().history;
        Self {
            enabled: current.enabled,
            folder: Folder::new(current.prefixes),
            store,
            status,
            settings,
        }
    }

    fn push(&self, rows: Vec<QualityMinute>) {
        let dropped = self.store.push(rows);
        if dropped > 0 {
            self.status
                .dropped_minutes
                .fetch_add(dropped as u64, Ordering::Relaxed);
        }
    }

    /// One monitoring period: takes the settings in force, folds `snapshot` (when the history is
    /// enabled) and pushes the minute that finished. Turning the history off pushes the minute in
    /// progress at once.
    pub fn step(&mut self, snapshot: &Snapshot, now: SystemTime) {
        let current = (self.settings)().history;
        self.folder.set_prefixes(&current.prefixes);
        if self.enabled && !current.enabled {
            let rows = self.folder.flush();
            self.push(rows);
        }
        self.enabled = current.enabled;
        if !self.enabled {
            return;
        }
        if let Some(rows) = self.folder.fold(snapshot, now) {
            self.push(rows);
        }
    }

    /// The application stops: the minute in progress is pushed.
    pub fn finish(&mut self) {
        let rows = self.folder.flush();
        self.push(rows);
    }
}

fn run_sampler(monitor: &Monitor, recorder: &mut Recorder, stop: &StopToken) {
    loop {
        recorder.step(&monitor.snapshot(), SystemTime::now());
        // The period of the fast group, in slices, so a stop request is seen at once.
        let deadline = Instant::now() + monitor.next_period(IntervalGroup::Fast);
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            if stop.wait_timeout(left.min(SAMPLER_SLICE)) || stop.is_stopped() {
                recorder.finish();
                return;
            }
        }
    }
}

/// The service: a recorder thread and a writer thread, both of lowered priority.
pub struct QualityHistoryService {
    parts: Option<Parts>,
    threads: ThreadManager,
    handles: Vec<ThreadHandle>,
    store: QualityStore,
    status: Arc<Status>,
}

struct Parts {
    monitor: Monitor,
    recorder: Recorder,
    prune_old_rows: PruneOldRows,
    settings: SettingsSource,
}

impl QualityHistoryService {
    /// A recorder over `monitor` that keeps the minutes in `store` with the settings of
    /// `settings`; the counters are those of `status`.
    #[must_use]
    pub fn new(
        monitor: Monitor,
        store: QualityStore,
        prune_old_rows: PruneOldRows,
        settings: SettingsSource,
        status: Arc<Status>,
        threads: &ThreadManager,
    ) -> Self {
        Self {
            parts: Some(Parts {
                monitor,
                recorder: Recorder::new(store.clone(), Arc::clone(&status), Arc::clone(&settings)),
                prune_old_rows,
                settings,
            }),
            threads: threads.clone(),
            handles: Vec::new(),
            store,
            status,
        }
    }
}

impl Service for QualityHistoryService {
    fn name(&self) -> &'static str {
        "quality-history"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let Parts {
            monitor,
            recorder,
            prune_old_rows,
            settings,
        } = self
            .parts
            .take()
            .ok_or_else(|| ServiceError::new("the quality history is already started"))?;
        let (store, status) = (self.store.clone(), Arc::clone(&self.status));
        let writer = self
            .threads
            .spawn(
                ThreadSpec::new("swr-quality-wr", ThreadRole::LowPriority),
                move |stop| {
                    run_writer(
                        &store,
                        &prune_old_rows,
                        &status,
                        &settings,
                        Schedule::default(),
                        stop,
                    );
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the quality history writer: {error}")))?;
        self.handles.push(writer);
        let mut sampler = Some((monitor, recorder));
        let sampler = self
            .threads
            .spawn(
                ThreadSpec::new("swr-quality", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((monitor, mut recorder)) = sampler.take() {
                        run_sampler(&monitor, &mut recorder, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the quality history: {error}")))?;
        self.handles.push(sampler);
        Ok(())
    }

    fn stop(&mut self) {
        // The sampler first: it pushes the minute in progress; then the writer, which writes what
        // waits.
        let mut handles = std::mem::take(&mut self.handles).into_iter();
        let writer = handles.next();
        if let Some(sampler) = handles.next() {
            sampler.stop();
            if sampler.join_timeout(Duration::from_secs(5)).is_none() {
                swr_logging::storage!(warn, "the quality history recorder did not stop in time");
            }
        }
        if let Some(writer) = writer {
            writer.stop();
            if writer.join_timeout(Duration::from_secs(10)).is_none() {
                swr_logging::storage!(warn, "the quality history writer did not stop in time");
                return;
            }
        }
        // The writer may have ended before the sampler pushed its last minute (every thread is
        // asked to stop at once).
        flush(&self.store, &self.status);
    }
}
