// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history store (task 226): the minutes are written in one transaction, a
//! range of at most `max_points` minutes is returned as stored, a longer one is aggregated in SQL
//! in buckets counted from the start of the range (checked against a hand-computed expectation,
//! with an uneven last bucket), no series ever has more than `max_points` points, a minute with no
//! value stays unavailable and is never read as zero, and the retention deletes only the minutes
//! before the cutoff.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::float_cmp,
    clippy::print_stdout
)]

use swr_core::{EventBus, StandardState, ThreadManager};
use swr_storage::db::{Database, DatabaseOptions, DbError};
use swr_storage::quality::{
    self, MinuteAggregate, SeriesPoint, bucket_minutes, delete_before_blocking,
    insert_minutes_blocking, query_series,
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

fn row(name: &str, minute: i64, i: i64) -> MinuteAggregate {
    #[allow(clippy::cast_precision_loss)]
    let f = |v: i64| v as f64;
    MinuteAggregate {
        name: name.to_owned(),
        minute,
        min: Some(f(i)),
        max: Some(f(i + 10)),
        mean: Some(f(i + 5)),
        last: Some(f(i + 7)),
        samples: u64::try_from(i + 1).unwrap(),
        unavailable: u64::try_from(i % 2).unwrap(),
    }
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| (*n).to_owned()).collect()
}

