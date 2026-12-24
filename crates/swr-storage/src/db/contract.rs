// SPDX-License-Identifier: GPL-3.0-or-later

//! The store contract (ADR-024): what every backend implements, and the portable operations the
//! repositories are written with. A repository of this crate uses only [`Session`] and the
//! functions of this module, so a new backend needs no change in any repository or consumer.
//!
//! Rules of the portable data model, each proved by the conformance suite on every backend:
//!
//! - values are those of [`DbValue`]: time in UTC microseconds, booleans as 0/1, JSON as text;
//! - keys are given by the application (no `AUTOINCREMENT`, sequence or `RETURNING`);
//! - `=` on text is case-sensitive; text sorts by code point; a nullable column is sorted with
//!   `ORDER BY (c IS NULL), c` (engines put `NULL` at different ends);
//! - `LIKE` is case-sensitive and escapes with `!` ([`like_prefix`], `LIKE ? ESCAPE '!'`);
//! - pagination is `LIMIT ? OFFSET ?` after an `ORDER BY` that is a total order ([`PAGE`]);
//! - upsert and bulk insert go through [`upsert`] and [`insert_many`];
//! - identifiers are lowercase ASCII of at most [`MAX_IDENTIFIER_BYTES`] bytes and never quoted.

use std::path::Path;
use std::time::SystemTime;

use super::error::DbError;
use super::value::{DbValue, Rows};

/// Longest table or column name: 63 bytes, the limit of PostgreSQL (MariaDB allows 64).
pub const MAX_IDENTIFIER_BYTES: usize = 63;

/// Pagination clause of every paged query: bind the limit, then the offset ([`page_params`]).
pub const PAGE: &str = " LIMIT ? OFFSET ?";

/// A database engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BackendKind {
    /// SQLite (bundled).
    Sqlite,
    /// PostgreSQL (task 235).
    Postgresql,
    /// MariaDB (task 236).
    Mariadb,
}

impl BackendKind {
    /// Stable name, the same as in the `database` configuration section.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgresql => "postgresql",
            Self::Mariadb => "mariadb",
        }
    }

    /// The backend of a configuration value.
    #[must_use]
    pub fn from_config(backend: swr_config::DatabaseBackend) -> Self {
        match backend {
            swr_config::DatabaseBackend::Sqlite => Self::Sqlite,
            swr_config::DatabaseBackend::Postgresql => Self::Postgresql,
            swr_config::DatabaseBackend::Mariadb => Self::Mariadb,
        }
    }
}

/// What a connection is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    /// The single writer: migrations, writes and integrity checks.
    Write,
    /// A reader: queries, exports and snapshots. A reader never writes.
    Read,
}

/// Result of an integrity check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrityReport {
    /// Whether nothing is wrong.
    pub ok: bool,
    /// What is wrong, at most [`IntegrityReport::MAX_FINDINGS`] short texts from the engine and
    /// the migration bookkeeping (no row values).
    pub findings: Vec<String>,
    /// When it ran.
    pub checked_at: SystemTime,
}

impl IntegrityReport {
    /// Most findings kept.
    pub const MAX_FINDINGS: usize = 20;
    /// Longest finding, in characters.
    pub const MAX_FINDING_CHARS: usize = 200;

    /// A report from findings, bounded.
    #[must_use]
    pub fn from_findings(findings: Vec<String>) -> Self {
        let findings: Vec<String> = findings
            .into_iter()
            .take(Self::MAX_FINDINGS)
            .map(|f| f.chars().take(Self::MAX_FINDING_CHARS).collect())
            .collect();
        Self {
            ok: findings.is_empty(),
            findings,
            checked_at: SystemTime::now(),
        }
    }
}

/// One open connection of a backend. Every call blocks; it runs only on a database thread.
///
/// SQL given to a session is static text of this crate, or text built by the functions of this
/// module from static identifiers; values are always bound parameters (`?`).
pub trait Session: Send {
    /// The engine.
    fn kind(&self) -> BackendKind;

    /// Runs one statement with bound parameters; returns the number of rows changed.
    fn execute(&mut self, sql: &str, params: &[DbValue]) -> Result<u64, DbError>;

    /// Runs one query, calling `row` with the values of each row in order.
    fn query_each(
        &mut self,
        sql: &str,
        params: &[DbValue],
        row: &mut dyn FnMut(&[DbValue]) -> Result<(), DbError>,
    ) -> Result<Vec<String>, DbError>;

    /// Sets the time after which a running statement is cancelled and answers
    /// [`DbError::Timeout`]; `None` removes the limit. A backend that cannot cancel keeps the
    /// default, which does nothing: the caller must not rely on it for safety of the engine.
    fn set_deadline(&mut self, deadline: Option<std::time::Instant>) {
        let _ = deadline;
    }

