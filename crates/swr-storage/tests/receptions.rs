// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history (task 170): a record opens, is checkpointed and closes once; a record
//! left open is closed as interrupted at startup with the values of its last checkpoint and never
//! an invented end; the statistics a pipeline does not provide stay unavailable; the products of
//! a reception are counted from their file references; the list filters and pages; and the
//! history is carried by the logical export that the backup uses.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::Area;
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::index::{self, IndexQuery};
use swr_storage::receptions::{
    self, EndFilter, EndReason, NewReception, PassMetadata, Quality, ReceptionQuery, SourceKind,
    Statistics,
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

fn at(second: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_700_000_000 + second)
}

fn new(id: &str, second: u64, satellite: &str, pipeline: &str) -> NewReception {
    NewReception {
        id: id.to_owned(),
        instance: "main".to_owned(),
        started: at(second),
        satellite: Some(satellite.to_owned()),
        satellite_version: Some(3),
        plugin: "goes-hrit".to_owned(),
        plugin_version: Some("0.1.0".to_owned()),
        pipeline: pipeline.to_owned(),
        pipeline_version: Some("1.0.0".to_owned()),
        source_kind: SourceKind::Device,
        source_id: "rtlsdr:sn:0001".to_owned(),
        source_model: Some("RTL2838".to_owned()),
        source_serial: Some("0001".to_owned()),
        frequency_hz: Some(1_694_100_000),
        sample_rate_hz: Some(2_400_000),
        pass: None,
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
}

fn stats(received: u64) -> Statistics {
    Statistics {
        packets_received: Some(received),
        packets_lost: Some(2),
        sample_loss: Some(0),
        quality: Some(Quality {
            indicator: "mer_db".to_owned(),
            samples: 4,
            min: 6.5,
            avg: 8.0,
            max: 9.25,
        }),
        ..Statistics::default()
    }
}

fn product(path: &str, reception: Option<&str>) -> FileReference {
    FileReference {
        area: Area::Products,
        path: path.to_owned(),
        size: 10,
        checksum: files::checksum_of(path.as_bytes()),
        layout_version: 1,
        satellite: Some("goes-19".to_owned()),
        plugin: "goes-hrit".to_owned(),
        product_type: "abi-image".to_owned(),
        product_time: at(5),
        time_from_reception: false,
        stored_at: at(6),
        reception: reception.map(str::to_owned),
        parent_id: None,
    }
}

#[test]
fn a_reception_opens_checkpoints_and_closes_once_with_its_final_statistics() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    receptions::open_blocking(&database, &new("r1", 10, "goes-19", "goes-hrit-lrit")).unwrap();
    let opened = rt
        .block_on(receptions::get(&database, "r1"))
        .unwrap()
        .unwrap();
    assert!(opened.in_progress());
    assert_eq!(opened.ended, None);
    assert_eq!(opened.statistics, Statistics::default(), "nothing is zero");
    assert_eq!(opened.open.source_kind, SourceKind::Device);

    assert!(receptions::checkpoint_blocking(&database, "r1", at(20), &stats(100)).unwrap());
    let checkpointed = receptions::get_blocking(&database, "r1").unwrap().unwrap();
    assert_eq!(checkpointed.last_checkpoint, Some(at(20)));
    assert_eq!(checkpointed.statistics.packets_received, Some(100));
    assert_eq!(checkpointed.statistics.images_received, None);

    assert!(
        receptions::close_blocking(
            &database,
            "r1",
            at(30),
            EndReason::Stopped,
            None,
            &stats(150)
        )
        .unwrap()
    );
    let closed = receptions::get_blocking(&database, "r1").unwrap().unwrap();
    assert_eq!(closed.end_reason, Some(EndReason::Stopped));
    assert_eq!(closed.ended, Some(at(30)));
    assert!(!closed.end_is_checkpoint);
    assert_eq!(closed.statistics, stats(150));
    // It ends once: a second close and a late checkpoint change nothing.
    assert!(
        !receptions::close_blocking(
            &database,
            "r1",
            at(40),
            EndReason::Error,
            Some("x"),
            &stats(1)
        )
        .unwrap()
    );
    assert!(!receptions::checkpoint_blocking(&database, "r1", at(41), &stats(2)).unwrap());
    assert_eq!(
        receptions::get_blocking(&database, "r1").unwrap().unwrap(),
        closed
    );
    // Only recovery closes a reception as interrupted.
    assert!(
        receptions::close_blocking(
            &database,
            "r1",
            at(50),
            EndReason::Interrupted,
            None,
            &Statistics::default()
        )
        .is_err()
    );
}

