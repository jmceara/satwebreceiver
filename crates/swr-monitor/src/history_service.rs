// SPDX-License-Identifier: GPL-3.0-or-later

//! The metrics history service (task 406, ADR-044 decision 5): samples the monitor every 5
//! seconds into the in-memory store, writes it to the data tree only after the configured
//! interval and at an orderly shutdown, and restores it at start. Memory first: nothing reaches
//! the SD card in between.
//!
//! Sampling reads the monitor's latest values in the blocking pool; reception never waits for it.
//! Time comes from an injected clock, so the tests need no sleep.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use swr_core::{Service, ServiceError, ShutdownSignal};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::monitor::Monitor;
use crate::segment::{self, RestoreReport};
use crate::series::{
    FINE_STEP, HistoryAnswer, MAX_SERIES, MetricsStore, Query, Sample, SampleMeta, SeriesInfo,
    StoreStats,
};

/// Default minutes between two writes to the disk.
pub const DEFAULT_FLUSH_MINUTES: u32 = 10;
/// Fewest minutes between two writes.
pub const MIN_FLUSH_MINUTES: u32 = 5;
/// Most minutes between two writes.
pub const MAX_FLUSH_MINUTES: u32 = 1_440;
/// Default days kept, and the most.
pub const MAX_KEEP_DAYS: u32 = 7;

/// Units of measurements that are not quantities (texts, names, states, identifiers): never a
/// series.
const NON_NUMERIC_UNITS: [&str; 6] = ["text", "name", "state", "version", "result", "id"];

/// The settings of the history (`monitoring.metricsHistory`), read again at every tick, so a
/// change applies at once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsSettings {
    /// Whether the history is recorded.
    pub enabled: bool,
    /// Time between two writes to the disk.
    pub flush_interval: Duration,
    /// Days kept, 1 to 7.
    pub keep_days: u32,
    /// The measurements chosen by the administrator: names, or prefixes that end with a point.
    /// `None` keeps the first [`MAX_SERIES`] to appear.
    pub series: Option<Arc<[String]>>,
}

/// Whether `choice` (a name, or a prefix that ends with a point) selects the measurement `name`.
fn selects(choice: &str, name: &str) -> bool {
    choice == name || (choice.ends_with('.') && name.starts_with(choice))
}

/// Why a measurement has no series.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOutReason {
    /// The store has no place left.
    Cap,
    /// The administrator chose others.
    NotSelected,
}

impl LeftOutReason {
    /// Stable name used in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Cap => "cap",
            Self::NotSelected => "notSelected",
        }
    }
}

/// A numeric measurement that is not recorded in the history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LeftOut {
    /// The measurement name.
    pub name: &'static str,
    /// Its unit.
    pub unit: &'static str,
    /// Why it is left out.
    pub reason: LeftOutReason,
}

/// Told when the set of the measurements left out changes, never at each sample.
pub type LeftOutObserver = Arc<dyn Fn(&[LeftOut]) + Send + Sync>;

impl MetricsSettings {
    /// The settings of the document values, with the bounds applied.
    #[must_use]
    pub fn new(enabled: bool, flush_minutes: u32, keep_days: u32) -> Self {
        Self {
            enabled,
            flush_interval: Duration::from_secs(
                u64::from(flush_minutes.clamp(MIN_FLUSH_MINUTES, MAX_FLUSH_MINUTES)) * 60,
            ),
            keep_days: keep_days.clamp(1, MAX_KEEP_DAYS),
            series: None,
        }
    }

    /// The same with the measurements chosen by the administrator.
    #[must_use]
    pub fn with_series(mut self, series: Option<Vec<String>>) -> Self {
        self.series = series.map(Into::into);
        self
    }
}

impl Default for MetricsSettings {
    fn default() -> Self {
        Self::new(true, DEFAULT_FLUSH_MINUTES, MAX_KEEP_DAYS)
    }
}