    /// Runs a script of statements without parameters (a migration).
    fn execute_script(&mut self, sql: &str) -> Result<(), DbError>;

    /// Starts a transaction (for the writer, one that takes the write lock at once).
    fn begin(&mut self) -> Result<(), DbError>;
    /// Commits the transaction.
    fn commit(&mut self) -> Result<(), DbError>;
    /// Rolls the transaction back.
    fn rollback(&mut self) -> Result<(), DbError>;
    /// Defers the foreign key checks of the current transaction to its commit (import).
    fn defer_constraints(&mut self) -> Result<(), DbError>;

    /// Names of the tables of the store, sorted.
    fn tables(&mut self) -> Result<Vec<String>, DbError>;

    /// The upsert statement of this engine for `table`: insert `columns`, or update the columns
    /// that are not in `keys` when a row with the same `keys` exists. Identifiers were checked.
    fn upsert_statement(&self, table: &str, columns: &[&str], keys: &[&str]) -> String;
}

/// A database engine: how to open its connections and what it can do besides SQL.
pub trait Backend: Send + Sync {
    /// The engine.
    fn kind(&self) -> BackendKind;

    /// Prepares the storage before the first connection (SQLite: creates the file with
    /// restricted permissions; servers: nothing). Returns whether it was created.
    fn prepare(&self) -> Result<bool, DbError>;

    /// Opens a connection. A server that cannot be reached answers [`DbError::Unavailable`].
    fn connect(&self, purpose: Purpose) -> Result<Box<dyn Session>, DbError>;

    /// Checks the engine's own consistency on the writer connection.
    fn integrity(&self, session: &mut dyn Session) -> Result<Vec<String>, DbError>;

    /// Version text of the engine.
    fn engine_version(&self, session: &mut dyn Session) -> Result<String, DbError>;

    /// Size of the store in bytes, when the engine can tell.
    fn size(&self) -> Option<u64>;

    /// Preserves a damaged store under a new name so a new one can be created. Only an embedded
    /// engine does it; a server is never altered (the default refuses). Returns the new file name
    /// (a name, not a path).
    fn preserve_damaged(&self) -> Result<String, DbError> {
        Err(DbError::Corrupt)
    }

    /// Writes a consistent copy of the store to `destination` while it is in use, on a reader
    /// connection. Only an embedded engine can; the default refuses.
    fn copy_to(&self, _session: &mut dyn Session, _destination: &Path) -> Result<(), DbError> {
        Err(DbError::NotImplemented)
    }

    /// Whether [`Backend::copy_to`] works, so a copy is kept before migrations.
    fn can_copy(&self) -> bool {
        false
    }

    /// Where the backup taken before migrating from version `from` to `to` goes, for an engine
    /// that can copy; the folder is created here. `None` when it cannot be made.
    fn pre_migration_copy_path(&self, _from: u32, _to: u32) -> Option<std::path::PathBuf> {
        None
    }

    /// Opens the copy at `copy` and checks that it reports schema version `expected`.
    fn verify_copy(&self, _copy: &Path, _expected: u32) -> Result<(), DbError> {
        Ok(())
    }

    /// Deletes the oldest pre-migration backups of this store, keeping the newest `keep` (never
    /// fewer than one).
    fn prune_pre_migration_copies(&self, _keep: usize) {}
}