#[test]
fn a_gated_reception_keeps_its_predicted_pass_and_another_has_none() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let pass = PassMetadata {
        aos: at(100),
        los: at(760),
        max_elevation_deg: 47.25,
    };
    let gated = NewReception {
        pass: Some(pass),
        ..new("gated", 40, "meteor-m2-4", "meteor-lrpt-reception")
    };
    receptions::open_blocking(&database, &gated).unwrap();
    receptions::open_blocking(&database, &new("plain", 50, "goes-19", "goes-hrit-lrit")).unwrap();
    let read = receptions::get_blocking(&database, "gated")
        .unwrap()
        .unwrap();
    assert_eq!(read.open.pass, Some(pass));
    assert_eq!(read.open, gated);
    let plain = receptions::get_blocking(&database, "plain")
        .unwrap()
        .unwrap();
    assert_eq!(plain.open.pass, None);
}

#[test]
fn an_error_end_keeps_its_reason_and_a_second_open_of_the_same_identifier_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(&database, &new("r1", 10, "goes-19", "p")).unwrap();
    assert!(receptions::open_blocking(&database, &new("r1", 11, "goes-19", "p")).is_err());
    receptions::close_blocking(
        &database,
        "r1",
        at(12),
        EndReason::Error,
        Some("pipeline.source_lost"),
        &Statistics::default(),
    )
    .unwrap();
    let record = receptions::get_blocking(&database, "r1").unwrap().unwrap();
    assert_eq!(record.end_reason, Some(EndReason::Error));
    assert_eq!(record.end_detail.as_deref(), Some("pipeline.source_lost"));
}

#[test]
fn a_record_left_open_becomes_interrupted_with_its_last_checkpoint_and_never_an_invented_end() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(&database, &new("with", 10, "goes-19", "p")).unwrap();
    receptions::checkpoint_blocking(&database, "with", at(25), &stats(77)).unwrap();
    receptions::open_blocking(&database, &new("without", 11, "goes-19", "p")).unwrap();
    receptions::open_blocking(&database, &new("done", 12, "goes-19", "p")).unwrap();
    receptions::close_blocking(
        &database,
        "done",
        at(13),
        EndReason::Stopped,
        None,
        &stats(5),
    )
    .unwrap();

    assert_eq!(
        receptions::recover_interrupted_blocking(&database).unwrap(),
        2
    );
    let with = receptions::get_blocking(&database, "with")
        .unwrap()
        .unwrap();
    assert_eq!(with.end_reason, Some(EndReason::Interrupted));
    assert_eq!(with.ended, Some(at(25)), "the end is the last checkpoint");
    assert!(with.end_is_checkpoint);
    assert_eq!(with.statistics.packets_received, Some(77));
    let without = receptions::get_blocking(&database, "without")
        .unwrap()
        .unwrap();
    assert_eq!(without.end_reason, Some(EndReason::Interrupted));
    assert_eq!(without.ended, None, "no checkpoint, no end time");
    assert_eq!(without.statistics, Statistics::default());
    // A reception that ended is left as it was, and a second recovery has nothing to do.
    let done = receptions::get_blocking(&database, "done")
        .unwrap()
        .unwrap();
    assert_eq!(done.end_reason, Some(EndReason::Stopped));
    assert_eq!(
        receptions::recover_interrupted_blocking(&database).unwrap(),
        0
    );
}

#[test]
fn the_products_of_a_reception_are_counted_from_the_references_that_carry_its_identifier() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(&database, &new("r1", 10, "goes-19", "p")).unwrap();
    receptions::open_blocking(&database, &new("r2", 11, "goes-19", "p")).unwrap();
    for (path, reception) in [
        ("a/1.lrit", Some("r1")),
        ("a/2.lrit", Some("r1")),
        ("a/3.lrit", Some("r2")),
        ("a/4.lrit", None),
    ] {
        files::record_blocking(&database, &product(path, reception)).unwrap();
    }
    let rt = runtime();
    let page = rt
        .block_on(receptions::list(&database, &ReceptionQuery::default()))
        .unwrap();
    let counts: Vec<_> = page
        .items
        .iter()
        .map(|r| (r.open.id.as_str(), r.products))
        .collect();
    assert_eq!(counts, [("r2", 1), ("r1", 2)], "newest first");
    // The reception filter of the product index uses the same identifier.
    let query = IndexQuery {
        reception: Some("r1".to_owned()),
        ..IndexQuery::default()
    };
    assert_eq!(
        rt.block_on(index::list(&database, &query)).unwrap().total,
        0,
        "unindexed files are not in the index"
    );
}

