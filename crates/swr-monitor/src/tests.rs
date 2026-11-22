// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the monitor and the sampling service with fake sources. No hardware.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use swr_core::{
    DegradationLevel, DegradationThresholds, Service, ShutdownSignal, StandardState, Treatment,
};

use crate::*;

fn settings(interval_ms: u64) -> MonitorSettings {
    MonitorSettings {
        interval: Duration::from_millis(interval_ms),
        thresholds: DegradationThresholds {
            elevated: 60,
            high: 75,
            critical: 90,
        },
    }
}

/// A source that counts its samples and reports the count as a measurement.
struct Counting {
    id: &'static str,
    name: &'static str,
    group: IntervalGroup,
    samples: Arc<AtomicU64>,
}

impl MeasurementSource for Counting {
    fn id(&self) -> &'static str {
        self.id
    }
    fn group(&self) -> IntervalGroup {
        self.group
    }
    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![MeasurementSpec::new(self.name, "count", true)]
    }
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let count = self.samples.fetch_add(1, Ordering::SeqCst) + 1;
        Ok(vec![Reading::measured(self.name, Value::Integer(count))])
    }
}

fn counting(
    id: &'static str,
    name: &'static str,
    group: IntervalGroup,
) -> (Box<dyn MeasurementSource>, Arc<AtomicU64>) {
    let samples = Arc::new(AtomicU64::new(0));
    let source = Counting {
        id,
        name,
        group,
        samples: Arc::clone(&samples),
    };
    (Box::new(source), samples)
}

/// A source with a scripted behavior.
enum Mode {
    Fail,
    Panic,
    Value(f64),
}

struct Scripted {
    id: &'static str,
    name: &'static str,
    mode: Arc<std::sync::Mutex<Mode>>,
}

impl MeasurementSource for Scripted {
    fn id(&self) -> &'static str {
        self.id
    }
    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }
    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![MeasurementSpec::new(self.name, "percent", true)]
    }
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        match &*self.mode.lock().unwrap() {
            Mode::Fail => Err(SourceFailure::new("the sensor does not answer")),
            Mode::Panic => panic!("bug in the source"),
            Mode::Value(value) => Ok(vec![Reading::calculated(self.name, Value::Number(*value))]),
        }
    }
}

fn scripted(
    id: &'static str,
    name: &'static str,
    mode: Mode,
) -> (Box<dyn MeasurementSource>, Arc<std::sync::Mutex<Mode>>) {
    let mode = Arc::new(std::sync::Mutex::new(mode));
    let source = Scripted {
        id,
        name,
        mode: Arc::clone(&mode),
    };
    (Box::new(source), mode)
}

fn value_of(monitor: &Monitor, name: &str) -> (Option<Value>, Provenance) {
    let snapshot = monitor.snapshot();
    let entry = snapshot
        .measurements
        .iter()
        .find(|m| m.name == name)
        .unwrap();
    (entry.value.clone(), entry.provenance)
}

#[test]
fn the_descriptor_reports_available() {
    let d = descriptor();
    assert_eq!(d.id(), "swr-monitor");
    assert_eq!(d.layer(), 1);
    assert_eq!(d.state(), &StandardState::Available);
}

#[test]
fn a_registered_measurement_is_unavailable_until_it_is_sampled() {
    let monitor = Monitor::new(settings(500));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    assert_eq!(
        value_of(&monitor, "test.count"),
        (None, Provenance::Unavailable)
    );
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        value_of(&monitor, "test.count"),
        (Some(Value::Integer(1)), Provenance::Measured)
    );
}

#[test]
fn a_group_samples_only_its_own_sources() {
    let monitor = Monitor::new(settings(500));
    let (fast, fast_count) = counting("fast", "test.fast", IntervalGroup::Fast);
    let (slow, slow_count) = counting("slow", "test.slow", IntervalGroup::Slow);
    monitor.register(fast).unwrap();
    monitor.register(slow).unwrap();
    monitor.sample_group(IntervalGroup::Slow);
    assert_eq!(fast_count.load(Ordering::SeqCst), 0);
    assert_eq!(slow_count.load(Ordering::SeqCst), 1);
    assert_eq!(
        monitor.groups_in_use(),
        [IntervalGroup::Fast, IntervalGroup::Slow]
    );
}

