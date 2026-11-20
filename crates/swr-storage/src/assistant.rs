// SPDX-License-Identifier: GPL-3.0-or-later

//! The state of the alignment assistant (task 115, table `alignment_assistant`): the step the
//! operator is on and the satellite chosen, so the session can be resumed from another browser.
//! There is one session at a time. The store keeps no location, no reading and no secret: the
//! positions the operator records are the entries of the [alignment log](crate::alignment).

use std::time::SystemTime;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// The number of steps of the assistant.
pub const STEPS: u8 = 8;
/// Longest satellite identifier, in bytes.
pub const MAX_NAME_BYTES: usize = 256;

/// The session of the assistant.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// When the session started.
    pub started_at: SystemTime,
    /// When it was last changed.
    pub updated_at: SystemTime,
    /// The step the operator is on, 1 to [`STEPS`].
    pub step: u8,
    /// The satellite profile chosen in the first step.
    pub satellite: Option<String>,
    /// When the operator completed it; `None` while it is open.
    pub completed_at: Option<SystemTime>,
}

/// What the operator changes: where they are, the satellite and whether it is complete.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Update {
    /// The step, 1 to [`STEPS`].
    pub step: u8,
    /// The satellite profile; `None` leaves none chosen.
    pub satellite: Option<String>,
    /// Whether the session is complete.
    pub completed: bool,
}

/// Whether an update can be stored.
#[must_use]
pub fn is_valid(update: &Update) -> bool {
    (1..=STEPS).contains(&update.step)
        && update
            .satellite
            .as_ref()
            .is_none_or(|name| !name.is_empty() && name.len() <= MAX_NAME_BYTES)
}

fn session_of(row: &[DbValue]) -> Option<Session> {
    let micros = |i: usize| row.get(i).and_then(DbValue::as_i64);
    Some(Session {
        started_at: time_from_micros(micros(0)?),
        updated_at: time_from_micros(micros(1)?),
        step: u8::try_from(micros(2)?).ok()?,
        satellite: row.get(3).and_then(DbValue::as_str).map(str::to_owned),
        completed_at: micros(4).map(time_from_micros),
    })
}

const SELECT: &str = "SELECT started_at, updated_at, step, satellite, completed_at FROM alignment_assistant WHERE id = 1";

/// The session, or `None` when there is none.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database) -> Result<Option<Session>, DbError> {
    database
        .read(|session| {
            let rows = query(session, SELECT, &[])?;
            Ok(rows.rows.first().and_then(|row| session_of(row)))
        })
        .await
}

/// Stores the update at `now`: the session starts when there is none, keeps its start and the time
/// it was completed otherwise, and is reopened by an update that is not complete.
///
/// # Errors
///
/// `InvalidRequest` for an update that [`is_valid`] refuses; the database error.
pub async fn put(database: &Database, update: Update, now: SystemTime) -> Result<Session, DbError> {
    if !is_valid(&update) {
        return Err(DbError::InvalidRequest("alignment assistant"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let rows = query(session, SELECT, &[])?;
                let existing = rows.rows.first().and_then(|row| session_of(row));
                let now_micros = micros_from_time(now);
                let satellite = update
                    .satellite
                    .clone()
                    .map_or(DbValue::Null, DbValue::text);
                let started = existing.as_ref().map_or(now, |e| e.started_at);
                let completed = if update.completed {
                    Some(existing.as_ref().and_then(|e| e.completed_at).unwrap_or(now))
                } else {
                    None
                };
                let completed_value = completed.map_or(DbValue::Null, |at| DbValue::Integer(micros_from_time(at)));
                if existing.is_some() {
                    execute(
                        session,
                        "UPDATE alignment_assistant SET updated_at = ?, step = ?, satellite = ?, \
                         completed_at = ? WHERE id = 1",
                        &[
                            DbValue::Integer(now_micros),
                            DbValue::Integer(i64::from(update.step)),
                            satellite,
                            completed_value,
                        ],
                    )?;
                } else {
                    execute(
                        session,
                        "INSERT INTO alignment_assistant (id, started_at, updated_at, step, satellite, \
                         completed_at) VALUES (1, ?, ?, ?, ?, ?)",
                        &[
                            DbValue::Integer(now_micros),
                            DbValue::Integer(now_micros),
                            DbValue::Integer(i64::from(update.step)),
                            satellite,
                            completed_value,
                        ],
                    )?;
                }
                Ok(Session {
                    started_at: started,
                    updated_at: now,
                    step: update.step,
                    satellite: update.satellite.clone(),
                    completed_at: completed,
                })
            })
        })
        .await
}

/// Forgets the session; `false` when there was none.
///
/// # Errors
///
/// The database error.
pub async fn clear(database: &Database) -> Result<bool, DbError> {
    database
        .write(|session| {
            let removed = execute(session, "DELETE FROM alignment_assistant WHERE id = 1", &[])?;
            Ok(removed > 0)
        })
        .await
}
