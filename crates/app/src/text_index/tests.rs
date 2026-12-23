// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the search database of the received text at run time (task 376): the readings, and the
//! path from the EMWIN stage through the worker to a query, with the buffer in memory.

use std::time::Instant;

use swr_core::{ThreadRole, ThreadSpec};
use swr_plugin_goes_hrit::emwin::BulletinTap;
use swr_storage::bulletins::{queue, BulletinPolicy, BulletinStore};
use swr_storage::text_index::{real_clock, Filter, Operator, TextQuery, TextSource};

use super::*;
use crate::bulletin_worker::{run, sink, Status};

const OBSERVATION: &[u8] = b"SAUS31 KWBC 141650\nMETAR KSEA 141650Z 18005KT 10SM CLR 10/05 A3000\n";

fn text_database(dir: &std::path::Path, threads: &ThreadManager) -> Database {
    Database::open_text_index(
        &swr_config::Database::default(),
        dir,
        DatabaseOptions::default(),
        threads,
        EventBus::new(),
    )
}

#[test]
fn the_readings_are_unavailable_when_the_index_is_off_and_match_the_declared_names() {
    let off = IndexStatus::default();
    let values = readings(&off, SystemTime::now());
    assert_eq!(values.len(), NAMES.len());
    assert!(values.iter().all(|r| r.value.is_none()));

    let on = IndexStatus {
        enabled: true,
        dropped: 7,
        ..IndexStatus::default()
    };
    let values = readings(&on, SystemTime::now());
    let names: Vec<&str> = values.iter().map(|r| r.name).collect();
    assert_eq!(names, NAMES);
    assert!(values
        .iter()
        .any(|r| r.name == DROPPED_RECORDS && matches!(r.value, Some(Value::Integer(7)))));
    // The name is the one of the contract of the monitor: lowercase letters, digits, `_` and `.`.
    for name in NAMES {
        assert!(
            name.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.'),
            "{name}"
        );
    }
}

#[test]
fn a_bulletin_offered_by_the_stage_is_searchable_at_once_and_written_when_the_service_stops() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let metadata = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let text_db = text_database(dir.path(), &threads);
    let index = TextIndex::new(
        swr_storage::text_index::store_for(&text_db),
        IndexConfig::default(),
        real_clock(),
        None,
    )
    .unwrap();
    let policy = BulletinPolicy::default();
    let mut store = BulletinStore::open(metadata, dir.path(), policy.clone()).unwrap();
    store.set_text_index(index.clone());
    let (sender, receiver) = queue(policy.queue_capacity);
    let tap = BulletinTap::new();
    tap.set(sink(sender));
    let shared = Status::default();
    let worker_shared = shared.clone();
    let worker = threads
        .spawn(
            ThreadSpec::new("swr-text-test", ThreadRole::LowPriority),
            move |stop| {
                let settings = || (1, BulletinPolicy::default());
                run(&mut store, &receiver, &worker_shared, &settings, stop);
                Ok(())
            },
        )
        .unwrap();
    tap.offer(
        "A_SAUS31KWBC141650_C_KWIN_20261114165000_1.TXT",
        OBSERVATION,
    );

    let deadline = Instant::now() + Duration::from_secs(20);
    let mut query = TextQuery::newest(TextSource::Bulletins, 10);
    query.filter = Some(Filter::condition(
        "text",
        Operator::Match("metar ksea".to_owned()),
    ));
    query.columns = vec![
        "station".into(),
        "wmo_header".into(),
        "office".into(),
        "tier".into(),
    ];
    let rows = loop {
        let rows = index.query(&query).unwrap();
        if !rows.is_empty() {
            break rows;
        }
        assert!(
            Instant::now() < deadline,
            "the bulletin never reached the index"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].values,
        vec![
            swr_storage::text_index::FieldValue::Text("KSEA".into()),
            swr_storage::text_index::FieldValue::Text("SAUS31".into()),
            swr_storage::text_index::FieldValue::Text("KWBC".into()),
            swr_storage::text_index::FieldValue::Text("C".into()),
        ]
    );
    // Still in memory: the interval is a minute, nothing was written to the disk.
    assert_eq!(index.status().flushed, 0);
    assert_eq!(index.status().buffered_records, 1);
    worker.stop();
    assert!(worker.join_timeout(Duration::from_secs(10)).is_some());
    // The final flush, then the row is in the database file.
    assert!(matches!(
        index.shutdown(),
        swr_storage::text_index::FlushReport::Written { records: 1, .. }
    ));
    let stats = swr_storage::text_index::store_for(&text_db)
        .stats()
        .unwrap();
    assert_eq!(stats.bulletins.rows, 1);
    assert!(text_db.shutdown(Duration::from_secs(10)));
}
