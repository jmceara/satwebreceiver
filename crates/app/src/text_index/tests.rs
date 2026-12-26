// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the search database of the received text at run time (task 376): the readings, and the
//! path from the EMWIN stage through the worker to a query, with the buffer in memory.

use std::time::Instant;

use swr_core::{ThreadRole, ThreadSpec};
use swr_plugin_goes_hrit::emwin::BulletinTap;
use swr_storage::bulletins::{BulletinPolicy, BulletinStore, queue};
use swr_storage::text_index::{Filter, Operator, TextQuery, TextSource, real_clock};

use super::*;
use crate::bulletin_worker::{Status, run, sink};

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
    assert!(
        values
            .iter()
            .any(|r| r.name == DROPPED_RECORDS && matches!(r.value, Some(Value::Integer(7))))
    );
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

fn files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| {
                if e.path().is_dir() {
                    files(&e.path())
                } else {
                    1
                }
            })
            .sum()
    })
}

/// Task 386: a bulletin whose raw copy is not stored (the default storage choices) reaches the
/// index through the same queue and worker, with no file in the bulletin store.
#[test]
fn a_bulletin_decoded_for_the_index_only_is_searchable_and_files_nothing() {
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
    tap.set(sink(sender.clone()));
    // Without the index-only sink nothing is offered.
    assert!(!tap.offer_index_only("A.TXT", OBSERVATION));
    tap.set_index_only(crate::bulletin_worker::index_only_sink(sender));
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
    assert!(tap.offer_index_only(
        "A_SAUS31KWBC141650_C_KWIN_20261114165000_1.TXT",
        OBSERVATION,
    ));
    let mut query = TextQuery::newest(TextSource::Bulletins, 10);
    query.filter = Some(Filter::condition(
        "text",
        Operator::Match("metar ksea".to_owned()),
    ));
    query.columns = vec!["station".into(), "file_id".into()];
    let deadline = Instant::now() + Duration::from_secs(20);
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
    assert_eq!(
        rows[0].values,
        vec![
            swr_storage::text_index::FieldValue::Text("KSEA".into()),
            swr_storage::text_index::FieldValue::Null,
        ]
    );
    worker.stop();
    assert!(worker.join_timeout(Duration::from_secs(10)).is_some());
    // No file was written under the bulletin store.
    assert_eq!(files(&dir.path().join("bulletins")), 0);
    index.shutdown();
    assert!(text_db.shutdown(Duration::from_secs(10)));
}

mod dcs {
    use swr_plugin_goes_hrit::dcs::testing::{Spec, dcp_block, file};
    use swr_storage::text_index::FieldValue;

    use super::*;

    fn index_and_database(dir: &std::path::Path) -> (TextIndex, Database) {
        let threads = ThreadManager::new();
        let text_db = text_database(dir, &threads);
        let index = TextIndex::new(
            swr_storage::text_index::store_for(&text_db),
            IndexConfig::default(),
            real_clock(),
            None,
        )
        .unwrap();
        (index, text_db)
    }

    fn manager(storage: swr_config::Storage) -> Arc<ConfigManager> {
        let settings = swr_config::Settings {
            storage,
            ..swr_config::Settings::default()
        };
        Arc::new(ConfigManager::with_validator(
            settings,
            EventBus::new(),
            swr_config::Validator::default(),
        ))
    }

    #[test]
    fn a_kept_message_is_searchable_from_memory_with_every_field_and_a_skipped_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let (index, text_db) = index_and_database(dir.path());
        let filter_file = dir.path().join("platforms.txt");
        std::fs::write(&filter_file, "# mine\nce12ab34\n").unwrap();
        let manager = manager(swr_config::Storage {
            text_index_dcs_all_platforms: false,
            text_index_dcs_filter_file: "platforms.txt".to_owned(),
            ..swr_config::Storage::default()
        });
        let hub = DcsHub::new();
        connect_dcs(&hub, Some(&index), &manager, dir.path());
        hub.process(&file(
            "pH-1",
            &[
                dcp_block(1, &Spec::new(0xCE12_AB34, "temp 21.4 hum 40")),
                dcp_block(2, &Spec::new(0x1111_2222, "not mine")),
            ],
        ));
        let status = hub.status();
        assert_eq!((status.kept, status.skipped_by_filter), (1, 1));

        let mut query = TextQuery::newest(TextSource::Dcs, 10);
        query.columns = [
            "address",
            "signal_dbm",
            "modulation",
            "data_rate",
            "channel",
            "spacecraft",
            "parity_errors",
            "crc_ok",
            "text",
        ]
        .map(String::from)
        .to_vec();
        let rows = index.query(&query).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(
            rows[0].values,
            vec![
                FieldValue::Text("CE12AB34".into()),
                FieldValue::Real(45.6),
                FieldValue::Text("normal".into()),
                FieldValue::Integer(1200),
                FieldValue::Integer(123),
                FieldValue::Text("GOES-East".into()),
                FieldValue::Integer(0),
                FieldValue::Integer(1),
                FieldValue::Text("temp 21.4 hum 40".into()),
            ]
        );
        // Found by full text, still in memory.
        let mut by_text = TextQuery::newest(TextSource::Dcs, 10);
        by_text.filter = Some(Filter::condition("text", Operator::Match("hum".to_owned())));
        assert_eq!(index.query(&by_text).unwrap().len(), 1);
        assert_eq!(index.status().flushed, 0);
        assert!(matches!(
            index.shutdown(),
            swr_storage::text_index::FlushReport::Written { records: 1, .. }
        ));
        assert_eq!(
            swr_storage::text_index::store_for(&text_db)
                .stats()
                .unwrap()
                .dcs
                .rows,
            1
        );
        assert!(text_db.shutdown(Duration::from_secs(10)));
    }

    #[test]
    fn a_relative_filter_path_starts_at_the_data_directory() {
        let data = std::path::Path::new("/srv/swr");
        let mut storage = swr_config::Storage::default();
        assert_eq!(
            dcs_settings(&storage, data),
            DcsSettings {
                all_platforms: true,
                filter_file: None
            }
        );
        storage.text_index_dcs_filter_file = " dcs/platforms.txt ".to_owned();
        assert_eq!(
            dcs_settings(&storage, data).filter_file,
            Some(data.join("dcs/platforms.txt"))
        );
        storage.text_index_dcs_filter_file = std::env::current_dir()
            .unwrap()
            .join("p.txt")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            dcs_settings(&storage, data).filter_file,
            Some(std::env::current_dir().unwrap().join("p.txt"))
        );
    }

    #[test]
    fn without_an_index_the_messages_are_decoded_and_counted() {
        let hub = DcsHub::new();
        connect_dcs(
            &hub,
            None,
            &manager(swr_config::Storage::default()),
            std::path::Path::new("."),
        );
        hub.process(&file("pH-2", &[dcp_block(1, &Spec::new(7, "x"))]));
        assert_eq!(hub.status().kept, 1);
    }
}