#[test]
fn bad_and_repeated_names_are_refused() {
    let monitor = Monitor::new(settings(500));
    let (first, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(first).unwrap();
    let (repeated, _) = counting("b", "test.count", IntervalGroup::Fast);
    assert!(matches!(
        monitor.register(repeated),
        Err(MonitorError::InvalidSource("b"))
    ));
    let (bad, _) = counting("c", "Bad Name", IntervalGroup::Fast);
    assert!(monitor.register(bad).is_err());
    assert_eq!(monitor.snapshot().measurements.len(), 1);
}

#[test]
fn a_failing_source_is_isolated_and_reports_unavailable() {
    let monitor = Monitor::new(settings(500));
    let (bad, mode) = scripted("bad", "test.bad", Mode::Fail);
    let (good, _) = counting("good", "test.good", IntervalGroup::Fast);
    monitor.register(bad).unwrap();
    monitor.register(good).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        value_of(&monitor, "test.bad"),
        (None, Provenance::Unavailable)
    );
    assert_eq!(
        value_of(&monitor, "test.good"),
        (Some(Value::Integer(1)), Provenance::Measured)
    );
    let status = monitor.source_status();
    assert_eq!(status[0].failures, 1);
    assert_eq!(
        status[0].last_failure.as_deref(),
        Some("the sensor does not answer")
    );
    assert_eq!(status[1].failures, 0);

    // The source recovers on its own.
    *mode.lock().unwrap() = Mode::Value(12.5);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        value_of(&monitor, "test.bad"),
        (Some(Value::Number(12.5)), Provenance::Calculated)
    );
}

#[test]
fn a_panicking_source_does_not_stop_the_monitor() {
    let monitor = Monitor::new(settings(500));
    let (bad, _) = scripted("bad", "test.bad", Mode::Panic);
    let (good, _) = counting("good", "test.good", IntervalGroup::Fast);
    monitor.register(bad).unwrap();
    monitor.register(good).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        value_of(&monitor, "test.good"),
        (Some(Value::Integer(2)), Provenance::Measured)
    );
    assert_eq!(monitor.source_status()[0].failures, 2);
}

#[test]
fn a_missing_reading_is_unavailable() {
    struct Silent;
    impl MeasurementSource for Silent {
        fn id(&self) -> &'static str {
            "silent"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            vec![MeasurementSpec::new("test.silent", "s", false)]
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok(Vec::new())
        }
    }
    let monitor = Monitor::new(settings(500));
    monitor.register(Box::new(Silent)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        value_of(&monitor, "test.silent"),
        (None, Provenance::Unavailable)
    );
}

#[test]
fn the_history_is_bounded_and_ordered() {
    let monitor = Monitor::new(settings(500));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    let capacity = monitor.settings().history_capacity(IntervalGroup::Fast);
    for _ in 0..capacity + 25 {
        monitor.sample_group(IntervalGroup::Fast);
    }
    let series = monitor.history("test.count").unwrap();
    assert_eq!(series.capacity, capacity);
    assert_eq!(series.points.len(), capacity);
    let values: Vec<_> = series.points.iter().filter_map(|p| p.value).collect();
    assert!(values.windows(2).all(|pair| pair[0] < pair[1]));
    #[allow(clippy::cast_precision_loss)]
    let newest = (capacity + 25) as f64;
    assert_eq!(values.last().copied(), Some(newest));
}

#[test]
fn history_capacity_follows_the_interval_within_limits() {
    // 600 s at 1 s = 600 points; at 500 ms the cap applies; at 60 s the floor applies.
    assert_eq!(settings(1000).history_capacity(IntervalGroup::Fast), 600);
    assert_eq!(
        settings(500).history_capacity(IntervalGroup::Fast),
        MAX_HISTORY_POINTS
    );
    assert_eq!(
        settings(60_000).history_capacity(IntervalGroup::Fast),
        MIN_HISTORY_POINTS
    );
    assert_eq!(settings(1000).history_capacity(IntervalGroup::Slow), 100);
}

#[test]
fn measurements_without_history_have_an_empty_one() {
    let monitor = Monitor::new(settings(500));
    let general = GeneralSource::new(
        GeneralFacts {
            os_name: None,
            os_version: None,
            hardware_model: None,
            architecture: "x86_64",
            version: "0.1.0.7".to_owned(),
        },
        Arc::new(|| "Running".to_owned()),
        GeneralSource::uptime_since_now(),
    );
    monitor.register(Box::new(general)).unwrap();
    monitor.sample_group(IntervalGroup::Slow);
    let series = monitor.history(GENERAL_UPTIME).unwrap();
    assert_eq!(series.capacity, 0);
    assert_eq!(series.points.len(), 0);
    assert!(matches!(
        monitor.history("nothing.here"),
        Err(MonitorError::UnknownMeasurement)
    ));
}

#[test]
fn the_period_follows_the_group_and_the_treatment() {
    let s = settings(1000);
    let secs = |group, treatment| s.period(group, treatment).as_secs();
    assert_eq!(secs(IntervalGroup::Fast, Treatment::Full), 1);
    assert_eq!(secs(IntervalGroup::Slow, Treatment::Full), 6);
    assert_eq!(secs(IntervalGroup::Fast, Treatment::Reduced), 4);
    assert_eq!(secs(IntervalGroup::Fast, Treatment::Minimal), 10);
}

