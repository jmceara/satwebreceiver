// SPDX-License-Identifier: GPL-3.0-or-later

//! The SQLite backend (task 154): one file in the data directory, write-ahead journal, foreign keys
//! enforced, `synchronous = NORMAL` (the file survives a power loss; the last transactions may be
//! lost, which a history accepts), case-sensitive `LIKE` (the portable rule).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, ErrorCode, OpenFlags, params_from_iter};

use crate::db::contract::{Backend, BackendKind, Purpose, Session};
use crate::db::error::DbError;
use crate::db::value::DbValue;

/// Wait for a lock held by another connection before answering busy.
pub const DEFAULT_BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// A SQLite store in one file.
#[derive(Debug, Clone)]
pub struct SqliteBackend {
    path: PathBuf,
    busy_timeout: Duration,
}

impl SqliteBackend {
    /// A store in `path` (created when missing).
    #[must_use]
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            busy_timeout: DEFAULT_BUSY_TIMEOUT,
        }
    }

    /// The same store with another lock wait.
    #[must_use]
    pub fn with_busy_timeout(mut self, timeout: Duration) -> Self {
        self.busy_timeout = timeout;
        self
    }

    /// The file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `backups` beside the file.
    fn backup_folder(&self) -> Option<PathBuf> {
        Some(self.path.parent()?.join("backups"))
    }

    fn companion(&self, suffix: &str) -> PathBuf {
        let mut name = self.path.as_os_str().to_owned();
        name.push(suffix);
        PathBuf::from(name)
    }
}

/// Start of the part of a backup name that follows the file name: `<file>.before-v<from>-to-v<to>-<time>`.
const BACKUP_MARK: &str = ".before-v";

/// Creates the folder of the pre-migration backups (Linux `0750`, like the data tree).
fn make_backup_folder(folder: &Path) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(folder, fs::Permissions::from_mode(0o750))?;
    }
    Ok(())
}

/// Creates `path` empty, readable and writable by its owner only (Linux `0600`; on Windows the
/// file takes the access rules of the data directory).
fn create_owner_only(path: &Path) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map(drop)
}

impl Backend for SqliteBackend {
    fn kind(&self) -> BackendKind {
        BackendKind::Sqlite
    }

