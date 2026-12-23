// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing history (task 106) through the real store, database, index and worker: a record on
//! every save, the tree of an original, a chain applied again to another original and refused when
//! an operation version is gone, and the deletion of a derived version with the originals untouched.

use serde_json::{Value, json};
use swr_storage::processing::{self, DeleteError, NewProcessing};

use super::*;
use crate::processing::{ReapplyError, SOFTWARE_VERSION};
use crate::thumbnail::tests::encode_test_png;

fn value(x: usize, y: usize) -> u32 {
    u32::try_from((x * 7 + y * 5) % 256).unwrap()
}

fn index_one(station: &Station, name: &str, minute: u64) -> IndexedProduct {
    let mut product = image(name, minute, "C13", "Full Disk", "complete");
    product.bytes = encode_test_png(40, 30, 8, 0, 0, value, |_| 0);
    let before = station.all().len();
    station.offer(product);
    wait("the product is indexed", || {
        station.all().len() == before + 1
    });
    station
        .all()
        .into_iter()
        .find(|p| p.path.ends_with(name) && p.parent_id.is_none())
        .unwrap()
}

fn chain(value: &Value) -> swr_image_proc::Chain {
    ImageIndex::enhancement_chain(value).unwrap()
}

#[test]
fn every_save_records_the_chain_with_its_versions_the_parent_and_the_software_version() {
    let station = station();
    let product = index_one(&station, "a.png", 0);
    let steps = json!([{"id": "invert"}, {"id": "gamma", "parameters": {"gamma": 150}}]);
    let saved = station
        .index
        .enhance_save(&product, &chain(&steps))
        .unwrap();
    let entry = station.index.processing_of(&saved.id).unwrap();
    assert_eq!(entry.kind, "chain");
    assert_eq!(entry.software_version, SOFTWARE_VERSION);
    let stored = entry.chain.as_array().unwrap();
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0]["id"], "invert");
    assert_eq!(stored[0]["version"], 1);
    assert_eq!(stored[1]["parameters"]["gamma"], 150);
    assert_eq!(
        entry.parents,
        [(String::new(), product.entry.id.clone(), true)]
    );
    // The same chain is the same version: still one record.
    station
        .index
        .enhance_save(&product, &chain(&steps))
        .unwrap();
    let tree = station.index.processing_history(&product.entry.id);
    assert_eq!(tree.len(), 1);
    // Another chain is another entry, oldest first.
    station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "flip"}])))
        .unwrap();
    assert_eq!(station.index.processing_history(&product.entry.id).len(), 2);
    station.stop();
}

#[test]
fn a_chain_is_applied_again_to_another_original() {
    let station = station();
    let first = index_one(&station, "a.png", 0);
    let second = index_one(&station, "b.png", 1);
    let steps = json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 8000}}]);
    let saved = station.index.enhance_save(&first, &chain(&steps)).unwrap();
    let again = station
        .index
        .processing_reapply(&saved.id, &second)
        .unwrap();
    assert_ne!(again.id, saved.id);
    let entry = station.index.processing_of(&again.id).unwrap();
    assert_eq!(entry.parents[0].1, second.entry.id);
    assert_eq!(
        entry.chain,
        station.index.processing_of(&saved.id).unwrap().chain
    );
    assert_eq!(
        station
            .index
            .processing_reapply("0".repeat(32).as_str(), &second),
        Err(ReapplyError::NoRecord)
    );
    station.stop();
}

#[test]
fn a_chain_whose_operation_version_is_gone_is_refused_with_the_step() {
    let station = station();
    let product = index_one(&station, "a.png", 0);
    let saved = station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "invert"}])))
        .unwrap();
    // A record written by an older release: step 1 names a version this build does not have.
    let old = swr_storage::derived::store_blocking(
        &station.database,
        &station.dir.path().join("derived"),
        &swr_storage::derived::NewDerived {
            parent_id: &product.entry.id,
            parent: &files::find_blocking(&station.database, product.area, &product.path)
                .unwrap()
                .unwrap(),
            kind: "enhanced",
            maker: "swr-image-proc",
            name: "old.png",
            bytes: b"old",
            now: std::time::SystemTime::now(),
        },
    )
    .unwrap();
    let text = r#"[{"id":"invert","version":1,"parameters":{}},{"id":"invert","version":99,"parameters":{}}]"#;
    processing::record_blocking(
        &station.database,
        &NewProcessing {
            derived_id: &old.id,
            kind: "chain",
            chain: text,
            recipe: None,
            parents: &[("", product.entry.id.as_str())],
            created_at: std::time::SystemTime::now(),
            software_version: "0.0.1",
        },
    )
    .unwrap();
    let refused = station.index.processing_reapply(&old.id, &product);
    assert!(matches!(
        refused,
        Err(ReapplyError::Unavailable(
            swr_image_proc::ChainError::UnknownVersion { step: 1 }
        ))
    ));
    // The refusal changed nothing.
    assert_eq!(derived_count(&station, &product), 2);
    let _ = saved;
    station.stop();
}

fn derived_count(station: &Station, product: &IndexedProduct) -> u64 {
    swr_storage::derived::count_blocking(&station.database, &product.entry.id).unwrap()
}

#[test]
fn deleting_a_derived_version_removes_its_file_and_rows_and_leaves_the_original() {
    let station = station();
    let product = index_one(&station, "a.png", 0);
    let before = std::fs::read(station.root.join(&product.path)).unwrap();
    let saved = station
        .index
        .enhance_save(&product, &chain(&json!([{"id": "invert"}])))
        .unwrap();
    let file = station
        .dir
        .path()
        .join("derived")
        .join(&saved.reference.path);
    assert!(file.is_file());
    assert!(station.index.processing_delete(&saved.id).unwrap());
    assert!(!file.exists());
    assert!(station.index.processing_of(&saved.id).is_none());
    assert!(
        station
            .index
            .processing_history(&product.entry.id)
            .is_empty()
    );
    assert_eq!(derived_count(&station, &product), 0);
    assert_eq!(
        std::fs::read(station.root.join(&product.path)).unwrap(),
        before
    );
    assert!(!station.index.processing_delete(&saved.id).unwrap());
    // An original is refused and stays.
    assert!(matches!(
        station.index.processing_delete(&product.entry.id),
        Err(DeleteError::NotDerived)
    ));
    assert_eq!(
        std::fs::read(station.root.join(&product.path)).unwrap(),
        before
    );
    station.stop();
}
