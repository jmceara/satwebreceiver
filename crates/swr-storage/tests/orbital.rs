// SPDX-License-Identifier: GPL-3.0-or-later

//! The orbital elements store (task 110): the latest set per satellite, a newer epoch replaces, the
//! same epoch only refreshes the source and the fetch time, an older epoch never replaces, the
//! table is bounded and refuses a new satellite when full, and the fields are validated before
//! anything is written.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions, DbError};
use swr_storage::orbital::{self, MAX_DATA_BYTES, MAX_OBJECTS, StoreOutcome, Stored};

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

fn set(norad_id: u64, epoch_seconds: u64, source: &str) -> Stored {
    Stored {
        norad_id,
        name: Some("GOES 19".to_owned()),
        epoch: UNIX_EPOCH + Duration::from_secs(epoch_seconds),
        format: "tle".to_owned(),
        data: format!("GOES 19\n1 {norad_id}\n2 {norad_id}"),
        source: source.to_owned(),
        fetched_at: UNIX_EPOCH + Duration::from_secs(epoch_seconds + 60),
    }
}

#[test]
fn a_newer_epoch_replaces_the_same_epoch_refreshes_and_an_older_one_is_kept_out() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    assert_eq!(
        rt.block_on(orbital::store(&database, set(60133, 1_000, "celestrak")))
            .unwrap(),
        StoreOutcome::Inserted
    );
    // The same epoch from another source: only the source and the fetch time change.
    let mut again = set(60133, 1_000, "upload");
    again.fetched_at = UNIX_EPOCH + Duration::from_secs(9_999);
    again.data = "ignored".to_owned();
    assert_eq!(
        rt.block_on(orbital::store(&database, again)).unwrap(),
        StoreOutcome::Refreshed
    );
    let kept = rt
        .block_on(orbital::get(&database, 60133))
        .unwrap()
        .unwrap();
    assert_eq!(kept.source, "upload");
    assert_eq!(kept.fetched_at, UNIX_EPOCH + Duration::from_secs(9_999));
    assert_eq!(kept.data, "GOES 19\n1 60133\n2 60133");
    // An older epoch never replaces.
    assert_eq!(
        rt.block_on(orbital::store(&database, set(60133, 500, "celestrak")))
            .unwrap(),
        StoreOutcome::KeptNewer
    );
    assert_eq!(
        rt.block_on(orbital::get(&database, 60133))
            .unwrap()
            .unwrap()
            .epoch,
        UNIX_EPOCH + Duration::from_secs(1_000)
    );
    // A newer one does.
    let mut newer = set(60133, 2_000, "celestrak");
    newer.name = None;
    assert_eq!(
        rt.block_on(orbital::store(&database, newer.clone()))
            .unwrap(),
        StoreOutcome::Replaced
    );
    assert_eq!(
        rt.block_on(orbital::get(&database, 60133))
            .unwrap()
            .unwrap(),
        newer
    );    // The blocking read of a service thread sees the same set.
    assert_eq!(
        orbital::get_blocking(&database, 60133).unwrap(),
        Some(newer)
    );
    assert_eq!(orbital::get_blocking(&database, 1).unwrap(), None);
}

#[test]
fn the_list_is_by_catalog_number_and_a_deleted_set_is_gone() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    for id in [60133, 41866, 51850] {
        rt.block_on(orbital::store(&database, set(id, 1_000, "celestrak")))
            .unwrap();
    }
    let ids: Vec<u64> = rt
        .block_on(orbital::list(&database))
        .unwrap()
        .iter()
        .map(|s| s.norad_id)
        .collect();
    assert_eq!(ids, [41866, 51850, 60133]);
    assert!(rt.block_on(orbital::delete(&database, 51850)).unwrap());
    assert!(!rt.block_on(orbital::delete(&database, 51850)).unwrap());
    assert!(
        rt.block_on(orbital::get(&database, 51850))
            .unwrap()
            .is_none()
    );
    assert_eq!(rt.block_on(orbital::list(&database)).unwrap().len(), 2);
}

#[test]
fn the_table_is_bounded_and_refuses_a_new_satellite_when_full() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    for id in 1..=u64::from(MAX_OBJECTS) {
        assert_eq!(
            rt.block_on(orbital::store(&database, set(id, 1_000, "upload")))
                .unwrap(),
            StoreOutcome::Inserted
        );
    }
    assert_eq!(
        rt.block_on(orbital::store(&database, set(500, 1_000, "upload")))
            .unwrap(),
        StoreOutcome::Full
    );
    // A satellite already stored can still be updated when the table is full.
    assert_eq!(
        rt.block_on(orbital::store(&database, set(1, 2_000, "upload")))
            .unwrap(),
        StoreOutcome::Replaced
    );
}

#[test]
fn the_fields_are_validated_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let mut bad = [set(0, 1, "a"), set(1_000_000_000, 1, "a"), set(5, 1, "")];
    bad[0].norad_id = 0;
    let mut long = set(7, 1, "a");
    long.data = "x".repeat(MAX_DATA_BYTES + 1);
    let mut format = set(8, 1, "a");
    format.format = "xml".to_owned();
    let mut empty = set(9, 1, "a");
    empty.data = String::new();
    for entry in bad.into_iter().chain([long, format, empty]) {
        assert!(matches!(
            rt.block_on(orbital::store(&database, entry)),
            Err(DbError::InvalidRequest(_))
        ));
    }
    assert!(rt.block_on(orbital::list(&database)).unwrap().is_empty());
}
