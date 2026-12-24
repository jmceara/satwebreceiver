// SPDX-License-Identifier: GPL-3.0-or-later

//! The monitor: the registration point of the sources, the latest value of every measurement and
//! its bounded history. Cheap to clone; every clone is the same monitor.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{
    DegradationChanged, DegradationController, DegradationLevel, DegradationState,
    DegradationThresholds, EventBus, LoadInput, LoadSignal, Parameter, PerformanceProfile,
    Priority, Subscription, Treatment,
};
use tokio::sync::Notify;

use crate::error::MonitorError;
use crate::history::{History, HistoryPoint};
use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Provenance, Reading, Thresholds, Value,
    is_valid_name,
};

/// Name of the measurement the degradation level is derived from (task 032 provides it). While no
/// source provides it, the monitor does not change the level.
pub const CPU_LOAD_MEASUREMENT: &str = "cpu.usage_percent";
/// Name of the measurement of memory in use, percent of the total, the second input of the load
/// signal (task 032 provides it).
pub const MEMORY_LOAD_MEASUREMENT: &str = "memory.used_percent";

/// How much time the history of a measurement covers.
pub const HISTORY_WINDOW: Duration = Duration::from_secs(600);
/// Fewest points a history keeps.
pub const MIN_HISTORY_POINTS: usize = 30;
/// Most points a history keeps.
pub const MAX_HISTORY_POINTS: usize = 720;
/// Most measurements the monitor accepts, so memory does not depend on what is registered.
pub const MAX_MEASUREMENTS: usize = 256;

/// Settings of the monitor, from the performance profile.
#[derive(Debug, Clone, Copy)]
pub struct MonitorSettings {
    /// Sampling interval of the fast group (`monitoringIntervalMs`).
    pub interval: Duration,
    /// Load thresholds of the degradation levels.
    pub thresholds: DegradationThresholds,
}

impl MonitorSettings {
    /// The settings of a profile.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        Self {
            interval: profile.duration(Parameter::MonitoringIntervalMs),
            thresholds: DegradationThresholds::from_profile(profile),
        }
    }

    /// Time between two samples of a group when the work has the given treatment: the interval
    /// times the multiplier of the group, times 4 when reduced and 10 when minimal. Sampling never
    /// stops, so the values stay current enough to leave the degraded state.
    #[must_use]
    pub fn period(&self, group: IntervalGroup, treatment: Treatment) -> Duration {
        let factor = match treatment {
            Treatment::Full => 1,
            Treatment::Reduced => 4,
            Treatment::Minimal => 10,
        };
        self.interval * (group.multiplier() * factor)
    }

    /// Points kept in the history of a measurement of the group: the history window divided by
    /// the full-rate period, between [`MIN_HISTORY_POINTS`] and [`MAX_HISTORY_POINTS`].
    #[must_use]
    pub fn history_capacity(&self, group: IntervalGroup) -> usize {
        let period = self.period(group, Treatment::Full).as_millis().max(1);
        let points = HISTORY_WINDOW.as_millis() / period;
        usize::try_from(points)
            .unwrap_or(MAX_HISTORY_POINTS)
            .clamp(MIN_HISTORY_POINTS, MAX_HISTORY_POINTS)
    }
}

/// The current value of a measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct MeasurementSnapshot {
    /// Name of the measurement.
    pub name: &'static str,
    /// Unit.
    pub unit: &'static str,
    /// The value; `None` when unavailable or not sampled yet.
    pub value: Option<Value>,
    /// Where the value comes from.
    pub provenance: Provenance,
    /// When the value was sampled; `None` before the first sample.
    pub sampled_at: Option<SystemTime>,
    /// Warning and error thresholds, when the measurement has them.
    pub thresholds: Option<Thresholds>,
}

/// Every measurement at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// Increases with every sample taken by any group.
    pub sequence: u64,
    /// When the snapshot was taken.
    pub time: SystemTime,
    /// The degradation level in effect.
    pub degradation: DegradationLevel,
    /// The measurements, in registration order.
    pub measurements: Vec<MeasurementSnapshot>,
}

