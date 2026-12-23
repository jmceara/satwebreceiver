// SPDX-License-Identifier: GPL-3.0-or-later

//! The operating-state repository and the stored recovery reports (task 158, migration 20).
//!
//! `operating_state` holds, per participant and subject, the state the operator intends; a module
//! writes it when the operator starts or stops something, and the recovery reads it after an
//! unexpected shutdown. `recovery_reports` holds each report as compact JSON until the operator
//! acknowledges it. The blocking functions are for the startup (before the runtime serves) and for
//! the modules' own threads; the asynchronous ones for the Web API.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use swr_core::recovery::{
    Check, CheckOutcome, CheckSubject, FileAction, HandledFile, IntendedState, PreviousRun,
    RecoveryReport, ResumeDecision, StateRestore, bounded_detail,
};

use crate::db::contract::{execute, query, transaction, upsert};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue, Session};

/// Longest participant or subject name, in bytes.
pub const MAX_NAME_BYTES: usize = 256;
/// Most unacknowledged reports kept: beyond it the oldest is acknowledged automatically.
pub const MAX_OPEN_REPORTS: usize = 10;
/// Longest stored report, in bytes.
pub const MAX_REPORT_BYTES: usize = 256 * 1024;

/// One recorded intended state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordedState {
    /// The participant.
    pub participant: String,
    /// The subject.
    pub subject: String,
    /// The intended state.
    pub intended: IntendedState,
    /// When it was recorded.
    pub updated_at: SystemTime,
}

fn name_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES
}

/// Records the state the operator intends for `subject` of `participant`, replacing the previous
/// one.
///
/// # Errors
///
/// The database error; `InvalidRequest` for an empty or over-long name.
pub fn record_state_blocking(
    database: &Database,
    participant: &str,
    subject: &str,
    intended: IntendedState,
    at: SystemTime,
) -> Result<(), DbError> {
    if !name_ok(participant) || !name_ok(subject) {
        return Err(DbError::InvalidRequest("operating state"));
    }
    let row = vec![
        DbValue::text(participant),
        DbValue::text(subject),
        DbValue::text(intended.name()),
        DbValue::Integer(micros_from_time(at)),
    ];
    database.write_blocking(move |session| {
        transaction(session, |session| {
            upsert(
                session,
                "operating_state",
                &["participant", "subject", "intended", "updated_at"],
                &["participant", "subject"],
                &[row],
            )
        })
    })
}

/// Drops the recorded state of `subject` of `participant`; dropping one that is not recorded is a
/// success.
///
/// # Errors
///
/// The database error; `InvalidRequest` for an empty or over-long name.
pub fn delete_state_blocking(
    database: &Database,
    participant: &str,
    subject: &str,
) -> Result<(), DbError> {
    if !name_ok(participant) || !name_ok(subject) {
        return Err(DbError::InvalidRequest("operating state"));
    }
    let params = vec![DbValue::text(participant), DbValue::text(subject)];
    database.write_blocking(move |session| {
        transaction(session, |session| {
            execute(
                session,
                "DELETE FROM operating_state WHERE participant = ? AND subject = ?",
                &params,
            )
            .map(|_| ())
        })
    })
}

/// Every recorded state, by participant and subject.
///
/// # Errors
///
/// The database error.
pub fn states_blocking(database: &Database) -> Result<Vec<RecordedState>, DbError> {
    database.read_blocking(|session| {
        let rows = query(
            session,
            "SELECT participant, subject, intended, updated_at FROM operating_state \
             ORDER BY participant, subject",
            &[],
        )?;
        Ok(rows
            .rows
            .iter()
            .filter_map(|row| {
                Some(RecordedState {
                    participant: row.first()?.as_str()?.to_owned(),
                    subject: row.get(1)?.as_str()?.to_owned(),
                    intended: IntendedState::from_name(row.get(2)?.as_str()?)?,
                    updated_at: time_from_micros(row.get(3)?.as_i64()?),
                })
            })
            .collect())
    })
}

