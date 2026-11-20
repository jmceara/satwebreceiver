// SPDX-License-Identifier: GPL-3.0-or-later

//! The state of the alignment assistant (task 115): one session at a time, created by the first
//! update, resumed after the database is opened again, reopened by an update that is not complete,
//! cleared on request, and refused when the step or the satellite is outside the limits.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::assistant::{self, MAX_NAME_BYTES, STEPS, Update};
use swr_storage::db::{Database, DatabaseOptions};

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

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn update(step: u8, satellite: Option<&str>, completed: bool) -> Update {
    Update {
        step,
        satellite: satellite.map(str::to_owned),
        completed,
    }
}

fn at(seconds: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn there_is_no_session_until_the_first_update() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        assert_eq!(assistant::get(&database).await.unwrap(), None);
        assert!(!assistant::clear(&database).await.unwrap());
    });
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_first_update_starts_the_session_and_the_next_keeps_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        let first = assistant::put(&database, update(1, None, false), at(100))
            .await
            .unwrap();
        assert_eq!(first.started_at, at(100));
        assert_eq!(first.step, 1);
        assert_eq!(first.satellite, None);
        let second = assistant::put(&database, update(3, Some("goes-19"), false), at(200))
            .await
            .unwrap();
        assert_eq!(second.started_at, at(100));
        assert_eq!(second.updated_at, at(200));
        assert_eq!(assistant::get(&database).await.unwrap(), Some(second));
    });
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_session_is_resumed_after_the_database_is_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        assistant::put(&database, update(5, Some("goes-19"), false), at(100))
            .await
            .unwrap();
    });
    assert!(database.shutdown(Duration::from_secs(5)));
    let again = open_at(dir.path(), &threads);
    runtime().block_on(async {
        let session = assistant::get(&again).await.unwrap().unwrap();
        assert_eq!(session.step, 5);
        assert_eq!(session.satellite.as_deref(), Some("goes-19"));
        assert_eq!(session.completed_at, None);
    });
    assert!(again.shutdown(Duration::from_secs(5)));
}

#[test]
fn completing_keeps_the_first_time_and_a_later_update_reopens_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        let done = assistant::put(&database, update(STEPS, Some("goes-19"), true), at(300))
            .await
            .unwrap();
        assert_eq!(done.completed_at, Some(at(300)));
        let again = assistant::put(&database, update(STEPS, Some("goes-19"), true), at(400))
            .await
            .unwrap();
        assert_eq!(again.completed_at, Some(at(300)));
        let reopened = assistant::put(&database, update(6, Some("goes-19"), false), at(500))
            .await
            .unwrap();
        assert_eq!(reopened.completed_at, None);
        assert_eq!(
            assistant::get(&database)
                .await
                .unwrap()
                .unwrap()
                .completed_at,
            None
        );
    });
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn clearing_forgets_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        assistant::put(&database, update(2, None, false), at(100))
            .await
            .unwrap();
        assert!(assistant::clear(&database).await.unwrap());
        assert_eq!(assistant::get(&database).await.unwrap(), None);
        // A new session starts afresh.
        let fresh = assistant::put(&database, update(1, None, false), at(900))
            .await
            .unwrap();
        assert_eq!(fresh.started_at, at(900));
    });
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_step_or_a_satellite_outside_the_limits_is_refused_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    runtime().block_on(async {
        for bad in [
            update(0, None, false),
            update(STEPS + 1, None, false),
            update(1, Some(""), false),
            update(1, Some(&"x".repeat(MAX_NAME_BYTES + 1)), false),
        ] {
            assert!(assistant::put(&database, bad, at(1)).await.is_err());
        }
        assert_eq!(assistant::get(&database).await.unwrap(), None);
        assert!(
            assistant::put(
                &database,
                update(1, Some(&"x".repeat(MAX_NAME_BYTES)), false),
                at(1)
            )
            .await
            .is_ok()
        );
    });
    assert!(database.shutdown(Duration::from_secs(5)));
}