/// The history of one measurement.
#[derive(Debug, Clone, PartialEq)]
pub struct HistorySeries {
    /// Name of the measurement.
    pub name: &'static str,
    /// Unit.
    pub unit: &'static str,
    /// The most points the history keeps (0 for a measurement without history).
    pub capacity: usize,
    /// The points, oldest first.
    pub points: Vec<HistoryPoint>,
}

/// Failure counters of a source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStatus {
    /// Identifier of the source.
    pub id: &'static str,
    /// Samples that failed (an error or a panic).
    pub failures: u64,
    /// Message of the last failure.
    pub last_failure: Option<String>,
}

struct Registered {
    id: &'static str,
    group: IntervalGroup,
    specs: Vec<MeasurementSpec>,
    source: Arc<Mutex<Box<dyn MeasurementSource>>>,
    failures: u64,
    last_failure: Option<String>,
}

struct Entry {
    spec: MeasurementSpec,
    value: Option<Value>,
    provenance: Provenance,
    sampled_at: Option<SystemTime>,
    history: Option<History>,
}

#[derive(Default)]
struct State {
    sources: Vec<Registered>,
    entries: Vec<Entry>,
    index: HashMap<&'static str, usize>,
    sequence: u64,
}

struct Shared {
    settings: MonitorSettings,
    state: Mutex<State>,
    controller: Mutex<DegradationController>,
    degradation: DegradationState,
    processing_load: LoadInput,
    level_changes: EventBus<DegradationChanged>,
    changed: Notify,
}

