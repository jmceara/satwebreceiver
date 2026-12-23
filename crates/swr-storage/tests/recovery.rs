// SPDX-License-Identifier: GPL-3.0-or-later

//! The operating-state repository and the stored recovery reports (task 158): a state is replaced
//! per participant and subject, a report survives the round trip through its JSON, the open
//! reports are bounded, and an acknowledged report is no longer open.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::recovery::{
    Check, CheckOutcome, CheckSubject, FileAction, HandledFile, IntendedState, PreviousRun,
    RecoveryReport, ResumeDecision, StateRestore,
};
use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions, DbError};
use swr_storage::recovery::{
    self, MAX_OPEN_REPORTS, report_from_json, report_to_json, states_blocking,
};

fn open_at(dir: &std::path::Path, threads: &ThreadManager) -> Database {
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    database
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn report(seconds: u64) -> RecoveryReport {
    let mut report = RecoveryReport::new(
        at(seconds),
        PreviousRun {
            started_at: Some(at(seconds - 100)),
            version: Some("0.4.0".to_owned()),
        },
    );
    report.checks = vec![
        Check {
            subject: CheckSubject::Configuration,
            outcome: CheckOutcome::Passed,
            detail: String::new(),
        },
        Check {
            subject: CheckSubject::Database,
            outcome: CheckOutcome::Problems,
            detail: "found 2 problems".to_owned(),
        },
    ];
    report.add_files(vec![HandledFile {
        participant: "products".to_owned(),
        path: "tmp".to_owned(),
        action: FileAction::Removed,
        detail: "3 partial files".to_owned(),
    }]);
    report.resume = ResumeDecision::CrashLoop {
        count: 4,
        window: Duration::from_mins(30),
    };
    report.states = vec![StateRestore {
        participant: "pipelines".to_owned(),
        subject: "goes-19".to_owned(),
        intended: IntendedState::Running,
        not_restored: Some("crash loop".to_owned()),
    }];
    report
}

#[test]
fn a_report_survives_its_json() {
    let report = report(1_800_000_000);
    assert_eq!(report_from_json(&report_to_json(&report)), Some(report));
    let mut resumed = RecoveryReport::new(
        at(10),
        PreviousRun {
            started_at: None,
            version: None,
        },
    );
    resumed.resume = ResumeDecision::Resumed;
    assert_eq!(report_from_json(&report_to_json(&resumed)), Some(resumed));
    assert_eq!(report_from_json(&serde_json::json!({"resume": "x"})), None);
}

#[test]
fn a_state_is_replaced_per_participant_and_subject() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    recovery::record_state_blocking(&database, "pipelines", "a", IntendedState::Running, at(1))
        .unwrap();
    recovery::record_state_blocking(&database, "pipelines", "b", IntendedState::Running, at(2))
        .unwrap();
    recovery::record_state_blocking(&database, "pipelines", "a", IntendedState::Stopped, at(3))
        .unwrap();
    let states = states_blocking(&database).unwrap();
    assert_eq!(states.len(), 2);
    assert_eq!(states[0].subject, "a");
    assert_eq!(states[0].intended, IntendedState::Stopped);
    assert_eq!(states[0].updated_at, at(3));
    assert_eq!(states[1].intended, IntendedState::Running);
    assert_eq!(
        recovery::record_state_blocking(&database, "", "a", IntendedState::Running, at(4)),
        Err(DbError::InvalidRequest("operating state"))
    );
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_recorded_state_is_dropped_and_dropping_a_missing_one_succeeds() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    recovery::record_state_blocking(&database, "pipelines", "a", IntendedState::Running, at(1))
        .unwrap();
    recovery::record_state_blocking(&database, "pipelines", "b", IntendedState::Running, at(2))
        .unwrap();
    recovery::delete_state_blocking(&database, "pipelines", "a").unwrap();
    recovery::delete_state_blocking(&database, "pipelines", "a").unwrap();
    let states = states_blocking(&database).unwrap();
    assert_eq!(states.len(), 1);
    assert_eq!(states[0].subject, "b");
    assert_eq!(
        recovery::delete_state_blocking(&database, "", "a"),
        Err(DbError::InvalidRequest("operating state"))
    );
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn open_reports_are_bounded_and_an_acknowledged_one_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let mut ids = Vec::new();
    for n in 0..=MAX_OPEN_REPORTS as u64 {
        ids.push(recovery::store_report_blocking(&database, &report(1_000_000 + n)).unwrap());
    }
    let open = recovery::open_reports_blocking(&database).unwrap();
    assert_eq!(open.len(), MAX_OPEN_REPORTS);
    // The oldest was acknowledged when the bound was passed.
    assert_eq!(open[0].id, ids[1]);
    assert_eq!(open[0].report, report(1_000_001));
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert!(
        rt.block_on(recovery::acknowledge(&database, ids[1], at(5)))
            .unwrap()
    );
    assert!(
        !rt.block_on(recovery::acknowledge(&database, ids[1], at(6)))
            .unwrap()
    );
    assert!(
        !rt.block_on(recovery::acknowledge(&database, 999, at(6)))
            .unwrap()
    );
    let open = recovery::open_reports_blocking(&database).unwrap();
    assert_eq!(open.len(), MAX_OPEN_REPORTS - 1);
    assert!(open.iter().all(|r| r.id != ids[1]));
    assert!(database.shutdown(Duration::from_secs(5)));
}
