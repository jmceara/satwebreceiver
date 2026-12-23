// SPDX-License-Identifier: GPL-3.0-or-later

//! The antenna alignment log (task 114): an entry keeps the positions the operator entered and the
//! two sources of the signal apart, a value that was not entered stays absent (never zero), the
//! list is newest first, a deleted entry is gone, the log is bounded and refuses a new entry when
//! full, and the fields are validated before anything is written.

#![allow(clippy::unwrap_used, clippy::panic, clippy::float_cmp)]

use std::time::{Duration, UNIX_EPOCH};

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::alignment::{
    self, DecoderReading, MAX_ENTRIES, MAX_GAIN_BYTES, MAX_NOTES_BYTES, NewEntry, RecordError,
    SpectrumReading,
};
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

fn entry(seconds: u64) -> NewEntry {
    NewEntry {
        recorded_at: UNIX_EPOCH + Duration::from_secs(seconds),
        device: Some("rtlsdr:sn:0001".to_owned()),
        satellite: Some("goes-19".to_owned()),
        azimuth_deg: Some(231.5),
        elevation_deg: Some(41.0),
        skew_deg: None,
        notes: "after tightening the mast".to_owned(),
        spectrum: Some(SpectrumReading {
            snr_db: 12.5,
            channel_power_dbfs: -48.25,
            level: "usable".to_owned(),
        }),
        decoder: Some(DecoderReading {
            channel_error_rate_percent: Some(3.5),
            signal_level_dbfs: None,
        }),
        gain: Some(r#"{"overallDb":32.8}"#.to_owned()),
    }
}

#[test]
fn an_entry_keeps_what_was_entered_and_what_was_not() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let id = rt
        .block_on(alignment::record(&database, entry(1_000)))
        .unwrap();
    assert_eq!(id, 1);
    let mut bare = entry(2_000);
    bare.azimuth_deg = None;
    bare.elevation_deg = None;
    bare.spectrum = None;
    bare.decoder = None;
    bare.device = None;
    bare.satellite = None;
    bare.notes = String::new();
    bare.gain = None;
    assert_eq!(
        rt.block_on(alignment::record(&database, bare.clone()))
            .unwrap(),
        2
    );

    let listed = rt.block_on(alignment::list(&database)).unwrap();
    // Newest first.
    assert_eq!(listed.iter().map(|e| e.id).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(listed[1].entry, entry(1_000));
    // The values the operator left out are absent, not zero.
    assert_eq!(listed[1].entry.skew_deg, None);
    assert_eq!(listed[0].entry, bare);
    drop(listed);
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn a_deleted_entry_is_gone_and_a_missing_one_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    rt.block_on(alignment::record(&database, entry(1))).unwrap();
    let second = rt.block_on(alignment::record(&database, entry(2))).unwrap();
    assert!(rt.block_on(alignment::delete(&database, 1)).unwrap());
    assert!(!rt.block_on(alignment::delete(&database, 1)).unwrap());
    let listed = rt.block_on(alignment::list(&database)).unwrap();
    assert_eq!(listed.iter().map(|e| e.id).collect::<Vec<_>>(), [second]);
    // An identifier is never reused while a larger one exists.
    assert_eq!(
        rt.block_on(alignment::record(&database, entry(3))).unwrap(),
        second + 1
    );
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_fields_are_validated_before_anything_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let mut long = entry(1);
    long.notes = "x".repeat(MAX_NOTES_BYTES + 1);
    let mut nan = entry(1);
    nan.azimuth_deg = Some(f64::NAN);
    let mut empty_name = entry(1);
    empty_name.device = Some(String::new());
    let mut long_gain = entry(1);
    long_gain.gain = Some("x".repeat(MAX_GAIN_BYTES + 1));
    let mut empty_gain = entry(1);
    empty_gain.gain = Some(String::new());
    for bad in [long, nan, empty_name, long_gain, empty_gain] {
        assert!(!alignment::is_valid(&bad));
        assert!(matches!(
            rt.block_on(alignment::record(&database, bad)),
            Err(RecordError::Database(_))
        ));
    }
    assert_eq!(rt.block_on(alignment::list(&database)).unwrap().len(), 0);
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn the_log_is_bounded_and_refuses_a_new_entry_when_full() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::default();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    for second in 0..u64::from(MAX_ENTRIES) {
        rt.block_on(alignment::record(&database, entry(second)))
            .unwrap();
    }
    assert!(matches!(
        rt.block_on(alignment::record(&database, entry(5_000))),
        Err(RecordError::Full)
    ));
    assert_eq!(
        rt.block_on(alignment::list(&database)).unwrap().len(),
        MAX_ENTRIES as usize
    );
    // Deleting one makes room again.
    assert!(rt.block_on(alignment::delete(&database, 1)).unwrap());
    rt.block_on(alignment::record(&database, entry(5_000)))
        .unwrap();
    assert!(database.shutdown(Duration::from_secs(5)));
}
