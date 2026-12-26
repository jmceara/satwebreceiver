// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history recorder (tasks 226 and 423): the folding of the snapshots of
//! the monitor into per-minute aggregates (exact minimum, maximum, mean, last value, samples and
//! unavailable samples; a flag as 0 or 1; the prefix filter; a sample never folded twice), the
//! minute boundary, memory first (nothing on the disk before the interval, no row in the
//! database), a disk that refuses, the daily deletion by `keepDays`, the restart, the turning off
//! of the history, and the counters as monitor measurements. No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::float_cmp)]

#[path = "../src/quality_history.rs"]
#[allow(dead_code)]
mod quality_history;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{
    DegradationLevel, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState, StopToken, ThreadManager,
};
use swr_monitor::{
    IntervalGroup, MAX_PENDING_MINUTES, MeasurementSnapshot, MeasurementSource, MeasurementSpec,
    Monitor, MonitorSettings, Provenance, QualityMinute, QualityStore, Reading, Snapshot,
    SourceFailure, Value as MonitorValue,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::quality::{delete_before_blocking, names};

use quality_history::{
    DROPPED_MINUTES, Folder, PruneOldRows, QualityHistoryService, QualityHistorySource,
    ROWS_WRITTEN, Recorder, RecorderSettings, Schedule, SettingsSource, Status, WRITE_MS, flush,
    minute_of, run_writer,
};

/// A minute well inside the epoch, on a minute boundary: 2023-11-14T22:13:00Z.
const BASE: u64 = 1_699_999_980;

fn at(second: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(BASE + second)
}

fn measurement(
    name: &'static str,
    value: Option<MonitorValue>,
    sampled: u64,
) -> MeasurementSnapshot {
    MeasurementSnapshot {
        name,
        unit: "u",
        provenance: if value.is_some() {
            Provenance::Measured
        } else {
            Provenance::Unavailable
        },
        value,
        sampled_at: Some(at(sampled)),
        thresholds: None,
    }
}

fn snapshot(second: u64, measurements: Vec<MeasurementSnapshot>) -> Snapshot {
    Snapshot {
        sequence: second,
        time: at(second),
        degradation: DegradationLevel::Normal,
        measurements,
    }
}

#[allow(clippy::unnecessary_wraps)] // Fills `Option` fields of the snapshot.
fn number(v: f64) -> Option<MonitorValue> {
    Some(MonitorValue::Number(v))
}

fn settings(enabled: bool, prefixes: &[&str], keep_days: u32) -> SettingsSource {
    let value = RecorderSettings {
        history: swr_config::QualityHistory {
            enabled,
            prefixes: prefixes.iter().map(|p| (*p).to_owned()).collect(),
            keep_days,
        },
        flush_interval: Duration::from_mins(10),
    };
    Arc::new(move || value.clone())
}

fn no_old_rows() -> PruneOldRows {
    Box::new(|_| 0)
}

/// A schedule that looks at the clock often and deletes nothing during the test.
fn quick() -> Schedule {
    Schedule {
        wait: Duration::from_millis(5),
        ..Schedule::default()
    }
}

fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, Iterator::count)
}

