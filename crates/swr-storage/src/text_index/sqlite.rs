// SPDX-License-Identifier: GPL-3.0-or-later

//! The SQLite implementation of the text store (task 376): the default engine of the index. It uses
//! the `Database` threads of the storage layer (one writer, readers) over its own file
//! (`text-index.sqlite`, [`crate::db::migrations::TEXT_INDEX_MIGRATIONS`]). Every statement uses bound
//! parameters; table and column names are constants of the catalogue of fields, never input.
//!
//! This module is the only one of the index that knows SQL. The filter tree is turned into a `WHERE`
//! fragment by [`where_clause`], which agrees with the in-memory matcher of the buffer: a comparison
//! with a missing value is false, a negation is made two-valued.

use std::time::Instant;

use crate::db::contract::{execute, query, transaction};
use crate::db::{Database, DbValue};

use super::fields::{FieldKind, FieldValue, TextContent, TextRecord, TextSource};
use super::filter::{Condition, Filter, FtsQuery, Operator};
use super::{Plan, StoreStats, TableStats, TextError, TextStore, WriteBatch, WriteReport};

/// The text store over a [`Database`] opened with the text index migrations.
#[derive(Clone, Debug)]
pub struct SqliteTextStore {
    database: Database,
}

impl SqliteTextStore {
    /// A store over `database`.
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }
}

fn to_db(value: &FieldValue) -> DbValue {
    match value {
        FieldValue::Null => DbValue::Null,
        FieldValue::Integer(v) => DbValue::Integer(*v),
        FieldValue::Real(v) => DbValue::Real(*v),
        FieldValue::Text(v) => DbValue::Text(v.clone()),
    }
}

fn from_db(value: &DbValue) -> FieldValue {
    match value {
        DbValue::Integer(v) => FieldValue::Integer(*v),
        DbValue::Real(v) => FieldValue::Real(*v),
        DbValue::Text(v) => FieldValue::Text(v.clone()),
        DbValue::Null | DbValue::Blob(_) => FieldValue::Null,
    }
}

fn opt_int(value: Option<i64>) -> DbValue {
    value.map_or(DbValue::Null, DbValue::Integer)
}

fn opt_real(value: Option<f64>) -> DbValue {
    value
        .filter(|v| v.is_finite())
        .map_or(DbValue::Null, DbValue::Real)
}

/// The text without NUL (the portable model refuses it).
fn clean(text: &str) -> DbValue {
    if text.contains('\0') {
        DbValue::Text(text.replace('\0', ""))
    } else {
        DbValue::Text(text.to_owned())
    }
}

// ---- The filter as SQL. ----

/// The `WHERE` fragment of a filter and its parameters (appended to `params`).
///
/// # Errors
///
/// A field that the source does not have.
pub fn where_clause(
    filter: &Filter,
    source: TextSource,
    params: &mut Vec<DbValue>,
) -> Result<String, TextError> {
    Ok(match filter {
        Filter::And(children) if children.is_empty() => "1".to_owned(),
        Filter::Or(children) if children.is_empty() => "0".to_owned(),
        Filter::And(children) => join(children, " AND ", source, params)?,
        Filter::Or(children) => join(children, " OR ", source, params)?,
        Filter::Not(child) => {
            format!(
                "NOT COALESCE(({}), 0)",
                where_clause(child, source, params)?
            )
        }
        Filter::Condition(condition) => condition_sql(condition, source, params)?,
    })
}

fn join(
    children: &[Filter],
    glue: &str,
    source: TextSource,
    params: &mut Vec<DbValue>,
) -> Result<String, TextError> {
    let parts = children
        .iter()
        .map(|c| where_clause(c, source, params))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(format!("({})", parts.join(glue)))
}