    fn prepare(&self) -> Result<bool, DbError> {
        if self.path.exists() {
            return Ok(false);
        }
        if let Some(parent) = self.path.parent().filter(|p| !p.as_os_str().is_empty()) {
            swr_core::permissions::create_data_dirs(parent)?;
        }
        match create_owner_only(&self.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error.into()),
        }
    }

    fn connect(&self, purpose: Purpose) -> Result<Box<dyn Session>, DbError> {
        let flags = match purpose {
            Purpose::Write => OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            Purpose::Read => OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        };
        let connection = Connection::open_with_flags(&self.path, flags).map_err(map_error)?;
        connection
            .busy_timeout(self.busy_timeout)
            .map_err(map_error)?;
        // The first statement reads the header: a file that is not a database fails here.
        let settings = match purpose {
            Purpose::Write => {
                let mode: String = connection
                    .query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))
                    .map_err(map_error)?;
                if !mode.eq_ignore_ascii_case("wal") {
                    return Err(DbError::Failed);
                }
                "PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON; \
                 PRAGMA case_sensitive_like = ON; PRAGMA trusted_schema = OFF;"
            }
            Purpose::Read => {
                connection
                    .query_row("SELECT count(*) FROM sqlite_schema", [], |row| {
                        row.get::<_, i64>(0)
                    })
                    .map_err(map_error)?;
                "PRAGMA foreign_keys = ON; PRAGMA case_sensitive_like = ON; \
                 PRAGMA trusted_schema = OFF; PRAGMA query_only = ON;"
            }
        };
        connection.execute_batch(settings).map_err(map_error)?;
        Ok(Box::new(SqliteSession {
            connection,
            purpose,
        }))
    }

    fn integrity(&self, session: &mut dyn Session) -> Result<Vec<String>, DbError> {
        let mut findings = Vec::new();
        // A store damaged enough makes the check itself fail: that is a finding, not an error.
        let checked = session.query_each("PRAGMA integrity_check(20)", &[], &mut |row| {
            match row.first() {
                Some(DbValue::Text(text)) if text == "ok" => {}
                Some(DbValue::Text(text)) => findings.push(text.clone()),
                _ => findings.push("unexpected integrity check result".to_owned()),
            }
            Ok(())
        });
        match checked {
            Ok(_) => {}
            Err(DbError::Corrupt) => {
                findings.push("database disk image is malformed".to_owned());
                return Ok(findings);
            }
            Err(error) => return Err(error),
        }
        let foreign = session.query_each("PRAGMA foreign_key_check", &[], &mut |row| {
            if let Some(DbValue::Text(table)) = row.first() {
                findings.push(format!("foreign key violation in {table}"));
            }
            Ok(())
        });
        match foreign {
            Ok(_) => Ok(findings),
            Err(DbError::Corrupt) => {
                findings.push("database disk image is malformed".to_owned());
                Ok(findings)
            }
            Err(error) => Err(error),
        }
    }

    fn engine_version(&self, session: &mut dyn Session) -> Result<String, DbError> {
        let mut version = String::new();
        session.query_each("SELECT sqlite_version()", &[], &mut |row| {
            if let Some(DbValue::Text(text)) = row.first() {
                version.clone_from(text);
            }
            Ok(())
        })?;
        Ok(format!("SQLite {version}"))
    }

    fn size(&self) -> Option<u64> {
        let main = fs::metadata(&self.path).ok()?.len();
        let wal = fs::metadata(self.companion("-wal")).map_or(0, |m| m.len());
        Some(main + wal)
    }

    fn preserve_damaged(&self) -> Result<String, DbError> {
        let stamp = compact_utc(SystemTime::now());
        let mut chosen = None;
        for attempt in 0..100u32 {
            let suffix = if attempt == 0 {
                format!(".damaged-{stamp}")
            } else {
                format!(".damaged-{stamp}-{attempt}")
            };
            if !self.companion(&suffix).exists() {
                chosen = Some(suffix);
                break;
            }
        }
        let suffix = chosen.ok_or(DbError::Io("AlreadyExists".into()))?;
        // The journal files first: the main file is renamed last, so a failure leaves it in place.
        for journal in ["-wal", "-shm"] {
            let from = self.companion(journal);
            if from.exists() {
                fs::rename(&from, self.companion(&format!("{journal}{suffix}")))?;
            }
        }
        let preserved = self.companion(&suffix);
        fs::rename(&self.path, &preserved)?;
        Ok(preserved
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default())
    }

    fn copy_to(&self, session: &mut dyn Session, destination: &Path) -> Result<(), DbError> {
        let target = destination
            .to_str()
            .ok_or(DbError::InvalidRequest("destination"))?;
        if destination.exists() {
            return Err(DbError::Io("AlreadyExists".into()));
        }
        // `VACUUM INTO` writes a consistent copy from one read transaction. A reader is
        // `query_only`, which refuses it: lifted for this statement only (the source is still
        // opened read-only, so nothing of the store can change).
        session.execute_script("PRAGMA query_only = OFF")?;
        let copied = session.execute("VACUUM INTO ?", &[DbValue::text(target)]);
        let restored = session.execute_script("PRAGMA query_only = ON");
        copied?;
        restored?;
        restrict(destination)?;
        Ok(())
    }

    fn can_copy(&self) -> bool {
        true
    }

    fn pre_migration_copy_path(&self, from: u32, to: u32) -> Option<PathBuf> {
        let folder = self.backup_folder()?;
        make_backup_folder(&folder).ok()?;
        let name = self.path.file_name()?.to_string_lossy().into_owned();
        Some(folder.join(format!(
            "{name}{BACKUP_MARK}{from}-to-v{to}-{}",
            compact_utc(SystemTime::now())
        )))
    }

    fn verify_copy(&self, copy: &Path, expected: u32) -> Result<(), DbError> {
        let mut session = SqliteBackend::new(copy).connect(Purpose::Read)?;
        let applied = crate::db::migrations::applied(session.as_mut())?;
        if applied.last().map(|a| a.number) == Some(expected) {
            Ok(())
        } else {
            Err(DbError::Io("BackupVersion".into()))
        }
    }

    fn prune_pre_migration_copies(&self, keep: usize) {
        let (Some(folder), Some(name)) = (self.backup_folder(), self.path.file_name()) else {
            return;
        };
        let prefix = format!("{}{BACKUP_MARK}", name.to_string_lossy());
        let Ok(entries) = fs::read_dir(&folder) else {
            return;
        };
        // The time stamp ends the name and sorts as time.
        let mut found: Vec<(String, PathBuf)> = entries
            .flatten()
            .filter_map(|e| {
                let file = e.file_name().to_string_lossy().into_owned();
                (file.starts_with(&prefix) && e.path().is_file()).then(|| {
                    let stamp = file.rsplit('-').next().unwrap_or_default().to_owned();
                    (stamp, e.path())
                })
            })
            .collect();
        found.sort();
        let surplus = found.len().saturating_sub(keep.max(1));
        for (_, path) in found.into_iter().take(surplus) {
            let _ = fs::remove_file(path);
        }
    }
}