#[test]
fn minutes_are_stored_and_read_back_as_they_are() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let rows: Vec<MinuteAggregate> = (0..5)
        .map(|i| row("reception.sample_loss", 1000 + i, i))
        .collect();
    assert_eq!(insert_minutes_blocking(&database, rows.clone()).unwrap(), 5);
    let result = rt
        .block_on(query_series(
            &database,
            &names(&["reception.sample_loss", "nothing"]),
            1000,
            1005,
            5,
        ))
        .unwrap();
    assert_eq!(result.bucket_minutes, 1);
    assert_eq!(result.series.len(), 2);
    assert_eq!(result.series[1].name, "nothing");
    assert!(
        result.series[1].points.is_empty(),
        "an unknown name has no points"
    );
    let points = &result.series[0].points;
    assert_eq!(points.len(), 5);
    for (point, row) in points.iter().zip(&rows) {
        assert_eq!(
            point,
            &SeriesPoint {
                minute: row.minute,
                min: row.min,
                mean: row.mean,
                max: row.max,
                last: row.last,
                samples: row.samples,
                unavailable: row.unavailable,
            }
        );
    }
    // A repeated minute replaces the stored one.
    let mut again = row("reception.sample_loss", 1002, 40);
    again.samples = 9;
    insert_minutes_blocking(&database, vec![again]).unwrap();
    let result = rt
        .block_on(query_series(
            &database,
            &names(&["reception.sample_loss"]),
            1002,
            1003,
            10,
        ))
        .unwrap();
    assert_eq!(result.series[0].points[0].samples, 9);
    assert_eq!(result.series[0].points[0].min, Some(40.0));
    // The names are listed with their newest minute.
    let listed = rt.block_on(quality::names(&database)).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].name.as_str(), listed[0].last_minute),
        ("reception.sample_loss", 1004)
    );
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn a_minute_without_values_stays_unavailable_and_a_failed_batch_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let empty = MinuteAggregate {
        name: "pipeline.input_samples_per_second".to_owned(),
        minute: 50,
        min: None,
        max: None,
        mean: None,
        last: None,
        samples: 0,
        unavailable: 60,
    };
    insert_minutes_blocking(&database, vec![empty]).unwrap();
    let result = rt
        .block_on(query_series(
            &database,
            &names(&["pipeline.input_samples_per_second"]),
            50,
            51,
            10,
        ))
        .unwrap();
    let point = &result.series[0].points[0];
    assert_eq!(
        (point.min, point.mean, point.max, point.last),
        (None, None, None, None)
    );
    assert_eq!((point.samples, point.unavailable), (0, 60));
    // Not finite values are never stored as numbers.
    let mut odd = row("a", 60, 1);
    odd.max = Some(f64::NAN);
    insert_minutes_blocking(&database, vec![odd]).unwrap();
    let result = rt
        .block_on(query_series(&database, &names(&["a"]), 60, 61, 10))
        .unwrap();
    assert_eq!(result.series[0].points[0].max, None);

    // One bad name refuses the whole batch: nothing of it is written.
    let batch = vec![row("good", 70, 1), row("", 70, 1)];
    assert!(matches!(
        insert_minutes_blocking(&database, batch),
        Err(DbError::InvalidRequest(_))
    ));
    let listed = rt.block_on(quality::names(&database)).unwrap();
    assert!(listed.iter().all(|n| n.name != "good"));
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn buckets_are_aggregated_in_sql_with_an_uneven_last_bucket() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let rows: Vec<MinuteAggregate> = (0..10).map(|i| row("a", 1000 + i, i)).collect();
    insert_minutes_blocking(&database, rows).unwrap();
    // 10 minutes in at most 4 points: buckets of ceil(10 / 4) = 3 minutes, the last of 1 minute.
    assert_eq!(bucket_minutes(1000, 1010, 4), 3);
    let result = rt
        .block_on(query_series(&database, &names(&["a"]), 1000, 1010, 4))
        .unwrap();
    assert_eq!(result.bucket_minutes, 3);
    let points = &result.series[0].points;
    assert_eq!(points.len(), 4);
    let close = |a: Option<f64>, b: f64| (a.unwrap() - b).abs() < 1e-9;
    // (minute of the bucket, min, max, weighted mean, last, samples, unavailable)
    let expected = [
        (1000, 0.0, 12.0, 38.0 / 6.0, 9.0, 6, 1),
        (1003, 3.0, 15.0, 137.0 / 15.0, 12.0, 15, 2),
        (1006, 6.0, 18.0, 290.0 / 24.0, 15.0, 24, 1),
        (1009, 9.0, 19.0, 14.0, 16.0, 10, 1),
    ];
    for (point, (minute, min, max, mean, last, samples, unavailable)) in points.iter().zip(expected)
    {
        assert_eq!(point.minute, minute);
        assert_eq!(point.min, Some(min));
        assert_eq!(point.max, Some(max));
        assert!(close(point.mean, mean), "{:?} vs {mean}", point.mean);
        assert_eq!(point.last, Some(last));
        assert_eq!((point.samples, point.unavailable), (samples, unavailable));
    }
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn a_bucket_ignores_minutes_without_values_in_the_mean_and_keeps_the_last_minute_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let mut rows = vec![row("a", 0, 1), row("a", 1, 3)];
    rows.push(MinuteAggregate {
        name: "a".to_owned(),
        minute: 2,
        min: None,
        max: None,
        mean: None,
        last: None,
        samples: 0,
        unavailable: 60,
    });
    rows.push(row("a", 3, 5));
    insert_minutes_blocking(&database, rows).unwrap();
    // Two buckets of two minutes: [0, 1] and [2, 3].
    let result = rt
        .block_on(query_series(&database, &names(&["a"]), 0, 4, 2))
        .unwrap();
    assert_eq!(result.bucket_minutes, 2);
    let points = &result.series[0].points;
    assert_eq!(points.len(), 2);
    // First: weights 2 and 4, means 6 and 8.
    assert_eq!(points[0].mean, Some((6.0 * 2.0 + 8.0 * 4.0) / 6.0));
    // Second: the unavailable minute adds its unavailable count only; the mean is the one of
    // the minute that has values.
    assert_eq!(points[1].mean, Some(10.0));
    assert_eq!((points[1].samples, points[1].unavailable), (6, 61));
    // A bucket whose last minute has no value reports no last value (never a stale one).
    let mut tail = row("b", 0, 1);
    tail.samples = 1;
    let blank = MinuteAggregate {
        name: "b".to_owned(),
        minute: 1,
        min: None,
        max: None,
        mean: None,
        last: None,
        samples: 0,
        unavailable: 60,
    };
    insert_minutes_blocking(&database, vec![tail, blank]).unwrap();
    let result = rt
        .block_on(query_series(&database, &names(&["b"]), 0, 4, 2))
        .unwrap();
    assert_eq!(result.series[0].points[0].last, None);
    assert_eq!(result.series[0].points[0].min, Some(1.0));
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn a_thirty_day_range_returns_at_most_max_points_points_for_every_limit() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    let minutes: i64 = 30 * 24 * 60;
    let rows: Vec<MinuteAggregate> = (0..minutes).map(|m| row("a", m, m % 7)).collect();
    for chunk in rows.chunks(5_000) {
        insert_minutes_blocking(&database, chunk.to_vec()).unwrap();
    }
    for max_points in [10_u32, 100, 720, 1999, 2000] {
        let result = rt
            .block_on(query_series(
                &database,
                &names(&["a"]),
                0,
                minutes,
                max_points,
            ))
            .unwrap();
        let points = &result.series[0].points;
        assert!(
            points.len() <= max_points as usize,
            "{} points for {max_points}",
            points.len()
        );
        // The points are in time order and together hold every sample of the range.
        assert!(points.windows(2).all(|w| w[0].minute < w[1].minute));
        let total: u64 = points.iter().map(|p| p.samples).sum();
        let expected: u64 = (0..minutes)
            .map(|m| u64::try_from(m % 7 + 1).unwrap())
            .sum();
        assert_eq!(total, expected, "{max_points}");
    }
    // A range of at most max_points minutes is not aggregated.
    let result = rt
        .block_on(query_series(&database, &names(&["a"]), 100, 200, 100))
        .unwrap();
    assert_eq!(result.bucket_minutes, 1);
    assert_eq!(result.series[0].points.len(), 100);
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn invalid_requests_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    for (names, from, to, max) in [
        (names(&["a"]), 10, 10, 10),
        (names(&["a"]), 10, 5, 10),
        (names(&["a"]), 0, 10, 0),
        (Vec::new(), 0, 10, 10),
        ((0..65).map(|n| format!("n{n}")).collect(), 0, 10, 10),
    ] {
        let result = rt.block_on(query_series(&database, &names, from, to, max));
        assert!(
            matches!(result, Err(DbError::InvalidRequest(_))),
            "{from} {to} {max}"
        );
    }
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

