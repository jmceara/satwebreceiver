// SPDX-License-Identifier: GPL-3.0-or-later

//! The alert history (task 313, ADR-039; migration 23, table `alerts`): one row for each alert,
//! written by the records of its life (raised, repeated, resolved or withdrawn) and by its
//! acknowledgment. The row types are this crate's own: the composition root maps the records of
//! the evaluation to them, so the names of sources, conditions and severities are plain text here.
//!
//! A record carries everything known about its alert, so a record lost before the store does not
//! make the next one useless: the row is written from whichever arrives. [`record_blocking`] keeps
//! the table inside [`Bounds`] in the same transaction, removing ended alerts only, oldest first.
//!
//! Operations marked `_blocking` are for a dedicated thread, never a runtime worker.

use std::time::{Duration, SystemTime};

use crate::db::contract::{PAGE, Session, execute, insert_many, page_params, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Longest identifier, rule, name, subject or user, in bytes.
pub const MAX_NAME_BYTES: usize = 256;
/// Most subjects listed in a row.
pub const MAX_SUBJECTS: usize = 16;
/// Most rows of one page.
pub const MAX_PAGE: u32 = 500;
/// Default number of alerts kept. Larger than the active alerts there can be (64 rules with 64
/// alerts each), so the ended ones are always enough to make room.
pub const DEFAULT_MAX_ALERTS: u32 = 10_000;
/// Default age at which an ended alert is removed, counted from its end.
pub const DEFAULT_MAX_AGE: Duration = Duration::from_hours(24 * 90);

/// Whether an alert is still followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertState {
    /// It has not cleared.
    Active,
    /// It cleared.
    Resolved,
    /// It stopped being followed without knowing whether it cleared.
    Withdrawn,
}

impl AlertState {
    /// Every state.
    pub const ALL: [Self; 3] = [Self::Active, Self::Resolved, Self::Withdrawn];

    /// The stored name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Resolved => "resolved",
            Self::Withdrawn => "withdrawn",
        }
    }

    /// The state of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// What a record adds to the row of its alert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The alert starts.
    Raised,
    /// It was repeated at this time.
    Repeated(SystemTime),
    /// It ended at this time: `Resolved` or `Withdrawn`.
    Ended(AlertState, SystemTime),
}

/// One record of an alert: what is known about the alert and what the record adds.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertUpdate {
    /// Identifier of the alert, the same in all its records.
    pub id: String,
    /// Identifier of the rule.
    pub rule: String,
    /// Name of the source.
    pub source: String,
    /// Name of the condition.
    pub condition: String,
    /// The threshold, for a condition that has one, in the unit of the source.
    pub threshold: Option<f64>,
    /// Name of the severity.
    pub severity: String,
    /// The listed subjects, at most [`MAX_SUBJECTS`].
    pub subjects: Vec<String>,
    /// How many subjects there were, listed or not.
    pub subject_count: u32,
    /// The last value read.
    pub value: Option<f64>,
    /// How many times the event happened.
    pub occurrences: u32,
    /// When the condition began to hold.
    pub since: SystemTime,
    /// When the alert was raised.
    pub raised: SystemTime,
    /// What this record adds.
    pub step: Step,
}

impl AlertUpdate {
    fn is_valid(&self) -> bool {
        let name = |text: &str| !text.is_empty() && text.len() <= MAX_NAME_BYTES;
        [
            &self.id,
            &self.rule,
            &self.source,
            &self.condition,
            &self.severity,
        ]
        .into_iter()
        .all(|text| name(text))
            && self.subjects.len() <= MAX_SUBJECTS
            && self.subjects.iter().all(|s| s.len() <= MAX_NAME_BYTES)
            && !matches!(self.step, Step::Ended(AlertState::Active, _))
    }
}

