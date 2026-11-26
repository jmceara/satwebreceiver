// SPDX-License-Identifier: GPL-3.0-or-later

//! The logical export (task 154): every row of every table in a portable, versioned format that
//! does not depend on the engine, so it restores into any backend (task 030 backs up with it, task
//! 237 transfers between backends with it).
//!
//! Format `satwebreceiver-database-export`, version 1: UTF-8 JSON Lines.
//!
//! 1. A header: `{"format", "formatVersion", "schemaVersion", "migrations": [{"version", "name"}],
//!    "source", "application", "exportedAt"}` (`exportedAt` in microseconds since the epoch, UTC).
//! 2. For each table, sorted by name: `{"table": name, "columns": [names]}`, then one
//!    `{"row": [values]}` per row. A value is `null`, `{"i": integer}`, `{"r": real}`,
//!    `{"t": text}` or `{"b": hexadecimal bytes}`.
//! 3. A trailer: `{"end": true, "tables": count, "rows": count}`.
//!
//! The migration bookkeeping is described by the header and is not exported as rows: each backend
//! records its own checksums. An import needs a store at the same schema version, with the same
//! migrations, and holding no record.

use std::fs;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use super::contract::{Session, is_portable_identifier};
use super::error::DbError;
use super::migrations::{self, BOOKKEEPING_TABLE, Migration};
use super::value::{DbValue, micros_from_time};

/// Name of the format.
pub const EXPORT_FORMAT: &str = "satwebreceiver-database-export";
/// Version of the format.
pub const EXPORT_FORMAT_VERSION: u64 = 1;
/// Longest line read by an import, in bytes.
pub const MAX_LINE_BYTES: u64 = 16 << 20;

/// What an export or an import covered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSummary {
    /// Schema version of the store.
    pub schema_version: u32,
    /// Tables written or read.
    pub tables: usize,
    /// Rows written or read.
    pub rows: u64,
}

fn encode(value: &DbValue) -> Value {
    match value {
        DbValue::Null => Value::Null,
        DbValue::Integer(v) => json!({ "i": v }),
        DbValue::Real(v) => json!({ "r": v }),
        DbValue::Text(v) => json!({ "t": v }),
        DbValue::Blob(v) => {
            let mut hex = String::with_capacity(v.len() * 2);
            for byte in v {
                hex.push(char::from(HEX[usize::from(byte >> 4)]));
                hex.push(char::from(HEX[usize::from(byte & 0x0f)]));
            }
            json!({ "b": hex })
        }
    }
}

const HEX: &[u8; 16] = b"0123456789abcdef";

fn decode(value: &Value) -> Result<DbValue, DbError> {
    const BAD: DbError = DbError::ExportInvalid("value");
    let Value::Object(map) = value else {
        return if value.is_null() {
            Ok(DbValue::Null)
        } else {
            Err(BAD)
        };
    };
    let (key, inner) = map.iter().next().filter(|_| map.len() == 1).ok_or(BAD)?;
    match key.as_str() {
        "i" => inner.as_i64().map(DbValue::Integer).ok_or(BAD),
        "r" => inner.as_f64().map(DbValue::Real).ok_or(BAD),
        "t" => inner.as_str().map(DbValue::text).ok_or(BAD),
        "b" => {
            let text = inner.as_str().ok_or(BAD)?.as_bytes();
            if text.len() % 2 != 0 {
                return Err(BAD);
            }
            let digit = |c: u8| (c as char).to_digit(16).ok_or(BAD);
            text.chunks(2)
                .map(|pair| u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).map_err(|_| BAD))
                .collect::<Result<Vec<u8>, DbError>>()
                .map(DbValue::Blob)
        }
        _ => Err(BAD),
    }
}

fn line(out: &mut impl Write, value: &Value) -> Result<(), DbError> {
    serde_json::to_writer(&mut *out, value).map_err(|_| DbError::Failed)?;
    out.write_all(b"\n")?;
    Ok(())
}

/// The tables whose rows an export carries.
fn data_tables(session: &mut dyn Session) -> Result<Vec<String>, DbError> {
    let tables: Vec<String> = session
        .tables()?
        .into_iter()
        .filter(|t| t != BOOKKEEPING_TABLE)
        .collect();
    if tables.iter().all(|t| is_portable_identifier(t)) {
        Ok(tables)
    } else {
        // Every table comes from a migration; another name means the store was changed by hand.
        Err(DbError::Corrupt)
    }
}

/// Writes the export of the store to `out`, from one read transaction (a consistent snapshot).
pub fn export(
    session: &mut dyn Session,
    known: &[Migration],
    out: &mut impl Write,
    app_version: &str,
) -> Result<ExportSummary, DbError> {
    session.begin()?;
    let result = export_in_transaction(session, known, out, app_version);
    let _ = session.commit();
    result
}