/// The monitor handle.
#[derive(Clone)]
pub struct Monitor {
    shared: Arc<Shared>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Monitor {
    /// A monitor without sources.
    #[must_use]
    pub fn new(settings: MonitorSettings) -> Self {
        let controller = DegradationController::new(settings.thresholds);
        let degradation = controller.state();
        Self {
            shared: Arc::new(Shared {
                settings,
                state: Mutex::new(State::default()),
                controller: Mutex::new(controller),
                degradation,
                processing_load: LoadInput::new(),
                level_changes: EventBus::new(),
                changed: Notify::new(),
            }),
        }
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> MonitorSettings {
        self.shared.settings
    }

    /// The degradation state the monitor maintains from the load signal; other consumers read
    /// it.
    #[must_use]
    pub fn degradation_state(&self) -> DegradationState {
        self.shared.degradation.clone()
    }

    /// The input of the load signal for the fill of the processing queues: the composition root
    /// hands it to the device manager, which measures it (task 059); the monitor reads it at
    /// every sample.
    #[must_use]
    pub fn processing_load(&self) -> LoadInput {
        self.shared.processing_load.clone()
    }

    /// Subscribes to the changes of the degradation level (bounded, lossy per subscriber).
    #[must_use]
    pub fn level_changes(&self, capacity: usize) -> Subscription<DegradationChanged> {
        self.shared.level_changes.subscribe(capacity)
    }

    /// Registers a source. Modules call this at the composition root; nothing in the monitor
    /// depends on what the source reads.
    ///
    /// # Errors
    /// `monitor.invalid_source` for a malformed or repeated measurement name, a source without
    /// measurements, or when the monitor holds [`MAX_MEASUREMENTS`] already.
    pub fn register(&self, source: Box<dyn MeasurementSource>) -> Result<(), MonitorError> {
        let id = source.id();
        let group = source.group();
        let specs = source.specs();
        let mut state = lock(&self.shared.state);
        if specs.is_empty() {
            return Err(MonitorError::InvalidSource(id));
        }
        let mut seen: Vec<&str> = Vec::with_capacity(specs.len());
        for spec in &specs {
            if !is_valid_name(spec.name)
                || state.index.contains_key(spec.name)
                || seen.contains(&spec.name)
            {
                return Err(MonitorError::InvalidSource(id));
            }
            seen.push(spec.name);
        }
        if state.entries.len() + specs.len() > MAX_MEASUREMENTS {
            return Err(MonitorError::InvalidSource(id));
        }
        let capacity = self.shared.settings.history_capacity(group);
        for spec in &specs {
            let position = state.entries.len();
            state.index.insert(spec.name, position);
            state.entries.push(Entry {
                spec: *spec,
                value: None,
                provenance: Provenance::Unavailable,
                sampled_at: None,
                history: spec.history.then(|| History::new(capacity)),
            });
        }
        state.sources.push(Registered {
            id,
            group,
            specs,
            source: Arc::new(Mutex::new(source)),
            failures: 0,
            last_failure: None,
        });
        Ok(())
    }

    /// Samples every source of `group` and stores the results. Blocks while the sources read the
    /// system: callers run it off the asynchronous workers. A source that fails or panics is
    /// isolated: its measurements become `unavailable` and the others are unaffected.
    pub fn sample_group(&self, group: IntervalGroup) {
        let sources: Vec<_> = lock(&self.shared.state)
            .sources
            .iter()
            .enumerate()
            .filter(|(_, registered)| registered.group == group)
            .map(|(position, registered)| (position, Arc::clone(&registered.source)))
            .collect();
        for (position, source) in sources {
            let outcome = {
                let mut source = lock(&source);
                catch_unwind(AssertUnwindSafe(|| source.sample()))
            };
            let now = SystemTime::now();
            match outcome {
                Ok(Ok(readings)) => self.store(position, &readings, now),
                Ok(Err(failure)) => self.fail(position, failure.to_string(), now),
                Err(_) => self.fail(
                    position,
                    "the source panicked while sampling".to_owned(),
                    now,
                ),
            }
        }
        self.apply_load();
        self.shared.changed.notify_one();
    }

    fn store(&self, source: usize, readings: &[Reading], now: SystemTime) {
        let mut state = lock(&self.shared.state);
        let State {
            sources,
            entries,
            index,
            sequence,
        } = &mut *state;
        *sequence += 1;
        let Some(registered) = sources.get(source) else {
            return;
        };
        for spec in &registered.specs {
            let Some(&position) = index.get(spec.name) else {
                continue;
            };
            let reading = readings.iter().find(|reading| reading.name == spec.name);
            if let Some(entry) = entries.get_mut(position) {
                let (value, provenance) = match reading {
                    Some(Reading {
                        value: Some(value),
                        provenance,
                        ..
                    }) if *provenance != Provenance::Unavailable => {
                        (Some(value.clone()), *provenance)
                    }
                    _ => (None, Provenance::Unavailable),
                };
                record(entry, value, provenance, now);
            }
        }
    }

    fn fail(&self, source: usize, message: String, now: SystemTime) {
        let mut state = lock(&self.shared.state);
        let State {
            sources,
            entries,
            index,
            sequence,
        } = &mut *state;
        *sequence += 1;
        let Some(registered) = sources.get_mut(source) else {
            return;
        };
        registered.failures += 1;
        registered.last_failure = Some(message);
        for spec in &registered.specs {
            if let Some(entry) = index.get(spec.name).and_then(|&p| entries.get_mut(p)) {
                record(entry, None, Provenance::Unavailable, now);
            }
        }
    }

    /// Feeds the CPU load, the memory in use and the fill of the processing queues, when known,
    /// to the degradation controller, and publishes a change of the level.
    fn apply_load(&self) {
        let (cpu, memory) = {
            let state = lock(&self.shared.state);
            let percent = |name: &str| {
                state
                    .index
                    .get(name)
                    .and_then(|&p| state.entries.get(p))
                    .filter(|entry| entry.provenance != Provenance::Unavailable)
                    .and_then(|entry| entry.value.as_ref().and_then(Value::as_f64))
                    .map(whole_percent)
            };
            (
                percent(CPU_LOAD_MEASUREMENT),
                percent(MEMORY_LOAD_MEASUREMENT),
            )
        };
        let signal = LoadSignal {
            cpu_percent: cpu,
            memory_used_percent: memory,
            processing_queue_fill_percent: self.shared.processing_load.get(),
        };
        if signal.load_percent().is_none() {
            return;
        }
        let from = self.shared.degradation.current();
        let to = lock(&self.shared.controller).update(signal);
        if to != from {
            self.shared
                .level_changes
                .publish(DegradationChanged { from, to, signal });
        }
    }

    /// The latest value of every measurement.
    #[must_use]
    pub fn snapshot(&self) -> Snapshot {
        let state = lock(&self.shared.state);
        Snapshot {
            sequence: state.sequence,
            time: SystemTime::now(),
            degradation: self.shared.degradation.current(),
            measurements: state
                .entries
                .iter()
                .map(|entry| MeasurementSnapshot {
                    name: entry.spec.name,
                    unit: entry.spec.unit,
                    value: entry.value.clone(),
                    provenance: entry.provenance,
                    sampled_at: entry.sampled_at,
                    thresholds: entry.spec.thresholds,
                })
                .collect(),
        }
    }

    /// Calls `visit` for every measurement with its declaration, its latest value as a number
    /// (`None` when unavailable, not sampled yet or not numeric) and its provenance, in
    /// registration order. The metrics history reads the monitor through this; it holds the
    /// monitor's lock while `visit` runs, so `visit` must not call the monitor.
    pub fn visit_numeric(&self, mut visit: impl FnMut(&MeasurementSpec, Option<f64>, Provenance)) {
        let state = lock(&self.shared.state);
        for entry in &state.entries {
            let value = entry
                .value
                .as_ref()
                .filter(|_| entry.provenance != Provenance::Unavailable)
                .and_then(Value::as_f64);
            visit(&entry.spec, value, entry.provenance);
        }
    }

    /// The history of a measurement.
    ///
    /// # Errors
    /// `monitor.unknown_measurement` when no source provides `name`.
    pub fn history(&self, name: &str) -> Result<HistorySeries, MonitorError> {
        let state = lock(&self.shared.state);
        let entry = state
            .index
            .get(name)
            .and_then(|&position| state.entries.get(position))
            .ok_or(MonitorError::UnknownMeasurement)?;
        Ok(HistorySeries {
            name: entry.spec.name,
            unit: entry.spec.unit,
            capacity: entry.history.as_ref().map_or(0, History::capacity),
            points: entry
                .history
                .as_ref()
                .map(History::points)
                .unwrap_or_default(),
        })
    }

    /// Failure counters of every source.
    #[must_use]
    pub fn source_status(&self) -> Vec<SourceStatus> {
        lock(&self.shared.state)
            .sources
            .iter()
            .map(|registered| SourceStatus {
                id: registered.id,
                failures: registered.failures,
                last_failure: registered.last_failure.clone(),
            })
            .collect()
    }

    /// Groups that have at least one source.
    #[must_use]
    pub fn groups_in_use(&self) -> Vec<IntervalGroup> {
        let state = lock(&self.shared.state);
        IntervalGroup::ALL
            .into_iter()
            .filter(|group| state.sources.iter().any(|s| s.group == *group))
            .collect()
    }

    /// Time to wait before the next sample of `group`, at the current degradation level.
    #[must_use]
    pub fn next_period(&self, group: IntervalGroup) -> Duration {
        let treatment = self
            .shared
            .degradation
            .treatment(Priority::OperationalInformation);
        self.shared.settings.period(group, treatment)
    }

    /// Completes after a sample was taken. A sample taken before the call completes it at once
    /// (one stored notification), so no update is missed.
    pub async fn changed(&self) {
        self.shared.changed.notified().await;
    }
}

/// A percentage clamped to 0..=100 and rounded.
fn whole_percent(value: f64) -> u8 {
    // The value is clamped before the conversion, so it always fits.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let percent = value.clamp(0.0, 100.0).round() as u8;
    percent
}

fn record(entry: &mut Entry, value: Option<Value>, provenance: Provenance, now: SystemTime) {
    if let Some(history) = entry.history.as_mut() {
        history.push(HistoryPoint {
            time: now,
            value: value.as_ref().and_then(Value::as_f64),
        });
    }
    entry.value = value;
    entry.provenance = provenance;
    entry.sampled_at = Some(now);
}