/// Makes a file written by the engine owner-only (Linux; no-op elsewhere).
#[cfg_attr(not(unix), allow(clippy::unnecessary_wraps))] // fails only where it does something
fn restrict(path: &Path) -> Result<(), DbError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

/// `YYYYMMDDTHHMMSSZ`, a time stamp usable in a file name on every system.
fn compact_utc(time: SystemTime) -> String {
    crate::products::utc_timestamp(time).replace(['-', ':'], "")
}

/// One connection.
struct SqliteSession {
    connection: Connection,
    purpose: Purpose,
}

fn to_sql(value: &DbValue) -> Value {
    match value {
        DbValue::Null => Value::Null,
        DbValue::Integer(v) => Value::Integer(*v),
        DbValue::Real(v) => Value::Real(*v),
        DbValue::Text(v) => Value::Text(v.clone()),
        DbValue::Blob(v) => Value::Blob(v.clone()),
    }
}

fn from_sql(value: ValueRef<'_>) -> DbValue {
    match value {
        ValueRef::Null => DbValue::Null,
        ValueRef::Integer(v) => DbValue::Integer(v),
        ValueRef::Real(v) => DbValue::Real(v),
        ValueRef::Text(v) => DbValue::Text(String::from_utf8_lossy(v).into_owned()),
        ValueRef::Blob(v) => DbValue::Blob(v.to_vec()),
    }
}

/// The engine's error as a [`DbError`], without its message (it may name values or paths).
#[allow(clippy::needless_pass_by_value)] // the shape `map_err` calls
pub(crate) fn map_error(error: rusqlite::Error) -> DbError {
    match error {
        rusqlite::Error::SqliteFailure(failure, _) => match failure.code {
            ErrorCode::ConstraintViolation => DbError::Constraint,
            ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase => DbError::Corrupt,
            ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked => DbError::Busy,
            ErrorCode::OperationInterrupted => DbError::Timeout,
            ErrorCode::CannotOpen => DbError::Io("CannotOpen".into()),
            ErrorCode::PermissionDenied => DbError::Io("PermissionDenied".into()),
            ErrorCode::ReadOnly => DbError::Io("ReadOnly".into()),
            ErrorCode::DiskFull => DbError::Io("StorageFull".into()),
            ErrorCode::SystemIoFailure => DbError::Io("Other".into()),
            _ => DbError::Failed,
        },
        rusqlite::Error::InvalidParameterCount(..) | rusqlite::Error::InvalidColumnIndex(_) => {
            DbError::InvalidRequest("statement")
        }
        _ => DbError::Failed,
    }
}

impl Session for SqliteSession {
    fn kind(&self) -> BackendKind {
        BackendKind::Sqlite
    }

    fn execute(&mut self, sql: &str, params: &[DbValue]) -> Result<u64, DbError> {
        let mut statement = self.connection.prepare_cached(sql).map_err(map_error)?;
        // `VACUUM INTO` and pragmas return rows on some versions; run them as a query.
        if statement.readonly() || statement.column_count() > 0 {
            let mut rows = statement
                .query(params_from_iter(params.iter().map(to_sql)))
                .map_err(map_error)?;
            while rows.next().map_err(map_error)?.is_some() {}
            return Ok(0);
        }
        let changed = statement
            .execute(params_from_iter(params.iter().map(to_sql)))
            .map_err(map_error)?;
        Ok(u64::try_from(changed).unwrap_or(u64::MAX))
    }