fn export_in_transaction(
    session: &mut dyn Session,
    known: &[Migration],
    out: &mut impl Write,
    app_version: &str,
) -> Result<ExportSummary, DbError> {
    let applied = migrations::applied(session)?;
    let version = migrations::verify(&applied, known, session.kind())?;
    let listed: Vec<Value> = applied
        .iter()
        .map(|a| json!({ "version": a.number, "name": a.name }))
        .collect();
    line(
        out,
        &json!({
            "format": EXPORT_FORMAT,
            "formatVersion": EXPORT_FORMAT_VERSION,
            "schemaVersion": version,
            "migrations": listed,
            "source": session.kind().name(),
            "application": app_version,
            "exportedAt": micros_from_time(SystemTime::now()),
        }),
    )?;
    let tables = data_tables(session)?;
    let mut rows = 0u64;
    for table in &tables {
        let columns = columns_of(session, table)?;
        line(out, &json!({ "table": table, "columns": columns }))?;
        let sql = format!("SELECT {} FROM {table} ORDER BY 1", columns.join(", "));
        let mut write_error = None;
        session.query_each(&sql, &[], &mut |row| {
            let values: Vec<Value> = row.iter().map(encode).collect();
            if let Err(error) = line(out, &json!({ "row": values })) {
                write_error = Some(error.clone());
                return Err(error);
            }
            rows += 1;
            Ok(())
        })?;
        if let Some(error) = write_error {
            return Err(error);
        }
    }
    line(
        out,
        &json!({ "end": true, "tables": tables.len(), "rows": rows }),
    )?;
    out.flush()?;
    Ok(ExportSummary {
        schema_version: version,
        tables: tables.len(),
        rows,
    })
}

/// The column names of a table (checked identifiers).
fn columns_of(session: &mut dyn Session, table: &str) -> Result<Vec<String>, DbError> {
    if !is_portable_identifier(table) {
        return Err(DbError::InvalidRequest("identifier"));
    }
    let columns =
        session.query_each(&format!("SELECT * FROM {table} LIMIT 0"), &[], &mut |_| {
            Ok(())
        })?;
    if columns.iter().all(|c| is_portable_identifier(c)) {
        Ok(columns)
    } else {
        Err(DbError::Corrupt)
    }
}

/// Writes the export to `destination` (which must not exist): under a temporary name, owner-only,
/// renamed when complete.
pub fn export_to_file(
    session: &mut dyn Session,
    known: &[Migration],
    destination: &Path,
    app_version: &str,
) -> Result<ExportSummary, DbError> {
    if destination.exists() {
        return Err(DbError::Io("AlreadyExists".into()));
    }
    let mut partial = destination.as_os_str().to_owned();
    partial.push(".part");
    let partial = std::path::PathBuf::from(partial);
    let file = owner_only_file(&partial)?;
    let mut out = BufWriter::new(file);
    let result = export(session, known, &mut out, app_version).and_then(|summary| {
        let file = out
            .into_inner()
            .map_err(|e| DbError::from(e.into_error()))?;
        file.sync_all()?;
        Ok(summary)
    });
    match result {
        Ok(summary) => {
            fs::rename(&partial, destination)?;
            Ok(summary)
        }
        Err(error) => {
            let _ = fs::remove_file(&partial);
            Err(error)
        }
    }
}

fn owner_only_file(path: &Path) -> Result<fs::File, DbError> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(path)?)
}

/// Reads one line of at most [`MAX_LINE_BYTES`].
fn next_line(input: &mut impl BufRead) -> Result<Option<Map<String, Value>>, DbError> {
    let mut buffer = Vec::new();
    let read = input
        .by_ref()
        .take(MAX_LINE_BYTES + 1)
        .read_until(b'\n', &mut buffer)?;
    if read == 0 {
        return Ok(None);
    }
    if u64::try_from(buffer.len()).unwrap_or(u64::MAX) > MAX_LINE_BYTES {
        return Err(DbError::ExportInvalid("line too long"));
    }
    match serde_json::from_slice(&buffer) {
        Ok(Value::Object(map)) => Ok(Some(map)),
        _ => Err(DbError::ExportInvalid("line")),
    }
}

/// Restores an export into an empty store at the same schema version, in one transaction with
/// the foreign keys checked at its end. The store information row of the target is replaced.
pub fn import(
    session: &mut dyn Session,
    known: &[Migration],
    input: &mut impl BufRead,
) -> Result<ExportSummary, DbError> {
    load(session, known, input, false)
}

/// Replaces every record of the store by those of an export at the same schema version (a
/// restore, task 030), in one transaction with the foreign keys checked at its end: all or
/// nothing. The store information row of the target is kept.
pub fn replace(
    session: &mut dyn Session,
    known: &[Migration],
    input: &mut impl BufRead,
) -> Result<ExportSummary, DbError> {
    load(session, known, input, true)
}

