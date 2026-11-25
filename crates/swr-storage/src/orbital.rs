// SPDX-License-Identifier: GPL-3.0-or-later

//! The orbital elements the station keeps (task 110, table `orbital_elements`): for each NORAD
//! catalog number the **latest** set of elements, as the text it was received in, with the source
//! it came from and when the station got it. The store keeps text and numbers only; parsing,
//! validation and propagation are `swr_satellite::orbit`.
//!
//! A newer epoch replaces the stored set, the same epoch only refreshes the source and the fetch
//! time, and an older epoch never replaces anything (a source that lags cannot make the data
//! older). The table is bounded ([`MAX_OBJECTS`]): a new satellite is refused when it is full,
//! nothing is dropped silently.

use std::time::SystemTime;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Most satellites the table holds.
pub const MAX_OBJECTS: u32 = 64;
/// Longest stored text, in bytes.
pub const MAX_DATA_BYTES: usize = 8_192;
/// Longest name or source identifier, in bytes.
pub const MAX_NAME_BYTES: usize = 256;

/// A stored set of elements.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// NORAD catalog number.
    pub norad_id: u64,
    /// Object name, when the source gave one.
    pub name: Option<String>,
    /// Epoch of the elements (UTC).
    pub epoch: SystemTime,
    /// `tle` or `omm-json`.
    pub format: String,
    /// The text as received.
    pub data: String,
    /// Identifier of the source, or `upload`.
    pub source: String,
    /// When the station got the elements.
    pub fetched_at: SystemTime,
}

/// What [`store`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreOutcome {
    /// A new satellite.
    Inserted,
    /// A newer epoch replaced the stored set.
    Replaced,
    /// The epoch is the stored one: only the source and the fetch time were updated.
    Refreshed,
    /// The stored epoch is newer: nothing changed.
    KeptNewer,
    /// The table holds [`MAX_OBJECTS`] satellites and this one is new: nothing changed.
    Full,
}

fn is_valid(set: &Stored) -> bool {
    set.norad_id >= 1
        && set.norad_id <= 999_999_999
        && !set.data.is_empty()
        && set.data.len() <= MAX_DATA_BYTES
        && matches!(set.format.as_str(), "tle" | "omm-json")
        && !set.source.is_empty()
        && set.source.len() <= MAX_NAME_BYTES
        && set.name.as_ref().is_none_or(|n| n.len() <= MAX_NAME_BYTES)
}

/// Stores a set of elements according to the rules in the module documentation.
///
/// # Errors
///
/// The database error; `InvalidRequest` for a set whose fields exceed the limits.
pub async fn store(database: &Database, set: Stored) -> Result<StoreOutcome, DbError> {
    if !is_valid(&set) {
        return Err(DbError::InvalidRequest("orbital elements"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let id = DbValue::Integer(i64::try_from(set.norad_id).unwrap_or(i64::MAX));
                let current = query(
                    session,
                    "SELECT epoch FROM orbital_elements WHERE norad_id = ?",
                    std::slice::from_ref(&id),
                )?;
                let stored_epoch = current
                    .rows
                    .first()
                    .and_then(|row| row.first())
                    .and_then(DbValue::as_i64);
                let epoch = micros_from_time(set.epoch);
                let fetched = micros_from_time(set.fetched_at);
                let name = set.name.clone().map_or(DbValue::Null, DbValue::text);
                match stored_epoch {
                    None => {
                        let count = query(session, "SELECT COUNT(*) FROM orbital_elements", &[])?
                            .rows
                            .first()
                            .and_then(|row| row.first())
                            .and_then(DbValue::as_i64)
                            .unwrap_or(0);
                        if count >= i64::from(MAX_OBJECTS) {
                            return Ok(StoreOutcome::Full);
                        }
                        execute(
                            session,
                            "INSERT INTO orbital_elements (norad_id, name, epoch, format, data, \
                             source, fetched_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                            &[
                                id,
                                name,
                                DbValue::Integer(epoch),
                                DbValue::text(set.format.clone()),
                                DbValue::text(set.data.clone()),
                                DbValue::text(set.source.clone()),
                                DbValue::Integer(fetched),
                            ],
                        )?;
                        Ok(StoreOutcome::Inserted)
                    }
                    Some(old) if old > epoch => Ok(StoreOutcome::KeptNewer),
                    Some(old) if old == epoch => {
                        execute(
                            session,
                            "UPDATE orbital_elements SET source = ?, fetched_at = ? \
                             WHERE norad_id = ?",
                            &[
                                DbValue::text(set.source.clone()),
                                DbValue::Integer(fetched),
                                id,
                            ],
                        )?;
                        Ok(StoreOutcome::Refreshed)
                    }
                    Some(_) => {
                        execute(
                            session,
                            "UPDATE orbital_elements SET name = ?, epoch = ?, format = ?, \
                             data = ?, source = ?, fetched_at = ? WHERE norad_id = ?",
                            &[
                                name,
                                DbValue::Integer(epoch),
                                DbValue::text(set.format.clone()),
                                DbValue::text(set.data.clone()),
                                DbValue::text(set.source.clone()),
                                DbValue::Integer(fetched),
                                id,
                            ],
                        )?;
                        Ok(StoreOutcome::Replaced)
                    }
                }
            })
        })
        .await
}

const SELECT: &str =
    "SELECT norad_id, name, epoch, format, data, source, fetched_at FROM orbital_elements";

fn stored_of(row: &[DbValue]) -> Option<Stored> {
    let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
    Some(Stored {
        norad_id: u64::try_from(row.first()?.as_i64()?).ok()?,
        name: text(1),
        epoch: time_from_micros(row.get(2)?.as_i64()?),
        format: text(3)?,
        data: text(4)?,
        source: text(5)?,
        fetched_at: time_from_micros(row.get(6)?.as_i64()?),
    })
}

/// The stored set of a satellite.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database, norad_id: u64) -> Result<Option<Stored>, DbError> {
    let id = i64::try_from(norad_id).unwrap_or(i64::MAX);
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("{SELECT} WHERE norad_id = ?"),
                &[DbValue::Integer(id)],
            )?;
            Ok(rows.rows.first().and_then(|row| stored_of(row)))
        })
        .await
}

/// The stored set of a satellite, for a service thread that is not a runtime worker (the pass gate
/// of task 303).
///
/// # Errors
///
/// The database error.
pub fn get_blocking(database: &Database, norad_id: u64) -> Result<Option<Stored>, DbError> {
    let id = i64::try_from(norad_id).unwrap_or(i64::MAX);
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!("{SELECT} WHERE norad_id = ?"),
            &[DbValue::Integer(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| stored_of(row)))
    })
}

/// Every stored set, by catalog number.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database) -> Result<Vec<Stored>, DbError> {
    database
        .read(|session| {
            let rows = query(
                session,
                &format!("{SELECT} ORDER BY norad_id LIMIT ?"),
                &[DbValue::Integer(i64::from(MAX_OBJECTS))],
            )?;
            Ok(rows.rows.iter().filter_map(|row| stored_of(row)).collect())
        })
        .await
}

/// Deletes the set of a satellite; `false` when there is none.
///
/// # Errors
///
/// The database error.
pub async fn delete(database: &Database, norad_id: u64) -> Result<bool, DbError> {
    let id = i64::try_from(norad_id).unwrap_or(i64::MAX);
    database
        .write(move |session| {
            let removed = execute(
                session,
                "DELETE FROM orbital_elements WHERE norad_id = ?",
                &[DbValue::Integer(id)],
            )?;
            Ok(removed > 0)
        })
        .await
}
