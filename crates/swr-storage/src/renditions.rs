// SPDX-License-Identifier: GPL-3.0-or-later

//! The access times of the zoom tiles (task 219, table `rendition_access`): when the tile pyramid
//! of a product was last asked for. The image manager writes a time at most once per hour per
//! product and reads the old ones once a day to delete the pyramids nobody looks at. The tiles are
//! regenerable cache files, so nothing here is the only copy of anything.
//!
//! Every operation is `*_blocking`: for a dedicated thread, never a runtime worker.

use std::time::SystemTime;

use crate::db::contract::{PAGE, execute, page_params, query, transaction, upsert};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};

/// Most products one call of [`older_than_blocking`] returns.
pub const MAX_PAGE: u32 = 500;

const COLUMNS: &[&str] = &["file_id", "last_access"];

/// Records the last access of each product in `accesses` (product identifier and time), replacing
/// the time it had. A product without a file reference is refused by the database (constraint).
///
/// # Errors
///
/// The database error.
pub fn touch_blocking(
    database: &Database,
    accesses: &[(String, SystemTime)],
) -> Result<(), DbError> {
    if accesses.is_empty() {
        return Ok(());
    }
    let rows: Vec<Vec<DbValue>> = accesses
        .iter()
        .map(|(id, time)| vec![DbValue::text(id.clone()), DbValue::from_time(*time)])
        .collect();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            upsert(session, "rendition_access", COLUMNS, &["file_id"], &rows)
        })
    })
}

/// The last recorded access of the tiles of `id`.
///
/// # Errors
///
/// The database error.
pub fn last_access_blocking(database: &Database, id: &str) -> Result<Option<SystemTime>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT last_access FROM rendition_access WHERE file_id = ?",
            &[DbValue::text(id)],
        )?;
        Ok(rows
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(DbValue::as_i64)
            .map(time_from_micros))
    })
}

/// The products whose tiles were last asked for before `before`, oldest first, at most `limit`
/// (clamped to [`MAX_PAGE`]), each with its recorded time.
///
/// # Errors
///
/// The database error.
pub fn older_than_blocking(
    database: &Database,
    before: SystemTime,
    limit: u32,
) -> Result<Vec<(String, SystemTime)>, DbError> {
    let limit = limit.clamp(1, MAX_PAGE);
    database.read_blocking(move |session| {
        let mut params = vec![DbValue::from_time(before)];
        params.extend(page_params(limit, 0));
        let rows = query(
            session,
            &format!(
                "SELECT file_id, last_access FROM rendition_access WHERE last_access < ? \
                 ORDER BY last_access, file_id{PAGE}"
            ),
            &params,
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                Some((
                    row.first()?.as_str()?.to_owned(),
                    time_from_micros(row.get(1)?.as_i64()?),
                ))
            })
            .collect())
    })
}

/// Forgets the access time of `id` (its tiles were deleted). Returns whether a row existed.
///
/// # Errors
///
/// The database error.
pub fn forget_blocking(database: &Database, id: &str) -> Result<bool, DbError> {
    let id = id.to_owned();
    database.write_blocking(move |session| {
        Ok(execute(
            session,
            "DELETE FROM rendition_access WHERE file_id = ?",
            &[DbValue::text(id)],
        )? > 0)
    })
}
