// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history recorder (task 226): every fast monitoring period it reads the
//! monitor snapshot and folds the numeric measurements whose name starts with a configured prefix
//! into the aggregate of the current UTC minute (minimum, maximum, sum, count, last value, and the
//! samples that were unavailable); at each minute boundary the finished minute is pushed into a
//! bounded queue (ten minutes, the oldest dropped and counted when it is full) and a writer thread
//! inserts it in one transaction through `swr-storage`. Once a day the writer deletes the minutes
//! older than `monitoring.qualityHistory.keepDays`.
//!
//! The recorder only reads the monitor through its public API (`snapshot`, `next_period`); it
//! never blocks sampling nor the reception path: a slow or failing disk makes minutes pile up in
//! the bounded queue and, beyond it, be dropped and counted (storage yields first,
//! `docs/architecture/data-flow.md`). The accumulators are allocated when a name first appears and
//! reused afterwards. This module is self-contained (the tests include it from `tests/`).

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Monitor, Reading, Snapshot, SourceFailure,
    Value,
};
use swr_storage::db::{Database, DbError};
use swr_storage::quality::{self, MinuteAggregate};

/// Finished minutes waiting for the writer; the oldest is dropped when the queue is full.
pub const QUEUE_CAPACITY: usize = 10;
/// How often the oldest minutes are deleted.
pub const PRUNE_INTERVAL: Duration = Duration::from_hours(24);
/// How long after the start the first deletion runs.
pub const FIRST_PRUNE_DELAY: Duration = Duration::from_mins(2);
/// The wait between two attempts to write a minute the database refused.
const RETRY_PAUSE: Duration = Duration::from_secs(5);
/// How long the writer waits for the queue before looking at the stop request and the clock.
const WRITER_WAIT: Duration = Duration::from_millis(250);
/// Longest wait of the sampler between two looks at the stop request.
const SAMPLER_SLICE: Duration = Duration::from_millis(500);

/// Rows written since the start (monitor measurement).
pub const ROWS_WRITTEN: &str = "quality_history.rows_written";
/// Minutes dropped because the queue was full (monitor measurement).
pub const DROPPED_MINUTES: &str = "quality_history.dropped_minutes";
/// Duration of the last write transaction, in milliseconds (monitor measurement).
pub const WRITE_MS: &str = "quality_history.write_ms";