/// Where the settings come from.
pub type SettingsSource = Arc<dyn Fn() -> MetricsSettings + Send + Sync>;
/// The clock, in Unix seconds.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

/// The system clock.
#[must_use]
pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    })
}

/// What the writes to the disk did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlushStatus {
    /// When the last write was tried, Unix seconds.
    pub last_attempt: Option<u64>,
    /// When the last write succeeded.
    pub last_success: Option<u64>,
    /// Bytes of the last successful write.
    pub last_bytes: u64,
    /// Bytes written since the start.
    pub total_bytes: u64,
    /// Writes that succeeded with data.
    pub flushes: u64,
    /// Writes that failed.
    pub failures: u64,
    /// The last error, without any path.
    pub last_error: Option<String>,
    /// What the restore at start found.
    pub restore: RestoreReport,
}

/// A summary for the API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricsInfo {
    /// The settings in effect.
    pub settings: MetricsSettings,
    /// When the store started, Unix seconds.
    pub started_at: u64,
    /// Counters of the store.
    pub stats: StoreStats,
    /// Writes to the disk.
    pub flush: FlushStatus,
}

struct Inner {
    store: Mutex<MetricsStore>,
    status: Mutex<FlushStatus>,
    settings: SettingsSource,
    clock: Clock,
    dir: PathBuf,
    left_out: Mutex<Vec<LeftOut>>,
    observer: Option<LeftOutObserver>,
}

/// The history handle: cheap to clone, every clone is the same history.
#[derive(Clone)]
pub struct MetricsHistory {
    inner: Arc<Inner>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a measurement becomes a series: a quantity, and not one of the per-core figures.
fn is_series(name: &str, unit: &str) -> bool {
    let per_core = name.starts_with("cpu.core") && name.ends_with("_percent");
    !NON_NUMERIC_UNITS.contains(&unit) && !per_core
}

impl MetricsHistory {
    /// A history that keeps its segments in `dir` (`<data>/metrics`). Nothing is read or written
    /// until [`Self::restore`] and the first tick.
    #[must_use]
    pub fn new(dir: PathBuf, settings: SettingsSource, clock: Clock) -> Self {
        Self::build(dir, settings, clock, None)
    }

    /// The same, telling `observer` which measurements are left out each time the set changes.
    #[must_use]
    pub fn with_observer(
        dir: PathBuf,
        settings: SettingsSource,
        clock: Clock,
        observer: LeftOutObserver,
    ) -> Self {
        Self::build(dir, settings, clock, Some(observer))
    }

    fn build(
        dir: PathBuf,
        settings: SettingsSource,
        clock: Clock,
        observer: Option<LeftOutObserver>,
    ) -> Self {
        let now = clock();
        Self {
            inner: Arc::new(Inner {
                store: Mutex::new(MetricsStore::new(now)),
                status: Mutex::new(FlushStatus::default()),
                settings,
                clock,
                dir,
                left_out: Mutex::new(Vec::new()),
                observer,
            }),
        }
    }

    /// The settings in effect.
    #[must_use]
    pub fn settings(&self) -> MetricsSettings {
        (self.inner.settings)()
    }

    /// The current time, Unix seconds.
    #[must_use]
    pub fn now(&self) -> u64 {
        (self.inner.clock)()
    }

    /// Reads the segments into the store and deletes the expired ones. A missing or damaged file
    /// is an empty history, never a failure. Blocks on the file system.
    #[must_use]
    pub fn restore(&self) -> RestoreReport {
        let now = self.now();
        let keep = self.settings().keep_days;
        let report = {
            let mut store = lock(&self.inner.store);
            segment::restore(&mut store, &self.inner.dir, now, keep)
        };
        segment::delete_expired(&self.inner.dir, now, keep);
        lock(&self.inner.status).restore = report;
        report
    }