fn condition_sql(
    condition: &Condition,
    source: TextSource,
    params: &mut Vec<DbValue>,
) -> Result<String, TextError> {
    let def = source
        .field(&condition.field)
        .ok_or(TextError::UnknownField)?;
    let column = def.name;
    let one = |value: &FieldValue, params: &mut Vec<DbValue>| {
        params.push(to_db(value));
    };
    Ok(match &condition.operator {
        Operator::Eq(v) => {
            one(v, params);
            format!("{column} = ?")
        }
        Operator::Ne(v) => {
            one(v, params);
            format!("{column} <> ?")
        }
        Operator::Gt(v) => {
            one(v, params);
            format!("{column} > ?")
        }
        Operator::Ge(v) => {
            one(v, params);
            format!("{column} >= ?")
        }
        Operator::Lt(v) => {
            one(v, params);
            format!("{column} < ?")
        }
        Operator::Le(v) => {
            one(v, params);
            format!("{column} <= ?")
        }
        Operator::Between(a, b) => {
            one(a, params);
            one(b, params);
            format!("{column} BETWEEN ? AND ?")
        }
        Operator::In(values) | Operator::NotIn(values) => {
            let marks = vec!["?"; values.len()].join(", ");
            for v in values {
                one(v, params);
            }
            let not = if matches!(condition.operator, Operator::NotIn(_)) {
                "NOT "
            } else {
                ""
            };
            format!("{column} {not}IN ({marks})")
        }
        Operator::Contains(t) => {
            params.push(DbValue::Text(t.to_ascii_lowercase()));
            format!("instr(lower({column}), ?) > 0")
        }
        Operator::StartsWith(t) => {
            let n = t.chars().count();
            params.push(DbValue::Text(t.to_ascii_lowercase()));
            format!("substr(lower({column}), 1, {n}) = ?")
        }
        Operator::EndsWith(t) => {
            let n = t.chars().count();
            if n == 0 {
                format!("{column} IS NOT NULL")
            } else {
                params.push(DbValue::Text(t.to_ascii_lowercase()));
                format!("substr(lower({column}), -{n}) = ?")
            }
        }
        Operator::IsEmpty if def.kind == FieldKind::Text => {
            format!("({column} IS NULL OR {column} = '')")
        }
        Operator::IsEmpty => format!("{column} IS NULL"),
        Operator::NotEmpty if def.kind == FieldKind::Text => {
            format!("({column} IS NOT NULL AND {column} <> '')")
        }
        Operator::NotEmpty => format!("{column} IS NOT NULL"),
        Operator::Match(text) => {
            let expression = FtsQuery::parse(text)
                .ok_or(TextError::InvalidFilter("empty full-text query"))?
                .expression();
            params.push(DbValue::Text(expression));
            let fts = source.fts_table();
            format!("id IN (SELECT rowid FROM {fts} WHERE {fts} MATCH ?)")
        }
    })
}

/// The statement of a select and its parameters.
fn select_sql(
    plan: &Plan,
    filter: Option<&Filter>,
    below_id: i64,
    limit: u64,
) -> Result<(String, Vec<DbValue>), TextError> {
    let columns = plan
        .select
        .iter()
        .map(|d| d.name)
        .collect::<Vec<_>>()
        .join(", ");
    // `+id` keeps the engine from walking the rowid for the bound: the order and the filters pick
    // the index.
    let mut params = vec![DbValue::Integer(below_id)];
    let mut sql = format!(
        "SELECT {columns} FROM {} WHERE +id < ?",
        plan.source.table()
    );
    if let Some(filter) = filter {
        let fragment = where_clause(filter, plan.source, &mut params)?;
        sql.push_str(" AND ");
        sql.push_str(&fragment);
    }
    sql.push_str(" ORDER BY ");
    for (position, descending) in &plan.sort {
        sql.push_str(plan.select[*position].name);
        sql.push_str(if *descending { " DESC, " } else { " ASC, " });
    }
    sql.push_str(if plan.id_descending {
        "id DESC"
    } else {
        "id ASC"
    });
    sql.push_str(" LIMIT ?");
    params.push(DbValue::Integer(i64::try_from(limit).unwrap_or(i64::MAX)));
    Ok((sql, params))
}

/// The statement and parameters of the main select of a query, for `EXPLAIN QUERY PLAN` in the tests
/// and for the documentation.
///
/// # Errors
///
/// A field that the source does not have.
pub fn select_statement(
    plan: &Plan,
    filter: Option<&Filter>,
    below_id: i64,
    limit: u64,
) -> Result<(String, Vec<DbValue>), TextError> {
    select_sql(plan, filter, below_id, limit)
}

// ---- Writing. ----

const BULLETIN_INSERT: &str = "INSERT INTO text_bulletins \
    (id, received_at, issued_at, satellite, station, wmo_header, office, product, class, tier, \
     name, header, size, truncated, checksum, file_id, text) \
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
    ON CONFLICT (checksum) DO NOTHING";

