// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the quality history: memory first, the values read back exactly from RAM and from the
//! files, the restart, a damaged end, a disk that refuses, the buckets and the retention.

#![allow(clippy::cast_precision_loss)]

use super::*;

const DAY: i64 = 20_000;
const START: i64 = DAY * MINUTES_PER_DAY;
const SECONDS: u64 = 20_000 * 86_400;

fn point(minute: i64, value: f64) -> QualityPoint {
    QualityPoint {
        minute,
        min: Some(value - 1.0),
        mean: Some(value),
        max: Some(value + 1.0),
        last: Some(value + 0.1),
        samples: 60,
        unavailable: 0,
    }
}

fn constant(minute: i64, value: f64) -> QualityPoint {
    QualityPoint {
        min: Some(value),
        max: Some(value),
        last: Some(value),
        ..point(minute, value)
    }
}

fn nothing(minute: i64) -> QualityPoint {
    QualityPoint {
        minute,
        min: None,
        mean: None,
        max: None,
        last: None,
        samples: 0,
        unavailable: 7,
    }
}

fn rows(minute: i64) -> Vec<QualityMinute> {
    let value = (minute - START) as f64;
    vec![
        QualityMinute {
            name: "pipeline.level",
            point: point(minute, value),
        },
        QualityMinute {
            name: "pipeline.locked",
            point: constant(minute, 1.0),
        },
        QualityMinute {
            name: "reception.loss",
            point: nothing(minute),
        },
    ]
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_owned()).collect()
}

fn files(dir: &std::path::Path) -> usize {
    fs::read_dir(dir).map_or(0, Iterator::count)
}

#[test]
fn minutes_are_served_from_ram_then_from_the_file_with_the_same_values() {
    let dir = tempfile::tempdir().unwrap();
    let metrics = dir.path().join("metrics");
    let store = QualityStore::new(metrics.clone());
    for minute in START..START + 5 {
        assert_eq!(store.push(rows(minute)), 0);
    }
    assert!(!metrics.exists(), "memory first");
    let wanted = names(&[
        "reception.loss",
        "pipeline.level",
        "pipeline.locked",
        "none",
    ]);
    let ram = store.query(&wanted, START, START + 5, 1);
    assert_eq!(ram[0], (START..START + 5).map(nothing).collect::<Vec<_>>());
    assert_eq!(ram[1][3], point(START + 3, 3.0));
    assert_eq!(ram[2][4], constant(START + 4, 1.0));
    assert!(ram[3].is_empty());

    assert_eq!(store.flush().unwrap(), 15);
    assert_eq!((store.pending_minutes(), files(&metrics)), (0, 1));
    assert_eq!(store.query(&wanted, START, START + 5, 1), ram);
    // Nothing waits: nothing is written.
    assert_eq!(store.flush().unwrap(), 0);

    // A restart, with newer minutes in RAM.
    let second = QualityStore::new(metrics);
    second.open(SECONDS + 600);
    assert_eq!(second.names(), store.names());
    assert_eq!(second.names()[0].last_minute, START + 4);
    second.push(rows(START + 5));
    let joined = second.query(&wanted, START, START + 10, 1);
    assert_eq!(joined[1].len(), 6);
    assert_eq!(joined[1][..5], ram[1][..]);
    // The end of the range is exclusive and the start inclusive.
    assert_eq!(second.query(&wanted, START + 1, START + 3, 1)[1].len(), 2);
}

#[test]
fn a_minute_written_again_after_a_restart_replaces_the_earlier_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    for value in [1.0, 2.0] {
        store.push(vec![QualityMinute {
            name: "a",
            point: point(START, value),
        }]);
        store.flush().unwrap();
    }
    assert_eq!(
        store.query(&names(&["a"]), START, START + 1, 1),
        [[point(START, 2.0)]]
    );
}

#[test]
fn buckets_weigh_the_mean_and_keep_the_extremes_the_last_and_the_counts() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    let heavy = QualityPoint {
        samples: 30,
        ..point(START, 10.0)
    };
    let light = QualityPoint {
        samples: 10,
        ..point(START + 1, 2.0)
    };
    for p in [heavy, light, nothing(START + 2), point(START + 3, 5.0)] {
        store.push(vec![QualityMinute {
            name: "a",
            point: p,
        }]);
    }
    let found = store.query(&names(&["a"]), START, START + 4, 3);
    assert_eq!(found[0].len(), 2);
    let first = found[0][0];
    assert_eq!(
        (first.minute, first.min, first.max),
        (START, Some(1.0), Some(11.0))
    );
    assert_eq!((first.mean, first.last), (Some(8.0), None));
    assert_eq!((first.samples, first.unavailable), (40, 7));
    assert_eq!(found[0][1], point(START + 3, 5.0));
}

