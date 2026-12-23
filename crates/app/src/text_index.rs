// SPDX-License-Identifier: GPL-3.0-or-later

//! The search database of the received text at run time (task 376): opens the text index store
//! (its own database file), starts the writer thread that flushes the memory buffer to
//! the disk, applies the `storage.textIndex*` settings when they change, logs what is worth a line
//! (once per episode) and publishes the counters as monitor readings.
//!
//! The index belongs to the bulletin service (`bulletin_worker`): the worker offers each bulletin to
//! it without waiting, and the service stops the writer (final flush) after the worker and before the
//! database closes. The index never delays reception: a full buffer drops its oldest record and
//! counts it (`text_index.dropped_records`).

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_config::ConfigManager;
use swr_core::{EventBus, StandardState, ThreadHandle, ThreadManager};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::text_index::{
    real_clock, EventSink, IndexConfig, IndexEvent, IndexStatus, TextIndex,
};

/// The time given to the writer to flush and stop, and to the database to close.
const STOP_WAIT: Duration = Duration::from_secs(15);

/// Names of the readings (module status of the text index).
pub const BUFFERED_RECORDS: &str = "text_index.buffered_records";
/// Memory taken by the buffer.
pub const BUFFERED_BYTES: &str = "text_index.buffered_bytes";
/// Records offered to the index.
pub const PUSHED: &str = "text_index.pushed";
/// Records written to the database.
pub const FLUSHED: &str = "text_index.flushed";
/// Records dropped because the buffer was full (the oldest first).
pub const DROPPED_RECORDS: &str = "text_index.dropped_records";
/// Transactions written to the database.
pub const FLUSHES: &str = "text_index.flushes";
/// Flushes that failed.
pub const FLUSH_FAILURES: &str = "text_index.flush_failures";
/// Records ignored because the bulletin was already in the database.
pub const DUPLICATES: &str = "text_index.duplicates";
/// Rows removed by the retention.
pub const RETENTION_DELETED: &str = "text_index.retention_deleted";
/// Seconds since the last successful flush.
pub const LAST_FLUSH_AGE: &str = "text_index.last_flush_age";
/// Milliseconds the last flush took.
pub const LAST_FLUSH_MS: &str = "text_index.last_flush_ms";
/// Bulletins in the database.
pub const BULLETIN_ROWS: &str = "text_index.bulletin_rows";
/// DCS messages in the database.
pub const DCS_ROWS: &str = "text_index.dcs_rows";
/// Octets the data of the database takes.
pub const USED_BYTES: &str = "text_index.used_bytes";
/// Octets of the database file and its journal.
pub const FILE_BYTES: &str = "text_index.file_bytes";
/// The last error, empty when there is none.
pub const LAST_ERROR: &str = "text_index.last_error";

const NAMES: [&str; 16] = [
    BUFFERED_RECORDS,
    BUFFERED_BYTES,
    PUSHED,
    FLUSHED,
    DROPPED_RECORDS,
    FLUSHES,
    FLUSH_FAILURES,
    DUPLICATES,
    RETENTION_DELETED,
    LAST_FLUSH_AGE,
    LAST_FLUSH_MS,
    BULLETIN_ROWS,
    DCS_ROWS,
    USED_BYTES,
    FILE_BYTES,
    LAST_ERROR,
];

/// The index with its database and its writer thread.
pub struct TextIndexRuntime {
    index: TextIndex,
    database: Database,
    threads: ThreadManager,
    configuration: Arc<ConfigManager>,
    handle: Mutex<Option<ThreadHandle>>,
}

/// Opens the text index store and builds the index. `None` when the store does not open: the
/// failure is logged and the received text is simply not searchable (reception is not affected).
#[must_use]
pub fn open(
    configuration: &Arc<ConfigManager>,
    data_dir: &Path,
    threads: &ThreadManager,
) -> Option<Arc<TextIndexRuntime>> {
    let snapshot = configuration.snapshot();
    let settings = snapshot.settings();
    let config = IndexConfig::from_storage(&settings.storage);
    if !config.enabled {
        swr_logging::storage!(info, "the search database of the received text is off");
    }
    let database = Database::open_text_index(
        &configuration.startup().database,
        data_dir,
        DatabaseOptions {
            read_connections: 1,
            queue_capacity: 32,
            ..DatabaseOptions::default()
        },
        threads,
        EventBus::new(),
    );
    if let StandardState::Error(reason) = database.state() {
        swr_logging::storage!(
            warn,
            reason = %reason.code(),
            "the received text is not searchable: the text index store did not open"
        );
        let _ = database.shutdown(STOP_WAIT);
        return None;
    }
    let sink: EventSink = Arc::new(log_event);
    let store = swr_storage::text_index::store_for(&database);
    match TextIndex::new(store, config, real_clock(), Some(sink)) {
        Ok(index) => Some(Arc::new(TextIndexRuntime {
            index,
            database,
            threads: threads.clone(),
            configuration: Arc::clone(configuration),
            handle: Mutex::new(None),
        })),
        Err(error) => {
            swr_logging::storage!(warn, %error, "the received text is not searchable");
            let _ = database.shutdown(STOP_WAIT);
            None
        }
    }
}