    /// One sampling moment at `now`: reads the monitor into the store and, when the interval
    /// since the last write has passed, writes. Does nothing while disabled.
    pub fn tick(&self, monitor: &Monitor, now: u64) {
        let settings = self.settings();
        if !settings.enabled {
            return;
        }
        let mut readings = Vec::with_capacity(MAX_SERIES + 16);
        monitor.visit_numeric(|spec, value, provenance| {
            if is_series(spec.name, spec.unit) {
                readings.push((*spec, value, provenance));
            }
        });
        // The measurements declared with a history come first: when more than `MAX_SERIES` exist,
        // the ones the charts need are kept (the order of registration decides within each
        // group, and the sort is stable).
        readings.sort_by_key(|(spec, _, _)| !spec.history);
        // With a choice of the administrator only the chosen ones are recorded; what the others
        // already have stays until it ages out or a chosen one needs the place.
        let selected = |name: &str| {
            settings
                .series
                .as_ref()
                .is_none_or(|choices| choices.iter().any(|choice| selects(choice, name)))
        };
        let known: Vec<(&'static str, &'static str)> = readings
            .iter()
            .map(|(spec, _, _)| (spec.name, spec.unit))
            .collect();
        readings.retain(|(spec, _, _)| selected(spec.name));
        let wanted: Vec<&str> = readings
            .iter()
            .filter(|(spec, _, _)| spec.history || settings.series.is_some())
            .map(|(spec, _, _)| spec.name)
            .take(MAX_SERIES)
            .collect();
        let mut store = lock(&self.inner.store);
        store.make_room(&wanted);
        store.record(
            now,
            readings.iter().map(|(spec, value, provenance)| Sample {
                name: spec.name,
                meta: SampleMeta {
                    unit: spec.unit,
                    kind: spec.kind,
                    provenance: *provenance,
                    thresholds: spec.thresholds,
                },
                value: *value,
            }),
        );
        let started = store.started_at();
        let left_out: Vec<LeftOut> = known
            .into_iter()
            .filter_map(|(name, unit)| {
                let reason = if !selected(name) {
                    LeftOutReason::NotSelected
                } else if !store.has(name) {
                    LeftOutReason::Cap
                } else {
                    return None;
                };
                Some(LeftOut { name, unit, reason })
            })
            .collect();
        drop(store);
        self.note_left_out(&left_out);
        let since = lock(&self.inner.status).last_attempt.unwrap_or(started);
        if now.saturating_sub(since) >= settings.flush_interval.as_secs() {
            self.flush(now, false);
        }
    }

    fn note_left_out(&self, now: &[LeftOut]) {
        {
            let mut known = lock(&self.inner.left_out);
            if known.as_slice() == now {
                return;
            }
            now.clone_into(&mut known);
        }
        if let Some(observer) = &self.inner.observer {
            observer(now);
        }
    }

    /// The numeric measurements that are not recorded, with the reason.
    #[must_use]
    pub fn left_out(&self) -> Vec<LeftOut> {
        lock(&self.inner.left_out).clone()
    }

    /// Writes what is closed and not written yet. With `closing`, the open steps are closed as
    /// they are first (an orderly shutdown loses nothing); [`Self::info`] says how the write went.
    pub fn flush(&self, now: u64, closing: bool) {
        let keep = self.settings().keep_days;
        let batch = {
            let mut store = lock(&self.inner.store);
            if closing {
                store.finish_open_steps();
                store.plan_flush(now / 60, now / 300)
            } else {
                store.plan_flush((now / 60).saturating_sub(1), (now / 300).saturating_sub(1))
            }
        };
        lock(&self.inner.status).last_attempt = Some(now);
        let Some(batch) = batch else {
            return;
        };
        let written = segment::write_batch(&self.inner.dir, &batch);
        if written.is_ok() {
            lock(&self.inner.store).commit_flush(&batch);
        }
        {
            let mut status = lock(&self.inner.status);
            match &written {
                Ok(()) => {
                    let bytes = batch.bytes() as u64;
                    status.last_success = Some(now);
                    status.last_bytes = bytes;
                    status.total_bytes += bytes;
                    status.flushes += 1;
                    status.last_error = None;
                }
                Err(error) => {
                    // The points stay in the rings; the next interval tries again.
                    status.failures += 1;
                    status.last_error = Some(error.kind().to_string());
                }
            }
        }
        if written.is_ok() {
            segment::delete_expired(&self.inner.dir, now, keep);
        }
    }

