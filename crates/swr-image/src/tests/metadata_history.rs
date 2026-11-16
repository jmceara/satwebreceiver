// SPDX-License-Identifier: GPL-3.0-or-later

//! The metadata and the history of a product (task 093) through the real store, database and
//! index: every field of the record stored as written, hostile values stored safely, one history
//! entry per event in order, the append contract, a full queue counted and reported, and
//! re-indexing keeping the history and adding one entry.

use serde_json::json;
use swr_storage::history::{self, Entry};
use swr_storage::metadata::{self, FLAG_REPLACED, FLAG_TRUNCATED};

use super::*;

fn history_of(station: &Station, id: &str) -> Vec<Entry> {
    history::list_blocking(&station.database, id, 1_000).unwrap()
}

fn kinds(entries: &[Entry]) -> Vec<&str> {
    entries.iter().map(|e| e.kind.as_str()).collect()
}

/// Waits until the history of `id` has `count` entries (the index writes them in batches).
fn wait_for_history(station: &Station, id: &str, count: usize) -> Vec<Entry> {
    wait("the history is written", || {
        history_of(station, id).len() >= count
    });
    history_of(station, id)
}

fn the_only_id(station: &Station) -> String {
    let rows = station.all();
    assert_eq!(rows.len(), 1);
    rows[0].entry.id.clone()
}

fn with_extra_record(mut product: StoredProduct, extra: &str) -> StoredProduct {
    product.record.push_str(extra);
    product
}

#[test]
fn every_field_of_the_record_is_stored_as_received_and_a_hostile_value_safely() {
    let station = station();
    let long = "z".repeat(5_000);
    let extra = format!(
        "hrit.header_type_2=Image Structure\nhrit.note=<script>alert(1)</script>\n\
         hrit.long={long}\nhrit.control=a\\x00b\\x1b[0m\nhrit.bytes=\\xff\\xfe\n"
    );
    station.offer(with_extra_record(
        image("a.png", 0, "C13", "Full Disk", "complete"),
        &extra,
    ));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let id = the_only_id(&station);
    let fields = metadata::list_blocking(&station.database, &id).unwrap();
    let get = |name: &str| fields.iter().find(|f| f.name == name).unwrap();
    // Everything the record delivered is there, with its original name, in order.
    let names: Vec<&str> = fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        &names[..4],
        ["product", "type", "status", "image.satellite"],
        "the order of the record"
    );
    assert_eq!(get("image.channel").value, "C13");
    assert_eq!(get("image.columns").value, "8");
    assert_eq!(get("hrit.header_type_2").value, "Image Structure");
    // Markup is text, unchanged.
    assert_eq!(get("hrit.note").value, "<script>alert(1)</script>");
    assert_eq!(get("hrit.note").flags, 0);
    // A very long value is cut and flagged.
    assert_eq!(get("hrit.long").value.chars().count(), 1_024);
    assert_eq!(get("hrit.long").flags, FLAG_TRUNCATED);
    // Control characters and invalid encodings are replaced and flagged.
    assert_eq!(get("hrit.control").value, "a\u{fffd}b\u{fffd}[0m");
    assert_eq!(get("hrit.control").flags, FLAG_REPLACED);
    assert_eq!(get("hrit.bytes").flags, FLAG_REPLACED);
    // A product with no record has no headers.
    station.offer(text("w.txt", 1));
    station.expect("the text is indexed", |e| {
        matches!(e, IndexEvent::Indexed { .. })
    });
    station.stop();
}

#[test]
fn each_event_of_a_product_is_one_history_entry_in_order() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let id = the_only_id(&station);
    let entries = wait_for_history(&station, &id, 3);
    assert_eq!(kinds(&entries)[..3], ["received", "stored", "indexed"]);
    assert_eq!(
        entries.iter().map(|e| e.seq).collect::<Vec<_>>()[..3],
        [1, 2, 3]
    );
    // The time of the reception is the one the product arrived with, not the time of indexing.
    assert_eq!(
        entries[0].at,
        UNIX_EPOCH + Duration::from_secs(BASE_TIME + 30)
    );
    let received: serde_json::Value = serde_json::from_str(&entries[0].detail).unwrap();
    assert_eq!(received["plugin"], "goes-hrit");
    assert_eq!(received["reception"], "goes19-hrit");
    let stored: serde_json::Value = serde_json::from_str(&entries[1].detail).unwrap();
    assert!(stored["sizeBytes"].as_u64().unwrap() > 0);
    // No server path in any detail.
    assert!(entries.iter().all(|e| !e.detail.contains("products")));
    // The same product again is a duplicate: nothing is appended.
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(history_of(&station, &id).len(), entries.len());
    station.stop();
}

