// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface preferences of each user (task 407, migration 25): the migration of a database of
//! the previous version adds the table and keeps a verified backup; a document is written against
//! its revision, a stale revision is refused with the current value, a row of a deleted user is
//! ignored and swept, and a document above the limit is refused.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::ui_preferences::{self, MAX_JSON_BYTES, PutOutcome};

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

fn at(seconds: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

#[test]
fn the_migration_of_version_24_adds_the_table_and_keeps_a_verified_backup() {
    let dir = tempfile::tempdir().unwrap();
    let fixture =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/db/sqlite/v0024.sqlite");
    let file = swr_config::Database::default().resolved_sqlite_file(dir.path());
    std::fs::copy(fixture, &file).unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    assert!(database.info().schema_version >= Some(25));
    let rt = runtime();
    let json = r#"{"schemaVersion":1,"theme":"dark"}"#.to_owned();
    assert!(matches!(
        rt.block_on(ui_preferences::put(&database, 1, at(10), 0, json, at(20)))
            .unwrap(),
        PutOutcome::Stored { revision: 1, .. }
    ));
    drop(database);
    let backups: Vec<String> = std::fs::read_dir(dir.path().join("backups"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        backups.iter().any(|name| name.contains("before-v24-to-v")),
        "{backups:?}"
    );
}

#[test]
fn a_write_needs_the_current_revision_and_a_stale_one_returns_the_current_document() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    assert_eq!(
        rt.block_on(ui_preferences::get(&database, 1, at(10)))
            .unwrap(),
        None
    );
    // A write based on revision 1 where there is none is stale.
    assert_eq!(
        rt.block_on(ui_preferences::put(
            &database,
            1,
            at(10),
            1,
            "{}".into(),
            at(11)
        ))
        .unwrap(),
        PutOutcome::Stale(None)
    );
    let first = rt
        .block_on(ui_preferences::put(
            &database,
            1,
            at(10),
            0,
            r#"{"a":1}"#.into(),
            at(12),
        ))
        .unwrap();
    assert_eq!(
        first,
        PutOutcome::Stored {
            revision: 1,
            updated_at: at(12)
        }
    );
    let second = rt
        .block_on(ui_preferences::put(
            &database,
            1,
            at(10),
            1,
            r#"{"a":2}"#.into(),
            at(13),
        ))
        .unwrap();
    assert!(matches!(second, PutOutcome::Stored { revision: 2, .. }));
    // Another device still based on revision 1 is refused with the current value.
    let PutOutcome::Stale(Some(current)) = rt
        .block_on(ui_preferences::put(
            &database,
            1,
            at(10),
            1,
            r#"{"a":3}"#.into(),
            at(14),
        ))
        .unwrap()
    else {
        panic!("expected a stale answer with the current document");
    };
    assert_eq!((current.revision, current.json.as_str()), (2, r#"{"a":2}"#));
    // Users never see each other's document.
    assert_eq!(
        rt.block_on(ui_preferences::get(&database, 2, at(10)))
            .unwrap(),
        None
    );
    drop(database);
}

#[test]
fn the_row_of_a_deleted_user_is_ignored_replaced_and_swept() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    rt.block_on(ui_preferences::put(
        &database,
        7,
        at(10),
        0,
        r#"{"old":true}"#.into(),
        at(11),
    ))
    .unwrap();
    // The database gave identifier 7 to a new user: the old row is not theirs.
    assert_eq!(
        rt.block_on(ui_preferences::get(&database, 7, at(500)))
            .unwrap(),
        None
    );
    let outcome = rt
        .block_on(ui_preferences::put(
            &database,
            7,
            at(500),
            0,
            r#"{"new":true}"#.into(),
            at(501),
        ))
        .unwrap();
    assert!(matches!(outcome, PutOutcome::Stored { revision: 1, .. }));
    let own = rt
        .block_on(ui_preferences::get(&database, 7, at(500)))
        .unwrap()
        .unwrap();
    assert_eq!(own.json, r#"{"new":true}"#);
    // Sweep: user 7 (new) stays, the row of user 8 has no user.
    rt.block_on(ui_preferences::put(
        &database,
        8,
        at(20),
        0,
        "{}".into(),
        at(21),
    ))
    .unwrap();
    let removed = rt
        .block_on(ui_preferences::sweep(&database, vec![(7, at(500))]))
        .unwrap();
    assert_eq!(removed, 1);
    assert!(
        rt.block_on(ui_preferences::get(&database, 7, at(500)))
            .unwrap()
            .is_some()
    );
    assert!(
        rt.block_on(ui_preferences::delete_user(&database, 7))
            .unwrap()
    );
    assert!(
        !rt.block_on(ui_preferences::delete_user(&database, 7))
            .unwrap()
    );
    drop(database);
}

#[test]
fn a_document_above_the_limit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let big = "x".repeat(MAX_JSON_BYTES + 1);
    assert!(
        rt.block_on(ui_preferences::put(&database, 1, at(1), 0, big, at(2)))
            .is_err()
    );
    let exact = format!(r#"{{"k":"{}"}}"#, "x".repeat(MAX_JSON_BYTES - 8));
    assert_eq!(exact.len(), MAX_JSON_BYTES);
    assert!(
        rt.block_on(ui_preferences::put(&database, 1, at(1), 0, exact, at(2)))
            .is_ok()
    );
    drop(database);
}