#[test]
fn three_minutes_fold_into_exact_aggregates() {
    let mut folder = Folder::new(vec!["pipeline.".to_owned(), "reception.".to_owned()]);
    let mut finished = Vec::new();
    // Minute 0: three numbers, then an unavailable sample; a flag (the integer 0 or 1) with 0, 1,
    // 1; a text and a measurement outside the prefixes that are never folded.
    let minute0 = [
        (0, number(2.0), Some(MonitorValue::Integer(0))),
        (20, number(4.0), Some(MonitorValue::Integer(1))),
        (40, number(6.0), Some(MonitorValue::Integer(1))),
        (50, None, Some(MonitorValue::Integer(1))),
    ];
    // Minute 1: only unavailable samples of the first measurement, one value of the flag.
    let minute1 = [(60, None, Some(MonitorValue::Integer(0))), (90, None, None)];
    // Minute 2: negative and fractional values.
    let minute2 = [(120, number(-1.5), None), (150, number(0.25), None)];
    for (second, value, flag) in minute0.into_iter().chain(minute1).chain(minute2) {
        let snap = snapshot(
            second,
            vec![
                measurement("pipeline.level", value, second),
                measurement("pipeline.locked", flag, second),
                measurement(
                    "pipeline.state",
                    Some(MonitorValue::Text("running".into())),
                    second,
                ),
                measurement("cpu.usage_percent", number(99.0), second),
            ],
        );
        if let Some(rows) = folder.fold(&snap, at(second)) {
            finished.push(rows);
        }
    }
    finished.push(folder.flush());
    assert_eq!(
        finished.len(),
        3,
        "one finished minute at each boundary and the one flushed"
    );

    let m =
        |rows: &[QualityMinute], name: &str| rows.iter().find(|r| r.name == name).map(|r| r.point);
    // Minute 0.
    let level = m(&finished[0], "pipeline.level").unwrap();
    assert_eq!(level.minute, minute_of(at(0)));
    assert_eq!(
        (level.min, level.max, level.mean, level.last),
        (Some(2.0), Some(6.0), Some(4.0), Some(6.0))
    );
    assert_eq!((level.samples, level.unavailable), (3, 1));
    let locked = m(&finished[0], "pipeline.locked").unwrap();
    assert_eq!(
        (locked.min, locked.max, locked.last),
        (Some(0.0), Some(1.0), Some(1.0))
    );
    assert_eq!(locked.mean, Some(0.75));
    assert_eq!((locked.samples, locked.unavailable), (4, 0));
    // The text and the measurement outside the prefixes are not in any minute.
    for rows in &finished {
        assert!(m(rows, "pipeline.state").is_none());
        assert!(m(rows, "cpu.usage_percent").is_none());
        assert!(
            rows.windows(2).all(|w| w[0].name < w[1].name),
            "sorted by name"
        );
    }
    // Minute 1: nothing was available: no value, never zero, the count of the unavailable ones.
    let level = m(&finished[1], "pipeline.level").unwrap();
    assert_eq!(level.minute, minute_of(at(60)));
    assert_eq!(
        (level.min, level.max, level.mean, level.last),
        (None, None, None, None)
    );
    assert_eq!((level.samples, level.unavailable), (0, 2));
    let locked = m(&finished[1], "pipeline.locked").unwrap();
    assert_eq!(
        (locked.mean, locked.samples, locked.unavailable),
        (Some(0.0), 1, 1)
    );
    // Minute 2, flushed.
    let level = m(&finished[2], "pipeline.level").unwrap();
    assert_eq!(level.minute, minute_of(at(120)));
    assert_eq!(
        (level.min, level.max, level.last),
        (Some(-1.5), Some(0.25), Some(0.25))
    );
    assert_eq!(level.mean, Some(-0.625));
    assert_eq!((level.samples, level.unavailable), (2, 0));
    // A minute that had no sample of a name has no row for it.
    assert!(
        m(&finished[2], "pipeline.locked").is_some_and(|r| r.samples == 0 && r.unavailable == 2)
    );
    assert!(folder.flush().is_empty(), "nothing is left after the flush");
}