#[test]
fn a_change_of_status_and_a_later_task_entry_are_appended_through_the_contract() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let id = the_only_id(&station);
    wait_for_history(&station, &id, 3);
    assert!(
        station
            .index
            .change_status(&id, ReceptionStatus::Incomplete)
            .unwrap()
    );
    // The same status again is not a change.
    assert!(
        station
            .index
            .change_status(&id, ReceptionStatus::Incomplete)
            .unwrap()
    );
    assert!(
        !station
            .index
            .change_status(&"0".repeat(32), ReceptionStatus::Complete)
            .unwrap()
    );
    // The contract of later tasks: any valid kind, a small object, no schema change.
    station
        .index
        .append_history(
            &id,
            UNIX_EPOCH + Duration::from_secs(BASE_TIME + 600),
            "exported",
            &json!({ "format": "png" }),
        )
        .unwrap();
    assert_eq!(
        station
            .index
            .append_history(&id, UNIX_EPOCH, "Not Valid", &json!({})),
        Err(crate::HistoryRefused::InvalidKind)
    );
    assert_eq!(
        station
            .index
            .append_history(&id, UNIX_EPOCH, "exported", &json!("text")),
        Err(crate::HistoryRefused::InvalidDetail)
    );
    let entries = wait_for_history(&station, &id, 5);
    assert_eq!(
        kinds(&entries)[3..5],
        ["status_changed", "exported"],
        "{entries:?}"
    );
    let change: serde_json::Value = serde_json::from_str(&entries[3].detail).unwrap();
    assert_eq!(change, json!({ "from": "complete", "to": "incomplete" }));
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.kind == "status_changed")
            .count(),
        1
    );
    station.stop();
}

#[test]
fn a_full_queue_is_counted_and_reported_and_never_blocks() {
    let station = station();
    let started = Instant::now();
    // A product without a reference: the database refuses its entries one by one, so the queue
    // fills faster than it is written.
    let ghost = "0".repeat(32);
    let mut refused = 0;
    for _ in 0..20_000 {
        if station
            .index
            .append_history(&ghost, UNIX_EPOCH, "exported", &json!({}))
            .is_err()
        {
            refused += 1;
        }
    }
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "appending waits for nothing"
    );
    assert!(refused > 0, "the queue is bounded");
    assert_eq!(station.index.status().history_dropped, refused);
    station.expect(
        "the loss is reported",
        |e| matches!(e, IndexEvent::HistoryDropped { count } if *count > 0),
    );
    wait("the refused entries are counted", || {
        station.index.status().history_failed > 0
    });
    station.stop();
}

#[test]
fn reindexing_keeps_the_history_and_adds_one_entry_only_when_something_changed() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let row = station.all().remove(0);
    let id = row.entry.id.clone();
    let before = wait_for_history(&station, &id, 3);
    // Nothing changed: the run adds nothing.
    let report = station.reindex_and_wait();
    assert_eq!(report.unchanged, 1);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(history_of(&station, &id).len(), before.len());
    // The headers of the file changed: they are read again and one entry is added.
    let record = station.root.join(format!("{}.record", row.path));
    let mut text = std::fs::read_to_string(&record).unwrap();
    text.push_str("hrit.added=yes\n");
    // The store writes its files read-only.
    let mut permissions = std::fs::metadata(&record).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&record, permissions).unwrap();
    std::fs::write(&record, text).unwrap();
    station.reindex_and_wait();
    let after = wait_for_history(&station, &id, before.len() + 1);
    assert_eq!(after.len(), before.len() + 1);
    assert_eq!(kinds(&after[..before.len()]), kinds(&before));
    assert_eq!(after.last().unwrap().kind, "reindexed");
    let detail: serde_json::Value = serde_json::from_str(&after.last().unwrap().detail).unwrap();
    assert_eq!(detail["change"], "headers");
    let fields = metadata::list_blocking(&station.database, &id).unwrap();
    assert!(
        fields
            .iter()
            .any(|f| f.name == "hrit.added" && f.value == "yes")
    );
    // A second run changes nothing again.
    station.reindex_and_wait();
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(history_of(&station, &id).len(), after.len());
    station.stop();
}

#[test]
fn history_lost_with_the_database_is_not_recreated() {
    let station = station();
    station.offer(image("a.png", 0, "C13", "Full Disk", "complete"));
    station.expect("indexed", |e| matches!(e, IndexEvent::Indexed { .. }));
    let id = the_only_id(&station);
    wait_for_history(&station, &id, 3);
    // The database forgets the product (the reference, the row and with them the history).
    assert!(index::forget_blocking(&station.database, &id).unwrap());
    assert!(history_of(&station, &id).is_empty());
    station.reindex_and_wait();
    let entries = wait_for_history(&station, &id, 1);
    // Only what the re-indexing itself did: nothing is invented about the reception.
    assert_eq!(kinds(&entries), ["reindexed"]);
    let detail: serde_json::Value = serde_json::from_str(&entries[0].detail).unwrap();
    assert_eq!(detail["change"], "rebuilt");
    // The headers come back from the file.
    assert!(
        metadata::list_blocking(&station.database, &id)
            .unwrap()
            .iter()
            .any(|f| f.name == "image.channel")
    );
    station.stop();
}