/// A stored alert.
#[derive(Clone, Debug, PartialEq)]
pub struct Alert {
    /// Identifier.
    pub id: String,
    /// Identifier of the rule.
    pub rule: String,
    /// Name of the source.
    pub source: String,
    /// Name of the condition.
    pub condition: String,
    /// The threshold when it fired.
    pub threshold: Option<f64>,
    /// Name of the severity.
    pub severity: String,
    /// The listed subjects.
    pub subjects: Vec<String>,
    /// How many subjects there were, listed or not.
    pub subject_count: u32,
    /// The last value read.
    pub value: Option<f64>,
    /// How many times the event happened.
    pub occurrences: u32,
    /// Whether it is still followed.
    pub state: AlertState,
    /// When the condition began to hold.
    pub since: SystemTime,
    /// When it was raised.
    pub raised: SystemTime,
    /// The last repeat.
    pub repeated: Option<SystemTime>,
    /// How many repeats there were.
    pub repeats: u32,
    /// When it cleared or stopped being followed.
    pub ended: Option<SystemTime>,
    /// When it was acknowledged.
    pub acknowledged: Option<SystemTime>,
    /// Who acknowledged it.
    pub acknowledged_by: Option<String>,
}

/// The bounds of the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bounds {
    /// Most alerts kept.
    pub max_alerts: u32,
    /// Age, from its end, at which an ended alert is removed.
    pub max_age: Duration,
}

impl Default for Bounds {
    fn default() -> Self {
        Self {
            max_alerts: DEFAULT_MAX_ALERTS,
            max_age: DEFAULT_MAX_AGE,
        }
    }
}

const COLUMNS: [&str; 18] = [
    "id",
    "rule",
    "source",
    "rule_condition",
    "threshold",
    "severity",
    "subjects",
    "subject_count",
    "last_value",
    "occurrences",
    "state",
    "since_at",
    "raised_at",
    "repeated_at",
    "repeats",
    "ended_at",
    "acknowledged_at",
    "acknowledged_by",
];

fn optional_real(value: Option<f64>) -> DbValue {
    value
        .filter(|v| v.is_finite())
        .map_or(DbValue::Null, DbValue::Real)
}

