// SPDX-License-Identifier: GPL-3.0-or-later

//! The receiver setting changes of a reception (task 262, ADR-029; migration 14, table
//! `reception_setting_changes`): the gain, the AGC and the Bias-T applied to the device while a
//! reception of the history was open, each with its time, the value before and the value after,
//! as compact JSON text the writer produces (the store only bounds it). The values in effect when
//! the reception opened are written first, with no previous value, so a change of the error rate
//! can be read against the settings of the whole run. `actor` is who made the change: `None`
//! until authentication exists.
//!
//! A reception keeps at most [`MAX_PER_RECEPTION`] rows: beyond it the rows are refused and
//! counted by the caller, never written past the bound. Part of the reception history, so part of
//! every backup. The writer ([`record_blocking`]) is for the recorder's own thread; the reader is
//! asynchronous.

use std::time::SystemTime;

use crate::db::contract::{PAGE, execute, page_params, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Most rows one reception keeps.
pub const MAX_PER_RECEPTION: u32 = 10_000;
/// Longest value text (compact JSON), in bytes.
pub const MAX_VALUE_BYTES: usize = 2_048;
/// Longest reception identifier or actor, in bytes.
pub const MAX_NAME_BYTES: usize = 256;
/// Most rows of one page.
pub const MAX_PAGE: u32 = 1_000;

/// The receiver setting a row is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Setting {
    /// The gain.
    Gain,
    /// The automatic gain control.
    Agc,
    /// The Bias-T.
    BiasTee,
}

impl Setting {
    /// Every setting, in the order they are written for one moment.
    pub const ALL: [Self; 3] = [Self::Gain, Self::Agc, Self::BiasTee];

    /// The stored name, which is also the field of the SDR API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Gain => "gain",
            Self::Agc => "agc",
            Self::BiasTee => "biasTee",
        }
    }

    /// The setting of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// A change to store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewChange {
    /// The reception of the history it belongs to.
    pub reception: String,
    /// When the change was applied.
    pub at: SystemTime,
    /// What changed.
    pub setting: Setting,
    /// The value before; `None` for the value in effect when the reception opened.
    pub previous: Option<String>,
    /// The value applied.
    pub value: String,
    /// Who made it; `None` when not known.
    pub actor: Option<String>,
}

/// A stored change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// Order within the reception, from 1.
    pub seq: i64,
    /// What was stored.
    pub change: NewChange,
}

/// Whether a change can be stored: every text is within its limits.
#[must_use]
pub fn is_valid(change: &NewChange) -> bool {
    let value_ok = |v: &str| !v.is_empty() && v.len() <= MAX_VALUE_BYTES;
    let name_ok = |v: &str| !v.is_empty() && v.len() <= MAX_NAME_BYTES;
    name_ok(&change.reception)
        && value_ok(&change.value)
        && change.previous.as_deref().is_none_or(value_ok)
        && change.actor.as_deref().is_none_or(name_ok)
}

fn optional_text(value: Option<&String>) -> DbValue {
    value.map_or(DbValue::Null, |text| DbValue::text(text.clone()))
}

/// Stores the changes in one transaction, each after the last one of its reception, and returns
/// how many were stored: a change beyond [`MAX_PER_RECEPTION`] rows of its reception is not
/// stored (the caller counts the difference).
///
/// # Errors
///
/// The database error; `InvalidRequest` for a change [`is_valid`] refuses (nothing is stored).
pub fn record_blocking(database: &Database, changes: &[NewChange]) -> Result<usize, DbError> {
    if changes.is_empty() {
        return Ok(0);
    }
    if !changes.iter().all(is_valid) {
        return Err(DbError::InvalidRequest("reception setting change"));
    }
    let changes = changes.to_vec();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let mut stored = 0;
            for change in &changes {
                let rows = query(
                    session,
                    "SELECT COUNT(*), COALESCE(MAX(seq), 0) FROM reception_setting_changes \
                     WHERE reception = ?",
                    &[DbValue::text(change.reception.clone())],
                )?;
                let row = rows.rows.first();
                let count = row
                    .and_then(|r| r.first())
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                let largest = row
                    .and_then(|r| r.get(1))
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                if count >= i64::from(MAX_PER_RECEPTION) {
                    continue;
                }
                execute(
                    session,
                    "INSERT INTO reception_setting_changes (reception, seq, changed_at, setting, \
                     previous, value, actor) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::text(change.reception.clone()),
                        DbValue::Integer(largest.saturating_add(1)),
                        DbValue::Integer(micros_from_time(change.at)),
                        DbValue::text(change.setting.name()),
                        optional_text(change.previous.as_ref()),
                        DbValue::text(change.value.clone()),
                        optional_text(change.actor.as_ref()),
                    ],
                )?;
                stored += 1;
            }
            Ok(stored)
        })
    })
}

/// A query of the changes: a time range, optionally one reception, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangeQuery {
    /// Applied at or after.
    pub from: SystemTime,
    /// Applied before.
    pub to: SystemTime,
    /// Only this reception.
    pub reception: Option<String>,
    /// Rows per page (1 to [`MAX_PAGE`]).
    pub limit: u32,
    /// Rows to skip.
    pub offset: u64,
}

/// A page of changes and how many match the query.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangePage {
    /// The rows of the page, oldest first (ties by reception and order).
    pub items: Vec<Change>,
    /// How many rows match.
    pub total: u64,
}

fn change_of(row: &[DbValue]) -> Option<Change> {
    let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
    Some(Change {
        seq: row.get(1)?.as_i64()?,
        change: NewChange {
            reception: text(0)?,
            at: time_from_micros(row.get(2)?.as_i64()?),
            setting: Setting::from_name(row.get(3)?.as_str()?)?,
            previous: text(4),
            value: text(5)?,
            actor: text(6),
        },
    })
}

/// The changes that match `q`, one page.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, q: &ChangeQuery) -> Result<ChangePage, DbError> {
    let q = q.clone();
    database
        .read(move |session| {
            let mut filter = "changed_at >= ? AND changed_at < ?".to_owned();
            let mut params = vec![
                DbValue::Integer(micros_from_time(q.from)),
                DbValue::Integer(micros_from_time(q.to)),
            ];
            if let Some(reception) = &q.reception {
                filter.push_str(" AND reception = ?");
                params.push(DbValue::text(reception.clone()));
            }
            let total = query(
                session,
                &format!("SELECT count(*) FROM reception_setting_changes WHERE {filter}"),
                &params,
            )?
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(DbValue::as_i64)
            .and_then(|n| u64::try_from(n).ok())
            .ok_or(DbError::Failed)?;
            params.extend(page_params(q.limit.clamp(1, MAX_PAGE), q.offset));
            let rows = query(
                session,
                &format!(
                    "SELECT reception, seq, changed_at, setting, previous, value, actor \
                     FROM reception_setting_changes WHERE {filter} \
                     ORDER BY changed_at, reception, seq{PAGE}"
                ),
                &params,
            )?;
            Ok(ChangePage {
                items: rows.rows.iter().filter_map(|row| change_of(row)).collect(),
                total,
            })
        })
        .await
}