#[test]
fn the_retention_deletes_only_the_minutes_before_the_cutoff() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let rt = runtime();
    // Two days of minutes of two names, and a third name that only has old minutes.
    let mut rows = Vec::new();
    for m in 0..2_880 {
        rows.push(row("a", m, 1));
        rows.push(row("b", m, 2));
    }
    rows.push(row("old", 10, 3));
    for chunk in rows.chunks(2_000) {
        insert_minutes_blocking(&database, chunk.to_vec()).unwrap();
    }
    let cutoff = 1_440;
    let deleted = delete_before_blocking(&database, cutoff).unwrap();
    assert_eq!(deleted, 2 * 1_440 + 1);
    let result = rt
        .block_on(query_series(
            &database,
            &names(&["a", "b", "old"]),
            0,
            2_880,
            2_880,
        ))
        .unwrap();
    for series in &result.series[..2] {
        assert_eq!(series.points.len(), 1_440, "{}", series.name);
        assert_eq!(
            series.points[0].minute, cutoff,
            "the minute at the cutoff is kept"
        );
        assert_eq!(series.points.last().unwrap().minute, 2_879);
    }
    assert_eq!(result.series[2].points.len(), 0);
    // The name that has nothing left is no longer listed.
    let listed: Vec<String> = rt
        .block_on(quality::names(&database))
        .unwrap()
        .into_iter()
        .map(|n| n.name)
        .collect();
    assert_eq!(listed, ["a", "b"]);
    // Nothing older remains: a second run deletes nothing.
    assert_eq!(delete_before_blocking(&database, cutoff).unwrap(), 0);
    // A cutoff before every minute deletes nothing.
    assert_eq!(delete_before_blocking(&database, -5).unwrap(), 0);
    assert!(database.shutdown(std::time::Duration::from_secs(5)));
}

/// Measures the size of a day of 100 series (run with `--nocapture` to see it): the figure of
/// `docs/operations/storage.md`.
#[test]
fn the_size_of_a_day_of_one_hundred_series_is_measured_and_stays_modest() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = open_at(dir.path(), &threads);
    let file = swr_config::Database::default().resolved_sqlite_file(dir.path());
    let size = |database: &Database| {
        // Fold the write-ahead log into the file so its size is the size of the data.
        assert!(database.shutdown(std::time::Duration::from_secs(5)));
        std::fs::metadata(&file).unwrap().len()
    };
    let before = {
        let probe = tempfile::tempdir().unwrap();
        let empty = open_at(probe.path(), &threads);
        let file = swr_config::Database::default().resolved_sqlite_file(probe.path());
        assert!(empty.shutdown(std::time::Duration::from_secs(5)));
        std::fs::metadata(file).unwrap().len()
    };
    let mut rows = Vec::new();
    for m in 0..1_440_i64 {
        for s in 0..100 {
            rows.push(row(&format!("pipeline.measurement_name_{s:03}"), m, m % 50));
        }
    }
    for chunk in rows.chunks(10_000) {
        insert_minutes_blocking(&database, chunk.to_vec()).unwrap();
    }
    let after = size(&database);
    let per_row = (after - before) / 144_000;
    println!(
        "quality_minute: {} bytes for 144000 rows, {per_row} bytes per row",
        after - before
    );
    assert!(per_row < 200, "{per_row} bytes per row");
}