/// The recorder settings in force, read at each period so a saved change applies at once.
pub type SettingsSource = Arc<dyn Fn() -> swr_config::QualityHistory + Send + Sync>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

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
    /// Minutes dropped because the queue was full.
    pub dropped_minutes: AtomicU64,
    /// Duration of the last write transaction, in milliseconds; [`Status::NO_WRITE`] before the
    /// first.
    pub write_ms: AtomicU64,
    /// Writes the database refused.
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
    fn row(&self, name: &str, minute: i64) -> MinuteAggregate {
        let has_values = self.count > 0;
        MinuteAggregate {
            name: name.to_owned(),
            minute,
            min: has_values.then_some(self.min),
            max: has_values.then_some(self.max),
            mean: has_values.then(|| self.sum / self.count as f64),
            last: self.last,
            samples: self.count,
            unavailable: self.unavailable,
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
    fn advance(&mut self, minute: i64) -> Option<Vec<MinuteAggregate>> {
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

    fn take(&mut self, minute: i64) -> Vec<MinuteAggregate> {
        let mut rows: Vec<MinuteAggregate> = self
            .entries
            .iter()
            .filter(|(_, entry)| !entry.is_empty())
            .map(|(name, entry)| entry.row(name, minute))
            .collect();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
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
    pub fn fold(&mut self, snapshot: &Snapshot, now: SystemTime) -> Option<Vec<MinuteAggregate>> {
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
    pub fn flush(&mut self) -> Vec<MinuteAggregate> {
        match self.minute.take() {
            Some(minute) => self.take(minute),
            None => Vec::new(),
        }
    }
}

// ---- the queue ---------------------------------------------------------------------------------

/// The bounded queue of finished minutes between the recorder and the writer.
#[derive(Debug)]
pub struct MinuteQueue {
    items: Mutex<VecDeque<Vec<MinuteAggregate>>>,
    ready: Condvar,
    capacity: usize,
    closed: AtomicBool,
    status: Arc<Status>,
}

impl MinuteQueue {
    /// A queue of `capacity` minutes that counts what it drops in `status`.
    #[must_use]
    pub fn new(capacity: usize, status: Arc<Status>) -> Self {
        Self {
            items: Mutex::new(VecDeque::with_capacity(capacity.max(1))),
            ready: Condvar::new(),
            capacity: capacity.max(1),
            closed: AtomicBool::new(false),
            status,
        }
    }

    /// Adds a finished minute; when the queue is full the oldest minute is dropped and counted.
    /// Never blocks. Returns whether a minute was dropped.
    pub fn push(&self, rows: Vec<MinuteAggregate>) -> bool {
        if rows.is_empty() {
            return false;
        }
        let mut dropped = false;
        {
            let mut items = lock(&self.items);
            if items.len() >= self.capacity {
                items.pop_front();
                self.status.dropped_minutes.fetch_add(1, Ordering::Relaxed);
                dropped = true;
            }
            items.push_back(rows);
        }
        self.ready.notify_one();
        dropped
    }

    /// Puts a minute the database refused back in front of the others, unless the queue is full
    /// (newer minutes win: storage yields).
    fn restore(&self, rows: Vec<MinuteAggregate>) {
        let mut items = lock(&self.items);
        if items.len() < self.capacity {
            items.push_front(rows);
        } else {
            self.status.dropped_minutes.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// The oldest minute, waiting up to `wait` for one.
    fn pop(&self, wait: Duration) -> Option<Vec<MinuteAggregate>> {
        let mut items = lock(&self.items);
        if items.is_empty() && !self.closed.load(Ordering::Acquire) {
            items = self
                .ready
                .wait_timeout(items, wait)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        items.pop_front()
    }

    /// How many minutes wait.
    #[cfg(test)]
    #[allow(dead_code)] // Used by tests/quality_history.rs, which includes this module.
    #[must_use]
    pub fn len(&self) -> usize {
        lock(&self.items).len()
    }

    /// Whether no minute waits.
    #[cfg(test)]
    #[allow(dead_code)] // Used by tests/quality_history.rs, which includes this module.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        lock(&self.items).is_empty()
    }

    /// No more minutes will be pushed: the writer ends when it has written what waits.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.ready.notify_all();
    }

    fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

// ---- the writer --------------------------------------------------------------------------------

/// Why a minute could not be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinkError {
    /// The store refused for now (busy, unavailable): the minute is kept for another attempt.
    Retry,
    /// The minute cannot be stored at all: it is dropped.
    Drop,
}

/// Where the writer stores the minutes: the database of the station; a fake in the tests.
pub trait Sink: Send + Sync + 'static {
    /// Stores the rows in one transaction.
    ///
    /// # Errors
    ///
    /// [`SinkError::Retry`] when the store may accept them later.
    fn write(&self, rows: Vec<MinuteAggregate>) -> Result<(), SinkError>;

    /// Deletes the minutes before `cutoff_minute`; returns how many rows.
    ///
    /// # Errors
    ///
    /// The store refused.
    fn prune(&self, cutoff_minute: i64) -> Result<u64, SinkError>;
}

/// The sink over the database of the station.
pub struct DatabaseSink {
    database: Database,
}

impl DatabaseSink {
    /// A sink that writes to `database`.
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

fn classify(error: &DbError) -> SinkError {
    match error {
        DbError::InvalidRequest(_) => SinkError::Drop,
        _ => SinkError::Retry,
    }
}

impl Sink for DatabaseSink {
    fn write(&self, rows: Vec<MinuteAggregate>) -> Result<(), SinkError> {
        quality::insert_minutes_blocking(&self.database, rows)
            .map(|_| ())
            .map_err(|error| classify(&error))
    }

    fn prune(&self, cutoff_minute: i64) -> Result<u64, SinkError> {
        quality::delete_before_blocking(&self.database, cutoff_minute)
            .map_err(|error| classify(&error))
    }
}

/// When the writer deletes the old minutes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Schedule {
    /// How long after the start the first deletion runs.
    pub first_prune: Duration,
    /// How often it runs afterwards.
    pub prune_interval: Duration,
    /// The wait before another attempt to write a minute the store refused.
    pub retry_pause: Duration,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            first_prune: FIRST_PRUNE_DELAY,
            prune_interval: PRUNE_INTERVAL,
            retry_pause: RETRY_PAUSE,
        }
    }
}

/// Writes the minutes of `queue` to `sink` until the queue is closed and empty, or `stop` is
/// requested and nothing waits; deletes the old minutes once a day.
pub fn run_writer(
    queue: &MinuteQueue,
    sink: &dyn Sink,
    status: &Status,
    settings: &SettingsSource,
    schedule: Schedule,
    stop: &StopToken,
) {
    let mut next_prune = Instant::now() + schedule.first_prune;
    loop {
        match queue.pop(WRITER_WAIT) {
            Some(rows) => {
                let count = u64::try_from(rows.len()).unwrap_or(u64::MAX);
                let started = Instant::now();
                match sink.write(rows.clone()) {
                    Ok(()) => {
                        status.rows_written.fetch_add(count, Ordering::Relaxed);
                        status.write_ms.store(
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX - 1),
                            Ordering::Relaxed,
                        );
                    }
                    Err(SinkError::Drop) => {
                        status.dropped_minutes.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(SinkError::Retry) => {
                        let before = status.failed_writes.fetch_add(1, Ordering::Relaxed);
                        // The first failure and then one in a hundred: a database that is down
                        // would flood the log.
                        if before.is_multiple_of(100) {
                            swr_logging::storage!(
                                warn,
                                "the reception quality history could not be written; \
                                 the minutes wait in a bounded queue and the oldest are dropped"
                            );
                        }
                        queue.restore(rows);
                        if stop.wait_timeout(schedule.retry_pause) {
                            return;
                        }
                    }
                }
            }
            None => {
                if queue.is_closed() || stop.is_stopped() {
                    return;
                }
            }
        }
        if Instant::now() >= next_prune {
            next_prune = Instant::now() + schedule.prune_interval;
            prune(sink, &settings());
        }
    }
}

fn prune(sink: &dyn Sink, settings: &swr_config::QualityHistory) {
    let cutoff = minute_of(SystemTime::now()) - i64::from(settings.keep_days) * 24 * 60;
    match sink.prune(cutoff) {
        Ok(0) | Err(_) => {}
        Ok(rows) => swr_logging::storage!(
            info,
            rows,
            "the reception quality history deleted the minutes older than {} days",
            settings.keep_days
        ),
    }
}

// ---- the recorder ------------------------------------------------------------------------------

/// The sampling side: folds snapshots, pushes the finished minutes.
pub struct Recorder {
    folder: Folder,
    queue: Arc<MinuteQueue>,
    settings: SettingsSource,
    enabled: bool,
}

impl Recorder {
    /// A recorder that pushes into `queue`.
    #[must_use]
    pub fn new(queue: Arc<MinuteQueue>, settings: SettingsSource) -> Self {
        let current = settings();
        Self {
            enabled: current.enabled,
            folder: Folder::new(current.prefixes),
            queue,
            settings,
        }
    }

    /// One monitoring period: takes the settings in force, folds `snapshot` (when the history is
    /// enabled) and pushes the minute that finished. Turning the history off pushes the minute in
    /// progress at once.
    pub fn step(&mut self, snapshot: &Snapshot, now: SystemTime) {
        let current = (self.settings)();
        self.folder.set_prefixes(&current.prefixes);
        if self.enabled && !current.enabled {
            self.queue.push(self.folder.flush());
        }
        self.enabled = current.enabled;
        if !self.enabled {
            return;
        }
        if let Some(rows) = self.folder.fold(snapshot, now) {
            self.queue.push(rows);
        }
    }

    /// The application stops: the minute in progress is pushed and the queue closed.
    pub fn finish(&mut self) {
        self.queue.push(self.folder.flush());
        self.queue.close();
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
    queue: Arc<MinuteQueue>,
}

struct Parts {
    monitor: Monitor,
    recorder: Recorder,
    sink: Arc<dyn Sink>,
    status: Arc<Status>,
    settings: SettingsSource,
}

impl QualityHistoryService {
    /// A recorder over `monitor` that writes to `sink` with the settings of `settings`; the
    /// counters are those of `status`.
    #[must_use]
    pub fn new(
        monitor: Monitor,
        sink: Arc<dyn Sink>,
        settings: SettingsSource,
        status: Arc<Status>,
        threads: &ThreadManager,
    ) -> Self {
        let queue = Arc::new(MinuteQueue::new(QUEUE_CAPACITY, Arc::clone(&status)));
        Self {
            parts: Some(Parts {
                monitor,
                recorder: Recorder::new(Arc::clone(&queue), Arc::clone(&settings)),
                sink,
                status,
                settings,
            }),
            threads: threads.clone(),
            handles: Vec::new(),
            queue,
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
            sink,
            status,
            settings,
        } = self
            .parts
            .take()
            .ok_or_else(|| ServiceError::new("the quality history is already started"))?;
        let queue = Arc::clone(&self.queue);
        let writer = self
            .threads
            .spawn(
                ThreadSpec::new("swr-quality-wr", ThreadRole::LowPriority),
                move |stop| {
                    run_writer(
                        &queue,
                        sink.as_ref(),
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
        // The sampler first: it pushes the minute in progress and closes the queue; then the
        // writer, which writes what waits.
        let mut handles = std::mem::take(&mut self.handles).into_iter();
        let writer = handles.next();
        if let Some(sampler) = handles.next() {
            sampler.stop();
            if sampler.join_timeout(Duration::from_secs(5)).is_none() {
                swr_logging::storage!(warn, "the quality history recorder did not stop in time");
            }
        }
        self.queue.close();
        if let Some(writer) = writer {
            writer.stop();
            if writer.join_timeout(Duration::from_secs(10)).is_none() {
                swr_logging::storage!(warn, "the quality history writer did not stop in time");
            }
        }
    }
}
