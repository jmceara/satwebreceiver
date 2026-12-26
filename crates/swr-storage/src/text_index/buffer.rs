// SPDX-License-Identifier: GPL-3.0-or-later

//! The memory buffer, the writer and the queries of the text index (task 376).
//!
//! A record enters a bounded queue under a lock held for a constant time ([`TextIndex::push_bulletin`]);
//! when the queue is full the **oldest** record is dropped and counted. The writer ([`TextIndex::tick`],
//! run by a thread started with [`TextIndex::spawn_writer`]) takes the whole queue out under the lock
//! and writes it in one transaction outside it, so the push is never held up by the disk. The batch
//! stays visible to queries while it is written (`in_flight`) and returns to the queue when the write
//! fails.
//!
//! **Queries see both sides without duplicates.** Identifiers grow in arrival order and records leave
//! the buffer oldest first, so the buffer always holds a suffix of the identifiers. A query takes a
//! snapshot of the buffer (cheap: `Arc` clones), reads the database for identifiers below the first
//! one of the snapshot, and merges: a record that was flushed in between is read once, from the
//! snapshot.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::{StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec};

use super::fields::{BulletinRecord, DcsRecord, FieldValue, TextContent, TextRecord, TextSource};
use super::{IndexConfig, Plan, StoreStats, TextError, TextQuery, TextRow, TextStore, WriteBatch};

/// A monotonic clock in milliseconds; tests replace it.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The clock of the process.
#[must_use]
pub fn real_clock() -> Clock {
    let start = std::time::Instant::now();
    Arc::new(move || u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX))
}

/// Something worth a log line, once per episode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexEvent {
    /// A flush failed; the batch stays in the buffer. Raised once until a flush succeeds.
    FlushFailed(String),
    /// A flush succeeded after a failure.
    FlushRecovered,
    /// The buffer is full and drops its oldest records. Raised once until a flush succeeds.
    Dropping,
}

/// Receives the events; it must not block.
pub type EventSink = Arc<dyn Fn(&IndexEvent) + Send + Sync>;

/// What a push did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// Taken; `dropped` older records left to make room.
    Accepted {
        /// Records dropped by this push.
        dropped: u32,
    },
    /// The index is switched off.
    Disabled,
    /// The buffer is full of records being written and the new one did not fit: it is dropped
    /// (counted).
    Rejected,
}

/// What a flush did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FlushReport {
    /// Nothing waited.
    Idle,
    /// Written in one transaction.
    Written {
        /// Records written.
        records: u64,
        /// Records ignored as already present.
        duplicates: u64,
    },
    /// The write failed; everything stays in the buffer.
    Failed(String),
}

/// The state of the index for the monitoring status.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexStatus {
    /// Whether the index takes records.
    pub enabled: bool,
    /// Records in the buffer (waiting or being written).
    pub buffered_records: u64,
    /// Memory of the buffer, in octets.
    pub buffered_bytes: u64,
    /// Records pushed.
    pub pushed: u64,
    /// Records written to the database.
    pub flushed: u64,
    /// Records dropped (the oldest of a full buffer, or a rejected one).
    pub dropped: u64,
    /// Transactions written.
    pub flushes: u64,
    /// Flushes that failed.
    pub flush_failures: u64,
    /// Records ignored because the bulletin was already in the database.
    pub duplicates: u64,
    /// Rows removed by the retention.
    pub retention_deleted: u64,
    /// Queries answered (task 378); the text of a query is never recorded, only how many.
    pub queries: u64,
    /// Queries cancelled at their deadline.
    pub query_timeouts: u64,
    /// Time of the last successful flush (milliseconds since the epoch).
    pub last_flush_unix_ms: Option<i64>,
    /// Duration of the last successful flush, milliseconds.
    pub last_flush_ms: u64,
    /// The last error, kept until a flush succeeds.
    pub last_error: Option<String>,
    /// Rows and size of the database as of the last refresh.
    pub store: StoreStats,
}