    fn query_each(
        &mut self,
        sql: &str,
        params: &[DbValue],
        row: &mut dyn FnMut(&[DbValue]) -> Result<(), DbError>,
    ) -> Result<Vec<String>, DbError> {
        let mut statement = self.connection.prepare_cached(sql).map_err(map_error)?;
        let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
        let width = columns.len();
        let mut rows = statement
            .query(params_from_iter(params.iter().map(to_sql)))
            .map_err(map_error)?;
        let mut values = Vec::with_capacity(width);
        while let Some(found) = rows.next().map_err(map_error)? {
            values.clear();
            for index in 0..width {
                values.push(from_sql(found.get_ref(index).map_err(map_error)?));
            }
            row(&values)?;
        }
        Ok(columns)
    }

    fn set_deadline(&mut self, deadline: Option<Instant>) {
        // The handler runs every 200 virtual machine instructions: a statement that does not
        // return rows for a long time (a scan with a filter that matches nothing) is cancelled too.
        let handler = deadline.map(|limit| move || Instant::now() >= limit);
        let _ = self.connection.progress_handler(200, handler);
    }

    fn execute_script(&mut self, sql: &str) -> Result<(), DbError> {
        self.connection.execute_batch(sql).map_err(map_error)
    }

    fn begin(&mut self) -> Result<(), DbError> {
        let sql = match self.purpose {
            Purpose::Write => "BEGIN IMMEDIATE",
            Purpose::Read => "BEGIN",
        };
        self.connection.execute_batch(sql).map_err(map_error)
    }

    fn commit(&mut self) -> Result<(), DbError> {
        self.connection.execute_batch("COMMIT").map_err(map_error)
    }

    fn rollback(&mut self) -> Result<(), DbError> {
        self.connection.execute_batch("ROLLBACK").map_err(map_error)
    }

    fn defer_constraints(&mut self) -> Result<(), DbError> {
        self.connection
            .execute_batch("PRAGMA defer_foreign_keys = ON")
            .map_err(map_error)
    }

    fn tables(&mut self) -> Result<Vec<String>, DbError> {
        let mut tables = Vec::new();
        self.query_each(
            "SELECT name FROM sqlite_schema WHERE type = 'table' \
             AND name NOT LIKE 'sqlite!_%' ESCAPE '!' ORDER BY name",
            &[],
            &mut |row| {
                if let Some(DbValue::Text(name)) = row.first() {
                    tables.push(name.clone());
                }
                Ok(())
            },
        )?;
        Ok(tables)
    }

    fn upsert_statement(&self, table: &str, columns: &[&str], keys: &[&str]) -> String {
        let insert = crate::db::contract::insert_statement(table, columns);
        let updates: Vec<String> = columns
            .iter()
            .filter(|column| !keys.contains(column))
            .map(|column| format!("{column} = excluded.{column}"))
            .collect();
        if updates.is_empty() {
            format!("{insert} ON CONFLICT ({}) DO NOTHING", keys.join(", "))
        } else {
            format!(
                "{insert} ON CONFLICT ({}) DO UPDATE SET {}",
                keys.join(", "),
                updates.join(", ")
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upserts_update_the_other_columns_or_do_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let backend = SqliteBackend::new(dir.path().join("x.sqlite"));
        backend.prepare().unwrap();
        let session = backend.connect(Purpose::Write).unwrap();
        assert_eq!(
            session.upsert_statement("t", &["a", "b"], &["a"]),
            "INSERT INTO t (a, b) VALUES (?, ?) ON CONFLICT (a) DO UPDATE SET b = excluded.b"
        );
        assert_eq!(
            session.upsert_statement("t", &["a"], &["a"]),
            "INSERT INTO t (a) VALUES (?) ON CONFLICT (a) DO NOTHING"
        );
    }

    #[test]
    fn time_stamps_in_file_names_have_no_separator() {
        let stamp = compact_utc(std::time::UNIX_EPOCH + Duration::from_secs(86_400 + 3_661));
        assert_eq!(stamp, "19700102T010101Z");
    }
}
