// SPDX-License-Identifier: GPL-3.0-or-later

//! The search database of the received text (task 376): every EMWIN bulletin, and later every GOES
//! DCS message (task 377), is also recorded in a query database with a table for each source,
//! searchable columns, indexes and a full-text index. SQLite is the default engine and sits behind
//! the [`TextStore`] trait; nothing outside [`sqlite`] depends on it.
//!
//! **RAM first, SD card later.** A record goes first into a bounded buffer in memory ([`TextIndex`]):
//! the push takes a lock for a constant time, never waits for the database and, when the buffer is
//! full, drops the oldest record and counts it. A writer thread writes the whole buffer in one
//! transaction when the flush interval elapses or the batch size is reached, and once more at normal
//! shutdown. Queries see both the database and the buffer ([`TextIndex::query`]). A power loss can
//! lose at most one flush interval of records.
//!
//! The index is a query copy, kept apart from the file storage: the original files are written as
//! before. Placement, the format of the identifiers and the retention are documented in
//! `docs/modules/text-index.md`.

mod buffer;
mod fields;
mod filter;
pub mod sqlite;

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::Instant;

pub use buffer::{
    Clock, EventSink, FlushReport, IndexEvent, IndexStatus, PushOutcome, TextIndex, real_clock,
};
pub use fields::{
    BulletinRecord, DcsRecord, FieldDef, FieldKind, FieldValue, TextContent, TextRecord,
    TextSource, clean_text,
};
pub use filter::{Condition, Filter, FtsQuery, FtsTerm, Operator, tokens};

/// Limits of the configuration (the settings are clamped to them).
pub mod limits {
    /// Seconds between flushes: 5 s to 1 h (0 is refused).
    pub const FLUSH_SECONDS: (u64, u64) = (5, 3_600);
    /// Records that trigger a flush before the interval.
    pub const FLUSH_BATCH: (usize, usize) = (1, 10_000);
    /// Capacity of the buffer, in records.
    pub const BUFFER_RECORDS: (usize, usize) = (100, 200_000);
    /// Capacity of the buffer, in MiB.
    pub const BUFFER_MIB: (usize, usize) = (1, 512);
    /// Days a bulletin is kept in the index; 0 follows the retention tiers of task 212.
    pub const BULLETIN_DAYS: (u32, u32) = (0, 3_650);
    /// Days a DCS message is kept.
    pub const DCS_DAYS: (u32, u32) = (1, 3_650);
    /// Largest size of the database, in MiB.
    pub const MAX_MIB: (u64, u64) = (1, 1 << 20);
    /// The longest text of one record, in octets.
    pub const TEXT_CAP_BYTES: (usize, usize) = (1_024, 4 << 20);
    /// The largest page of a query.
    pub const MAX_LIMIT: u32 = 1_000;
    /// The most sort keys.
    pub const MAX_SORT_KEYS: usize = 4;
}

/// File name of the text index store, in the directory of the metadata file.
pub use crate::db::TEXT_INDEX_FILE;

/// The store of the engine the database was opened with (SQLite today); the application holds it
/// only as the trait, so no engine name appears outside this crate.
#[must_use]
pub fn store_for(database: &crate::db::Database) -> Arc<dyn TextStore> {
    Arc::new(sqlite::SqliteTextStore::new(database.clone()))
}

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum TextError {
    /// The database failed.
    #[error("text index database: {0}")]
    Database(#[from] crate::db::DbError),
    /// A field that the source does not have.
    #[error("unknown field")]
    UnknownField,
    /// A filter that cannot be applied.
    #[error("invalid filter: {0}")]
    InvalidFilter(&'static str),
    /// A query that cannot be applied.
    #[error("invalid query: {0}")]
    InvalidQuery(&'static str),
    /// The query ran past its deadline and was cancelled.
    #[error("the query took too long")]
    Timeout,
    /// The index is switched off or not started.
    #[error("the text index is not available")]
    Unavailable,
}

/// The settings of the index (`storage.textIndex*`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexConfig {
    /// Whether records are taken at all.
    pub enabled: bool,
    /// Seconds between flushes (default 60).
    pub flush_interval_secs: u64,
    /// Records that trigger a flush before the interval (default 500).
    pub flush_batch: usize,
    /// Capacity of the buffer, in records (default 2 000).
    pub buffer_records: usize,
    /// Capacity of the buffer, in octets (default 16 MiB).
    pub buffer_bytes: usize,
    /// The longest text of one record, in octets (default 256 KiB); longer text is cut and flagged.
    pub text_cap_bytes: usize,
    /// Days a bulletin is kept; 0 follows the retention tiers of task 212 (default 30).
    pub bulletin_days: u32,
    /// Days a DCS message is kept (default 30).
    pub dcs_days: u32,
    /// Largest size of the database, in octets; the oldest rows go first (default 1 GiB).
    pub max_db_bytes: u64,
}

impl Default for IndexConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            flush_interval_secs: 60,
            flush_batch: 500,
            buffer_records: 2_000,
            buffer_bytes: 16 << 20,
            text_cap_bytes: 256 << 10,
            bulletin_days: 30,
            dcs_days: 30,
            max_db_bytes: 1 << 30,
        }
    }
}