/// The longest wait between two failed flushes.
const RETRY_CAP_MS: u64 = 30_000;
/// The most file operations kept for the next flush.
const MAX_PENDING_FILE_OPS: usize = 50_000;
/// How often the writer thread looks at the buffer.
const POLL: Duration = Duration::from_millis(500);
/// How often the retention runs.
const RETENTION_EVERY_MS: u64 = 600_000;
/// How often the statistics of the database are read.
const STATS_EVERY_MS: u64 = 60_000;
/// Rows deleted by one retention statement.
const RETENTION_BATCH: u32 = 2_000;
/// Statements of one retention run, at most (it continues at the next run).
const RETENTION_ROUNDS: u32 = 25;
const DAY_MS: i64 = 86_400_000;

struct Entry {
    record: Arc<TextRecord>,
    bytes: usize,
    /// Arrival time on the injected clock.
    arrived: u64,
}

struct State {
    config: IndexConfig,
    queue: VecDeque<Entry>,
    queue_bytes: usize,
    in_flight: Vec<Entry>,
    in_flight_bytes: usize,
    next_id: i64,
    detach: Vec<String>,
    delete: Vec<String>,
    /// When the oldest pending file operation was queued.
    ops_since: Option<u64>,
    next_attempt: u64,
    next_retention: u64,
    next_stats: u64,
    stats: StoreStats,
    last_flush_unix_ms: Option<i64>,
    last_flush_ms: u64,
    last_error: Option<String>,
    failing: bool,
    dropping: bool,
}

#[derive(Default)]
struct Counters {
    pushed: AtomicU64,
    flushed: AtomicU64,
    dropped: AtomicU64,
    flushes: AtomicU64,
    flush_failures: AtomicU64,
    duplicates: AtomicU64,
    retention_deleted: AtomicU64,
    queries: AtomicU64,
    query_timeouts: AtomicU64,
}

struct Shared {
    store: Arc<dyn TextStore>,
    clock: Clock,
    state: Mutex<State>,
    counters: Counters,
    events: Option<EventSink>,
    /// One flush at a time.
    flush_gate: Mutex<()>,
}

/// The text index: the buffer in memory, the writer and the queries. Clones share it.
#[derive(Clone)]
pub struct TextIndex {
    shared: Arc<Shared>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn unix_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

impl State {
    fn total_records(&self) -> usize {
        self.queue.len() + self.in_flight.len()
    }

    fn total_bytes(&self) -> usize {
        self.queue_bytes + self.in_flight_bytes
    }

    /// Drops the oldest queued records until `extra_records` and `extra_bytes` fit; returns how
    /// many went and whether the room could be made (it cannot when the queue is empty and what
    /// is being written takes all the room).
    fn make_room(&mut self, extra_records: usize, extra_bytes: usize) -> (u32, bool) {
        let mut dropped = 0;
        while self.total_records() + extra_records > self.config.buffer_records
            || self.total_bytes() + extra_bytes > self.config.buffer_bytes
        {
            match self.queue.pop_front() {
                Some(old) => {
                    self.queue_bytes -= old.bytes;
                    dropped += 1;
                }
                None => return (dropped, false),
            }
        }
        (dropped, true)
    }
}

impl TextIndex {
    /// An index over `store`.
    ///
    /// # Errors
    ///
    /// The store error while reading the last identifier.
    pub fn new(
        store: Arc<dyn TextStore>,
        config: IndexConfig,
        clock: Clock,
        events: Option<EventSink>,
    ) -> Result<Self, TextError> {
        let next_id = store.last_id()?.saturating_add(1);
        let now = clock();
        let config = config.clamped();
        let state = State {
            config,
            queue: VecDeque::new(),
            queue_bytes: 0,
            in_flight: Vec::new(),
            in_flight_bytes: 0,
            next_id,
            detach: Vec::new(),
            delete: Vec::new(),
            ops_since: None,
            next_attempt: 0,
            next_retention: now + RETENTION_EVERY_MS,
            next_stats: 0,
            stats: StoreStats::default(),
            last_flush_unix_ms: None,
            last_flush_ms: 0,
            last_error: None,
            failing: false,
            dropping: false,
        };
        Ok(Self {
            shared: Arc::new(Shared {
                store,
                clock,
                state: Mutex::new(state),
                counters: Counters::default(),
                events,
                flush_gate: Mutex::new(()),
            }),
        })
    }