/// A stored report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredReport {
    /// Its identifier.
    pub id: i64,
    /// The report.
    pub report: RecoveryReport,
}

fn seconds(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The report as compact JSON (times in seconds since the Unix epoch).
#[must_use]
pub fn report_to_json(report: &RecoveryReport) -> Value {
    let (crash_count, crash_window) = match report.resume {
        ResumeDecision::CrashLoop { count, window } => (Some(count), Some(window.as_secs())),
        _ => (None, None),
    };
    json!({
        "detectedAt": seconds(report.detected_at),
        "previous": {
            "startedAt": report.previous.started_at.map(seconds),
            "version": report.previous.version,
        },
        "checks": report.checks.iter().map(|c| json!({
            "subject": c.subject.name(),
            "outcome": c.outcome.name(),
            "detail": c.detail,
        })).collect::<Vec<_>>(),
        "files": report.files.iter().map(|f| json!({
            "participant": f.participant,
            "path": f.path,
            "action": f.action.name(),
            "detail": f.detail,
        })).collect::<Vec<_>>(),
        "filesNotListed": report.files_not_listed,
        "resume": report.resume.name(),
        "crashCount": crash_count,
        "crashWindowSeconds": crash_window,
        "states": report.states.iter().map(|s| json!({
            "participant": s.participant,
            "subject": s.subject,
            "intended": s.intended.name(),
            "notRestored": s.not_restored,
        })).collect::<Vec<_>>(),
    })
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(bounded_detail)
        .unwrap_or_default()
}

fn time(value: Option<&Value>) -> Option<SystemTime> {
    value
        .and_then(Value::as_u64)
        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

fn subject(name: &str) -> Option<CheckSubject> {
    [
        CheckSubject::Configuration,
        CheckSubject::Database,
        CheckSubject::Files,
    ]
    .into_iter()
    .find(|s| s.name() == name)
}

fn outcome(name: &str) -> Option<CheckOutcome> {
    [
        CheckOutcome::Passed,
        CheckOutcome::Recovered,
        CheckOutcome::Problems,
        CheckOutcome::Unavailable,
    ]
    .into_iter()
    .find(|o| o.name() == name)
}

fn action(name: &str) -> Option<FileAction> {
    [
        FileAction::Removed,
        FileAction::KeptIncomplete,
        FileAction::Quarantined,
        FileAction::Restored,
        FileAction::Completed,
        FileAction::Unresolved,
    ]
    .into_iter()
    .find(|a| a.name() == name)
}

fn list<'a>(value: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

/// The report of its JSON; `None` when the text is not a report of this version.
#[must_use]
pub fn report_from_json(value: &Value) -> Option<RecoveryReport> {
    let previous = value.get("previous")?;
    let resume = match value.get("resume")?.as_str()? {
        "resumed" => ResumeDecision::Resumed,
        "disabled" => ResumeDecision::Disabled,
        "unavailable" => ResumeDecision::Unavailable,
        "crashLoop" => ResumeDecision::CrashLoop {
            count: u32::try_from(value.get("crashCount")?.as_u64()?).ok()?,
            window: Duration::from_secs(value.get("crashWindowSeconds")?.as_u64()?),
        },
        _ => return None,
    };
    Some(RecoveryReport {
        detected_at: time(value.get("detectedAt"))?,
        previous: PreviousRun {
            started_at: time(previous.get("startedAt")),
            version: previous
                .get("version")
                .and_then(Value::as_str)
                .map(str::to_owned),
        },
        checks: list(value, "checks")
            .filter_map(|c| {
                Some(Check {
                    subject: subject(c.get("subject")?.as_str()?)?,
                    outcome: outcome(c.get("outcome")?.as_str()?)?,
                    detail: text(c, "detail"),
                })
            })
            .collect(),
        files: list(value, "files")
            .filter_map(|f| {
                Some(HandledFile {
                    participant: text(f, "participant"),
                    path: f.get("path")?.as_str()?.to_owned(),
                    action: action(f.get("action")?.as_str()?)?,
                    detail: text(f, "detail"),
                })
            })
            .collect(),
        files_not_listed: value
            .get("filesNotListed")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        resume,
        states: list(value, "states")
            .filter_map(|s| {
                Some(StateRestore {
                    participant: text(s, "participant"),
                    subject: text(s, "subject"),
                    intended: IntendedState::from_name(s.get("intended")?.as_str()?)?,
                    not_restored: s
                        .get("notRestored")
                        .and_then(Value::as_str)
                        .map(bounded_detail),
                })
            })
            .collect(),
    })
}

/// Stores a report and returns its identifier. Beyond [`MAX_OPEN_REPORTS`] unacknowledged
/// reports, the oldest are acknowledged at `report.detected_at`.
///
/// # Errors
///
/// The database error; `InvalidRequest` for a report longer than [`MAX_REPORT_BYTES`].
pub fn store_report_blocking(database: &Database, report: &RecoveryReport) -> Result<i64, DbError> {
    let text = report_to_json(report).to_string();
    if text.len() > MAX_REPORT_BYTES {
        return Err(DbError::InvalidRequest("recovery report"));
    }
    let detected = micros_from_time(report.detected_at);
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let rows = query(
                session,
                "SELECT COALESCE(MAX(id), 0) FROM recovery_reports",
                &[],
            )?;
            let id = rows
                .rows
                .first()
                .and_then(|r| r.first())
                .and_then(DbValue::as_i64)
                .unwrap_or(0)
                + 1;
            execute(
                session,
                "INSERT INTO recovery_reports (id, detected_at, report, acknowledged_at) \
                 VALUES (?, ?, ?, NULL)",
                &[
                    DbValue::Integer(id),
                    DbValue::Integer(detected),
                    DbValue::text(text),
                ],
            )?;
            let open = open_ids(session)?;
            let excess = open.len().saturating_sub(MAX_OPEN_REPORTS);
            for old in &open[..excess] {
                execute(
                    session,
                    "UPDATE recovery_reports SET acknowledged_at = ? WHERE id = ?",
                    &[DbValue::Integer(detected), DbValue::Integer(*old)],
                )?;
            }
            Ok(id)
        })
    })
}