#[test]
fn a_sample_is_folded_once_and_the_prefixes_can_change() {
    let mut folder = Folder::new(vec!["reception.".to_owned()]);
    // The same sample seen at three periods (a measurement of a slower group) counts once.
    for second in [0, 1, 2] {
        let snap = snapshot(
            second,
            vec![measurement("reception.sample_loss", number(5.0), 0)],
        );
        assert!(folder.fold(&snap, at(second)).is_none());
    }
    let snap = snapshot(
        3,
        vec![measurement("reception.sample_loss", number(7.0), 3)],
    );
    folder.fold(&snap, at(3));
    // A measurement that was never sampled is not a sample.
    let never = MeasurementSnapshot {
        sampled_at: None,
        ..measurement("reception.buffer_overruns", None, 0)
    };
    folder.fold(&snapshot(4, vec![never]), at(4));
    // A prefix added while the minute runs applies from then on; the folded values stay.
    folder.set_prefixes(&["reception.".to_owned(), "cpu.".to_owned()]);
    folder.fold(
        &snapshot(5, vec![measurement("cpu.usage_percent", number(30.0), 5)]),
        at(5),
    );
    let rows = folder.flush();
    let loss = rows
        .iter()
        .find(|r| r.name == "reception.sample_loss")
        .unwrap()
        .point;
    assert_eq!(
        (loss.samples, loss.mean, loss.last),
        (2, Some(6.0), Some(7.0))
    );
    assert!(rows.iter().all(|r| r.name != "reception.buffer_overruns"));
    assert!(rows.iter().any(|r| r.name == "cpu.usage_percent"));
    // A value that is not finite is not a measurement.
    folder.fold(
        &snapshot(
            6,
            vec![measurement("reception.sample_loss", number(f64::NAN), 6)],
        ),
        at(6),
    );
    assert!(folder.flush().is_empty());
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timeout waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Records `minutes` minutes at one sample every 10 seconds; the value of the minute `m` goes
/// from `m * 10` to `m * 10 + 5`.
fn record(recorder: &mut Recorder, minutes: u64) {
    for second in (0..minutes * 60).step_by(10) {
        let minute = second / 60;
        let value = f64::from(u32::try_from(minute * 10 + (second % 60) / 10).unwrap());
        recorder.step(
            &snapshot(
                second,
                vec![
                    measurement("pipeline.frames_decoded", number(value), second),
                    measurement("reception.sample_loss", number(0.0), second),
                    measurement("cpu.usage_percent", number(50.0), second),
                ],
            ),
            at(second),
        );
    }
}

#[test]
fn the_minutes_stay_in_memory_until_the_interval_and_a_restart_reads_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let metrics = dir.path().join("metrics");
    let store = QualityStore::new(metrics.clone());
    let status = Arc::new(Status::default());
    let interval = Arc::new(Mutex::new(Duration::from_hours(1)));
    let source: SettingsSource = {
        let (base, interval) = (
            settings(true, &["pipeline.", "reception."], 30),
            Arc::clone(&interval),
        );
        Arc::new(move || RecorderSettings {
            flush_interval: *interval.lock().unwrap(),
            ..base()
        })
    };
    let stop = StopToken::default();
    let writer = {
        let (store, status, source, stop) = (
            store.clone(),
            Arc::clone(&status),
            Arc::clone(&source),
            stop.clone(),
        );
        std::thread::spawn(move || {
            run_writer(&store, &no_old_rows(), &status, &source, quick(), &stop);
        })
    };
    let mut recorder = Recorder::new(store.clone(), Arc::clone(&status), source);
    record(&mut recorder, 5);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(files(&metrics), 0, "memory first");
    assert_eq!(store.pending_minutes(), 4, "the fifth minute is open");
    // The interval passes: one write with everything that waits.
    *interval.lock().unwrap() = Duration::ZERO;
    wait_until("the write", || store.pending_minutes() == 0);
    wait_until("the count", || {
        status.rows_written.load(Ordering::Relaxed) == 8
    });
    *interval.lock().unwrap() = Duration::from_hours(1);
    // An orderly stop writes the minute in progress.
    recorder.finish();
    stop.stop();
    writer.join().unwrap();
    assert_eq!(status.rows_written.load(Ordering::Relaxed), 10);
    assert_eq!(status.dropped_minutes.load(Ordering::Relaxed), 0);
    assert_eq!(status.failed_writes.load(Ordering::Relaxed), 0);

    let restarted = QualityStore::new(metrics);
    restarted.open(BASE + 600);
    let from = minute_of(at(0));
    let found = restarted.query(
        &[
            "pipeline.frames_decoded".to_owned(),
            "cpu.usage_percent".to_owned(),
        ],
        from,
        from + 5,
        1,
    );
    assert_eq!(found[0].len(), 5);
    for (index, point) in found[0].iter().enumerate() {
        let base = f64::from(u32::try_from(index).unwrap() * 10);
        assert_eq!(point.minute, from + i64::try_from(index).unwrap());
        assert_eq!(
            (point.min, point.mean, point.max, point.last),
            (
                Some(base),
                Some(base + 2.5),
                Some(base + 5.0),
                Some(base + 5.0)
            )
        );
        assert_eq!((point.samples, point.unavailable), (6, 0));
    }
    assert!(found[1].is_empty(), "the other prefixes are not recorded");
}

