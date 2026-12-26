// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface preferences of each user (task 407, ADR-044 decision 4, table
//! `user_ui_preferences`): one JSON document for each user with a revision. The store does not know
//! the shape of the document: the API validates it against the schema of the ADR and bounds it
//! ([`MAX_JSON_BYTES`]) before it gets here.
//!
//! The user lives in the credential database, so a row carries the creation time of its user
//! (`user_created_at`). SQLite may give the identifier of a deleted user to a new one: a row whose
//! creation time differs from the user's is ignored by [`get`] and replaced by [`put`] as if it were
//! absent. [`delete_user`] removes a user's row and [`sweep`] the rows without a user.
//!
//! A write names the revision it is based on (`0` for a user without a row); a different revision
//! is refused with the current value, so two devices never overwrite each other silently.

use std::time::SystemTime;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Largest document, in bytes (48 KiB; the general body limit of the API is 64 KiB).
pub const MAX_JSON_BYTES: usize = 48 * 1024;

/// A stored document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// The revision: 1 at the first write, plus one for each later write.
    pub revision: i64,
    /// The document as written.
    pub json: String,
    /// When it was written.
    pub updated_at: SystemTime,
}

/// The answer of [`put`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PutOutcome {
    /// Written: the new revision and time.
    Stored {
        /// The new revision.
        revision: i64,
        /// When it was written.
        updated_at: SystemTime,
    },
    /// The revision the write was based on is not the current one; the current document, or
    /// `None` when the user has none.
    Stale(Option<Stored>),
}

fn stored_of(row: &[DbValue]) -> Option<Stored> {
    Some(Stored {
        revision: row.first()?.as_i64()?,
        json: row.get(1)?.as_str()?.to_owned(),
        updated_at: time_from_micros(row.get(2)?.as_i64()?),
    })
}

/// The document of a user; `None` when there is none, or when it belongs to an earlier user of the
/// same identifier.
///
/// # Errors
///
/// The database error.
pub async fn get(
    database: &Database,
    user_id: i64,
    user_created_at: SystemTime,
) -> Result<Option<Stored>, DbError> {
    let created = micros_from_time(user_created_at);
    database
        .read(move |session| {
            let rows = query(
                session,
                "SELECT revision, json, updated_at FROM user_ui_preferences \
                 WHERE user_id = ? AND user_created_at = ?",
                &[DbValue::Integer(user_id), DbValue::Integer(created)],
            )?;
            Ok(rows.rows.first().and_then(|row| stored_of(row)))
        })
        .await
}

/// Writes the document of a user if `expected_revision` is the current one (`0` when there is
/// none).
///
/// # Errors
///
/// The database error; `InvalidRequest` for a document above [`MAX_JSON_BYTES`] or a negative
/// revision.
pub async fn put(
    database: &Database,
    user_id: i64,
    user_created_at: SystemTime,
    expected_revision: i64,
    json: String,
    now: SystemTime,
) -> Result<PutOutcome, DbError> {
    if json.len() > MAX_JSON_BYTES || expected_revision < 0 {
        return Err(DbError::InvalidRequest("ui preferences"));
    }
    let created = micros_from_time(user_created_at);
    let at = micros_from_time(now);
    database
        .write(move |session| {
            transaction(session, |session| {
                let rows = query(
                    session,
                    "SELECT revision, json, updated_at, user_created_at FROM user_ui_preferences \
                     WHERE user_id = ?",
                    &[DbValue::Integer(user_id)],
                )?;
                let row = rows.rows.first();
                let owned =
                    row.is_some_and(|r| r.get(3).and_then(DbValue::as_i64) == Some(created));
                let current = if owned {
                    row.and_then(|r| stored_of(r))
                } else {
                    None
                };
                let current_revision = current.as_ref().map_or(0, |c| c.revision);
                if current_revision != expected_revision {
                    return Ok(PutOutcome::Stale(current));
                }
                let revision = current_revision.saturating_add(1);
                execute(
                    session,
                    "INSERT INTO user_ui_preferences (user_id, user_created_at, revision, json, \
                     updated_at) VALUES (?, ?, ?, ?, ?) ON CONFLICT(user_id) DO UPDATE SET \
                     user_created_at = excluded.user_created_at, revision = excluded.revision, \
                     json = excluded.json, updated_at = excluded.updated_at",
                    &[
                        DbValue::Integer(user_id),
                        DbValue::Integer(created),
                        DbValue::Integer(revision),
                        DbValue::text(json.clone()),
                        DbValue::Integer(at),
                    ],
                )?;
                Ok(PutOutcome::Stored {
                    revision,
                    updated_at: time_from_micros(at),
                })
            })
        })
        .await
}

/// Removes the row of a user (`true` when there was one).
///
/// # Errors
///
/// The database error.
pub async fn delete_user(database: &Database, user_id: i64) -> Result<bool, DbError> {
    database
        .write(move |session| {
            let removed = execute(
                session,
                "DELETE FROM user_ui_preferences WHERE user_id = ?",
                &[DbValue::Integer(user_id)],
            )?;
            Ok(removed > 0)
        })
        .await
}

/// Removes every row whose user is not in `users` (identifier and creation time); returns how many.
///
/// # Errors
///
/// The database error.
pub async fn sweep(database: &Database, users: Vec<(i64, SystemTime)>) -> Result<usize, DbError> {
    database
        .write(move |session| {
            transaction(session, |session| {
                let rows = query(
                    session,
                    "SELECT user_id, user_created_at FROM user_ui_preferences",
                    &[],
                )?;
                let mut removed: u64 = 0;
                for row in &rows.rows {
                    let (Some(id), Some(created)) = (
                        row.first().and_then(DbValue::as_i64),
                        row.get(1).and_then(DbValue::as_i64),
                    ) else {
                        continue;
                    };
                    let kept = users
                        .iter()
                        .any(|(user, at)| *user == id && micros_from_time(*at) == created);
                    if !kept {
                        removed += execute(
                            session,
                            "DELETE FROM user_ui_preferences WHERE user_id = ?",
                            &[DbValue::Integer(id)],
                        )?;
                    }
                }
                Ok(usize::try_from(removed).unwrap_or(usize::MAX))
            })
        })
        .await
}
