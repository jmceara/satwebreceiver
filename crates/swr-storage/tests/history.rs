// SPDX-License-Identifier: GPL-3.0-or-later

//! The metadata and the history of a product (task 093): the fields stored as written and replaced
//! as a whole, the history appended in order with a sequence per product, paged newest first, the
//! limits, the removal with the product, and the history carried by the logical export that the
//! backup uses.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::Area;
use swr_storage::db::{Database, DatabaseOptions, SnapshotForm};
use swr_storage::files::{self, FileReference};
use swr_storage::history::{self, KIND_INDEXED, KIND_RECEIVED, NewEntry};
use swr_storage::metadata::{self, MetadataField};

fn open(dir: &std::path::Path, threads: &ThreadManager) -> Database {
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

fn reference(path: &str) -> FileReference {
    FileReference {
        area: Area::Products,
        path: path.to_owned(),
        size: 10,
        checksum: files::checksum_of(path.as_bytes()),
        layout_version: 1,
        satellite: Some("goes-19".to_owned()),
        plugin: "goes-hrit".to_owned(),
        product_type: "abi-image".to_owned(),
        product_time: UNIX_EPOCH + Duration::from_secs(1_700_000_000),
        time_from_reception: false,
        stored_at: UNIX_EPOCH + Duration::from_secs(1_700_000_100),
        reception: None,
        parent_id: None,
    }
}

fn field(name: &str, value: &str) -> MetadataField {
    MetadataField {
        name: name.to_owned(),
        value: value.to_owned(),
        flags: 0,
    }
}

fn entry(id: &str, second: u64, kind: &str, detail: &str) -> NewEntry {
    NewEntry {
        id: id.to_owned(),
        at: UNIX_EPOCH + Duration::from_secs(second),
        kind: kind.to_owned(),
        detail: detail.to_owned(),
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

#[test]
fn metadata_is_replaced_as_a_whole_in_the_order_written_and_unchanged_fields_are_not_rewritten() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open(dir.path(), &threads);
    let file = reference("a/one.png");
    files::record_blocking(&database, &file).unwrap();
    let id = file.id();
    let fields = vec![field("zeta", "1"), field("alpha", "2"), field("zeta", "3")];
    assert!(metadata::replace_blocking(&database, &id, &fields).unwrap());
    assert_eq!(metadata::list_blocking(&database, &id).unwrap(), fields);
    // The same fields: nothing is written.
    assert!(!metadata::replace_blocking(&database, &id, &fields).unwrap());
    let changed = vec![field("alpha", "other")];
    assert!(metadata::replace_blocking(&database, &id, &changed).unwrap());
    assert_eq!(metadata::list_blocking(&database, &id).unwrap(), changed);
    let rt = runtime();
    assert_eq!(
        rt.block_on(metadata::list(&database, &id)).unwrap(),
        changed
    );
    // The limit of fields is enforced here too.
    let too_many: Vec<_> = (0..=metadata::MAX_FIELDS)
        .map(|n| field(&format!("k{n}"), "v"))
        .collect();
    assert!(metadata::replace_blocking(&database, &id, &too_many).is_err());
    // A product without a reference is refused by the database.
    assert!(metadata::replace_blocking(&database, &"0".repeat(32), &changed).is_err());
}

#[test]
fn history_is_appended_in_order_per_product_and_paged_newest_first() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open(dir.path(), &threads);
    let (one, two) = (reference("a/one.png"), reference("a/two.png"));
    files::record_blocking(&database, &one).unwrap();
    files::record_blocking(&database, &two).unwrap();
    let (a, b) = (one.id(), two.id());
    history::append_blocking(
        &database,
        &[
            entry(&a, 10, KIND_RECEIVED, "{}"),
            entry(&b, 11, KIND_RECEIVED, "{}"),
            entry(&a, 12, "stored", "{\"x\":1}"),
        ],
    )
    .unwrap();
    history::append_blocking(&database, &[entry(&a, 13, KIND_INDEXED, "{}")]).unwrap();
    let all = history::list_blocking(&database, &a, 100).unwrap();
    let kinds: Vec<_> = all.iter().map(|e| (e.seq, e.kind.as_str())).collect();
    assert_eq!(kinds, [(1, "received"), (2, "stored"), (3, "indexed")]);
    assert_eq!(all[1].detail, "{\"x\":1}");
    assert_eq!(history::list_blocking(&database, &b, 100).unwrap().len(), 1);
    let rt = runtime();
    let (page, total) = rt.block_on(history::list(&database, &a, 2, 0)).unwrap();
    assert_eq!(total, 3);
    assert_eq!(
        page.iter().map(|e| e.seq).collect::<Vec<_>>(),
        [3, 2],
        "newest first"
    );
    let (rest, _) = rt.block_on(history::list(&database, &a, 2, 2)).unwrap();
    assert_eq!(rest.iter().map(|e| e.seq).collect::<Vec<_>>(), [1]);
}

#[test]
fn an_invalid_entry_is_refused_and_nothing_of_its_batch_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open(dir.path(), &threads);
    let file = reference("a/one.png");
    files::record_blocking(&database, &file).unwrap();
    let id = file.id();
    let long = format!("{{\"v\":\"{}\"}}", "x".repeat(history::MAX_DETAIL_BYTES));
    for bad in ["", "Upper", "with space", &"k".repeat(33), "a-b"] {
        assert!(!history::is_valid_kind(bad), "{bad}");
        assert!(history::append_blocking(&database, &[entry(&id, 1, bad, "{}")]).is_err());
    }
    assert!(
        history::append_blocking(
            &database,
            &[
                entry(&id, 1, "stored", "{}"),
                entry(&id, 2, "stored", &long)
            ]
        )
        .is_err()
    );
    // A product without a reference fails the whole batch.
    assert!(
        history::append_blocking(
            &database,
            &[
                entry(&id, 1, "stored", "{}"),
                entry(&"0".repeat(32), 2, "stored", "{}")
            ]
        )
        .is_err()
    );
    assert!(
        history::list_blocking(&database, &id, 10)
            .unwrap()
            .is_empty()
    );
    // An open set: a kind a later task adds needs no schema change.
    history::append_blocking(&database, &[entry(&id, 3, "processed_enhancement", "{}")]).unwrap();
}