fn log_event(event: &IndexEvent) {
    match event {
        IndexEvent::FlushFailed(error) => swr_logging::storage!(
            warn,
            %error,
            "the text index could not be written; the records wait in memory and are retried"
        ),
        IndexEvent::FlushRecovered => {
            swr_logging::storage!(info, "the text index is written again");
        }
        IndexEvent::Dropping => swr_logging::storage!(
            warn,
            "the text index buffer is full: the oldest records are dropped (counted in text_index.dropped_records)"
        ),
    }
}

impl TextIndexRuntime {
    /// The index, to offer records to.
    #[must_use]
    pub fn index(&self) -> &TextIndex {
        &self.index
    }

    /// Starts the writer thread (once).
    pub fn start(&self) {
        let mut handle = self.handle.lock().unwrap_or_else(PoisonError::into_inner);
        if handle.is_some() {
            return;
        }
        let configuration = Arc::clone(&self.configuration);
        let mut revision = None;
        let refresh = move |index: &TextIndex| {
            let snapshot = configuration.snapshot();
            let sequence = snapshot.revision().sequence();
            if revision != Some(sequence) {
                revision = Some(sequence);
                let config = IndexConfig::from_storage(&snapshot.settings().storage);
                if config != index.config() {
                    index.set_config(config);
                }
            }
        };
        match self.index.spawn_writer(&self.threads, refresh) {
            Ok(started) => *handle = Some(started),
            Err(error) => swr_logging::storage!(
                warn,
                %error,
                "the text index is not written to the disk: the writer did not start"
            ),
        }
    }

    /// Stops the writer, which writes what waits one last time, and closes the database.
    pub fn stop(&self) {
        let handle = self
            .handle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        match handle {
            Some(handle) => {
                handle.stop();
                if handle.join_timeout(STOP_WAIT).is_none() {
                    swr_logging::storage!(warn, "the text index writer did not stop in time");
                }
            }
            // Never started: still write what waits.
            None => {
                let _ = self.index.shutdown();
            }
        }
        let status = self.index.status();
        if status.buffered_records > 0 {
            swr_logging::storage!(
                warn,
                records = status.buffered_records,
                "records of the text index were not written at shutdown"
            );
        }
        if !self.database.shutdown(STOP_WAIT) {
            swr_logging::storage!(warn, "the text index database did not close in time");
        }
    }
}

/// The monitor source of the counters.
pub struct TextIndexSource {
    index: TextIndex,
}

impl TextIndexSource {
    /// A source reading `index`.
    #[must_use]
    pub fn new(index: TextIndex) -> Self {
        Self { index }
    }
}

/// The readings of a status (all unavailable when the index is off).
#[must_use]
pub fn readings(status: &IndexStatus, now: SystemTime) -> Vec<Reading> {
    if !status.enabled {
        return NAMES.into_iter().map(Reading::unavailable).collect();
    }
    let count = |name, value: u64| Reading::measured(name, Value::Integer(value));
    let age = status.last_flush_unix_ms.map_or(0, |ms| {
        let at = UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap_or(0));
        now.duration_since(at).map_or(0, |d| d.as_secs())
    });
    let mut out = vec![
        count(BUFFERED_RECORDS, status.buffered_records),
        count(BUFFERED_BYTES, status.buffered_bytes),
        count(PUSHED, status.pushed),
        count(FLUSHED, status.flushed),
        count(DROPPED_RECORDS, status.dropped),
        count(FLUSHES, status.flushes),
        count(FLUSH_FAILURES, status.flush_failures),
        count(DUPLICATES, status.duplicates),
        count(RETENTION_DELETED, status.retention_deleted),
    ];
    out.push(if status.last_flush_unix_ms.is_some() {
        count(LAST_FLUSH_AGE, age)
    } else {
        Reading::unavailable(LAST_FLUSH_AGE)
    });
    out.push(count(LAST_FLUSH_MS, status.last_flush_ms));
    out.push(count(BULLETIN_ROWS, status.store.bulletins.rows));
    out.push(count(DCS_ROWS, status.store.dcs.rows));
    out.push(count(USED_BYTES, status.store.used_bytes));
    out.push(count(FILE_BYTES, status.store.file_bytes));
    out.push(Reading::measured(
        LAST_ERROR,
        Value::Text(status.last_error.clone().unwrap_or_default()),
    ));
    out
}

impl MeasurementSource for TextIndexSource {
    fn id(&self) -> &'static str {
        "text_index"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(BUFFERED_RECORDS, "records", true),
            MeasurementSpec::new(BUFFERED_BYTES, "bytes", true),
            MeasurementSpec::new(PUSHED, "records", false),
            MeasurementSpec::new(FLUSHED, "records", false),
            MeasurementSpec::new(DROPPED_RECORDS, "records", true),
            MeasurementSpec::new(FLUSHES, "flushes", false),
            MeasurementSpec::new(FLUSH_FAILURES, "flushes", false),
            MeasurementSpec::new(DUPLICATES, "records", false),
            MeasurementSpec::new(RETENTION_DELETED, "rows", false),
            MeasurementSpec::new(LAST_FLUSH_AGE, "s", false),
            MeasurementSpec::new(LAST_FLUSH_MS, "ms", false),
            MeasurementSpec::new(BULLETIN_ROWS, "rows", false),
            MeasurementSpec::new(DCS_ROWS, "rows", false),
            MeasurementSpec::new(USED_BYTES, "bytes", true),
            MeasurementSpec::new(FILE_BYTES, "bytes", true),
            MeasurementSpec::new(LAST_ERROR, "text", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(readings(&self.index.status(), SystemTime::now()))
    }
}

#[cfg(test)]
mod tests;