#[test]
fn a_disk_that_refuses_keeps_the_minutes_and_the_oldest_beyond_the_bound_are_counted() {
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("metrics");
    std::fs::write(&blocked, b"not a directory").unwrap();
    let store = QualityStore::new(blocked.clone());
    let status = Arc::new(Status::default());
    let mut recorder = Recorder::new(
        store.clone(),
        Arc::clone(&status),
        settings(true, &["pipeline."], 30),
    );
    for minute in 0..u64::try_from(MAX_PENDING_MINUTES).unwrap() + 16 {
        let second = minute * 60;
        recorder.step(
            &snapshot(second, vec![measurement("pipeline.x", number(1.0), second)]),
            at(second),
        );
    }
    flush(&store, &status);
    assert_eq!(store.pending_minutes(), MAX_PENDING_MINUTES);
    assert_eq!(status.dropped_minutes.load(Ordering::Relaxed), 15);
    assert_eq!(status.failed_writes.load(Ordering::Relaxed), 1);
    assert_eq!(status.write_ms.load(Ordering::Relaxed), Status::NO_WRITE);
    std::fs::remove_file(&blocked).unwrap();
    flush(&store, &status);
    assert_eq!(store.pending_minutes(), 0);
    assert_eq!(
        status.rows_written.load(Ordering::Relaxed),
        MAX_PENDING_MINUTES as u64
    );
}

#[test]
fn the_writer_deletes_the_minutes_older_than_keep_days_on_its_schedule() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    // A minute of 2023 is far older than seven days.
    let mut recorder = Recorder::new(
        store.clone(),
        Arc::new(Status::default()),
        settings(true, &["pipeline."], 7),
    );
    record(&mut recorder, 1);
    recorder.finish();
    store.flush().unwrap();
    assert_eq!(files(dir.path()), 1);
    let cutoffs = Arc::new(Mutex::new(Vec::new()));
    let stop = StopToken::default();
    let before = minute_of(SystemTime::now());
    let handle = {
        let (store, cutoffs, stop) = (store.clone(), Arc::clone(&cutoffs), stop.clone());
        std::thread::spawn(move || {
            let old_rows: PruneOldRows = Box::new(move |cutoff| {
                cutoffs.lock().unwrap().push(cutoff);
                0
            });
            run_writer(
                &store,
                &old_rows,
                &Status::default(),
                &settings(true, &["pipeline."], 7),
                Schedule {
                    first_prune: Duration::ZERO,
                    prune_interval: Duration::from_millis(50),
                    wait: Duration::from_millis(5),
                },
                &stop,
            );
        })
    };
    wait_until("two deletions", || cutoffs.lock().unwrap().len() >= 2);
    stop.stop();
    handle.join().unwrap();
    let after = minute_of(SystemTime::now());
    for cutoff in cutoffs.lock().unwrap().iter() {
        let kept = 7 * 24 * 60;
        assert!((before - kept..=after - kept).contains(cutoff), "{cutoff}");
    }
    assert_eq!(files(dir.path()), 0);
    assert!(store.names().is_empty());
}

/// A measurement of the reception, for the service.
struct Level;

impl MeasurementSource for Level {
    fn id(&self) -> &'static str {
        "level"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![MeasurementSpec::new("pipeline.level", "dB", true)]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        Ok(vec![Reading::measured(
            "pipeline.level",
            MonitorValue::Number(6.0),
        )])
    }
}