const DCS_INSERT: &str = "INSERT INTO text_dcs_messages \
    (id, received_at, address, carrier_start, carrier_end, signal_dbm, freq_offset_hz, \
     phase_noise_deg, modulation, data_rate, channel, spacecraft, parity_errors, crc_ok, size, \
     truncated, payload, text) \
    VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)";

fn size_value(record: &TextRecord) -> DbValue {
    DbValue::Integer(i64::try_from(record.size).unwrap_or(i64::MAX))
}

fn insert_params(record: &TextRecord) -> (&'static str, Vec<DbValue>) {
    match &record.content {
        TextContent::Bulletin(b) => (
            BULLETIN_INSERT,
            vec![
                DbValue::Integer(record.id),
                DbValue::Integer(b.received_at),
                DbValue::Integer(b.issued_at),
                clean(&b.satellite),
                clean(&b.station),
                clean(&b.wmo_header),
                clean(&b.office),
                clean(&b.product),
                clean(&b.class),
                DbValue::Text(b.tier.to_string()),
                clean(&b.name),
                clean(&record.header()),
                size_value(record),
                DbValue::from_bool(record.truncated),
                clean(&b.checksum),
                b.file_id.as_deref().map_or(DbValue::Null, clean),
                clean(&record.text),
            ],
        ),
        TextContent::Dcs(d) => (
            DCS_INSERT,
            vec![
                DbValue::Integer(record.id),
                DbValue::Integer(d.received_at),
                clean(&d.address),
                opt_int(d.carrier_start),
                opt_int(d.carrier_end),
                opt_real(d.signal_dbm),
                opt_real(d.freq_offset_hz),
                opt_real(d.phase_noise_deg),
                clean(&d.modulation),
                opt_int(d.data_rate),
                opt_int(d.channel),
                clean(&d.spacecraft),
                opt_int(d.parity_errors),
                d.crc_ok
                    .map_or(DbValue::Null, |v| DbValue::Integer(i64::from(v))),
                size_value(record),
                DbValue::from_bool(record.truncated),
                DbValue::Blob(d.payload.clone()),
                clean(&record.text),
            ],
        ),
    }
}

/// Runs a read with a time limit: the limit is removed again whatever the outcome, because the
/// reader connection serves other statements afterwards.
fn with_deadline(
    session: &mut dyn crate::db::contract::Session,
    deadline: Option<Instant>,
    sql: &str,
    params: &[DbValue],
) -> Result<crate::db::Rows, crate::db::DbError> {
    if deadline.is_some() {
        session.set_deadline(deadline);
    }
    let rows = query(session, sql, params);
    if deadline.is_some() {
        session.set_deadline(None);
    }
    rows
}

/// A database error as a text error: the cancelled statement keeps its own variant.
fn map_db(error: crate::db::DbError) -> TextError {
    match error {
        crate::db::DbError::Timeout => TextError::Timeout,
        other => TextError::Database(other),
    }
}

fn first_int(rows: &crate::db::Rows) -> i64 {
    rows.rows
        .first()
        .and_then(|r| r.first())
        .and_then(DbValue::as_i64)
        .unwrap_or(0)
}

impl TextStore for SqliteTextStore {
    fn last_id(&self) -> Result<i64, TextError> {
        Ok(self.database.read_blocking(|session| {
            let a = query(
                session,
                "SELECT COALESCE(MAX(id), 0) FROM text_bulletins",
                &[],
            )?;
            let b = query(
                session,
                "SELECT COALESCE(MAX(id), 0) FROM text_dcs_messages",
                &[],
            )?;
            Ok(first_int(&a).max(first_int(&b)))
        })?)
    }

    fn write(&self, batch: &WriteBatch) -> Result<WriteReport, TextError> {
        let records = batch.records.clone();
        let detach = batch.detach_files.clone();
        let delete = batch.delete_files.clone();
        Ok(self.database.write_blocking(move |session| {
            transaction(session, |session| {
                let mut report = WriteReport::default();
                for record in &records {
                    let (sql, params) = insert_params(record);
                    let changed = execute(session, sql, &params)?;
                    report.inserted += changed;
                    report.duplicates += 1 - changed.min(1);
                }
                for id in &detach {
                    execute(
                        session,
                        "UPDATE text_bulletins SET file_id = NULL WHERE file_id = ?",
                        &[DbValue::text(id.clone())],
                    )?;
                }
                for id in &delete {
                    execute(
                        session,
                        "DELETE FROM text_bulletins WHERE file_id = ?",
                        &[DbValue::text(id.clone())],
                    )?;
                }
                Ok(report)
            })
        })?)
    }