    /// The settings in force.
    #[must_use]
    pub fn config(&self) -> IndexConfig {
        lock(&self.shared.state).config.clone()
    }

    /// Applies new settings: the interval, the batch, the days and the cap apply from the next
    /// tick; a smaller buffer is enforced by the next push.
    pub fn set_config(&self, config: IndexConfig) {
        lock(&self.shared.state).config = config.clamped();
    }

    fn emit(&self, event: &IndexEvent) {
        if let Some(sink) = &self.shared.events {
            sink(event);
        }
    }

    /// Takes a bulletin: never waits for the database. The record is built here (the text is
    /// cleaned and cut at the cap) before the lock is taken.
    #[allow(clippy::must_use_candidate)]
    pub fn push_bulletin(&self, record: BulletinRecord, bytes: &[u8]) -> PushOutcome {
        let (enabled, cap) = {
            let state = lock(&self.shared.state);
            (state.config.enabled, state.config.text_cap_bytes)
        };
        if !enabled {
            return PushOutcome::Disabled;
        }
        self.push_record(TextRecord::bulletin(record, bytes, cap))
    }

    /// Takes a DCS message (task 377): never waits for the database.
    #[allow(clippy::must_use_candidate)]
    pub fn push_dcs(&self, record: DcsRecord) -> PushOutcome {
        let (enabled, cap) = {
            let state = lock(&self.shared.state);
            (state.config.enabled, state.config.text_cap_bytes)
        };
        if !enabled {
            return PushOutcome::Disabled;
        }
        self.push_record(TextRecord::dcs(record, cap))
    }

    fn push_record(&self, mut record: TextRecord) -> PushOutcome {
        let bytes = record.memory_bytes();
        let now = (self.shared.clock)();
        let counters = &self.shared.counters;
        counters.pushed.fetch_add(1, Ordering::Relaxed);
        let (outcome, first_drop) = {
            let mut state = lock(&self.shared.state);
            let (dropped, fits) = state.make_room(1, bytes);
            if dropped > 0 {
                counters
                    .dropped
                    .fetch_add(u64::from(dropped), Ordering::Relaxed);
            }
            let first_drop = (dropped > 0 || !fits) && !state.dropping;
            if first_drop {
                state.dropping = true;
            }
            if fits {
                record.id = state.next_id;
                state.next_id += 1;
                state.queue.push_back(Entry {
                    record: Arc::new(record),
                    bytes,
                    arrived: now,
                });
                state.queue_bytes += bytes;
                (PushOutcome::Accepted { dropped }, first_drop)
            } else {
                counters.dropped.fetch_add(1, Ordering::Relaxed);
                (PushOutcome::Rejected, first_drop)
            }
        };
        if first_drop {
            self.emit(&IndexEvent::Dropping);
        }
        outcome
    }

    /// Tells the index that the stored bulletin files `ids` (their SHA-256 names) are gone: the
    /// rows lose the reference (the text stays), or go with the file when the days follow the
    /// retention tiers. Buffered rows are changed at once, rows already written at the next flush.
    pub fn release_files(&self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let now = (self.shared.clock)();
        let set: HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut state = lock(&self.shared.state);
        let delete_rows = state.config.bulletin_days == 0;
        let mut kept = VecDeque::with_capacity(state.queue.len());
        let mut bytes = 0;
        for entry in std::mem::take(&mut state.queue) {
            let named = match &entry.record.content {
                TextContent::Bulletin(b) => b.file_id.as_deref().is_some_and(|id| set.contains(id)),
                TextContent::Dcs(_) => false,
            };
            if !named {
                bytes += entry.bytes;
                kept.push_back(entry);
            } else if !delete_rows {
                let mut record = (*entry.record).clone();
                if let TextContent::Bulletin(b) = &mut record.content {
                    b.file_id = None;
                }
                let size = record.memory_bytes();
                bytes += size;
                kept.push_back(Entry {
                    record: Arc::new(record),
                    bytes: size,
                    arrived: entry.arrived,
                });
            }
        }
        state.queue = kept;
        state.queue_bytes = bytes;
        let room = MAX_PENDING_FILE_OPS.saturating_sub(state.detach.len() + state.delete.len());
        let target = if delete_rows {
            &mut state.delete
        } else {
            &mut state.detach
        };
        target.extend(ids.iter().take(room).cloned());
        if state.ops_since.is_none() {
            state.ops_since = Some(now);
        }
    }