fn alert_of(row: &[DbValue]) -> Option<Alert> {
    let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
    let number = |i: usize| {
        row.get(i)
            .and_then(DbValue::as_i64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let time = |i: usize| row.get(i).and_then(DbValue::as_i64).map(time_from_micros);
    Some(Alert {
        id: text(0)?,
        rule: text(1)?,
        source: text(2)?,
        condition: text(3)?,
        threshold: row.get(4).and_then(DbValue::as_f64),
        severity: text(5)?,
        subjects: serde_json::from_str(row.get(6)?.as_str()?).ok()?,
        subject_count: number(7)?,
        value: row.get(8).and_then(DbValue::as_f64),
        occurrences: number(9)?,
        state: AlertState::from_name(row.get(10)?.as_str()?)?,
        since: time(11)?,
        raised: time(12)?,
        repeated: time(13),
        repeats: number(14)?,
        ended: time(15),
        acknowledged: time(16),
        acknowledged_by: text(17),
    })
}

fn find(session: &mut dyn Session, id: &str) -> Result<Option<Alert>, DbError> {
    let rows = query(
        session,
        &format!("SELECT {} FROM alerts WHERE id = ?", COLUMNS.join(", ")),
        &[DbValue::text(id)],
    )?;
    Ok(rows.rows.first().and_then(|row| alert_of(row)))
}

fn write(session: &mut dyn Session, update: &AlertUpdate) -> Result<(), DbError> {
    let subjects =
        serde_json::to_string(&update.subjects).map_err(|_| DbError::InvalidRequest("alert"))?;
    let (state, repeated, ended) = match update.step {
        Step::Raised => (AlertState::Active, None, None),
        Step::Repeated(at) => (AlertState::Active, Some(at), None),
        Step::Ended(state, at) => (state, None, Some(at)),
    };
    let time = |t: Option<SystemTime>| t.map_or(DbValue::Null, DbValue::from_time);
    let changed = execute(
        session,
        "UPDATE alerts SET subjects = ?, subject_count = ?, last_value = ?, occurrences = ?, \
         state = ?, repeated_at = COALESCE(?, repeated_at), repeats = repeats + ?, ended_at = ? \
         WHERE id = ?",
        &[
            DbValue::text(subjects.clone()),
            DbValue::Integer(i64::from(update.subject_count)),
            optional_real(update.value),
            DbValue::Integer(i64::from(update.occurrences)),
            DbValue::text(state.name()),
            time(repeated),
            DbValue::Integer(i64::from(repeated.is_some())),
            time(ended),
            DbValue::text(update.id.clone()),
        ],
    )?;
    if changed > 0 {
        return Ok(());
    }
    insert_many(
        session,
        "alerts",
        &COLUMNS,
        &[vec![
            DbValue::text(update.id.clone()),
            DbValue::text(update.rule.clone()),
            DbValue::text(update.source.clone()),
            DbValue::text(update.condition.clone()),
            optional_real(update.threshold),
            DbValue::text(update.severity.clone()),
            DbValue::text(subjects),
            DbValue::Integer(i64::from(update.subject_count)),
            optional_real(update.value),
            DbValue::Integer(i64::from(update.occurrences)),
            DbValue::text(state.name()),
            DbValue::from_time(update.since),
            DbValue::from_time(update.raised),
            time(repeated),
            DbValue::Integer(i64::from(repeated.is_some())),
            time(ended),
            DbValue::Null,
            DbValue::Null,
        ]],
    )?;
    Ok(())
}

fn count(session: &mut dyn Session, filter: &str, params: &[DbValue]) -> Result<u64, DbError> {
    query(
        session,
        &format!("SELECT COUNT(*) FROM alerts WHERE {filter}"),
        params,
    )?
    .rows
    .first()
    .and_then(|row| row.first())
    .and_then(DbValue::as_i64)
    .and_then(|n| u64::try_from(n).ok())
    .ok_or(DbError::Failed)
}

/// Applies the bounds. Returns how many alerts were removed.
fn prune(session: &mut dyn Session, bounds: Bounds, now: SystemTime) -> Result<u64, DbError> {
    let cutoff = now.checked_sub(bounds.max_age).map_or(0, micros_from_time);
    let mut removed = execute(
        session,
        "DELETE FROM alerts WHERE state <> 'active' AND ended_at < ?",
        &[DbValue::Integer(cutoff)],
    )?;
    let excess = count(session, "1 = 1", &[])?.saturating_sub(u64::from(bounds.max_alerts));
    if excess > 0 {
        let oldest = query(
            session,
            &format!("SELECT id FROM alerts WHERE state <> 'active' ORDER BY raised_at, id{PAGE}"),
            &page_params(u32::try_from(excess).unwrap_or(u32::MAX), 0),
        )?;
        for row in oldest.rows {
            removed += execute(session, "DELETE FROM alerts WHERE id = ?", &row)?;
        }
    }
    Ok(removed)
}

/// Writes the records in order and applies the bounds, all in one transaction. Returns how many
/// alerts the bounds removed.
///
/// # Errors
///
/// The database error; `InvalidRequest` for a record outside the limits of this module (nothing
/// is stored).
pub fn record_blocking(
    database: &Database,
    updates: &[AlertUpdate],
    bounds: Bounds,
    now: SystemTime,
) -> Result<u64, DbError> {
    if !updates.iter().all(AlertUpdate::is_valid) {
        return Err(DbError::InvalidRequest("alert"));
    }
    let updates = updates.to_vec();
    database.write_blocking(move |session| {
        transaction(session, |session| {
            for update in &updates {
                write(session, update)?;
            }
            prune(session, bounds, now)
        })
    })
}

/// Ends the alerts a previous run left active (`Withdrawn`): the new evaluator knows nothing of
/// them. Call it before the first record of a run. Returns how many there were.
///
/// # Errors
///
/// The database error.
pub fn withdraw_active_blocking(database: &Database, now: SystemTime) -> Result<u64, DbError> {
    database.write_blocking(move |session| {
        execute(
            session,
            "UPDATE alerts SET state = 'withdrawn', ended_at = ? WHERE state = 'active'",
            &[DbValue::from_time(now)],
        )
    })
}

/// The result of an acknowledgment.
#[derive(Clone, Debug, PartialEq)]
pub enum Acknowledgment {
    /// It was acknowledged now.
    Done(Alert),
    /// It had been acknowledged before; that stays.
    Already(Alert),
    /// There is no such alert.
    NotFound,
}

/// Acknowledges an alert, active or ended, as `user`. The first acknowledgment stays.
///
/// # Errors
///
/// The database error; `InvalidRequest` for an empty or too long user name.
pub async fn acknowledge(
    database: &Database,
    id: &str,
    user: &str,
    at: SystemTime,
) -> Result<Acknowledgment, DbError> {
    if user.is_empty() || user.len() > MAX_NAME_BYTES {
        return Err(DbError::InvalidRequest("alert user"));
    }
    let (id, user) = (id.to_owned(), user.to_owned());
    database
        .write(move |session| {
            transaction(session, |session| {
                let changed = execute(
                    session,
                    "UPDATE alerts SET acknowledged_at = ?, acknowledged_by = ? \
                     WHERE id = ? AND acknowledged_at IS NULL",
                    &[
                        DbValue::from_time(at),
                        DbValue::text(user),
                        DbValue::text(id.clone()),
                    ],
                )?;
                Ok(match find(session, &id)? {
                    None => Acknowledgment::NotFound,
                    Some(alert) if changed > 0 => Acknowledgment::Done(alert),
                    Some(alert) => Acknowledgment::Already(alert),
                })
            })
        })
        .await
}

/// One alert.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database, id: &str) -> Result<Option<Alert>, DbError> {
    let id = id.to_owned();
    database.read(move |session| find(session, &id)).await
}

/// How many alerts are active.
///
/// # Errors
///
/// The database error.
pub async fn active_count(database: &Database) -> Result<u64, DbError> {
    database
        .read(|session| count(session, "state = 'active'", &[]))
        .await
}

/// A query of the history; a filter that is `None` accepts everything.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AlertQuery {
    /// Raised at or after.
    pub from: Option<SystemTime>,
    /// Raised before.
    pub to: Option<SystemTime>,
    /// Only this state.
    pub state: Option<AlertState>,
    /// Only this severity.
    pub severity: Option<String>,
    /// Only this source.
    pub source: Option<String>,
    /// Only this rule.
    pub rule: Option<String>,
    /// Only the acknowledged ones, or only the others.
    pub acknowledged: Option<bool>,
    /// Leave out every alert of a `security.*` source (the public API does not serve them).
    pub hide_security: bool,
    /// Rows per page (1 to [`MAX_PAGE`]).
    pub limit: u32,
    /// Rows to skip.
    pub offset: u64,
}