    /// The series that have been sampled.
    #[must_use]
    pub fn series(&self) -> Vec<SeriesInfo> {
        lock(&self.inner.store).list()
    }

    /// The history of some series.
    #[must_use]
    pub fn query(&self, query: &Query<'_>) -> HistoryAnswer {
        let keep = self.settings().keep_days;
        lock(&self.inner.store).query(self.now(), keep, query)
    }

    /// Settings, counters and the state of the writes.
    #[must_use]
    pub fn info(&self) -> MetricsInfo {
        let flush = lock(&self.inner.status).clone();
        let store = lock(&self.inner.store);
        MetricsInfo {
            settings: self.settings(),
            started_at: store.started_at(),
            stats: store.stats(),
            flush,
        }
    }

    /// Names of the measurements that did not fit in the store.
    #[must_use]
    pub fn dropped_names(&self) -> Vec<String> {
        lock(&self.inner.store).dropped_names().to_vec()
    }

    /// Bytes of the rings.
    #[must_use]
    pub fn ring_bytes(&self) -> usize {
        lock(&self.inner.store).ring_bytes()
    }
}

/// The service that drives a [`MetricsHistory`].
pub struct MetricsHistoryService {
    history: MetricsHistory,
    monitor: Monitor,
    /// Time between two ticks; `None` aligns them to the 5-second steps of the wall clock.
    pace: Option<Duration>,
    running: Option<Running>,
}

struct Running {
    runtime: Handle,
    task: JoinHandle<()>,
}

impl MetricsHistoryService {
    /// A service sampling `monitor` into `history`.
    #[must_use]
    pub fn new(history: MetricsHistory, monitor: Monitor) -> Self {
        Self {
            history,
            monitor,
            pace: None,
            running: None,
        }
    }

    /// The same service ticking every `pace` instead of at the 5-second steps of the clock (for
    /// the tests, which also inject the clock).
    #[must_use]
    pub fn with_pace(mut self, pace: Duration) -> Self {
        self.pace = Some(pace);
        self
    }
}

impl Service for MetricsHistoryService {
    fn name(&self) -> &'static str {
        "swr-metrics-history"
    }

    /// Must run inside the asynchronous runtime.
    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.running.is_some() {
            return Err(ServiceError::new("the metrics history is already started"));
        }
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the metrics history must start inside the runtime"))?;
        let task = runtime.spawn(run(
            self.history.clone(),
            self.monitor.clone(),
            self.pace,
            shutdown,
        ));
        self.running = Some(Running { runtime, task });
        Ok(())
    }

    /// Must not run on a runtime thread, as the composition root guarantees. Returns after the
    /// final write.
    fn stop(&mut self) {
        if let Some(Running { runtime, task }) = self.running.take() {
            runtime.block_on(async {
                let _ = task.await;
            });
        }
    }
}

/// Milliseconds to the next multiple of the fine step, plus a few to sit inside the step.
fn until_next_step() -> Duration {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let step = u128::from(FINE_STEP) * 1_000;
    let wait = step - millis % step + 20;
    Duration::from_millis(u64::try_from(wait).unwrap_or(5_000))
}