#[test]
fn a_high_cpu_load_lowers_the_sampling_rate() {
    let monitor = Monitor::new(settings(1000));
    assert_eq!(
        monitor.next_period(IntervalGroup::Fast),
        Duration::from_secs(1)
    );
    let (cpu, mode) = scripted("cpu", CPU_LOAD_MEASUREMENT, Mode::Value(30.0));
    monitor.register(cpu).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::Normal
    );

    // High: operational information is reduced.
    *mode.lock().unwrap() = Mode::Value(80.0);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::High
    );
    assert_eq!(
        monitor.next_period(IntervalGroup::Fast),
        Duration::from_secs(4)
    );
    assert_eq!(monitor.snapshot().degradation, DegradationLevel::High);

    // Critical: minimal.
    *mode.lock().unwrap() = Mode::Value(97.0);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.next_period(IntervalGroup::Fast),
        Duration::from_secs(10)
    );

    // The load falls: the rate comes back.
    *mode.lock().unwrap() = Mode::Value(10.0);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.next_period(IntervalGroup::Fast),
        Duration::from_secs(1)
    );
}

#[test]
fn the_processing_load_raises_the_level_and_each_change_is_published() {
    let monitor = Monitor::new(settings(1000));
    let changes = monitor.level_changes(8);
    let (cpu, _) = scripted("cpu", CPU_LOAD_MEASUREMENT, Mode::Value(20.0));
    monitor.register(cpu).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert!(
        changes.try_recv().is_none(),
        "no change at the first normal sample"
    );

    // The device manager reports full processing queues: the load is the highest input.
    let load = monitor.processing_load();
    load.set(Some(100));
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::Critical
    );
    let change = changes.try_recv().unwrap().event;
    assert_eq!(change.from, DegradationLevel::Normal);
    assert_eq!(change.to, DegradationLevel::Critical);
    assert_eq!(change.signal.processing_queue_fill_percent, Some(100));

    // Recovery with hysteresis: just below the threshold the level holds, well below it falls.
    let critical = monitor.settings().thresholds.critical;
    load.set(Some(critical - 1));
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::Critical
    );
    assert!(changes.try_recv().is_none());
    load.set(Some(0));
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::Normal
    );
    assert_eq!(
        changes.try_recv().unwrap().event.to,
        DegradationLevel::Normal
    );
}

#[test]
fn the_processing_load_alone_drives_the_level() {
    let monitor = Monitor::new(settings(1000));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    monitor.processing_load().set(Some(100));
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(
        monitor.degradation_state().current(),
        DegradationLevel::Critical
    );
}

#[test]
fn without_a_cpu_source_the_level_does_not_change() {
    let monitor = Monitor::new(settings(1000));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(monitor.snapshot().degradation, DegradationLevel::Normal);
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .unwrap()
}