    // ---- The writer. ----

    /// One step of the writer: flushes when the interval has elapsed since the oldest waiting
    /// record, or the batch size is reached; runs the retention and refreshes the statistics when
    /// they are due. Returns the flush report.
    #[allow(clippy::must_use_candidate)]
    pub fn tick(&self) -> FlushReport {
        let now = (self.shared.clock)();
        let due = {
            let state = lock(&self.shared.state);
            let interval = state.config.flush_interval_secs.saturating_mul(1_000);
            let oldest = state
                .queue
                .front()
                .map(|e| e.arrived)
                .into_iter()
                .chain(state.ops_since)
                .min();
            now >= state.next_attempt
                && (state.queue.len() >= state.config.flush_batch
                    || oldest.is_some_and(|t| now.saturating_sub(t) >= interval))
        };
        let report = if due {
            self.flush_now()
        } else {
            FlushReport::Idle
        };
        self.maintain(now);
        report
    }

    /// Writes everything that waits, in one transaction, now (the shutdown and the retention call
    /// it too).
    #[allow(clippy::must_use_candidate)]
    pub fn flush_now(&self) -> FlushReport {
        let _gate = lock(&self.shared.flush_gate);
        let started = (self.shared.clock)();
        let batch = {
            let mut state = lock(&self.shared.state);
            if state.queue.is_empty() && state.detach.is_empty() && state.delete.is_empty() {
                return FlushReport::Idle;
            }
            let entries: Vec<Entry> = state.queue.drain(..).collect();
            state.in_flight_bytes = state.queue_bytes;
            state.queue_bytes = 0;
            let batch = WriteBatch {
                records: entries.iter().map(|e| Arc::clone(&e.record)).collect(),
                detach_files: std::mem::take(&mut state.detach),
                delete_files: std::mem::take(&mut state.delete),
            };
            state.ops_since = None;
            state.in_flight = entries;
            batch
        };
        let result = self.shared.store.write(&batch);
        let finished = (self.shared.clock)();
        let counters = &self.shared.counters;
        match result {
            Ok(report) => {
                let recovered = {
                    let mut state = lock(&self.shared.state);
                    state.in_flight.clear();
                    state.in_flight_bytes = 0;
                    state.last_flush_unix_ms = Some(unix_ms(SystemTime::now()));
                    state.last_flush_ms = finished.saturating_sub(started);
                    state.last_error = None;
                    state.dropping = false;
                    std::mem::replace(&mut state.failing, false)
                };
                counters.flushes.fetch_add(1, Ordering::Relaxed);
                counters
                    .flushed
                    .fetch_add(report.inserted, Ordering::Relaxed);
                counters
                    .duplicates
                    .fetch_add(report.duplicates, Ordering::Relaxed);
                if recovered {
                    self.emit(&IndexEvent::FlushRecovered);
                }
                FlushReport::Written {
                    records: report.inserted,
                    duplicates: report.duplicates,
                }
            }
            Err(error) => {
                let message = error.to_string();
                let (first, dropped) = {
                    let mut state = lock(&self.shared.state);
                    // Back to the front of the queue, in order; then the bound again.
                    let mut back = std::mem::take(&mut state.in_flight);
                    back.extend(std::mem::take(&mut state.queue));
                    state.queue = back.into();
                    state.queue_bytes += state.in_flight_bytes;
                    state.in_flight_bytes = 0;
                    let mut back_detach = batch.detach_files;
                    back_detach.extend(std::mem::take(&mut state.detach));
                    state.detach = back_detach;
                    let mut back_delete = batch.delete_files;
                    back_delete.extend(std::mem::take(&mut state.delete));
                    state.delete = back_delete;
                    if state.ops_since.is_none()
                        && (!state.detach.is_empty() || !state.delete.is_empty())
                    {
                        state.ops_since = Some(started);
                    }
                    let (dropped, _) = state.make_room(0, 0);
                    let interval = state.config.flush_interval_secs.saturating_mul(1_000);
                    state.next_attempt = finished + interval.min(RETRY_CAP_MS);
                    state.last_error = Some(message.clone());
                    (!std::mem::replace(&mut state.failing, true), dropped)
                };
                counters.flush_failures.fetch_add(1, Ordering::Relaxed);
                if dropped > 0 {
                    counters
                        .dropped
                        .fetch_add(u64::from(dropped), Ordering::Relaxed);
                }
                if first {
                    self.emit(&IndexEvent::FlushFailed(message.clone()));
                }
                FlushReport::Failed(message)
            }
        }
    }