async fn run(
    history: MetricsHistory,
    monitor: Monitor,
    pace: Option<Duration>,
    shutdown: ShutdownSignal,
) {
    let restoring = history.clone();
    if tokio::task::spawn_blocking(move || restoring.restore())
        .await
        .is_err()
    {
        return;
    }
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => break,
            () = tokio::time::sleep(pace.unwrap_or_else(until_next_step)) => {}
        }
        let ticking = history.clone();
        let sampled = monitor.clone();
        // File and lock work: the blocking pool, never a worker.
        let tick = tokio::task::spawn_blocking(move || {
            let now = ticking.now();
            ticking.tick(&sampled, now);
        });
        if tick.await.is_err() {
            return;
        }
    }
    if history.settings().enabled {
        let closing = history.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let now = closing.now();
            closing.flush(now, true);
        })
        .await;
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::duration_suboptimal_units)]
mod tests {
    use super::*;
    use crate::MonitorSettings;
    use crate::series::MetricsStore;
    use crate::source::{
        IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
    };
    use std::sync::atomic::{AtomicU64, Ordering};
    use swr_core::{OsFamily, Platform, PlatformDescription, PlatformInfo, ProfileOverrides};

    const START: u64 = 20_000 * 86_400 + 3_600;

    struct Fixed;

