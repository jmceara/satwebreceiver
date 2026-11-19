// SPDX-License-Identifier: GPL-3.0-or-later

//! The receiver setting changes of a reception (task 262): the values at the start have no
//! previous value, each change is numbered within its reception, the reader filters by time and
//! reception and pages oldest first, a reception is bounded, and an invalid change refuses the
//! whole batch before anything is written.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions, DbError};
use swr_storage::setting_changes::{
    self, ChangeQuery, MAX_PER_RECEPTION, MAX_VALUE_BYTES, NewChange, Setting,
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

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn change(
    reception: &str,
    seconds: u64,
    setting: Setting,
    previous: Option<&str>,
    value: &str,
) -> NewChange {
    NewChange {
        reception: reception.to_owned(),
        at: at(seconds),
        setting,
        previous: previous.map(str::to_owned),
        value: value.to_owned(),
        actor: None,
    }
}

fn all(database: &Database, reception: Option<&str>) -> Vec<setting_changes::Change> {
    runtime()
        .block_on(setting_changes::list(
            database,
            &ChangeQuery {
                from: at(0),
                to: at(1_000_000),
                reception: reception.map(str::to_owned),
                limit: 1_000,
                offset: 0,
            },
        ))
        .unwrap()
        .items
}

#[test]
fn the_start_and_each_change_are_kept_in_order_with_their_values() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let start = [
        change("r1", 100, Setting::Gain, None, r#"{"overallDb":20}"#),
        change("r1", 100, Setting::Agc, None, r#"{"mode":null}"#),
        change("r1", 100, Setting::BiasTee, None, "false"),
    ];
    assert_eq!(
        setting_changes::record_blocking(&database, &start).unwrap(),
        3
    );
    let later = [
        change(
            "r1",
            160,
            Setting::Gain,
            Some(r#"{"overallDb":20}"#),
            r#"{"overallDb":30}"#,
        ),
        change("r1", 170, Setting::BiasTee, Some("false"), "true"),
    ];
    assert_eq!(
        setting_changes::record_blocking(&database, &later).unwrap(),
        2
    );

    let rows = all(&database, Some("r1"));
    assert_eq!(rows.len(), 5);
    assert_eq!(
        rows.iter().map(|r| r.seq).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5]
    );
    assert_eq!(rows[0].change, start[0]);
    assert_eq!(rows[0].change.previous, None);
    assert_eq!(rows[3].change, later[0]);
    assert_eq!(rows[4].change.setting, Setting::BiasTee);
    assert_eq!(rows[4].change.actor, None);
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_reader_filters_by_time_and_reception_and_pages_oldest_first() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    setting_changes::record_blocking(
        &database,
        &[
            change("r2", 300, Setting::Gain, None, "1"),
            change("r1", 100, Setting::Gain, None, "2"),
            change("r1", 200, Setting::Agc, None, "3"),
            change("r2", 200, Setting::BiasTee, None, "4"),
        ],
    )
    .unwrap();
    // Oldest first; a tie by reception and order.
    let values: Vec<String> = all(&database, None)
        .into_iter()
        .map(|r| r.change.value)
        .collect();
    assert_eq!(values, ["2", "3", "4", "1"]);
    // Only one reception.
    assert_eq!(all(&database, Some("r2")).len(), 2);
    // `[from, to)` and a page.
    let page = runtime()
        .block_on(setting_changes::list(
            &database,
            &ChangeQuery {
                from: at(200),
                to: at(300),
                reception: None,
                limit: 1,
                offset: 1,
            },
        ))
        .unwrap();
    assert_eq!(page.total, 2);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].change.value, "4");
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_reception_keeps_at_most_its_bound_and_the_rest_is_not_stored() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let many: Vec<NewChange> = (0..u64::from(MAX_PER_RECEPTION))
        .map(|n| change("full", n, Setting::Gain, None, "1"))
        .collect();
    assert_eq!(
        setting_changes::record_blocking(&database, &many).unwrap(),
        many.len()
    );
    let more = [
        change("full", 1, Setting::Agc, None, "x"),
        change("other", 1, Setting::Agc, None, "y"),
    ];
    // The full reception refuses its row; the other one is stored.
    assert_eq!(
        setting_changes::record_blocking(&database, &more).unwrap(),
        1
    );
    assert_eq!(all(&database, Some("other")).len(), 1);
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn an_invalid_change_refuses_the_batch_and_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    for bad in [
        change("", 1, Setting::Gain, None, "1"),
        change("r", 1, Setting::Gain, None, ""),
        change("r", 1, Setting::Gain, Some(""), "1"),
        change(
            "r",
            1,
            Setting::Gain,
            None,
            &"x".repeat(MAX_VALUE_BYTES + 1),
        ),
        NewChange {
            actor: Some(String::new()),
            ..change("r", 1, Setting::Gain, None, "1")
        },
    ] {
        let batch = [change("r", 0, Setting::Agc, None, "ok"), bad];
        assert!(matches!(
            setting_changes::record_blocking(&database, &batch),
            Err(DbError::InvalidRequest(_))
        ));
    }
    assert_eq!(all(&database, None), []);
    assert_eq!(Setting::from_name("biasTee"), Some(Setting::BiasTee));
    assert_eq!(Setting::from_name("frequency"), None);
    assert!(database.shutdown(Duration::from_secs(5)));
}