impl IndexConfig {
    /// The settings of the `storage` section.
    #[must_use]
    pub fn from_storage(storage: &swr_config::Storage) -> Self {
        let small = |v: u64| usize::try_from(v).unwrap_or(usize::MAX);
        let days = |v: u64| u32::try_from(v).unwrap_or(u32::MAX);
        Self {
            enabled: storage.text_index_enabled,
            flush_interval_secs: storage.text_index_flush_seconds,
            flush_batch: small(storage.text_index_flush_batch),
            buffer_records: small(storage.text_index_buffer_records),
            buffer_bytes: small(storage.text_index_buffer_mib.saturating_mul(1 << 20)),
            bulletin_days: days(storage.text_index_bulletin_days),
            dcs_days: days(storage.text_index_dcs_days),
            max_db_bytes: storage.text_index_max_mib.saturating_mul(1 << 20),
            ..Self::default()
        }
        .clamped()
    }

    /// The settings with every number inside its limits.
    #[must_use]
    pub fn clamped(mut self) -> Self {
        self.flush_interval_secs = self
            .flush_interval_secs
            .clamp(limits::FLUSH_SECONDS.0, limits::FLUSH_SECONDS.1);
        self.buffer_records = self
            .buffer_records
            .clamp(limits::BUFFER_RECORDS.0, limits::BUFFER_RECORDS.1);
        self.flush_batch = self
            .flush_batch
            .clamp(limits::FLUSH_BATCH.0, limits::FLUSH_BATCH.1)
            .min(self.buffer_records);
        self.buffer_bytes = self
            .buffer_bytes
            .clamp(limits::BUFFER_MIB.0 << 20, limits::BUFFER_MIB.1 << 20);
        self.text_cap_bytes = self
            .text_cap_bytes
            .clamp(limits::TEXT_CAP_BYTES.0, limits::TEXT_CAP_BYTES.1)
            .min(self.buffer_bytes / 4);
        self.bulletin_days = self
            .bulletin_days
            .clamp(limits::BULLETIN_DAYS.0, limits::BULLETIN_DAYS.1);
        self.dcs_days = self.dcs_days.clamp(limits::DCS_DAYS.0, limits::DCS_DAYS.1);
        self.max_db_bytes = self
            .max_db_bytes
            .clamp(limits::MAX_MIB.0 << 20, limits::MAX_MIB.1 << 20);
        self
    }

    /// Whether every value is inside its limits (a flush interval of 0 is not).
    #[must_use]
    pub fn is_valid(&self) -> bool {
        *self == self.clone().clamped()
    }

    /// Whether the bulletins the policy only counts (tier D) and those it replaces or refuses are
    /// recorded: yes, unless the days follow the retention tiers (`bulletin_days` = 0).
    #[must_use]
    pub fn records_unfiled_bulletins(&self) -> bool {
        self.bulletin_days > 0
    }
}

// ---- Queries. ----

/// One sort key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortKey {
    /// The field.
    pub field: String,
    /// Descending order.
    pub descending: bool,
}