    /// The final flush at a normal shutdown.
    #[allow(clippy::must_use_candidate)]
    pub fn shutdown(&self) -> FlushReport {
        self.flush_now()
    }

    fn maintain(&self, now: u64) {
        let (retention_due, stats_due) = {
            let mut state = lock(&self.shared.state);
            let r = now >= state.next_retention;
            if r {
                state.next_retention = now + RETENTION_EVERY_MS;
            }
            let s = now >= state.next_stats;
            if s {
                state.next_stats = now + STATS_EVERY_MS;
            }
            (r, s)
        };
        if retention_due {
            let _ = self.run_retention(unix_ms(SystemTime::now()));
        } else if stats_due {
            self.refresh_stats();
        }
    }

    fn refresh_stats(&self) {
        if let Ok(stats) = self.shared.store.stats() {
            lock(&self.shared.state).stats = stats;
        }
    }

    /// The retention: deletes the rows past their days (bounded batches), then the oldest rows
    /// while the database is over its size cap and folds the deleted rows out of the full-text index
    /// (no `VACUUM`). Returns
    /// the rows deleted. It continues at the next run when a run reaches its bound.
    ///
    /// # Errors
    ///
    /// The store error.
    pub fn run_retention(&self, now_unix_ms: i64) -> Result<u64, TextError> {
        let config = self.config();
        let store = &self.shared.store;
        let mut deleted = 0_u64;
        for source in TextSource::ALL {
            let days = match source {
                TextSource::Bulletins => config.bulletin_days,
                TextSource::Dcs => config.dcs_days,
            };
            if days == 0 {
                continue;
            }
            let cutoff = now_unix_ms.saturating_sub(i64::from(days) * DAY_MS);
            for _ in 0..RETENTION_ROUNDS {
                let n = store.delete_before(source, cutoff, RETENTION_BATCH)?;
                deleted += n;
                if n < u64::from(RETENTION_BATCH) {
                    break;
                }
            }
        }
        for _ in 0..RETENTION_ROUNDS {
            let stats = store.stats()?;
            if stats.used_bytes <= config.max_db_bytes {
                break;
            }
            // Rows to remove: the share of the rows that is over 90 % of the cap (the margin keeps
            // the next run from removing a few rows again), shared between the sources in
            // proportion to their rows. The deleted rows free their pages only after the
            // full-text index is compacted, which is done before the size is measured again.
            let rows = stats.bulletins.rows + stats.dcs.rows;
            if rows == 0 {
                break;
            }
            let target = config.max_db_bytes / 10 * 9;
            let wanted = (u128::from(rows) * u128::from(stats.used_bytes.saturating_sub(target))
                / u128::from(stats.used_bytes.max(1))
                + 1)
            .min(5_000) as u64;
            let mut round = 0;
            for (source, own) in [
                (TextSource::Bulletins, stats.bulletins.rows),
                (TextSource::Dcs, stats.dcs.rows),
            ] {
                let share = (wanted * own).div_ceil(rows);
                if share > 0 {
                    round +=
                        store.evict_oldest(source, u32::try_from(share).unwrap_or(u32::MAX))?;
                }
            }
            deleted += round;
            if round == 0 {
                break;
            }
            store.compact()?;
        }
        self.shared
            .counters
            .retention_deleted
            .fetch_add(deleted, Ordering::Relaxed);
        self.refresh_stats();
        Ok(deleted)
    }