#[test]
fn the_service_samples_at_the_interval_of_each_group_and_stops() {
    let runtime = runtime();
    // An interval far longer than the lateness of a loaded machine: a service woken late samples
    // every group that is due at once, and at 20 ms the slow group (120 ms) is due at every wake,
    // so the ratio of the two counts would measure the machine and not the service.
    let monitor = Monitor::new(settings(200));
    let (fast, fast_count) = counting("fast", "test.fast", IntervalGroup::Fast);
    let (slow, slow_count) = counting("slow", "test.slow", IntervalGroup::Slow);
    monitor.register(fast).unwrap();
    monitor.register(slow).unwrap();
    let mut service = MonitorService::new(monitor.clone());
    let shutdown = ShutdownSignal::new();
    {
        let _enter = runtime.enter();
        service.start(shutdown.clone()).unwrap();
    }
    // Run until the slow group has sampled a few times, not for a fixed time: a loaded machine
    // runs the service late.
    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    while slow_count.load(Ordering::SeqCst) < 3 {
        assert!(
            std::time::Instant::now() < deadline,
            "the service never ran"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    shutdown.trigger();
    service.stop();

    let fast = fast_count.load(Ordering::SeqCst);
    let slow = slow_count.load(Ordering::SeqCst);
    // Fast: every 200 ms; slow: every 1.2 s. The first sample is taken at once.
    assert!(fast >= 5, "fast sampled {fast} times");
    assert!(slow >= 2, "slow sampled {slow} times");
    assert!(
        fast > slow * 2,
        "fast {fast} should be well above slow {slow}"
    );

    // After the stop nothing is sampled any more.
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(fast_count.load(Ordering::SeqCst), fast);
}

#[test]
fn the_service_publishes_a_change_for_every_sample() {
    let runtime = runtime();
    let monitor = Monitor::new(settings(20));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    let mut service = MonitorService::new(monitor.clone());
    let shutdown = ShutdownSignal::new();
    {
        let _enter = runtime.enter();
        service.start(shutdown.clone()).unwrap();
    }
    let waiter = monitor.clone();
    let woke = runtime.block_on(async move {
        tokio::time::timeout(Duration::from_secs(5), waiter.changed())
            .await
            .is_ok()
    });
    shutdown.trigger();
    service.stop();
    assert!(woke);
    assert!(monitor.snapshot().sequence >= 1);
}

#[test]
fn starting_twice_or_outside_the_runtime_fails() {
    let monitor = Monitor::new(settings(20));
    let mut service = MonitorService::new(monitor.clone());
    assert!(service.start(ShutdownSignal::new()).is_err());

    let runtime = runtime();
    let mut service = MonitorService::new(monitor);
    let enter = runtime.enter();
    let shutdown = ShutdownSignal::new();
    service.start(shutdown.clone()).unwrap();
    assert!(service.start(shutdown.clone()).is_err());
    drop(enter);
    shutdown.trigger();
    service.stop();
}

#[test]
fn memory_does_not_depend_on_the_number_of_samples() {
    let monitor = Monitor::new(settings(500));
    let (source, _) = counting("a", "test.count", IntervalGroup::Fast);
    monitor.register(source).unwrap();
    for _ in 0..5_000 {
        monitor.sample_group(IntervalGroup::Fast);
    }
    let series = monitor.history("test.count").unwrap();
    assert_eq!(series.points.len(), series.capacity);
    assert_eq!(monitor.snapshot().measurements.len(), 1);
}

#[test]
fn the_registry_is_limited() {
    struct Many(usize);
    impl MeasurementSource for Many {
        fn id(&self) -> &'static str {
            "many"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            const NAMES: [&str; 3] = ["many.a", "many.b", "many.c"];
            NAMES
                .iter()
                .take(self.0)
                .map(|name| MeasurementSpec::new(name, "s", false))
                .collect()
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok(Vec::new())
        }
    }
    let monitor = Monitor::new(settings(500));
    assert!(monitor.register(Box::new(Many(0))).is_err());
    assert!(monitor.register(Box::new(Many(3))).is_ok());
}

#[test]
fn memory_pressure_also_lowers_the_sampling_rate() {
    let monitor = Monitor::new(settings(1000));
    let (memory, mode) = scripted("memory", MEMORY_LOAD_MEASUREMENT, Mode::Value(40.0));
    monitor.register(memory).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(monitor.snapshot().degradation, DegradationLevel::Normal);
    *mode.lock().unwrap() = Mode::Value(95.0);
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(monitor.snapshot().degradation, DegradationLevel::Critical);
    assert_eq!(
        monitor.next_period(IntervalGroup::Fast),
        Duration::from_secs(10)
    );
}

#[test]
fn the_load_is_the_highest_of_cpu_and_memory() {
    struct Both;
    impl MeasurementSource for Both {
        fn id(&self) -> &'static str {
            "both"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            vec![
                MeasurementSpec::new(CPU_LOAD_MEASUREMENT, "percent", false),
                MeasurementSpec::new(MEMORY_LOAD_MEASUREMENT, "percent", false),
            ]
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok(vec![
                Reading::calculated(CPU_LOAD_MEASUREMENT, Value::Number(20.0)),
                Reading::calculated(MEMORY_LOAD_MEASUREMENT, Value::Number(80.0)),
            ])
        }
    }
    let monitor = Monitor::new(settings(1000));
    monitor.register(Box::new(Both)).unwrap();
    monitor.sample_group(IntervalGroup::Fast);
    assert_eq!(monitor.snapshot().degradation, DegradationLevel::High);
}

#[test]
fn thresholds_reach_the_snapshot_and_the_error_is_never_below_the_warning() {
    struct Limited;
    impl MeasurementSource for Limited {
        fn id(&self) -> &'static str {
            "limited"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            vec![
                MeasurementSpec::new("test.a", "percent", false).with_thresholds(80.0, 95.0),
                MeasurementSpec::new("test.b", "percent", false).with_thresholds(90.0, 60.0),
                MeasurementSpec::new("test.c", "percent", false),
            ]
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok(Vec::new())
        }
    }
    let monitor = Monitor::new(settings(1000));
    monitor.register(Box::new(Limited)).unwrap();
    let measurements = monitor.snapshot().measurements;
    let pair = |i: usize| measurements[i].thresholds.map(|t| (t.warning, t.error));
    assert_eq!(pair(0), Some((80.0, 95.0)));
    assert_eq!(pair(1), Some((90.0, 90.0)));
    assert_eq!(pair(2), None);
}