/// A query: the source, a filter, the columns to return, the order and the page.
#[derive(Clone, Debug, PartialEq)]
pub struct TextQuery {
    /// The source.
    pub source: TextSource,
    /// The filter; `None` selects every record.
    pub filter: Option<Filter>,
    /// The columns to return, in order; empty: [`TextSource::default_columns`].
    pub columns: Vec<String>,
    /// The order; empty: the newest first (`received_at` descending).
    pub sort: Vec<SortKey>,
    /// Records skipped.
    pub offset: u64,
    /// Records returned, 1 to [`limits::MAX_LIMIT`].
    pub limit: u32,
}

impl TextQuery {
    /// A query for the newest `limit` records of a source.
    #[must_use]
    pub fn newest(source: TextSource, limit: u32) -> Self {
        Self {
            source,
            filter: None,
            columns: Vec::new(),
            sort: Vec::new(),
            offset: 0,
            limit,
        }
    }
}

/// One row of an answer.
#[derive(Clone, Debug, PartialEq)]
pub struct TextRow {
    /// The identifier of the record.
    pub id: i64,
    /// The values of the requested columns, in order.
    pub values: Vec<FieldValue>,
}

/// A query checked against its source: which fields to read from a row, which to show, how to sort.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The source.
    pub source: TextSource,
    /// The fields read for each row: `id`, the columns, then the sort fields not among them.
    pub select: Vec<&'static FieldDef>,
    /// The columns shown, as positions in `select`.
    pub shown: Vec<usize>,
    /// The sort keys: position in `select` and whether descending. The last tie-break is `id`.
    pub sort: Vec<(usize, bool)>,
    /// Whether the final tie-break on `id` is descending.
    pub id_descending: bool,
}

impl Plan {
    /// Checks `query` and builds its plan.
    ///
    /// # Errors
    ///
    /// An unknown or unsortable field, a bad filter, a page out of range.
    pub fn new(query: &TextQuery) -> Result<Self, TextError> {
        if query.limit == 0 || query.limit > limits::MAX_LIMIT {
            return Err(TextError::InvalidQuery("limit"));
        }
        if query.sort.len() > limits::MAX_SORT_KEYS {
            return Err(TextError::InvalidQuery("too many sort keys"));
        }
        let source = query.source;
        if let Some(filter) = &query.filter {
            filter.validate(source)?;
        }
        let mut select: Vec<&'static FieldDef> = vec![fields::resolve(source, "id")?];
        let default;
        let names: Vec<&str> = if query.columns.is_empty() {
            default = source.default_columns();
            default.clone()
        } else {
            query.columns.iter().map(String::as_str).collect()
        };
        let mut shown = Vec::with_capacity(names.len());
        for name in names {
            let def = fields::resolve(source, name)?;
            let position = select.iter().position(|d| d.name == def.name);
            shown.push(position.unwrap_or_else(|| {
                select.push(def);
                select.len() - 1
            }));
        }
        let mut sort = Vec::with_capacity(query.sort.len());
        let keys: Vec<SortKey> = if query.sort.is_empty() {
            vec![SortKey {
                field: "received_at".to_owned(),
                descending: true,
            }]
        } else {
            query.sort.clone()
        };
        for key in &keys {
            let def = fields::resolve(source, &key.field)?;
            if !def.sortable {
                return Err(TextError::InvalidQuery("field cannot be sorted"));
            }
            let position = select.iter().position(|d| d.name == def.name);
            let position = position.unwrap_or_else(|| {
                select.push(def);
                select.len() - 1
            });
            sort.push((position, key.descending));
        }
        let id_descending = sort.first().is_none_or(|(_, d)| *d);
        Ok(Self {
            source,
            select,
            shown,
            sort,
            id_descending,
        })
    }

    /// Orders two full rows (as read with `select`) by the sort keys, then by `id`.
    #[must_use]
    pub fn compare(&self, a: &[FieldValue], b: &[FieldValue]) -> std::cmp::Ordering {
        for (position, descending) in &self.sort {
            let ordering = a[*position].compare(&b[*position]);
            let ordering = if *descending {
                ordering.reverse()
            } else {
                ordering
            };
            if ordering.is_ne() {
                return ordering;
            }
        }
        let ordering = a[0].compare(&b[0]);
        if self.id_descending {
            ordering.reverse()
        } else {
            ordering
        }
    }