    /// Starts the writer thread: it calls `refresh` and ticks every half second, and flushes once
    /// more when it is asked to stop.
    ///
    /// # Errors
    ///
    /// The thread manager error.
    pub fn spawn_writer(
        &self,
        threads: &ThreadManager,
        mut refresh: impl FnMut(&Self) + Send + 'static,
    ) -> Result<ThreadHandle, swr_core::SpawnError> {
        let index = self.clone();
        threads.spawn(
            ThreadSpec::new("swr-text-index", ThreadRole::LowPriority),
            move |stop: &StopToken| {
                loop {
                    // The caller applies a new configuration here (a cheap look at a revision).
                    refresh(&index);
                    let _ = index.tick();
                    if stop.wait_timeout(POLL) {
                        break;
                    }
                }
                let _ = index.shutdown();
                Ok(())
            },
        )
    }

    // ---- Queries. ----

    /// The buffer as a query sees it: the records being written and the waiting ones, oldest first,
    /// and the identifier below which everything is in the database.
    fn snapshot(&self) -> (Vec<Arc<TextRecord>>, i64) {
        let state = lock(&self.shared.state);
        let records: Vec<Arc<TextRecord>> = state
            .in_flight
            .iter()
            .chain(state.queue.iter())
            .map(|e| Arc::clone(&e.record))
            .collect();
        let boundary = records.first().map_or(state.next_id, |r| r.id);
        (records, boundary)
    }

    /// Runs a query over the database and the buffer: the same filter and order for both, the
    /// buffered records merged in, each record once.
    ///
    /// # Errors
    ///
    /// A bad query, or the store error.
    pub fn query(&self, query: &TextQuery) -> Result<Vec<TextRow>, TextError> {
        self.query_until(query, None)
    }

    /// [`query`](Self::query) with a time limit: the database statement is cancelled when
    /// `deadline` passes ([`TextError::Timeout`]).
    ///
    /// # Errors
    ///
    /// A bad query, the deadline, or the store error.
    pub fn query_until(
        &self,
        query: &TextQuery,
        deadline: Option<std::time::Instant>,
    ) -> Result<Vec<TextRow>, TextError> {
        let counters = &self.shared.counters;
        counters.queries.fetch_add(1, Ordering::Relaxed);
        let result = self.run_query(query, deadline);
        if matches!(result, Err(TextError::Timeout)) {
            counters.query_timeouts.fetch_add(1, Ordering::Relaxed);
        }
        result
    }

