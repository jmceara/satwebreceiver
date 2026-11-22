// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history recorder (task 226): the folding of the snapshots of the monitor
//! into per-minute aggregates (exact minimum, maximum, mean, last value, samples and unavailable
//! samples; a flag as 0 or 1; the prefix filter; a sample never folded twice), the minute
//! boundary, the bounded queue with a blocked writer (minutes dropped and counted, no unbounded
//! growth), the writer over the real database, the daily deletion by `keepDays`, the turning off
//! of the history, and the counters as monitor measurements. No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::float_cmp)]

#[path = "../src/quality_history.rs"]
#[allow(dead_code)]
mod quality_history;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use swr_core::{DegradationLevel, EventBus, StandardState, StopToken, ThreadManager};
use swr_monitor::{
    MeasurementSnapshot, MeasurementSource, Provenance, Snapshot, Value as MonitorValue,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::quality::{self, MinuteAggregate};

use quality_history::{
    DROPPED_MINUTES, DatabaseSink, Folder, MinuteQueue, QUEUE_CAPACITY, QualityHistorySource,
    ROWS_WRITTEN, Recorder, Schedule, SettingsSource, Sink, SinkError, Status, WRITE_MS, minute_of,
    run_writer,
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
    let value = swr_config::QualityHistory {
        enabled,
        prefixes: prefixes.iter().map(|p| (*p).to_owned()).collect(),
        keep_days,
    };
    Arc::new(move || value.clone())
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

    let m = |rows: &[MinuteAggregate], name: &str| rows.iter().find(|r| r.name == name).cloned();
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
        .unwrap();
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

/// A sink that blocks until released, and keeps what it was given.
struct BlockedSink {
    gate: Mutex<bool>,
    open: Condvar,
    entered: AtomicBool,
    written: Mutex<Vec<Vec<MinuteAggregate>>>,
}

impl BlockedSink {
    fn new() -> Self {
        Self {
            gate: Mutex::new(false),
            open: Condvar::new(),
            entered: AtomicBool::new(false),
            written: Mutex::new(Vec::new()),
        }
    }

    fn release(&self) {
        *self.gate.lock().unwrap() = true;
        self.open.notify_all();
    }
}

impl Sink for BlockedSink {
    fn write(&self, rows: Vec<MinuteAggregate>) -> Result<(), SinkError> {
        self.entered.store(true, Ordering::SeqCst);
        let mut open = self.gate.lock().unwrap();
        while !*open {
            open = self.open.wait(open).unwrap();
        }
        self.written.lock().unwrap().push(rows);
        Ok(())
    }

    fn prune(&self, _cutoff_minute: i64) -> Result<u64, SinkError> {
        Ok(0)
    }
}

fn one_row(minute: i64) -> Vec<MinuteAggregate> {
    vec![MinuteAggregate {
        name: "pipeline.x".to_owned(),
        minute,
        min: Some(1.0),
        max: Some(1.0),
        mean: Some(1.0),
        last: Some(1.0),
        samples: 1,
        unavailable: 0,
    }]
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timeout waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_blocked_writer_drops_the_oldest_minutes_and_counts_them_without_growing() {
    let status = Arc::new(Status::default());
    let queue = Arc::new(MinuteQueue::new(QUEUE_CAPACITY, Arc::clone(&status)));
    let sink = Arc::new(BlockedSink::new());
    let stop = StopToken::default();
    let writer = {
        let (queue, sink, status, stop) = (
            Arc::clone(&queue),
            Arc::clone(&sink),
            Arc::clone(&status),
            stop.clone(),
        );
        let settings = settings(true, &["pipeline."], 30);
        std::thread::spawn(move || {
            run_writer(
                &queue,
                sink.as_ref(),
                &status,
                &settings,
                Schedule::default(),
                &stop,
            );
        })
    };
    // The writer takes the first minute and blocks inside the sink.
    queue.push(one_row(0));
    wait_until("the writer to block", || {
        sink.entered.load(Ordering::SeqCst)
    });
    // 25 more minutes arrive while it is blocked: the queue keeps the newest ten.
    for minute in 1..=25 {
        queue.push(one_row(minute));
        assert!(
            queue.len() <= QUEUE_CAPACITY,
            "the queue never grows beyond its capacity"
        );
    }
    assert_eq!(queue.len(), QUEUE_CAPACITY);
    assert_eq!(status.dropped_minutes.load(Ordering::Relaxed), 15);
    // Released, it writes the one in hand and the ten that wait, oldest first.
    sink.release();
    queue.close();
    writer.join().unwrap();
    let written = sink.written.lock().unwrap();
    let minutes: Vec<i64> = written.iter().map(|rows| rows[0].minute).collect();
    let mut expected = vec![0];
    expected.extend(16..=25);
    assert_eq!(minutes, expected);
    assert_eq!(status.rows_written.load(Ordering::Relaxed), 11);
    assert!(status.write_ms.load(Ordering::Relaxed) != Status::NO_WRITE);
    assert!(queue.is_empty());
}

/// A sink that refuses the first writes, then accepts.
struct FlakySink {
    refusals: AtomicU64,
    written: Mutex<Vec<i64>>,
    pruned: Mutex<Vec<i64>>,
}

impl Sink for FlakySink {
    fn write(&self, rows: Vec<MinuteAggregate>) -> Result<(), SinkError> {
        if self.refusals.load(Ordering::SeqCst) > 0 {
            self.refusals.fetch_sub(1, Ordering::SeqCst);
            return Err(SinkError::Retry);
        }
        self.written.lock().unwrap().push(rows[0].minute);
        Ok(())
    }

    fn prune(&self, cutoff_minute: i64) -> Result<u64, SinkError> {
        self.pruned.lock().unwrap().push(cutoff_minute);
        Ok(0)
    }
}

#[test]
fn a_minute_the_store_refused_is_kept_for_the_next_attempt_and_never_lost_silently() {
    let status = Arc::new(Status::default());
    let queue = MinuteQueue::new(3, Arc::clone(&status));
    // The writer holds a refused minute: it goes back in front when there is room.
    queue.push(one_row(1));
    queue.push(one_row(2));
    // (restore is private to the writer; the behaviour is seen through the writer below.)
    let sink = FlakySink {
        refusals: AtomicU64::new(1),
        written: Mutex::new(Vec::new()),
        pruned: Mutex::new(Vec::new()),
    };
    let stop = StopToken::default();
    let settings = settings(true, &["pipeline."], 30);
    // Stop at once: the retry pause returns, so the refused minute is not written in this run.
    stop.stop();
    queue.close();
    run_writer(
        &queue,
        &sink,
        &status,
        &settings,
        Schedule::default(),
        &stop,
    );
    assert_eq!(status.failed_writes.load(Ordering::Relaxed), 1);
    assert!(sink.written.lock().unwrap().is_empty());
    // Not stopped: the refused minute is retried after the pause and written before the next.
    let stop = StopToken::default();
    let queue = Arc::new(MinuteQueue::new(3, Arc::clone(&status)));
    queue.push(one_row(10));
    queue.push(one_row(11));
    queue.close();
    let sink = Arc::new(FlakySink {
        refusals: AtomicU64::new(1),
        written: Mutex::new(Vec::new()),
        pruned: Mutex::new(Vec::new()),
    });
    let quick = Schedule {
        retry_pause: Duration::from_millis(10),
        ..Schedule::default()
    };
    run_writer(&queue, sink.as_ref(), &status, &settings, quick, &stop);
    assert_eq!(*sink.written.lock().unwrap(), [10, 11]);
    assert_eq!(status.failed_writes.load(Ordering::Relaxed), 2);
    assert_eq!(status.dropped_minutes.load(Ordering::Relaxed), 0);
}

#[test]
fn the_writer_deletes_the_minutes_older_than_keep_days_on_its_schedule() {
    let status = Arc::new(Status::default());
    let queue = Arc::new(MinuteQueue::new(QUEUE_CAPACITY, Arc::clone(&status)));
    let sink = Arc::new(FlakySink {
        refusals: AtomicU64::new(0),
        written: Mutex::new(Vec::new()),
        pruned: Mutex::new(Vec::new()),
    });
    let stop = StopToken::default();
    let before = minute_of(SystemTime::now());
    let handle = {
        let (queue, sink, status, stop) = (
            Arc::clone(&queue),
            Arc::clone(&sink),
            Arc::clone(&status),
            stop.clone(),
        );
        let settings = settings(true, &["pipeline."], 7);
        std::thread::spawn(move || {
            run_writer(
                &queue,
                sink.as_ref(),
                &status,
                &settings,
                Schedule {
                    first_prune: Duration::ZERO,
                    prune_interval: Duration::from_millis(100),
                    ..Schedule::default()
                },
                &stop,
            );
        })
    };
    wait_until("two deletions", || sink.pruned.lock().unwrap().len() >= 2);
    stop.stop();
    handle.join().unwrap();
    let after = minute_of(SystemTime::now());
    for cutoff in sink.pruned.lock().unwrap().iter() {
        let kept = 7 * 24 * 60;
        assert!((before - kept..=after - kept).contains(cutoff), "{cutoff}");
    }
}

#[test]
fn the_recorder_writes_five_minutes_to_the_database_and_the_series_reads_them_back() {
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
    let status = Arc::new(Status::default());
    let queue = Arc::new(MinuteQueue::new(QUEUE_CAPACITY, Arc::clone(&status)));
    let settings = settings(true, &["pipeline.", "reception."], 30);
    let stop = StopToken::default();
    let writer = {
        let (queue, status, stop, settings) = (
            Arc::clone(&queue),
            Arc::clone(&status),
            stop.clone(),
            Arc::clone(&settings),
        );
        let sink = DatabaseSink::new(database.clone());
        std::thread::spawn(move || {
            run_writer(
                &queue,
                &sink,
                &status,
                &settings,
                Schedule::default(),
                &stop,
            );
        })
    };
    let mut recorder = Recorder::new(Arc::clone(&queue), settings);
    // Five minutes at one sample every 10 seconds: the value of the minute m is m * 10 + (0..5).
    for second in (0..300).step_by(10) {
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
    recorder.finish();
    writer.join().unwrap();
    assert_eq!(status.dropped_minutes.load(Ordering::Relaxed), 0);
    assert_eq!(status.rows_written.load(Ordering::Relaxed), 10);
    let rt = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let from = minute_of(at(0));
    let result = rt
        .block_on(quality::query_series(
            &database,
            &[
                "pipeline.frames_decoded".to_owned(),
                "cpu.usage_percent".to_owned(),
            ],
            from,
            from + 5,
            720,
        ))
        .unwrap();
    let frames = &result.series[0].points;
    assert_eq!(frames.len(), 5);
    for (index, point) in frames.iter().enumerate() {
        let base = f64::from(u32::try_from(index).unwrap() * 10);
        assert_eq!(point.minute, from + i64::try_from(index).unwrap());
        assert_eq!(
            (point.min, point.max, point.last),
            (Some(base), Some(base + 5.0), Some(base + 5.0))
        );
        assert_eq!(point.mean, Some(base + 2.5));
        assert_eq!((point.samples, point.unavailable), (6, 0));
    }
    assert!(
        result.series[1].points.is_empty(),
        "the other prefixes are not recorded"
    );
    assert!(database.shutdown(Duration::from_secs(5)));
}

#[test]
fn turning_the_history_off_writes_the_minute_in_progress_and_records_nothing_more() {
    let status = Arc::new(Status::default());
    let queue = Arc::new(MinuteQueue::new(QUEUE_CAPACITY, Arc::clone(&status)));
    let enabled = Arc::new(AtomicBool::new(true));
    let source: SettingsSource = {
        let enabled = Arc::clone(&enabled);
        Arc::new(move || swr_config::QualityHistory {
            enabled: enabled.load(Ordering::SeqCst),
            prefixes: vec!["pipeline.".to_owned()],
            keep_days: 30,
        })
    };
    let mut recorder = Recorder::new(Arc::clone(&queue), source);
    recorder.step(
        &snapshot(0, vec![measurement("pipeline.a", number(1.0), 0)]),
        at(0),
    );
    assert!(queue.is_empty());
    enabled.store(false, Ordering::SeqCst);
    recorder.step(
        &snapshot(10, vec![measurement("pipeline.a", number(2.0), 10)]),
        at(10),
    );
    assert_eq!(
        queue.len(),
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
    assert_eq!(queue.len(), 1);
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
    assert_eq!(queue.len(), 2);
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
