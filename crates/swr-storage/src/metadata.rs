// SPDX-License-Identifier: GPL-3.0-or-later

//! The source headers of a product (task 093, table `product_metadata`): the key/value data
//! delivered with the file, stored as received with the original names, in the order the producer
//! wrote them. The table is a copy of the record beside the file: re-indexing reads it again.
//!
//! Operations marked `_blocking` are for a dedicated thread, never a runtime worker.

use crate::db::contract::{PAGE, execute, insert_many, page_params, query, transaction};
use crate::db::{Database, DbError, DbValue};

/// Most fields stored for one product.
pub const MAX_FIELDS: usize = 256;
/// Longest name, in characters.
pub const MAX_NAME_CHARS: usize = 64;
/// Longest value, in characters.
pub const MAX_VALUE_CHARS: usize = 1_024;
/// The value was cut to [`MAX_VALUE_CHARS`] (or the name to [`MAX_NAME_CHARS`]).
pub const FLAG_TRUNCATED: u32 = 1;
/// Characters of the value were replaced: invalid encoding or control characters.
pub const FLAG_REPLACED: u32 = 2;

const COLUMNS: &[&str] = &["file_id", "position", "name", "value", "flags"];

/// One stored field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataField {
    /// The name, as the producer wrote it.
    pub name: String,
    /// The value.
    pub value: String,
    /// [`FLAG_TRUNCATED`] and [`FLAG_REPLACED`].
    pub flags: u32,
}

impl MetadataField {
    fn from_row(row: &[DbValue]) -> Option<Self> {
        Some(Self {
            name: row.first()?.as_str()?.to_owned(),
            value: row.get(1)?.as_str()?.to_owned(),
            flags: u32::try_from(row.get(2)?.as_i64()?).ok()?,
        })
    }
}

/// Replaces the fields of product `id` with `fields` (in order). Returns whether the stored fields
/// changed; the same fields leave the table untouched.
///
/// # Errors
///
/// The database error; a constraint error when the product has no file reference;
/// `InvalidRequest` when there are more than [`MAX_FIELDS`] fields.
pub fn replace_blocking(
    database: &Database,
    id: &str,
    fields: &[MetadataField],
) -> Result<bool, DbError> {
    if fields.len() > MAX_FIELDS {
        return Err(DbError::InvalidRequest("metadata fields"));
    }
    let id = id.to_owned();
    let fields = fields.to_vec();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let existing = query(
                session,
                "SELECT name, value, flags FROM product_metadata WHERE file_id = ? \
                 ORDER BY position",
                &[DbValue::text(id.clone())],
            )?;
            let stored: Vec<MetadataField> = existing
                .rows
                .iter()
                .filter_map(|row| MetadataField::from_row(row))
                .collect();
            if stored == fields {
                return Ok(false);
            }
            execute(
                session,
                "DELETE FROM product_metadata WHERE file_id = ?",
                &[DbValue::text(id.clone())],
            )?;
            let rows: Vec<Vec<DbValue>> = fields
                .iter()
                .enumerate()
                .map(|(position, field)| {
                    vec![
                        DbValue::text(id.clone()),
                        DbValue::Integer(i64::try_from(position).unwrap_or(i64::MAX)),
                        DbValue::text(field.name.clone()),
                        DbValue::text(field.value.clone()),
                        DbValue::Integer(i64::from(field.flags)),
                    ]
                })
                .collect();
            insert_many(session, "product_metadata", COLUMNS, &rows)?;
            Ok(true)
        })
    })
}

fn select() -> String {
    format!(
        "SELECT name, value, flags FROM product_metadata WHERE file_id = ? ORDER BY position{PAGE}"
    )
}

fn params(id: String) -> Vec<DbValue> {
    let mut params = vec![DbValue::text(id)];
    params.extend(page_params(
        u32::try_from(MAX_FIELDS).unwrap_or(u32::MAX),
        0,
    ));
    params
}

/// The fields of product `id`, in the order they were written (at most [`MAX_FIELDS`]).
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, id: &str) -> Result<Vec<MetadataField>, DbError> {
    let id = id.to_owned();
    database
        .read(move |session| {
            let rows = query(session, &select(), &params(id))?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| MetadataField::from_row(row))
                .collect())
        })
        .await
}

/// [`list`] for a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn list_blocking(database: &Database, id: &str) -> Result<Vec<MetadataField>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(session, &select(), &params(id))?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| MetadataField::from_row(row))
            .collect())
    })
}
