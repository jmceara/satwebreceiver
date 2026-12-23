// SPDX-License-Identifier: GPL-3.0-or-later

//! The recovery reports (task 158): what the recovery after an unexpected shutdown found and did,
//! shown until the operator acknowledges it. `GET /api/v1/system/recovery` lists the reports not
//! acknowledged (none after a clean start); `POST /api/v1/system/recovery/{id}/acknowledge`
//! acknowledges one. While a report is open the system state is `Warning`
//! (`system.unexpected_shutdown`); acknowledging the last one returns it to `Running`.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::recovery::RecoveryReport;
use swr_core::{ErrorClass, StandardState, StateReason};
use swr_storage::db::Database;
use swr_storage::recovery::StoredReport;

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, SystemStatus, format_time};

/// Path of the open recovery reports.
pub const RECOVERY_PATH: &str = "/api/v1/system/recovery";
/// Path of the acknowledgement of one report.
pub const RECOVERY_ACKNOWLEDGE_PATH: &str = "/api/v1/system/recovery/{id}/acknowledge";
/// Code of the `Warning` state while a report is open.
pub const UNEXPECTED_SHUTDOWN: &str = "system.unexpected_shutdown";
/// Code of an acknowledgement of a report that is not open.
pub const REPORT_NOT_FOUND: &str = "system.recovery_report_not_found";

/// The reasons of the `Warning` state while a report is open.
#[must_use]
pub fn warning_reason() -> StateReason {
    StateReason::new(
        UNEXPECTED_SHUTDOWN,
        "The previous run ended unexpectedly: see the recovery report.",
    )
}

/// The open reports, shared by the recovery sequence (which publishes them once the startup is
/// complete) and the API. A report the database could not keep has the identifier 0 and lives in
/// memory only, until it is acknowledged or the application stops.
#[derive(Clone, Default)]
pub struct RecoveryServices {
    reports: Arc<Mutex<Vec<StoredReport>>>,
    database: Option<Database>,
}

impl RecoveryServices {
    /// The holder; `database` keeps the acknowledgements.
    #[must_use]
    pub fn new(database: Option<Database>) -> Self {
        Self {
            reports: Arc::default(),
            database,
        }
    }

    /// Records, off the caller's thread when it is a runtime worker, the state the operator
    /// intends for `subject` of `participant` (task 342). A failure is logged and never reaches
    /// the caller: the command the operator gave has already succeeded.
    pub(crate) async fn record_intent(
        &self,
        participant: &'static str,
        subject: String,
        intended: swr_core::recovery::IntendedState,
    ) {
        let Some(database) = self.database.clone() else {
            return;
        };
        let outcome = tokio::task::spawn_blocking(move || {
            swr_storage::recovery::record_state_blocking(
                &database,
                participant,
                &subject,
                intended,
                SystemTime::now(),
            )
        })
        .await;
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(error)) => swr_logging::system!(
                warn,
                participant,
                code = error.code(),
                "the intended operating state could not be recorded"
            ),
            Err(_) => swr_logging::system!(
                warn,
                participant,
                "the intended operating state could not be recorded"
            ),
        }
    }

    /// Replaces the open reports and sets the system state: `Warning` while one is open.
    pub fn publish(&self, reports: Vec<StoredReport>, status: &SystemStatus, now: SystemTime) {
        let open = !reports.is_empty();
        *self.reports.lock().unwrap_or_else(PoisonError::into_inner) = reports;
        if open {
            status.set(StandardState::Warning(warning_reason()), now);
        }
    }

    /// The open reports, oldest first.
    #[must_use]
    pub fn reports(&self) -> Vec<StoredReport> {
        self.reports
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn remove(&self, id: i64) -> bool {
        let mut reports = self.reports.lock().unwrap_or_else(PoisonError::into_inner);
        let before = reports.len();
        reports.retain(|r| r.id != id);
        reports.len() != before
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckBody {
    subject: &'static str,
    outcome: &'static str,
    detail: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FileBody {
    participant: String,
    path: String,
    action: &'static str,
    detail: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody {
    participant: String,
    subject: String,
    intended: &'static str,
    restored: bool,
    reason: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResumeBody {
    decision: &'static str,
    crash_count: Option<u32>,
    crash_window_minutes: Option<u64>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReportBody {
    id: i64,
    detected_at: String,
    previous_started_at: Option<String>,
    previous_version: Option<String>,
    problems: bool,
    checks: Vec<CheckBody>,
    files: Vec<FileBody>,
    files_not_listed: u64,
    resume: ResumeBody,
    states: Vec<StateBody>,
}

#[derive(Debug, Serialize)]
struct ListBody {
    reports: Vec<ReportBody>,
}

fn body(id: i64, report: &RecoveryReport) -> ReportBody {
    let (crash_count, crash_window_minutes) = match report.resume {
        swr_core::recovery::ResumeDecision::CrashLoop { count, window } => {
            (Some(count), Some(window.as_secs() / 60))
        }
        _ => (None, None),
    };
    ReportBody {
        id,
        detected_at: format_time(report.detected_at),
        previous_started_at: report.previous.started_at.map(format_time),
        previous_version: report.previous.version.clone(),
        problems: report.has_problems(),
        checks: report
            .checks
            .iter()
            .map(|c| CheckBody {
                subject: c.subject.name(),
                outcome: c.outcome.name(),
                detail: c.detail.clone(),
            })
            .collect(),
        files: report
            .files
            .iter()
            .map(|f| FileBody {
                participant: f.participant.clone(),
                path: f.path.clone(),
                action: f.action.name(),
                detail: f.detail.clone(),
            })
            .collect(),
        files_not_listed: report.files_not_listed,
        resume: ResumeBody {
            decision: report.resume.name(),
            crash_count,
            crash_window_minutes,
        },
        states: report
            .states
            .iter()
            .map(|s| StateBody {
                participant: s.participant.clone(),
                subject: s.subject.clone(),
                intended: s.intended.name(),
                restored: s.not_restored.is_none(),
                reason: s.not_restored.clone(),
            })
            .collect(),
    }
}

/// `GET /api/v1/system/recovery`.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let reports = context
        .recovery()
        .map(RecoveryServices::reports)
        .unwrap_or_default();
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            reports: reports.iter().map(|r| body(r.id, &r.report)).collect(),
        },
    ))
}

fn not_found() -> ApiFailure {
    ApiFailure::from(swr_core::Error::new(
        "system",
        REPORT_NOT_FOUND,
        ErrorClass::NotFound,
        "There is no open recovery report with this identifier.",
    ))
}

/// `POST /api/v1/system/recovery/{id}/acknowledge`.
pub(crate) async fn acknowledge(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = context
        .recovery()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let id: i64 = id.parse().map_err(|_| not_found())?;
    if !services.reports().iter().any(|r| r.id == id) {
        return Err(not_found());
    }
    let now = SystemTime::now();
    if id > 0
        && let Some(database) = &services.database
    {
        swr_storage::recovery::acknowledge(database, id, now)
            .await
            .map_err(crate::products::database_failure)?;
    }
    services.remove(id);
    swr_logging::system!(info, report = id, "recovery report acknowledged");
    let status = context.status();
    if services.reports().is_empty()
        && matches!(status.get().0, StandardState::Warning(ref r) if r.code() == UNEXPECTED_SHUTDOWN)
    {
        status.set(StandardState::Running, now);
    }
    Ok(axum::response::IntoResponse::into_response(
        StatusCode::NO_CONTENT,
    ))
}
