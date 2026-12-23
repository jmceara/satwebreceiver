// SPDX-License-Identifier: GPL-3.0-or-later

//! The secrets of the credential store that must be used in clear (task 318, ADR-015): the token
//! of an alert delivery channel. The database is the one of
//! [`Database::open_credentials`](crate::db::Database::open_credentials). Only `swr-auth` calls
//! this module, as it does for the users and sessions. A value is never in an error or in debug
//! output ([`Sensitive`]).

use std::time::SystemTime;

use swr_core::Sensitive;

use crate::db::contract::{execute, query, upsert};
use crate::db::{Database, DbError, DbValue};

/// Longest name of a secret, in bytes.
pub const MAX_SECRET_NAME_BYTES: usize = 64;
/// Longest secret, in bytes.
pub const MAX_SECRET_BYTES: usize = 4_096;

/// Stores `value` under `name`, in place of the previous one.
///
/// # Errors
///
/// `InvalidRequest` for a name or a value that is empty or over its limit; the database error
/// otherwise.
pub fn set_blocking(
    database: &Database,
    name: &str,
    value: Sensitive<String>,
    now: SystemTime,
) -> Result<(), DbError> {
    if name.is_empty()
        || name.len() > MAX_SECRET_NAME_BYTES
        || value.expose().is_empty()
        || value.expose().len() > MAX_SECRET_BYTES
    {
        return Err(DbError::InvalidRequest("secret"));
    }
    let name = name.to_owned();
    database.write_blocking(move |session| {
        upsert(
            session,
            "secrets",
            &["name", "value", "updated_at"],
            &["name"],
            &[vec![
                DbValue::text(name),
                DbValue::text(value.expose().clone()),
                DbValue::from_time(now),
            ]],
        )
    })
}

/// The secret stored under `name`.
///
/// # Errors
///
/// The database error.
pub fn get_blocking(
    database: &Database,
    name: &str,
) -> Result<Option<Sensitive<String>>, DbError> {
    let name = name.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            "SELECT value FROM secrets WHERE name = ?",
            &[DbValue::text(name)],
        )?
        .rows;
        match rows.first() {
            None => Ok(None),
            Some(row) => row
                .first()
                .and_then(DbValue::as_str)
                .map(|value| Some(Sensitive::new(value.to_owned())))
                .ok_or(DbError::Corrupt),
        }
    })
}

/// Whether a secret is stored under `name`, without reading it.
///
/// # Errors
///
/// The database error.
pub fn is_set_blocking(database: &Database, name: &str) -> Result<bool, DbError> {
    let name = name.to_owned();
    database.read_blocking(move |session| {
        Ok(!query(
            session,
            "SELECT name FROM secrets WHERE name = ?",
            &[DbValue::text(name)],
        )?
        .rows
        .is_empty())
    })
}

/// Removes the secret stored under `name`. Returns whether there was one.
///
/// # Errors
///
/// The database error.
pub fn remove_blocking(database: &Database, name: &str) -> Result<bool, DbError> {
    let name = name.to_owned();
    database.write_blocking(move |session| {
        Ok(execute(
            session,
            "DELETE FROM secrets WHERE name = ?",
            &[DbValue::text(name)],
        )? > 0)
    })
}
