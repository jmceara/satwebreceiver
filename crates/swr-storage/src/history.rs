// SPDX-License-Identifier: GPL-3.0-or-later

//! The history of a product (task 093, table `product_history`): what happened to it since its
//! reception, append-only. There is no update and no delete here: an entry leaves the table only
//! with its product (the reference is removed). The history is operational data that cannot be
//! rebuilt from the files, so it is part of every backup: the logical export
//! ([`crate::db::export`]) covers every table.
//!
//! The kind is an open set (a short identifier), so a later task adds entries without a schema
//! change; the kinds of this version are the `KIND_*` constants.
//!
//! Operations marked `_blocking` are for a dedicated thread, never a runtime worker.

use std::collections::HashMap;
use std::time::SystemTime;

use crate::db::contract::{PAGE, insert_many, page_params, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};

/// The product was received (the reception chain delivered it).
pub const KIND_RECEIVED: &str = "received";
/// The product file was stored.
pub const KIND_STORED: &str = "stored";
/// The product was added to the index.
pub const KIND_INDEXED: &str = "indexed";
/// The reception status changed.
pub const KIND_STATUS_CHANGED: &str = "status_changed";
/// The product was indexed again from its file.
pub const KIND_REINDEXED: &str = "reindexed";
/// A rendition (preview, tiles, display) was created.
pub const KIND_RENDITION_CREATED: &str = "rendition_created";
/// The product was exported (task 095 appends it).
pub const KIND_EXPORTED: &str = "exported";
/// The original was stored again as a smaller lossless file (task 223): the detail has the sizes
/// before and after, the policy and the pixel checksum.
pub const KIND_COMPACTED: &str = "compacted";
/// The original was replaced by a reduced version (task 224, irreversible): the detail has the
/// sizes, the policy and the parameters.
pub const KIND_REDUCED: &str = "reduced";

/// Largest detail, in octets of JSON text.
pub const MAX_DETAIL_BYTES: usize = 1_024;
/// Longest kind, in characters.
pub const MAX_KIND_CHARS: usize = 32;
/// Most entries of one page.
pub const MAX_PAGE: u32 = 200;

const COLUMNS: &[&str] = &["file_id", "seq", "at", "kind", "detail"];

/// Whether `kind` is acceptable: 1 to [`MAX_KIND_CHARS`] of lowercase letters, digits and `_`.
#[must_use]
pub fn is_valid_kind(kind: &str) -> bool {
    !kind.is_empty()
        && kind.len() <= MAX_KIND_CHARS
        && kind
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// An entry to append.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewEntry {
    /// The product identifier.
    pub id: String,
    /// When it happened (UTC).
    pub at: SystemTime,
    /// The kind (see [`is_valid_kind`]).
    pub kind: String,
    /// A small JSON object (at most [`MAX_DETAIL_BYTES`]); `{}` when there is nothing to say.
    pub detail: String,
}

/// A stored entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The position in the history of the product, from 1.
    pub seq: u64,
    /// When it happened (UTC).
    pub at: SystemTime,
    /// The kind.
    pub kind: String,
    /// The detail, a JSON object as text.
    pub detail: String,
}

impl Entry {
    fn from_row(row: &[DbValue]) -> Option<Self> {
        Some(Self {
            seq: u64::try_from(row.first()?.as_i64()?).ok()?,
            at: time_from_micros(row.get(1)?.as_i64()?),
            kind: row.get(2)?.as_str()?.to_owned(),
            detail: row.get(3)?.as_str()?.to_owned(),
        })
    }
}

/// Appends `entries` in order, all or nothing, each product's sequence continuing from its last.
///
/// # Errors
///
/// The database error; a constraint error when a product has no file reference;
/// `InvalidRequest` for an invalid kind or a detail over [`MAX_DETAIL_BYTES`].
pub fn append_blocking(database: &Database, entries: &[NewEntry]) -> Result<(), DbError> {
    if entries.is_empty() {
        return Ok(());
    }
    if entries
        .iter()
        .any(|e| !is_valid_kind(&e.kind) || e.detail.len() > MAX_DETAIL_BYTES)
    {
        return Err(DbError::InvalidRequest("history entry"));
    }
    let entries = entries.to_vec();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let mut last: HashMap<String, i64> = HashMap::new();
            let mut rows = Vec::with_capacity(entries.len());
            for entry in &entries {
                if !last.contains_key(&entry.id) {
                    let found = query(
                        session,
                        "SELECT MAX(seq) FROM product_history WHERE file_id = ?",
                        &[DbValue::text(entry.id.clone())],
                    )?;
                    let found = found
                        .rows
                        .first()
                        .and_then(|row| row.first())
                        .and_then(DbValue::as_i64)
                        .unwrap_or(0);
                    last.insert(entry.id.clone(), found);
                }
                let seq = last.get_mut(&entry.id).map_or(1, |n| {
                    *n += 1;
                    *n
                });
                rows.push(vec![
                    DbValue::text(entry.id.clone()),
                    DbValue::Integer(seq),
                    DbValue::from_time(entry.at),
                    DbValue::text(entry.kind.clone()),
                    DbValue::text(entry.detail.clone()),
                ]);
            }
            insert_many(session, "product_history", COLUMNS, &rows)?;
            Ok(())
        })
    })
}

/// A page of the history of product `id`, newest first, and the total number of entries.
///
/// # Errors
///
/// The database error.
pub async fn list(
    database: &Database,
    id: &str,
    limit: u32,
    offset: u64,
) -> Result<(Vec<Entry>, u64), DbError> {
    let id = id.to_owned();
    let limit = limit.clamp(1, MAX_PAGE);
    database
        .read(move |session| {
            let mut params = vec![DbValue::text(id.clone())];
            params.extend(page_params(limit, offset));
            let rows = query(
                session,
                &format!(
                    "SELECT seq, at, kind, detail FROM product_history WHERE file_id = ? \
                     ORDER BY seq DESC{PAGE}"
                ),
                &params,
            )?;
            let total = query(
                session,
                "SELECT count(*) FROM product_history WHERE file_id = ?",
                &[DbValue::text(id)],
            )?;
            let total = total
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64)
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(DbError::Failed)?;
            Ok((
                rows.rows
                    .iter()
                    .filter_map(|r| Entry::from_row(r))
                    .collect(),
                total,
            ))
        })
        .await
}

/// The history of product `id`, oldest first (at most `limit` entries, up to 10 000), for a
/// dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn list_blocking(database: &Database, id: &str, limit: u32) -> Result<Vec<Entry>, DbError> {
    let id = id.to_owned();
    let limit = limit.clamp(1, 10_000);
    database.read_blocking(move |session| {
        let mut params = vec![DbValue::text(id)];
        params.extend(page_params(limit, 0));
        let rows = query(
            session,
            &format!(
                "SELECT seq, at, kind, detail FROM product_history WHERE file_id = ? \
                 ORDER BY seq{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|r| Entry::from_row(r))
            .collect())
    })
}