#[test]
fn the_service_writes_the_open_minute_when_it_stops_and_no_row_in_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(database.state(), StandardState::Running);
    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    );
    let monitor = Monitor::new(MonitorSettings::from_profile(platform.profile()));
    monitor.register(Box::new(Level)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    let store = QualityStore::new(dir.path().join("metrics"));
    let status = Arc::new(Status::default());
    let old_rows = database.clone();
    let mut service = QualityHistoryService::new(
        monitor,
        store.clone(),
        Box::new(move |cutoff| delete_before_blocking(&old_rows, cutoff).unwrap_or(0)),
        settings(true, &["pipeline."], 30),
        Arc::clone(&status),
        &threads,
    );
    service.start(ShutdownSignal::new()).unwrap();
    // The recorder folds the sample at its first period, before its first wait.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(files(&dir.path().join("metrics")), 0);
    service.stop();
    assert_eq!(status.rows_written.load(Ordering::Relaxed), 1);
    assert_eq!(store.pending_minutes(), 0);
    assert_eq!(store.names()[0].name, "pipeline.level");
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    assert!(rt.block_on(names(&database)).unwrap().is_empty());
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn turning_the_history_off_writes_the_minute_in_progress_and_records_nothing_more() {
    let dir = tempfile::tempdir().unwrap();
    let store = QualityStore::new(dir.path().to_path_buf());
    let enabled = Arc::new(AtomicBool::new(true));
    let source: SettingsSource = {
        let enabled = Arc::clone(&enabled);
        Arc::new(move || settings(enabled.load(Ordering::SeqCst), &["pipeline."], 30)())
    };
    let mut recorder = Recorder::new(store.clone(), Arc::new(Status::default()), source);
    recorder.step(
        &snapshot(0, vec![measurement("pipeline.a", number(1.0), 0)]),
        at(0),
    );
    assert_eq!(store.pending_minutes(), 0);
    enabled.store(false, Ordering::SeqCst);
    recorder.step(
        &snapshot(10, vec![measurement("pipeline.a", number(2.0), 10)]),
        at(10),
    );
    assert_eq!(
        store.pending_minutes(),
        1,
        "the minute in progress was pushed when the history was turned off"
    );
    // Off: later minutes are not folded.
    for second in [70, 130, 190] {
        recorder.step(
            &snapshot(second, vec![measurement("pipeline.a", number(3.0), second)]),
            at(second),
        );
    }
    assert_eq!(store.pending_minutes(), 1);
    // On again: recording resumes with the next minute.
    enabled.store(true, Ordering::SeqCst);
    recorder.step(
        &snapshot(250, vec![measurement("pipeline.a", number(4.0), 250)]),
        at(250),
    );
    recorder.step(
        &snapshot(310, vec![measurement("pipeline.a", number(5.0), 310)]),
        at(310),
    );
    assert_eq!(store.pending_minutes(), 2);
}

#[test]
fn the_counters_are_monitor_measurements_and_the_write_time_is_unavailable_before_a_write() {
    let status = Arc::new(Status::default());
    let mut source = QualityHistorySource::new(Arc::clone(&status));
    let names: Vec<&str> = source.specs().iter().map(|s| s.name).collect();
    assert_eq!(names, [ROWS_WRITTEN, DROPPED_MINUTES, WRITE_MS]);
    assert!(names.iter().all(|n| swr_monitor::is_valid_name(n)));
    let readings = source.sample().unwrap();
    assert_eq!(readings[0].value, Some(MonitorValue::Integer(0)));
    assert_eq!(readings[1].value, Some(MonitorValue::Integer(0)));
    assert_eq!(readings[2].provenance, Provenance::Unavailable);
    status.rows_written.store(42, Ordering::Relaxed);
    status.dropped_minutes.store(3, Ordering::Relaxed);
    status.write_ms.store(7, Ordering::Relaxed);
    let readings = source.sample().unwrap();
    assert_eq!(readings[0].value, Some(MonitorValue::Integer(42)));
    assert_eq!(readings[1].value, Some(MonitorValue::Integer(3)));
    assert_eq!(readings[2].value, Some(MonitorValue::Integer(7)));
    assert_eq!(readings[2].provenance, Provenance::Measured);
}