fn load(
    session: &mut dyn Session,
    known: &[Migration],
    input: &mut impl BufRead,
    replacing: bool,
) -> Result<ExportSummary, DbError> {
    let header = next_line(input)?.ok_or(DbError::ExportInvalid("empty"))?;
    if header.get("format").and_then(Value::as_str) != Some(EXPORT_FORMAT)
        || header.get("formatVersion").and_then(Value::as_u64) != Some(EXPORT_FORMAT_VERSION)
    {
        return Err(DbError::ExportInvalid("format"));
    }
    let applied = migrations::applied(session)?;
    let version = migrations::verify(&applied, known, session.kind())?;
    let listed: Vec<(u64, String)> = applied
        .iter()
        .map(|a| (u64::from(a.number), a.name.clone()))
        .collect();
    let found: Option<Vec<(u64, String)>> =
        header
            .get("migrations")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|m| {
                        Some((
                            m.get("version")?.as_u64()?,
                            m.get("name")?.as_str()?.to_owned(),
                        ))
                    })
                    .collect()
            });
    if header.get("schemaVersion").and_then(Value::as_u64) != Some(u64::from(version))
        || found.as_ref() != Some(&listed)
    {
        return Err(DbError::ExportInvalid("schema version"));
    }
    let targets = data_tables(session)?;
    super::contract::transaction(session, |session| {
        session.defer_constraints()?;
        for table in &targets {
            if table == STORE_INFO {
                if !replacing {
                    session.execute("DELETE FROM store_info", &[])?;
                }
                continue;
            }
            if replacing {
                session.execute(&format!("DELETE FROM {table}"), &[])?;
                continue;
            }
            let rows =
                super::contract::query(session, &format!("SELECT 1 FROM {table} LIMIT 1"), &[])?;
            if !rows.rows.is_empty() {
                return Err(DbError::NotEmpty);
            }
        }
        import_rows(session, &targets, input, version, replacing)
    })
}

/// The table of the store information: one row describing the store itself.
const STORE_INFO: &str = "store_info";

fn import_rows(
    session: &mut dyn Session,
    targets: &[String],
    input: &mut impl BufRead,
    version: u32,
    keep_store_info: bool,
) -> Result<ExportSummary, DbError> {
    // The insert of the current table and its width; no statement while the rows are skipped.
    let mut statement: Option<(Option<String>, usize)> = None;
    let mut seen = Vec::new();
    let mut rows = 0u64;
    loop {
        let line = next_line(input)?.ok_or(DbError::ExportInvalid("no trailer"))?;
        if let Some(table) = line.get("table").and_then(Value::as_str) {
            if !targets.iter().any(|t| t == table) || seen.iter().any(|t| t == table) {
                return Err(DbError::ExportInvalid("table"));
            }
            let columns: Vec<String> = line
                .get("columns")
                .and_then(Value::as_array)
                .ok_or(DbError::ExportInvalid("columns"))?
                .iter()
                .map(|c| c.as_str().map(str::to_owned))
                .collect::<Option<_>>()
                .ok_or(DbError::ExportInvalid("columns"))?;
            let mut expected = columns_of(session, table)?;
            let mut given = columns.clone();
            expected.sort();
            given.sort();
            if expected != given {
                return Err(DbError::ExportInvalid("columns"));
            }
            let names: Vec<&str> = columns.iter().map(String::as_str).collect();
            let insert = (!(keep_store_info && table == STORE_INFO))
                .then(|| super::contract::insert_statement(table, &names));
            statement = Some((insert, columns.len()));
            seen.push(table.to_owned());
        } else if let Some(values) = line.get("row").and_then(Value::as_array) {
            let (sql, width) = statement.as_ref().ok_or(DbError::ExportInvalid("row"))?;
            if values.len() != *width {
                return Err(DbError::ExportInvalid("row width"));
            }
            let values = values.iter().map(decode).collect::<Result<Vec<_>, _>>()?;
            if let Some(sql) = sql {
                super::contract::execute(session, sql, &values)?;
            }
            rows += 1;
        } else if line.get("end").and_then(Value::as_bool) == Some(true) {
            if line.get("rows").and_then(Value::as_u64) != Some(rows) {
                return Err(DbError::ExportInvalid("row count"));
            }
            return Ok(ExportSummary {
                schema_version: version,
                tables: seen.len(),
                rows,
            });
        } else {
            return Err(DbError::ExportInvalid("line"));
        }
    }
}

/// Restores an export file (see [`import`]).
pub fn import_from_file(
    session: &mut dyn Session,
    known: &[Migration],
    source: &Path,
) -> Result<ExportSummary, DbError> {
    let mut input = BufReader::new(fs::File::open(source)?);
    import(session, known, &mut input)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_encode_and_decode_without_loss() {
        for value in [
            DbValue::Null,
            DbValue::Integer(i64::MIN),
            DbValue::Integer(i64::MAX),
            DbValue::Real(-1.25e-300),
            DbValue::text("é \u{1F6F0} \"quoted\"\n"),
            DbValue::Blob((0..=255).collect()),
            DbValue::Blob(Vec::new()),
        ] {
            assert_eq!(decode(&encode(&value)).unwrap(), value);
        }
        for bad in [
            json!(1),
            json!({ "x": 1 }),
            json!({ "b": "abc" }),
            json!({ "b": "zz" }),
            json!({ "i": 1, "t": "a" }),
        ] {
            assert!(decode(&bad).is_err(), "{bad}");
        }
    }
}