    fn run_query(
        &self,
        query: &TextQuery,
        deadline: Option<std::time::Instant>,
    ) -> Result<Vec<TextRow>, TextError> {
        let plan = Plan::new(query)?;
        let (snapshot, boundary) = self.snapshot();
        let want = query.offset.saturating_add(u64::from(query.limit));
        let skip = usize::try_from(query.offset).unwrap_or(usize::MAX);
        // Late materialisation: the rows that are skipped or cut are never read whole. The first
        // statement reads only the identifier and the sort fields of the first `offset + limit`
        // rows (a large text column of a page that is not shown costs nothing); the second reads
        // the columns of the rows of the page.
        let narrow_query = TextQuery {
            columns: vec!["id".to_owned()],
            ..query.clone()
        };
        let narrow = Plan::new(&narrow_query)?;
        let matching: Vec<&Arc<TextRecord>> = snapshot
            .iter()
            .filter(|r| r.source() == plan.source)
            .filter(|r| query.filter.as_ref().is_none_or(|f| f.matches(r)))
            .collect();
        let mut rows: Vec<Vec<FieldValue>> = matching
            .iter()
            .map(|r| narrow.select.iter().map(|d| r.value(d.name)).collect())
            .collect();
        rows.extend(self.shared.store.select(
            &narrow,
            query.filter.as_ref(),
            boundary,
            want,
            deadline,
        )?);
        rows.sort_by(|a, b| narrow.compare(a, b));
        let page: Vec<i64> = rows
            .iter()
            .skip(skip)
            .take(query.limit as usize)
            .filter_map(|row| row[0].as_i64())
            .collect();
        let buffered: HashMap<i64, &Arc<TextRecord>> =
            matching.iter().map(|r| (r.id, *r)).collect();
        let stored: Vec<FieldValue> = page
            .iter()
            .filter(|id| !buffered.contains_key(id))
            .map(|id| FieldValue::Integer(*id))
            .collect();
        let mut fetched: HashMap<i64, Vec<FieldValue>> = HashMap::new();
        if !stored.is_empty() {
            let count = stored.len() as u64;
            let by_id = super::Filter::condition("id", super::Operator::In(stored));
            for row in self
                .shared
                .store
                .select(&plan, Some(&by_id), boundary, count, deadline)?
            {
                if let Some(id) = row[0].as_i64() {
                    fetched.insert(id, row);
                }
            }
        }
        // A row that the retention removed between the two statements is left out of the page.
        Ok(page
            .iter()
            .filter_map(|id| match buffered.get(id) {
                Some(record) => Some(
                    plan.project(
                        &plan
                            .select
                            .iter()
                            .map(|d| record.value(d.name))
                            .collect::<Vec<_>>(),
                    ),
                ),
                None => fetched.get(id).map(|row| plan.project(row)),
            })
            .collect())
    }

    /// How many records satisfy `filter`, in the database and in the buffer.
    ///
    /// # Errors
    ///
    /// A bad filter, or the store error.
    pub fn count(
        &self,
        source: TextSource,
        filter: Option<&super::Filter>,
    ) -> Result<u64, TextError> {
        self.count_until(source, filter, None)
    }

    /// [`count`](Self::count) with a time limit ([`TextError::Timeout`] when it passes).
    ///
    /// # Errors
    ///
    /// A bad filter, the deadline, or the store error.
    pub fn count_until(
        &self,
        source: TextSource,
        filter: Option<&super::Filter>,
        deadline: Option<std::time::Instant>,
    ) -> Result<u64, TextError> {
        if let Some(filter) = filter {
            filter.validate(source)?;
        }
        let (snapshot, boundary) = self.snapshot();
        let buffered = snapshot
            .iter()
            .filter(|r| r.source() == source)
            .filter(|r| filter.is_none_or(|f| f.matches(r)))
            .count() as u64;
        Ok(self
            .shared
            .store
            .count(source, filter, boundary, deadline)?
            + buffered)
    }

    /// The state for the monitoring status.
    #[must_use]
    pub fn status(&self) -> IndexStatus {
        let c = &self.shared.counters;
        let state = lock(&self.shared.state);
        IndexStatus {
            enabled: state.config.enabled,
            buffered_records: state.total_records() as u64,
            buffered_bytes: state.total_bytes() as u64,
            pushed: c.pushed.load(Ordering::Relaxed),
            flushed: c.flushed.load(Ordering::Relaxed),
            dropped: c.dropped.load(Ordering::Relaxed),
            flushes: c.flushes.load(Ordering::Relaxed),
            flush_failures: c.flush_failures.load(Ordering::Relaxed),
            duplicates: c.duplicates.load(Ordering::Relaxed),
            retention_deleted: c.retention_deleted.load(Ordering::Relaxed),
            queries: c.queries.load(Ordering::Relaxed),
            query_timeouts: c.query_timeouts.load(Ordering::Relaxed),
            last_flush_unix_ms: state.last_flush_unix_ms,
            last_flush_ms: state.last_flush_ms,
            last_error: state.last_error.clone(),
            store: state.stats,
        }
    }
}