/// A page of alerts and how many match the query.
#[derive(Clone, Debug, PartialEq)]
pub struct AlertPage {
    /// The alerts of the page, last raised first.
    pub items: Vec<Alert>,
    /// How many match.
    pub total: u64,
}

/// The alerts that match `q`, last raised first, one page.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, q: &AlertQuery) -> Result<AlertPage, DbError> {
    let q = q.clone();
    database
        .read(move |session| {
            let mut filter = "1 = 1".to_owned();
            let mut params = Vec::new();
            for (clause, value) in [
                (" AND raised_at >= ?", q.from.map(DbValue::from_time)),
                (" AND raised_at < ?", q.to.map(DbValue::from_time)),
                (" AND state = ?", q.state.map(|s| DbValue::text(s.name()))),
                (" AND severity = ?", q.severity.map(DbValue::text)),
                (" AND source = ?", q.source.map(DbValue::text)),
                (" AND rule = ?", q.rule.map(DbValue::text)),
            ] {
                if let Some(value) = value {
                    filter.push_str(clause);
                    params.push(value);
                }
            }
            if q.hide_security {
                filter.push_str(" AND source NOT LIKE 'security.%'");
            }
            match q.acknowledged {
                Some(true) => filter.push_str(" AND acknowledged_at IS NOT NULL"),
                Some(false) => filter.push_str(" AND acknowledged_at IS NULL"),
                None => {}
            }
            let total = count(session, &filter, &params)?;
            params.extend(page_params(q.limit.clamp(1, MAX_PAGE), q.offset));
            let rows = query(
                session,
                &format!(
                    "SELECT {} FROM alerts WHERE {filter} ORDER BY raised_at DESC, id DESC{PAGE}",
                    COLUMNS.join(", ")
                ),
                &params,
            )?;
            Ok(AlertPage {
                items: rows.rows.iter().filter_map(|row| alert_of(row)).collect(),
                total,
            })
        })
        .await
}