fn open_ids(session: &mut dyn Session) -> Result<Vec<i64>, DbError> {
    let rows = query(
        session,
        "SELECT id FROM recovery_reports WHERE acknowledged_at IS NULL ORDER BY id",
        &[],
    )?;
    Ok(rows
        .rows
        .iter()
        .filter_map(|r| r.first().and_then(DbValue::as_i64))
        .collect())
}

fn read_open(session: &mut dyn Session) -> Result<Vec<StoredReport>, DbError> {
    let rows = query(
        session,
        "SELECT id, report FROM recovery_reports WHERE acknowledged_at IS NULL ORDER BY id",
        &[],
    )?;
    Ok(rows
        .rows
        .iter()
        .filter_map(|row| {
            let id = row.first()?.as_i64()?;
            let value: Value = serde_json::from_str(row.get(1)?.as_str()?).ok()?;
            Some(StoredReport {
                id,
                report: report_from_json(&value)?,
            })
        })
        .collect())
}

/// The unacknowledged reports, oldest first (a report this version cannot read is left out).
///
/// # Errors
///
/// The database error.
pub fn open_reports_blocking(database: &Database) -> Result<Vec<StoredReport>, DbError> {
    database.read_blocking(read_open)
}

/// Acknowledges report `id` at `at`. Returns whether an unacknowledged report had that
/// identifier.
///
/// # Errors
///
/// The database error.
pub async fn acknowledge(database: &Database, id: i64, at: SystemTime) -> Result<bool, DbError> {
    let at = micros_from_time(at);
    database
        .write(move |session| {
            let changed = execute(
                session,
                "UPDATE recovery_reports SET acknowledged_at = ? \
                 WHERE id = ? AND acknowledged_at IS NULL",
                &[DbValue::Integer(at), DbValue::Integer(id)],
            )?;
            Ok(changed > 0)
        })
        .await
}