#[test]
fn a_range_across_midnight_uses_one_file_for_each_day_and_the_retention_deletes_whole_days() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    // Three days of the hour around midnight, in one flush.
    for day in 0..3 {
        for minute in -30..30 {
            store.push(rows(START + day * MINUTES_PER_DAY + minute));
        }
    }
    store.push(vec![QualityMinute {
        name: "old",
        point: point(START - 40, 1.0),
    }]);
    store.flush().unwrap();
    assert_eq!(files(dir.path()), 4);
    let all = store.query(
        &names(&["pipeline.level"]),
        START - 60,
        START + 3 * MINUTES_PER_DAY,
        1,
    );
    assert_eq!(all[0].len(), 180);
    assert!(
        all[0]
            .windows(2)
            .all(|pair| pair[0].minute < pair[1].minute)
    );

    assert_eq!(store.prune(START + 10), 1);
    assert_eq!(files(dir.path()), 3);
    assert!(store.names().iter().all(|n| n.name != "old"));
    assert_eq!(store.prune(START + 10), 0);
}

#[test]
fn a_cut_end_is_trimmed_at_the_start_and_what_is_written_later_is_read() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    store.push(rows(START));
    store.flush().unwrap();
    let path = dated_path(dir.path(), 20_000, QUALITY_EXTENSION);
    let whole = fs::read(&path).unwrap();
    let mut cut = whole.clone();
    cut.extend_from_slice(&whole[..whole.len() - 3]);
    fs::write(&path, &cut).unwrap();

    let second = QualityStore::new(dir.path().to_path_buf());
    second.open(SECONDS + 60);
    assert_eq!(fs::read(&path).unwrap(), whole);
    second.push(rows(START + 1));
    second.flush().unwrap();
    assert_eq!(
        second.query(&names(&["pipeline.level"]), START, START + 9, 1)[0].len(),
        2
    );
}

#[test]
fn a_disk_that_refuses_keeps_the_minutes_in_ram_up_to_the_bound() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("metrics");
    fs::write(&blocked, b"not a directory").unwrap();
    let store = QualityStore::new(blocked.clone());
    let mut dropped = 0;
    let count = i64::try_from(MAX_PENDING_MINUTES).unwrap() + 25;
    for minute in START..START + count {
        dropped += store.push(rows(minute));
    }
    assert!(store.flush().is_err());
    assert_eq!(
        (dropped, store.pending_minutes()),
        (25, MAX_PENDING_MINUTES)
    );
    // Usable again: everything that waited is written, in frames of an hour.
    fs::remove_file(&blocked).unwrap();
    assert_eq!(store.flush().unwrap(), 3 * MAX_PENDING_MINUTES as u64);
    let found = store.query(&names(&["pipeline.level"]), START, START + count, 1);
    assert_eq!(found[0].len(), MAX_PENDING_MINUTES);
    assert_eq!(found[0][0].minute, START + 25);
}

#[test]
fn garbage_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let path = dated_path(dir.path(), 20_000, QUALITY_EXTENSION);
    let sealed = |data: &[u8]| seal_frame(QUALITY_VERSION, data).unwrap();
    for junk in [
        vec![],
        vec![0; 64],
        vec![0xFF; 64],
        sealed(&[1, 2]),
        sealed(&[1, 0, 0, 0, 255, 255, 9]),
        sealed(&[1, 0, 0, 0, 1, 0, 1, b'a', 255, 255, 255, 255]),
        sealed(&[1, 0, 0, 0, 1, 0, 1, b'a', 2, 0, 0, 0, 7, 7]),
    ] {
        fs::write(&path, junk).unwrap();
        let store = QualityStore::new(dir.path().to_path_buf());
        store.open(SECONDS);
        assert!(store.query(&names(&["a"]), START, START + 60, 1)[0].is_empty());
    }
}

/// The size and the time of a month with the 36 series of the default prefixes, every value
/// different (the worst case) and written every ten minutes.
#[test]
#[ignore = "a measurement: run it alone, in release"]
fn measure_a_month_of_thirty_six_series() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    let list: Vec<&'static str> = (0..36)
        .map(|i| &*Box::leak(format!("pipeline.measurement_{i:02}").into_boxed_str()))
        .collect();
    let end = START + 30 * MINUTES_PER_DAY;
    for minute in START..end {
        let value = (minute - START) as f64;
        store.push(
            list.iter()
                .map(|name| QualityMinute {
                    name,
                    point: point(minute, value),
                })
                .collect(),
        );
        if minute % 10 == 9 {
            store.flush().unwrap();
        }
    }
    let bytes: u64 = dated_files(dir.path(), QUALITY_EXTENSION)
        .iter()
        .map(|(_, path)| fs::metadata(path).unwrap().len())
        .sum();
    let started = std::time::Instant::now();
    let found = store.query(&names(&list[..12]), START, end, 60);
    let query = started.elapsed();
    let started = std::time::Instant::now();
    QualityStore::new(dir.path().to_path_buf()).open(SECONDS);
    println!(
        "{bytes} bytes in 30 days, query {query:?}, open {:?}",
        started.elapsed()
    );
    assert_eq!(found[0].len(), 720);
}