#[test]
fn the_list_filters_sorts_and_pages_on_the_server() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(&database, &new("a", 10, "goes-19", "hrit")).unwrap();
    receptions::close_blocking(&database, "a", at(11), EndReason::Stopped, None, &stats(1))
        .unwrap();
    receptions::open_blocking(&database, &new("b", 20, "goes-18", "hrit")).unwrap();
    receptions::close_blocking(
        &database,
        "b",
        at(21),
        EndReason::Error,
        Some("x"),
        &Statistics::default(),
    )
    .unwrap();
    receptions::open_blocking(&database, &new("c", 30, "goes-19", "emwin")).unwrap();
    let rt = runtime();
    let ids = |q: &ReceptionQuery| -> Vec<String> {
        rt.block_on(receptions::list(&database, q))
            .unwrap()
            .items
            .into_iter()
            .map(|r| r.open.id)
            .collect()
    };
    assert_eq!(ids(&ReceptionQuery::default()), ["c", "b", "a"]);
    let oldest = ReceptionQuery {
        descending: false,
        ..ReceptionQuery::default()
    };
    assert_eq!(ids(&oldest), ["a", "b", "c"]);
    let satellite = ReceptionQuery {
        satellite: vec!["goes-19".to_owned()],
        ..ReceptionQuery::default()
    };
    assert_eq!(ids(&satellite), ["c", "a"]);
    let pipeline = ReceptionQuery {
        pipeline: vec!["emwin".to_owned()],
        ..ReceptionQuery::default()
    };
    assert_eq!(ids(&pipeline), ["c"]);
    let ended = ReceptionQuery {
        end: vec![EndFilter::InProgress, EndFilter::Ended(EndReason::Error)],
        ..ReceptionQuery::default()
    };
    assert_eq!(ids(&ended), ["c", "b"]);
    let range = ReceptionQuery {
        from: Some(at(15)),
        to: Some(at(25)),
        ..ReceptionQuery::default()
    };
    assert_eq!(ids(&range), ["b"]);
    let page = ReceptionQuery {
        limit: 2,
        offset: 2,
        ..ReceptionQuery::default()
    };
    let result = rt.block_on(receptions::list(&database, &page)).unwrap();
    assert_eq!(result.total, 3);
    assert_eq!(result.items.len(), 1);
    let facets = rt.block_on(receptions::facets(&database)).unwrap();
    assert_eq!(facets.satellites, ["goes-18", "goes-19"]);
    assert_eq!(facets.pipelines, ["emwin", "hrit"]);
}

#[test]
fn the_history_is_part_of_the_logical_export_the_backup_uses() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(&database, &new("r1", 10, "goes-19", "p")).unwrap();
    let rt = runtime();
    let destination = dir.path().join("export.jsonl");
    rt.block_on(database.snapshot(swr_storage::db::SnapshotForm::Logical, destination.clone()))
        .unwrap();
    let text = std::fs::read_to_string(&destination).unwrap();
    assert!(text.contains("\"receptions\""), "{text}");
    assert!(text.contains("\"r1\""), "{text}");
}

#[test]
fn the_link_summary_is_kept_with_the_statistics_and_absent_means_unavailable() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    receptions::open_blocking(
        &database,
        &new("m", 10, "meteor-m2-4", "meteor-lrpt-reception"),
    )
    .unwrap();
    receptions::open_blocking(&database, &new("g", 11, "goes-19", "goes-hrit-lrit")).unwrap();
    let summary = r#"{"version":1,"framesValid":922,"carrierOffsetHz":{"min":-410.5,"max":-12.0}}"#;
    let with_link = Statistics {
        link_summary: Some(summary.to_owned()),
        ..stats(5)
    };
    assert!(receptions::checkpoint_blocking(&database, "m", at(20), &with_link).unwrap());
    let read = receptions::get_blocking(&database, "m").unwrap().unwrap();
    assert_eq!(read.statistics.link_summary.as_deref(), Some(summary));
    // The final write replaces the checkpoint's summary; a pipeline without a link has none.
    assert!(
        receptions::close_blocking(&database, "m", at(30), EndReason::Stopped, None, &with_link)
            .unwrap()
    );
    receptions::close_blocking(&database, "g", at(31), EndReason::Stopped, None, &stats(1))
        .unwrap();
    let closed = receptions::get_blocking(&database, "m").unwrap().unwrap();
    assert_eq!(closed.statistics.link_summary.as_deref(), Some(summary));
    let other = receptions::get_blocking(&database, "g").unwrap().unwrap();
    assert_eq!(
        other.statistics.link_summary, None,
        "unavailable, never an empty summary"
    );
}