#[test]
fn metadata_and_history_leave_with_the_reference_of_the_product() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open(dir.path(), &threads);
    let file = reference("a/one.png");
    files::record_blocking(&database, &file).unwrap();
    let id = file.id();
    metadata::replace_blocking(&database, &id, &[field("a", "b")]).unwrap();
    history::append_blocking(&database, &[entry(&id, 1, "stored", "{}")]).unwrap();
    swr_storage::index::forget_blocking(&database, &id).unwrap();
    assert!(metadata::list_blocking(&database, &id).unwrap().is_empty());
    assert!(
        history::list_blocking(&database, &id, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_logical_export_of_the_backup_carries_the_history_and_restores_it() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open(&dir.path().join("source"), &threads);
    let file = reference("a/one.png");
    files::record_blocking(&database, &file).unwrap();
    let id = file.id();
    history::append_blocking(
        &database,
        &[
            entry(&id, 1, KIND_RECEIVED, "{}"),
            entry(&id, 2, KIND_INDEXED, "{}"),
        ],
    )
    .unwrap();
    let export = dir.path().join("export.jsonl");
    let rt = runtime();
    rt.block_on(database.snapshot(SnapshotForm::Logical, export.clone()))
        .unwrap();
    let text = std::fs::read_to_string(&export).unwrap();
    assert!(text.contains("\"table\":\"product_history\""), "{text}");
    let target = open(&dir.path().join("target"), &threads);
    rt.block_on(target.import(export)).unwrap();
    let restored = history::list_blocking(&target, &id, 10).unwrap();
    assert_eq!(
        restored.iter().map(|e| e.kind.as_str()).collect::<Vec<_>>(),
        ["received", "indexed"]
    );
}