    impl MeasurementSource for Fixed {
        fn id(&self) -> &'static str {
            "fixed"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            vec![
                MeasurementSpec::new("test.level", "percent", true),
                MeasurementSpec::new("test.count", "packets", false).counter(),
                MeasurementSpec::new("test.label", "text", false),
                MeasurementSpec::new("cpu.core0_percent", "percent", true),
            ]
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok(vec![
                Reading::measured("test.level", Value::Number(40.0)),
                Reading::measured("test.count", Value::Integer(7)),
                Reading::measured("test.label", Value::Text("x".into())),
                Reading::measured("cpu.core0_percent", Value::Number(1.0)),
            ])
        }
    }

    fn monitor() -> Monitor {
        let platform = Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        );
        let monitor = Monitor::new(MonitorSettings::from_profile(platform.profile()));
        monitor.register(Box::new(Fixed)).unwrap();
        monitor.sample_group(IntervalGroup::Fast);
        monitor
    }

    #[test]
    fn a_choice_takes_the_places_first_and_the_rest_is_reported_once() {
        let dir = tempfile::tempdir().unwrap();
        let choice: Arc<Mutex<Option<Vec<String>>>> = Arc::default();
        let told: Arc<Mutex<Vec<Vec<LeftOut>>>> = Arc::default();
        let (reader, teller) = (Arc::clone(&choice), Arc::clone(&told));
        let history = MetricsHistory::with_observer(
            dir.path().join("metrics"),
            Arc::new(move || MetricsSettings::default().with_series(lock(&reader).clone())),
            Arc::new(|| START),
            Arc::new(move |names| lock(&teller).push(names.to_vec())),
        );
        let monitor = monitor();
        monitor.register(Box::new(Many)).unwrap();
        monitor.sample_group(IntervalGroup::Fast);
        // Automatic: the cap leaves 26 of the 122 out, told once however many samples follow.
        for step in 0..5 {
            history.tick(&monitor, START + step * 5);
        }
        assert_eq!(lock(&told).len(), 1);
        let out = history.left_out();
        assert_eq!(out.len(), 122 - MAX_SERIES);
        assert!(out.iter().all(|l| l.reason == LeftOutReason::Cap));
        assert!(out.iter().any(|l| l.name == "many.m059" && l.unit == "u"));

        // A choice at run time: one that was out, by name, and a prefix.
        *lock(&choice) = Some(vec![
            "many.m059".into(),
            "test.".into(),
            "later.name".into(),
        ]);
        history.tick(&monitor, START + 30);
        history.tick(&monitor, START + 35);
        assert_eq!(lock(&told).len(), 2);
        let out = history.left_out();
        assert_eq!(out.len(), 122 - 3);
        assert!(out.iter().all(|l| l.reason == LeftOutReason::NotSelected));
        assert!(
            out.iter()
                .all(|l| l.name != "many.m059" && !l.name.starts_with("test."))
        );
        // What is no longer chosen keeps its points; the memory never grows.
        let names: Vec<String> = history.series().into_iter().map(|s| s.name).collect();
        assert!(names.contains(&"many.m119".to_owned()));
        assert_eq!(
            history.ring_bytes(),
            MAX_SERIES * crate::series::SERIES_BYTES
        );
        let latest = |name: &str| {
            history
                .query(&Query {
                    names: &[name],
                    from: START,
                    to: START + 60,
                    max_points: 720,
                    compare: false,
                })
                .series[0]
                .latest
                .map(|l| l.time)
        };
        assert_eq!(latest("many.m119"), Some(START + 20));
        assert_eq!(latest("many.m059"), Some(START + 35));

        // A prefix that selects more than the store holds: the cap decides again.
        *lock(&choice) = Some(vec!["many.".into()]);
        history.tick(&monitor, START + 40);
        let out = history.left_out();
        assert_eq!(
            out.iter()
                .filter(|l| l.reason == LeftOutReason::Cap)
                .count(),
            120 - MAX_SERIES
        );
        assert_eq!(
            out.iter()
                .filter(|l| l.reason == LeftOutReason::NotSelected)
                .count(),
            2
        );
        assert_eq!(
            history.ring_bytes(),
            MAX_SERIES * crate::series::SERIES_BYTES
        );
        // Without a choice again the station decides, as before.
        *lock(&choice) = None;
        history.tick(&monitor, START + 45);
        assert!(
            history
                .left_out()
                .iter()
                .all(|l| l.reason == LeftOutReason::Cap)
        );
    }

    fn history(
        dir: &std::path::Path,
        settings: MetricsSettings,
        clock: Arc<AtomicU64>,
    ) -> MetricsHistory {
        MetricsHistory::new(
            dir.to_path_buf(),
            Arc::new(move || settings.clone()),
            Arc::new(move || clock.load(Ordering::SeqCst)),
        )
    }

    fn files(dir: &std::path::Path) -> usize {
        std::fs::read_dir(dir).map_or(0, Iterator::count)
    }

    #[test]
    fn only_quantities_become_series_and_not_the_per_core_ones() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(
            &dir.path().join("metrics"),
            MetricsSettings::default(),
            clock,
        );
        history.tick(&monitor(), START);
        let names: Vec<_> = history.series().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["test.level", "test.count"]);
        let kinds: Vec<_> = history
            .series()
            .into_iter()
            .map(|s| s.meta.kind.name())
            .collect();
        assert_eq!(kinds, ["gauge", "counter"]);
    }

    /// 60 measurements without a history declared first, then 60 with one.
    struct Many;

    impl MeasurementSource for Many {
        fn id(&self) -> &'static str {
            "many"
        }
        fn group(&self) -> IntervalGroup {
            IntervalGroup::Fast
        }
        fn specs(&self) -> Vec<MeasurementSpec> {
            (0..120)
                .map(|i| {
                    let name: &'static str = Box::leak(format!("many.m{i:03}").into_boxed_str());
                    MeasurementSpec::new(name, "u", i >= 60)
                })
                .collect()
        }
        fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
            Ok((0..120)
                .map(|i| {
                    let name: &'static str = Box::leak(format!("many.m{i:03}").into_boxed_str());
                    Reading::measured(name, Value::Number(1.0))
                })
                .collect())
        }
    }

    #[test]
    fn when_more_measurements_exist_than_fit_the_ones_with_a_history_are_kept_first() {
        let dir = tempfile::tempdir().unwrap();
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(
            &dir.path().join("metrics"),
            MetricsSettings::default(),
            clock,
        );
        let monitor = monitor();
        monitor.register(Box::new(Many)).unwrap();
        monitor.sample_group(IntervalGroup::Fast);
        history.tick(&monitor, START);
        let names: Vec<String> = history.series().into_iter().map(|s| s.name).collect();
        assert_eq!(names.len(), MAX_SERIES);
        assert!(names.contains(&"many.m119".to_owned()));
        assert!(names.contains(&"many.m060".to_owned()));
        assert!(names.contains(&"test.level".to_owned()));
        // Of the 60 without a history only the earliest fit.
        assert!(names.contains(&"many.m000".to_owned()));
        assert!(!names.contains(&"many.m059".to_owned()));
        assert_eq!(history.dropped_names().len(), 122 - MAX_SERIES);
    }

    #[test]
    fn nothing_is_written_before_the_interval_and_then_once() {
        let dir = tempfile::tempdir().unwrap();
        let metrics = dir.path().join("metrics");
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(
            &metrics,
            MetricsSettings::new(true, 10, 7),
            Arc::clone(&clock),
        );
        let monitor = monitor();
        // 9 minutes 55 seconds of ticks every 5 seconds: the SD card is untouched.
        let mut now = START;
        while now < START + 595 {
            history.tick(&monitor, now);
            now += 5;
        }
        assert_eq!(files(&metrics), 0, "memory first");
        assert!(!metrics.exists());
        // The tick that reaches the interval writes.
        history.tick(&monitor, START + 600);
        assert_eq!(files(&metrics), 1);
        let info = history.info();
        assert_eq!(info.flush.flushes, 1);
        assert!(info.flush.last_bytes > 0);
        // And not again before the next interval.
        let before = std::fs::metadata(metrics.join(first_name(&metrics)))
            .unwrap()
            .len();
        let mut now = START + 605;
        while now < START + 1_195 {
            history.tick(&monitor, now);
            now += 5;
        }
        let after = std::fs::metadata(metrics.join(first_name(&metrics)))
            .unwrap()
            .len();
        assert_eq!(before, after);
        history.tick(&monitor, START + 1_200);
        let grown = std::fs::metadata(metrics.join(first_name(&metrics)))
            .unwrap()
            .len();
        assert!(grown > after);
        assert_eq!(history.info().flush.flushes, 2);
    }

    fn first_name(dir: &std::path::Path) -> String {
        std::fs::read_dir(dir)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .file_name()
            .into_string()
            .unwrap()
    }

    #[test]
    fn an_orderly_shutdown_writes_the_open_steps_and_a_restart_restores_them() {
        let dir = tempfile::tempdir().unwrap();
        let metrics = dir.path().join("metrics");
        let clock = Arc::new(AtomicU64::new(START));
        let first = history(&metrics, MetricsSettings::default(), Arc::clone(&clock));
        let monitor = monitor();
        let mut now = START;
        while now < START + 190 {
            first.tick(&monitor, now);
            now += 5;
        }
        assert_eq!(files(&metrics), 0);
        first.flush(START + 190, true);
        assert_eq!(files(&metrics), 1);

        clock.store(START + 400, Ordering::SeqCst);
        let second = history(&metrics, MetricsSettings::default(), Arc::clone(&clock));
        let report = second.restore();
        assert_eq!(report.frames, 1);
        // The first tick after the start describes the series again.
        second.tick(&monitor, START + 400);
        let asked = second.query(&Query {
            names: &["test.level"],
            from: START,
            to: START + 300,
            max_points: 720,
            compare: false,
        });
        let present = asked.series[0]
            .points
            .iter()
            .filter(|p| p.stats.is_some())
            .count();
        assert!(present >= 3, "{present}");
        // The time off is a gap, not zeros.
        assert!(
            asked.series[0]
                .points
                .iter()
                .all(|p| p.stats.is_none_or(|s| s.mean > 0.0))
        );
    }

    #[test]
    fn a_failing_write_keeps_the_points_and_tries_at_the_next_interval() {
        let dir = tempfile::tempdir().unwrap();
        // The metrics directory is a file: creating it fails.
        let blocked = dir.path().join("metrics");
        std::fs::write(&blocked, b"not a directory").unwrap();
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(&blocked, MetricsSettings::new(true, 5, 7), clock);
        let monitor = monitor();
        let mut now = START;
        while now <= START + 300 {
            history.tick(&monitor, now);
            now += 5;
        }
        let info = history.info();
        assert_eq!(info.flush.failures, 1);
        assert_eq!(info.flush.flushes, 0);
        assert!(info.flush.last_error.is_some());
        // Still in RAM.
        assert_eq!(history.series().len(), 2);
        // The directory becomes usable: the next interval writes everything that was pending.
        std::fs::remove_file(&blocked).unwrap();
        while now <= START + 600 {
            history.tick(&monitor, now);
            now += 5;
        }
        assert_eq!(history.info().flush.flushes, 1);
        assert_eq!(files(&blocked), 1);
    }

    #[test]
    fn disabled_records_and_writes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let metrics = dir.path().join("metrics");
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(&metrics, MetricsSettings::new(false, 5, 7), clock);
        let monitor = monitor();
        for step in 0..200 {
            history.tick(&monitor, START + step * 5);
        }
        assert!(history.series().is_empty());
        assert!(!metrics.exists());
    }

    #[test]
    fn the_service_samples_and_writes_what_is_left_when_it_stops() {
        let dir = tempfile::tempdir().unwrap();
        let metrics = dir.path().join("metrics");
        // Every reading of the clock is 5 seconds later than the last: no real time matters.
        let seconds = Arc::new(AtomicU64::new(START));
        let reader = Arc::clone(&seconds);
        // A day between two writes: only the stop can write.
        let history = MetricsHistory::new(
            metrics.clone(),
            Arc::new(|| MetricsSettings::new(true, 1_440, 7)),
            Arc::new(move || reader.fetch_add(5, Ordering::SeqCst)),
        );
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let mut service = MetricsHistoryService::new(history.clone(), monitor())
            .with_pace(Duration::from_millis(2));
        let shutdown = ShutdownSignal::new();
        {
            let _enter = runtime.enter();
            service.start(shutdown.clone()).unwrap();
        }
        // Run until enough moments passed for a few closed minutes, not for a fixed time.
        let deadline = std::time::Instant::now() + Duration::from_secs(60);
        while seconds.load(Ordering::SeqCst) < START + 400 {
            assert!(
                std::time::Instant::now() < deadline,
                "the service never ran"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(files(&metrics), 0, "memory first: nothing before the stop");
        shutdown.trigger();
        service.stop();
        assert_eq!(files(&metrics), 1, "the stop writes what is in memory");
        assert_eq!(history.info().flush.flushes, 1);
        let mut restored = MetricsStore::new(START + 10_000);
        let report = crate::segment::restore(&mut restored, &metrics, START + 10_000, 7);
        assert_eq!(report.frames, 1);
        assert!(
            !restored
                .cells(crate::series::Tier::Minute, START / 60, START / 60 + 6)
                .is_empty()
        );
    }

    #[test]
    fn settings_are_bounded() {
        let settings = MetricsSettings::new(true, 1, 99);
        assert_eq!(settings.flush_interval, Duration::from_secs(300));
        assert_eq!(settings.keep_days, 7);
        assert_eq!(
            MetricsSettings::new(true, 5_000, 0).flush_interval,
            Duration::from_secs(86_400)
        );
        assert_eq!(MetricsSettings::new(true, 5, 0).keep_days, 1);
        assert_eq!(
            MetricsSettings::default().flush_interval,
            Duration::from_secs(600)
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_files_are_private_to_the_station() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let metrics = dir.path().join("metrics");
        let clock = Arc::new(AtomicU64::new(START));
        let history = history(&metrics, MetricsSettings::new(true, 5, 7), clock);
        let monitor = monitor();
        for step in 0..=60 {
            history.tick(&monitor, START + step * 5);
        }
        let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        // The process umask can only remove bits.
        assert_eq!(mode(&metrics) & !0o750, 0);
        assert_eq!(mode(&metrics.join(first_name(&metrics))) & !0o640, 0);
    }
}