    /// The row an answer shows, from a full row.
    #[must_use]
    pub fn project(&self, row: &[FieldValue]) -> TextRow {
        TextRow {
            id: row[0].as_i64().unwrap_or(0),
            values: self.shown.iter().map(|&i| row[i].clone()).collect(),
        }
    }
}

// ---- The store contract. ----

/// What one flush writes, in one transaction.
#[derive(Clone, Debug, Default)]
pub struct WriteBatch {
    /// New records, in arrival order.
    pub records: Vec<Arc<TextRecord>>,
    /// Bulletin files that are gone: the rows keep their text and lose the reference.
    pub detach_files: Vec<String>,
    /// Bulletin files that are gone: the rows go too.
    pub delete_files: Vec<String>,
}

/// What a flush did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriteReport {
    /// Rows inserted.
    pub inserted: u64,
    /// Records ignored because the same bulletin was already there.
    pub duplicates: u64,
}

/// Rows and time span of one table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TableStats {
    /// Rows.
    pub rows: u64,
    /// Oldest reception time, milliseconds.
    pub oldest: Option<i64>,
    /// Newest reception time, milliseconds.
    pub newest: Option<i64>,
}

/// What the store holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StoreStats {
    /// The bulletins table.
    pub bulletins: TableStats,
    /// The DCS table.
    pub dcs: TableStats,
    /// Octets in use by the data (the file without its free pages).
    pub used_bytes: u64,
    /// Octets of the file and its journal.
    pub file_bytes: u64,
}

/// The engine of the text database. Every call is blocking: the index calls it from its writer
/// thread (writes, retention) and from the thread that asks a question. Never from reception.
pub trait TextStore: Send + Sync {
    /// The highest identifier stored (0 when empty).
    ///
    /// # Errors
    ///
    /// The engine error.
    fn last_id(&self) -> Result<i64, TextError>;

    /// Writes a batch in one transaction: either all of it or none.
    ///
    /// # Errors
    ///
    /// The engine error; nothing was written.
    fn write(&self, batch: &WriteBatch) -> Result<WriteReport, TextError>;

    /// The rows of the plan that satisfy `filter` and have an identifier below `below_id`, in the
    /// order of the plan, at most `limit` of them; each row has the values of `plan.select`.
    ///
    /// # Errors
    ///
    /// The engine error; [`TextError::Timeout`] when `deadline` passes before the statement ends
    /// (the engine cancels it).
    fn select(
        &self,
        plan: &Plan,
        filter: Option<&Filter>,
        below_id: i64,
        limit: u64,
        deadline: Option<Instant>,
    ) -> Result<Vec<Vec<FieldValue>>, TextError>;

    /// How many rows satisfy `filter` and have an identifier below `below_id`.
    ///
    /// # Errors
    ///
    /// The engine error; [`TextError::Timeout`] when `deadline` passes first.
    fn count(
        &self,
        source: TextSource,
        filter: Option<&Filter>,
        below_id: i64,
        deadline: Option<Instant>,
    ) -> Result<u64, TextError>;

    /// Deletes up to `limit` rows received before `cutoff` (milliseconds), oldest first; returns
    /// how many.
    ///
    /// # Errors
    ///
    /// The engine error.
    fn delete_before(&self, source: TextSource, cutoff: i64, limit: u32) -> Result<u64, TextError>;

    /// Deletes the `rows` oldest rows of a source; returns how many went.
    ///
    /// # Errors
    ///
    /// The engine error.
    fn evict_oldest(&self, source: TextSource, rows: u32) -> Result<u64, TextError>;

    /// Folds the deleted rows out of the full-text index so that the pages they held are free
    /// for new rows (the file itself does not shrink: there is no `VACUUM` on the reception
    /// path). Rewrites the index: called only after the size cap removed rows.
    ///
    /// # Errors
    ///
    /// The engine error.
    fn compact(&self) -> Result<(), TextError>;

    /// Rows and size.
    ///
    /// # Errors
    ///
    /// The engine error.
    fn stats(&self) -> Result<StoreStats, TextError>;
}