    fn select(
        &self,
        plan: &Plan,
        filter: Option<&Filter>,
        below_id: i64,
        limit: u64,
        deadline: Option<Instant>,
    ) -> Result<Vec<Vec<FieldValue>>, TextError> {
        let (sql, params) = select_sql(plan, filter, below_id, limit)?;
        let rows = self
            .database
            .read_blocking(move |session| with_deadline(session, deadline, &sql, &params))
            .map_err(map_db)?;
        Ok(rows
            .rows
            .iter()
            .map(|row| row.iter().map(from_db).collect())
            .collect())
    }

    fn count(
        &self,
        source: TextSource,
        filter: Option<&Filter>,
        below_id: i64,
        deadline: Option<Instant>,
    ) -> Result<u64, TextError> {
        let mut params = vec![DbValue::Integer(below_id)];
        let mut sql = format!("SELECT count(*) FROM {} WHERE +id < ?", source.table());
        if let Some(filter) = filter {
            let fragment = where_clause(filter, source, &mut params)?;
            sql.push_str(" AND ");
            sql.push_str(&fragment);
        }
        let rows = self
            .database
            .read_blocking(move |session| with_deadline(session, deadline, &sql, &params))
            .map_err(map_db)?;
        Ok(u64::try_from(first_int(&rows)).unwrap_or(0))
    }

    fn delete_before(&self, source: TextSource, cutoff: i64, limit: u32) -> Result<u64, TextError> {
        let table = source.table();
        let sql = format!(
            "DELETE FROM {table} WHERE id IN \
             (SELECT id FROM {table} WHERE received_at < ? ORDER BY received_at LIMIT ?)"
        );
        Ok(self.database.write_blocking(move |session| {
            transaction(session, |session| {
                execute(
                    session,
                    &sql,
                    &[DbValue::Integer(cutoff), DbValue::Integer(i64::from(limit))],
                )
            })
        })?)
    }

    fn evict_oldest(&self, source: TextSource, rows: u32) -> Result<u64, TextError> {
        let table = source.table();
        let sql =
            format!("DELETE FROM {table} WHERE id IN (SELECT id FROM {table} ORDER BY id LIMIT ?)");
        Ok(self.database.write_blocking(move |session| {
            transaction(session, |session| {
                execute(session, &sql, &[DbValue::Integer(i64::from(rows))])
            })
        })?)
    }

    fn compact(&self) -> Result<(), TextError> {
        Ok(self.database.write_blocking(move |session| {
            // Deleting rows leaves tombstones in the full-text segments; `optimize` merges them
            // away so that the space the rows held is really free.
            for source in TextSource::ALL {
                let fts = source.fts_table();
                execute(
                    session,
                    &format!("INSERT INTO {fts} ({fts}) VALUES ('optimize')"),
                    &[],
                )?;
            }
            Ok(())
        })?)
    }

    fn stats(&self) -> Result<StoreStats, TextError> {
        let file_bytes = self.database.info().size_bytes.unwrap_or(0);
        let mut stats = self.database.read_blocking(|session| {
            let mut out = StoreStats::default();
            for source in TextSource::ALL {
                let rows = query(
                    session,
                    &format!(
                        "SELECT count(*), min(received_at), max(received_at) FROM {}",
                        source.table()
                    ),
                    &[],
                )?;
                let row = rows.rows.first().cloned().unwrap_or_default();
                let table = TableStats {
                    rows: row
                        .first()
                        .and_then(DbValue::as_i64)
                        .and_then(|n| u64::try_from(n).ok())
                        .unwrap_or(0),
                    oldest: row.get(1).and_then(DbValue::as_i64),
                    newest: row.get(2).and_then(DbValue::as_i64),
                };
                match source {
                    TextSource::Bulletins => out.bulletins = table,
                    TextSource::Dcs => out.dcs = table,
                }
            }
            let pragma = |session: &mut dyn crate::db::Session, name: &str| {
                query(session, &format!("PRAGMA {name}"), &[]).map(|r| first_int(&r))
            };
            let pages = pragma(session, "page_count")?;
            let free = pragma(session, "freelist_count")?;
            let size = pragma(session, "page_size")?;
            out.used_bytes = u64::try_from((pages - free).max(0) * size).unwrap_or(0);
            Ok(out)
        })?;
        stats.file_bytes = file_bytes;
        Ok(stats)
    }
}