/// Whether `name` is a portable identifier: lowercase ASCII letters, digits and `_`, starting with
/// a letter or `_`, at most [`MAX_IDENTIFIER_BYTES`] bytes. Such a name is not quoted anywhere.
#[must_use]
pub fn is_portable_identifier(name: &str) -> bool {
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_IDENTIFIER_BYTES
        && (bytes[0].is_ascii_lowercase() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_')
}

fn check_identifiers(names: &[&str]) -> Result<(), DbError> {
    if names.iter().all(|name| is_portable_identifier(name)) {
        Ok(())
    } else {
        Err(DbError::InvalidRequest("identifier"))
    }
}

fn check_values(values: &[DbValue]) -> Result<(), DbError> {
    if values.iter().all(DbValue::is_portable) {
        Ok(())
    } else {
        Err(DbError::InvalidRequest("value"))
    }
}

/// Runs one statement after checking that every value is portable.
pub fn execute(session: &mut dyn Session, sql: &str, params: &[DbValue]) -> Result<u64, DbError> {
    check_values(params)?;
    session.execute(sql, params)
}

/// Runs one query and collects its rows (for bounded results: a paged query or a lookup).
pub fn query(session: &mut dyn Session, sql: &str, params: &[DbValue]) -> Result<Rows, DbError> {
    check_values(params)?;
    let mut rows = Vec::new();
    let columns = session.query_each(sql, params, &mut |row| {
        rows.push(row.to_vec());
        Ok(())
    })?;
    Ok(Rows { columns, rows })
}

/// Runs `work` in one transaction: committed when it succeeds, rolled back otherwise.
pub fn transaction<T>(
    session: &mut dyn Session,
    work: impl FnOnce(&mut dyn Session) -> Result<T, DbError>,
) -> Result<T, DbError> {
    session.begin()?;
    match work(session) {
        Ok(value) => {
            session.commit()?;
            Ok(value)
        }
        Err(error) => {
            // The original error matters; a failed rollback leaves the engine to undo it.
            let _ = session.rollback();
            Err(error)
        }
    }
}

/// Inserts `rows` into `table`, or updates the rows whose `keys` already exist. Runs in the
/// caller's transaction; each row has one value per column.
pub fn upsert(
    session: &mut dyn Session,
    table: &'static str,
    columns: &[&'static str],
    keys: &[&'static str],
    rows: &[Vec<DbValue>],
) -> Result<(), DbError> {
    check_identifiers(&[table])?;
    check_identifiers(columns)?;
    check_identifiers(keys)?;
    if keys.is_empty() || !keys.iter().all(|key| columns.contains(key)) {
        return Err(DbError::InvalidRequest("upsert keys"));
    }
    let sql = session.upsert_statement(table, columns, keys);
    for row in rows {
        if row.len() != columns.len() {
            return Err(DbError::InvalidRequest("row width"));
        }
        execute(session, &sql, row)?;
    }
    Ok(())
}

/// Inserts every row of `rows` into `table`, all or nothing (in its own transaction when the
/// caller has none: call it inside [`transaction`] to join a larger one).
pub fn insert_many(
    session: &mut dyn Session,
    table: &'static str,
    columns: &[&'static str],
    rows: &[Vec<DbValue>],
) -> Result<u64, DbError> {
    check_identifiers(&[table])?;
    check_identifiers(columns)?;
    let sql = insert_statement(table, columns);
    let mut inserted = 0;
    for row in rows {
        if row.len() != columns.len() {
            return Err(DbError::InvalidRequest("row width"));
        }
        inserted += execute(session, &sql, row)?;
    }
    Ok(inserted)
}

/// `INSERT INTO table (a, b) VALUES (?, ?)`, from checked identifiers.
pub(crate) fn insert_statement(table: &str, columns: &[&str]) -> String {
    let marks = vec!["?"; columns.len()].join(", ");
    format!(
        "INSERT INTO {table} ({}) VALUES ({marks})",
        columns.join(", ")
    )
}

/// The parameters of [`PAGE`]: the limit, then the offset.
#[must_use]
pub fn page_params(limit: u32, offset: u64) -> [DbValue; 2] {
    [
        DbValue::Integer(i64::from(limit)),
        DbValue::Integer(i64::try_from(offset).unwrap_or(i64::MAX)),
    ]
}

/// A `LIKE` pattern that matches the texts starting with `prefix`, with `!` as the escape
/// character (`LIKE ? ESCAPE '!'`).
#[must_use]
pub fn like_prefix(prefix: &str) -> String {
    let mut pattern = String::with_capacity(prefix.len() + 1);
    for c in prefix.chars() {
        if matches!(c, '%' | '_' | '!') {
            pattern.push('!');
        }
        pattern.push(c);
    }
    pattern.push('%');
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_short_lowercase_and_unquoted() {
        assert!(is_portable_identifier("store_info"));
        assert!(is_portable_identifier("_x1"));
        for bad in ["", "Store", "1a", "a-b", "a b", "a;drop", "é"] {
            assert!(!is_portable_identifier(bad), "{bad}");
        }
        assert!(is_portable_identifier(&"a".repeat(63)));
        assert!(!is_portable_identifier(&"a".repeat(64)));
    }

    #[test]
    fn like_prefixes_escape_the_wildcards_and_the_escape() {
        assert_eq!(like_prefix("a%b_c!d"), "a!%b!_c!!d%");
        assert_eq!(like_prefix(""), "%");
    }

    #[test]
    fn integrity_reports_are_bounded() {
        let report = IntegrityReport::from_findings(vec!["x".repeat(500); 50]);
        assert!(!report.ok);
        assert_eq!(report.findings.len(), IntegrityReport::MAX_FINDINGS);
        assert!(
            report
                .findings
                .iter()
                .all(|f| f.chars().count() == IntegrityReport::MAX_FINDING_CHARS)
        );
        assert!(IntegrityReport::from_findings(Vec::new()).ok);
    }

    #[test]
    fn insert_statements_list_one_placeholder_per_column() {
        assert_eq!(
            insert_statement("t", &["a", "b"]),
            "INSERT INTO t (a, b) VALUES (?, ?)"
        );
    }
}
