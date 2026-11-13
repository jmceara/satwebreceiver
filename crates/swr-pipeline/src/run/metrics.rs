// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline metrics (task 073, `docs/modules/swr-pipeline.md#metrics`): per stage, per link and
//! per pipeline, measured on the data path with atomic counters and per-thread accumulators
//! flushed once per batch (no allocation, no lock, no log, no timestamp per sample), turned into
//! rates and averages by the supervisor at snapshot time, and published as snapshots at an
//! interval of the performance profile that stretches under load.

use std::sync::atomic::{AtomicU16, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    DegradationState, EventBus, HistogramSnapshot, LatencyHistogram, Parameter, PerformanceProfile,
    Priority, QueueStats, Treatment,
};
use swr_plugin::{DataKind, KnownCounters, Stage, WellKnown};

use super::failure::ErrorReport;

/// How the metrics of a pipeline are collected and published.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MetricsPolicy {
    /// Collection on the data path. Off, the stages and links are not measured (the overhead
    /// benchmark compares both); the snapshots then carry the run counters only.
    pub enabled: bool,
    /// Interval between snapshots at full rate (at least 10 ms).
    pub interval: Duration,
}

impl Default for MetricsPolicy {
    /// Collection on, one snapshot per second.
    fn default() -> Self {
        Self {
            enabled: true,
            interval: Duration::from_secs(1),
        }
    }
}

impl MetricsPolicy {
    /// The policy of a profile: one snapshot per `monitoringIntervalMs`, the interval of the
    /// processing metrics of the monitor.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        Self {
            enabled: true,
            interval: profile.duration(Parameter::MonitoringIntervalMs),
        }
    }

    fn bounded(self) -> Self {
        Self {
            interval: self.interval.max(Duration::from_millis(10)),
            ..self
        }
    }
}

/// How much the snapshot interval is stretched at a treatment of operational information: the
/// factors of the monitor (`docs/modules/swr-monitor.md#sampling-service`).
fn stretch_of(treatment: Treatment) -> u32 {
    match treatment {
        Treatment::Full => 1,
        Treatment::Reduced => 4,
        Treatment::Minimal => 10,
    }
}

/// What one element of a port's unit is: samples, symbols, bits or bytes.
#[must_use]
pub fn item_unit(kind: DataKind) -> &'static str {
    match kind {
        DataKind::Iq | DataKind::Complex | DataKind::Real => "samples",
        DataKind::SoftSymbols => "symbols",
        DataKind::Bits => "bits",
        // Frames, packets, products and any later kind made of bytes.
        _ => "bytes",
    }
}

// ---------------------------------------------------------------------------------------------
// Data path

/// What the units publish for one stage, added once per batch from their accumulators.
#[derive(Debug, Default)]
pub(crate) struct StageMeter {
    units_in: AtomicU64,
    units_out: AtomicU64,
    items_in: AtomicU64,
    items_out: AtomicU64,
    /// Time inside the stage's calls, nanoseconds.
    busy_ns: AtomicU64,
    /// Batches in which the stage was called.
    batches: AtomicU64,
    /// Longest time of the stage in one batch since the last snapshot (taken by it).
    batch_max_ns: AtomicU64,
    discontinuities: AtomicU64,
    /// Bit `n` set: well-known counter `n` declared by the stage.
    declared: AtomicU16,
    known: [AtomicU64; 9],
}

impl StageMeter {
    /// The values of the declared well-known counters, written at a sample (batch boundary).
    pub(crate) fn store_known(&self, stage: &dyn Stage) {
        let mut values = KnownCounters::default();
        stage.known_counters(&mut values);
        let mut declared = 0u16;
        for &key in stage.well_known() {
            let n = known_index(key);
            if let Some(value) = values.get(key) {
                declared |= 1 << n;
                if let Some(slot) = self.known.get(n) {
                    slot.store(value, Ordering::Relaxed);
                }
            }
        }
        self.declared.store(declared, Ordering::Release);
    }

    fn known(&self) -> KnownCounters {
        let declared = self.declared.load(Ordering::Acquire);
        let mut out = KnownCounters::default();
        for key in WellKnown::ALL {
            let n = known_index(key);
            if declared & (1 << n) != 0
                && let Some(slot) = self.known.get(n)
            {
                out.set(key, slot.load(Ordering::Relaxed));
            }
        }
        out
    }

    fn raw(&self) -> StageRaw {
        StageRaw {
            units_in: self.units_in.load(Ordering::Relaxed),
            units_out: self.units_out.load(Ordering::Relaxed),
            items_in: self.items_in.load(Ordering::Relaxed),
            items_out: self.items_out.load(Ordering::Relaxed),
            busy_ns: self.busy_ns.load(Ordering::Relaxed),
            batches: self.batches.load(Ordering::Relaxed),
            discontinuities: self.discontinuities.load(Ordering::Relaxed),
        }
    }
}

fn known_index(key: WellKnown) -> usize {
    WellKnown::ALL.iter().position(|k| *k == key).unwrap_or(0)
}

/// What a unit counts for one of its stages during a batch (its own thread only).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Tally {
    pub(crate) units_in: u64,
    pub(crate) units_out: u64,
    pub(crate) items_in: u64,
    pub(crate) items_out: u64,
    pub(crate) busy_ns: u64,
    pub(crate) discontinuities: u64,
}

impl Tally {
    /// Adds the batch to `meter` and starts a new one.
    pub(crate) fn flush(&mut self, meter: &StageMeter) {
        let add = |counter: &AtomicU64, n: u64| {
            if n > 0 {
                counter.fetch_add(n, Ordering::Relaxed);
            }
        };
        add(&meter.units_in, self.units_in);
        add(&meter.units_out, self.units_out);
        add(&meter.items_in, self.items_in);
        add(&meter.items_out, self.items_out);
        add(&meter.discontinuities, self.discontinuities);
        if self.busy_ns > 0 || self.units_in > 0 {
            add(&meter.busy_ns, self.busy_ns);
            meter.batches.fetch_add(1, Ordering::Relaxed);
            meter
                .batch_max_ns
                .fetch_max(self.busy_ns, Ordering::Relaxed);
        }
        *self = Self::default();
    }
}

/// Nanoseconds, saturating.
pub(crate) fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// What the units publish for the pipeline as a whole.
#[derive(Debug)]
pub(crate) struct RunMeter {
    /// The origin of the run's monotonic offsets.
    origin: Instant,
    /// From the acquisition time of the block to the exit of the last stage.
    latency: LatencyHistogram,
    /// Longest latency since the last snapshot, microseconds (taken by it).
    latency_max_us: AtomicU64,
    /// Units out of the last stage.
    outputs: AtomicU64,
    /// When the last one left, nanoseconds after `origin` plus one (0: none yet).
    last_output: AtomicU64,
    /// Sample rate of the last block taken, `f64` bits (0: none yet).
    sample_rate: AtomicU64,
    /// Per link (after unit `n`), the time its producer waited for room, nanoseconds.
    held_ns: Box<[AtomicU64]>,
}

impl Default for RunMeter {
    fn default() -> Self {
        Self::new(0)
    }
}

impl RunMeter {
    pub(crate) fn new(links: usize) -> Self {
        Self {
            origin: Instant::now(),
            latency: LatencyHistogram::default(),
            latency_max_us: AtomicU64::new(0),
            outputs: AtomicU64::new(0),
            last_output: AtomicU64::new(0),
            sample_rate: AtomicU64::new(0),
            held_ns: (0..links).map(|_| AtomicU64::new(0)).collect(),
        }
    }

    /// One unit left the last stage at `now`, carrying the acquisition time `time`.
    pub(crate) fn output(&self, now: Instant, time: Option<Instant>) {
        if let Some(time) = time {
            let latency = now.saturating_duration_since(time);
            self.latency.record(latency);
            let us = u64::try_from(latency.as_micros()).unwrap_or(u64::MAX);
            self.latency_max_us.fetch_max(us, Ordering::Relaxed);
        }
        self.outputs.fetch_add(1, Ordering::Relaxed);
        let offset = nanos(now.saturating_duration_since(self.origin)).saturating_add(1);
        self.last_output.store(offset, Ordering::Relaxed);
    }

    /// The sample rate of the blocks being taken.
    pub(crate) fn sample_rate(&self, rate: f64) {
        if rate.is_finite() && rate > 0.0 {
            self.sample_rate.store(rate.to_bits(), Ordering::Relaxed);
        }
    }

    /// The producer of link `n` waited `held` for room.
    pub(crate) fn held(&self, link: usize, held: Duration) {
        if let Some(slot) = self.held_ns.get(link) {
            slot.fetch_add(nanos(held), Ordering::Relaxed);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Snapshots

/// A snapshot of the metrics of one pipeline. Published on the metrics bus at each interval
/// and readable through `Controller::metrics`. A value that does not exist yet is `None`
/// (absent), never zero: rates need two snapshots of the same run, a latency needs a unit that
/// left the last stage with an acquisition time, a well-known counter needs a stage that
/// declares it. Every value is measured or calculated from measured values; none is estimated.
#[derive(Clone, Debug, PartialEq)]
pub struct PipelineMetrics {
    /// Identifier of the pipeline.
    pub pipeline: String,
    /// Number of the snapshot, from 1, per pipeline.
    pub sequence: u64,
    /// When it was taken.
    pub time: SystemTime,
    /// The interval at full rate.
    pub interval: Duration,
    /// The factor applied to it because of the system load (1: not stretched; 4 or 10 when
    /// operational information is reduced or minimal). The next snapshot comes after
    /// `interval × stretch`.
    pub stretch: u32,
    /// The current run, or the last one when none runs; `None` when the pipeline never ran.
    pub run: Option<RunMetrics>,
    /// The well-known counters of the run: per key, the sum over the stages that declare it;
    /// absent when none does (or the pipeline never ran).
    pub known: KnownCounters,
    /// Runs started since the instance was created (operator starts and automatic restarts).
    pub runs: u64,
    /// Automatic restarts after a failure (task 072).
    pub recoveries: u64,
    /// Units discarded inside the pipeline by stops (forced or behind a failed stage), every
    /// run since the instance was created.
    pub discarded: u64,
    /// Error counters and last errors per stage, since the instance was created (task 072).
    pub errors: ErrorReport,
}

/// The metrics of one run. Counters start at 0 at each start (operator or automatic) and only
/// grow during the run: a smaller value means a new run, which `number` and `started` show.
#[derive(Clone, Debug, PartialEq)]
pub struct RunMetrics {
    /// Number of the run, from 1, since the instance was created.
    pub number: u64,
    /// When it started.
    pub started: SystemTime,
    /// Whether it is still running.
    pub running: bool,
    /// Collection was on during the run. Off, every value measured on the data path is absent:
    /// `input_samples`, `outputs`, the sample rate, the latency, the stages and the links.
    pub collected: bool,
    /// The time the rates and window values are computed over; `None` at the first snapshot
    /// of a run and once it ended.
    pub window: Option<Duration>,
    /// Samples taken by the first stage.
    pub input_samples: Option<u64>,
    /// Samples taken by the first stage per second over the window.
    pub input_samples_per_second: Option<f64>,
    /// Sample rate of the blocks taken (from their metadata).
    pub sample_rate: Option<f64>,
    /// `input_samples_per_second` over `sample_rate`: below 1 the pipeline does not keep up
    /// with its source (its processing queue then drops).
    pub processing_ratio: Option<f64>,
    /// From the acquisition time of the block to the exit of the last stage, over the window.
    pub latency: Option<LatencyMetrics>,
    /// Time since the run reached `Running`; `None` when it is not `Running`.
    pub time_running: Option<Duration>,
    /// When the last unit left the last stage.
    pub last_output: Option<SystemTime>,
    /// Units out of the last stage.
    pub outputs: Option<u64>,
    /// Units discarded inside the pipeline (a forced stop, a failed stage).
    pub discarded: u64,
    /// Per stage, in execution order (empty when not collected).
    pub stages: Vec<StageMetrics>,
    /// Per link between execution units, in chain order (empty when not collected).
    pub links: Vec<LinkMetrics>,
}

/// End-to-end latency over a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LatencyMetrics {
    /// Units measured.
    pub count: u64,
    /// Mean.
    pub mean: Duration,
    /// 95th percentile (the upper bound of its bucket, `swr_core::LATENCY_BUCKETS_US`).
    pub p95: Duration,
    /// Maximum.
    pub max: Duration,
}

/// The metrics of one stage in a run.
#[derive(Clone, Debug, PartialEq)]
pub struct StageMetrics {
    /// Identifier of the stage.
    pub stage: String,
    /// Units given to the stage (counted by the engine).
    pub units_in: u64,
    /// Units the stage wrote.
    pub units_out: u64,
    /// Elements of the units in (`items_in_unit`).
    pub items_in: u64,
    /// Elements of the units out (`items_out_unit`).
    pub items_out: u64,
    /// What an input element is: `samples`, `symbols`, `bits` or `bytes`.
    pub items_in_unit: Option<&'static str>,
    /// What an output element is.
    pub items_out_unit: Option<&'static str>,
    /// Units in per second over the window.
    pub units_in_per_second: Option<f64>,
    /// Units out per second over the window.
    pub units_out_per_second: Option<f64>,
    /// Elements in per second over the window.
    pub items_in_per_second: Option<f64>,
    /// Elements out per second over the window.
    pub items_out_per_second: Option<f64>,
    /// Batches in which the stage was called.
    pub batches: u64,
    /// Time inside the stage per batch: mean over the window.
    pub batch_time_mean: Option<Duration>,
    /// Time inside the stage per batch: maximum over the window.
    pub batch_time_max: Option<Duration>,
    /// Time inside the stage over the run.
    pub busy: Duration,
    /// Share of the window spent inside the stage, percent of one core.
    pub busy_percent: Option<f64>,
    /// Input units marked as following a gap (and gaps of the processing queue at the first
    /// stage).
    pub discontinuities: u64,
    /// Resets since the instance was created: one per start and one per recoverable failure.
    pub resets: u64,
    /// The well-known counters the stage declares.
    pub known: KnownCounters,
}

/// The metrics of one link between execution units in a run.
#[derive(Clone, Debug, PartialEq)]
pub struct LinkMetrics {
    /// Thread of the producing unit.
    pub from: String,
    /// Thread of the consuming unit.
    pub to: String,
    /// Capacity, units.
    pub capacity: usize,
    /// Units in the link now.
    pub occupancy: usize,
    /// Occupancy, percent of the capacity.
    pub fill_percent: u32,
    /// Most units it held at once.
    pub high_water: usize,
    /// Units that went through it.
    pub delivered: u64,
    /// Time its producer waited for room (backpressure) over the run.
    pub held: Duration,
    /// Share of the window its producer waited for room, percent.
    pub held_percent: Option<f64>,
}

/// The raw counters of a stage at a snapshot.
#[derive(Clone, Copy, Debug, Default)]
struct StageRaw {
    units_in: u64,
    units_out: u64,
    items_in: u64,
    items_out: u64,
    busy_ns: u64,
    batches: u64,
    discontinuities: u64,
}

/// The raw counters of a run at a snapshot.
#[derive(Clone, Debug)]
struct RunRaw {
    at: Instant,
    stages: Vec<StageRaw>,
    held: Vec<u64>,
    latency: HistogramSnapshot,
}

/// What the supervisor gives a snapshot of a run in progress.
pub(crate) struct LiveRun<'a> {
    pub(crate) meter: &'a RunMeter,
    pub(crate) stages: &'a [StageMeter],
    pub(crate) links: &'a [QueueStats],
    pub(crate) discarded: u64,
    pub(crate) time_running: Option<Duration>,
}

/// What the supervisor gives every snapshot.
pub(crate) struct Totals<'a> {
    pub(crate) errors: &'a ErrorReport,
    pub(crate) discarded: u64,
}

/// Builds the snapshots of one pipeline (supervisor thread).
pub(crate) struct Collector {
    pipeline: String,
    policy: MetricsPolicy,
    load: Option<DegradationState>,
    bus: Option<EventBus<PipelineMetrics>>,
    stage_ids: Vec<String>,
    units_in: Vec<Option<&'static str>>,
    units_out: Vec<Option<&'static str>>,
    /// Thread names of the execution units, in order.
    threads: Vec<String>,
    sequence: u64,
    runs: u64,
    started: SystemTime,
    previous: Option<RunRaw>,
    /// The run as it was at its last snapshot (kept once it ended).
    last: Option<RunMetrics>,
    next: Instant,
    stretch: u32,
    latest: Option<PipelineMetrics>,
}

impl Collector {
    pub(crate) fn new(
        pipeline: &str,
        policy: MetricsPolicy,
        load: Option<DegradationState>,
        bus: Option<EventBus<PipelineMetrics>>,
    ) -> Self {
        Self {
            pipeline: pipeline.to_owned(),
            policy: policy.bounded(),
            load,
            bus,
            stage_ids: Vec::new(),
            units_in: Vec::new(),
            units_out: Vec::new(),
            threads: Vec::new(),
            sequence: 0,
            runs: 0,
            started: SystemTime::now(),
            previous: None,
            last: None,
            next: Instant::now(),
            stretch: 1,
            latest: None,
        }
    }

    /// The same collector for stages `(identifier, input kind, output kind)` and the threads of
    /// the execution units.
    pub(crate) fn with_layout(
        mut self,
        stages: &[(String, Option<DataKind>, Option<DataKind>)],
        threads: Vec<String>,
    ) -> Self {
        self.stage_ids = stages.iter().map(|s| s.0.clone()).collect();
        self.units_in = stages.iter().map(|s| s.1.map(item_unit)).collect();
        self.units_out = stages.iter().map(|s| s.2.map(item_unit)).collect();
        self.threads = threads;
        self
    }

    /// Whether collection is on.
    pub(crate) fn enabled(&self) -> bool {
        self.policy.enabled
    }

    /// A new run starts: its counters start at 0.
    pub(crate) fn begin_run(&mut self) {
        self.runs += 1;
        self.started = SystemTime::now();
        self.previous = None;
        self.last = None;
    }

    /// Whether a periodic snapshot is due.
    pub(crate) fn due(&self, now: Instant) -> bool {
        now >= self.next
    }

    /// The latest snapshot.
    pub(crate) fn latest(&self) -> Option<PipelineMetrics> {
        self.latest.clone()
    }

    /// Takes a snapshot of the run in progress (`live`) or of the last one, publishes it and
    /// schedules the next one (stretched under load).
    pub(crate) fn snapshot(&mut self, live: Option<&LiveRun<'_>>, totals: &Totals<'_>) {
        let now = Instant::now();
        if let Some(live) = live {
            let run = self.measure(live, now, true);
            self.last = Some(run);
        } else if let Some(last) = self.last.as_mut() {
            // Nothing runs: the counters of the last run stay, its rates do not.
            last.running = false;
            last.window = None;
            last.time_running = None;
            clear_rates(last);
        }
        self.publish(now, totals);
    }

    /// The final snapshot of a run that ended, from its meters: its counters as they ended,
    /// without rates.
    pub(crate) fn end_run(&mut self, live: &LiveRun<'_>, totals: &Totals<'_>) {
        let now = Instant::now();
        let mut run = self.measure(live, now, false);
        run.running = false;
        run.time_running = None;
        // Its counters as it ended; nothing runs, so nothing has a rate.
        run.window = None;
        clear_rates(&mut run);
        self.last = Some(run);
        self.previous = None;
        self.publish(now, totals);
    }

    fn publish(&mut self, now: Instant, totals: &Totals<'_>) {
        self.stretch = self.load.as_ref().map_or(1, |l| {
            stretch_of(l.treatment(Priority::OperationalInformation))
        });
        self.next = now + self.policy.interval * self.stretch;
        self.sequence += 1;
        let known = self
            .last
            .as_ref()
            .map_or_else(KnownCounters::default, |run| {
                let mut sum = KnownCounters::default();
                for stage in &run.stages {
                    for (key, value) in stage.known.iter() {
                        if let Some(value) = value {
                            sum.add(key, value);
                        }
                    }
                }
                sum
            });
        let mut run = self.last.clone();
        if let Some(run) = run.as_mut() {
            for (stage, errors) in run.stages.iter_mut().zip(&totals.errors.stages) {
                stage.resets = self.runs + errors.recoverable;
            }
        }
        let snapshot = PipelineMetrics {
            pipeline: self.pipeline.clone(),
            sequence: self.sequence,
            time: SystemTime::now(),
            interval: self.policy.interval,
            stretch: self.stretch,
            run,
            known,
            runs: self.runs,
            recoveries: totals.errors.recovery.restarts,
            discarded: totals.discarded,
            errors: totals.errors.clone(),
        };
        if let Some(bus) = &self.bus {
            bus.publish(snapshot.clone());
        }
        self.latest = Some(snapshot);
    }

    /// The metrics of each stage; takes the window maximum of each meter.
    #[allow(clippy::cast_precision_loss)] // counts and nanoseconds far below 2^52 per window
    fn stage_metrics(
        &self,
        raw: &RunRaw,
        previous: Option<&RunRaw>,
        meters: &[StageMeter],
        seconds: Option<f64>,
    ) -> Vec<StageMetrics> {
        let rate = |now: u64, before: u64| seconds.map(|s| now.saturating_sub(before) as f64 / s);
        raw.stages
            .iter()
            .enumerate()
            .map(|(n, s)| {
                let p = previous
                    .and_then(|p| p.stages.get(n))
                    .copied()
                    .unwrap_or_default();
                let meter = meters.get(n);
                // The window maximum is taken by this snapshot.
                let max_ns = meter.map_or(0, |m| m.batch_max_ns.swap(0, Ordering::Relaxed));
                let batches = s.batches.saturating_sub(p.batches);
                let busy = s.busy_ns.saturating_sub(p.busy_ns);
                let in_window = seconds.is_some() && batches > 0;
                StageMetrics {
                    stage: self.stage_ids.get(n).cloned().unwrap_or_default(),
                    units_in: s.units_in,
                    units_out: s.units_out,
                    items_in: s.items_in,
                    items_out: s.items_out,
                    items_in_unit: self.units_in.get(n).copied().flatten(),
                    items_out_unit: self.units_out.get(n).copied().flatten(),
                    units_in_per_second: rate(s.units_in, p.units_in),
                    units_out_per_second: rate(s.units_out, p.units_out),
                    items_in_per_second: rate(s.items_in, p.items_in),
                    items_out_per_second: rate(s.items_out, p.items_out),
                    batches: s.batches,
                    batch_time_mean: in_window.then(|| Duration::from_nanos(busy / batches.max(1))),
                    batch_time_max: in_window.then(|| Duration::from_nanos(max_ns)),
                    busy: Duration::from_nanos(s.busy_ns),
                    busy_percent: seconds.map(|s| busy as f64 / 1e9 / s * 100.0),
                    discontinuities: s.discontinuities,
                    resets: 0,
                    known: meter.map_or_else(KnownCounters::default, StageMeter::known),
                }
            })
            .collect()
    }

    #[allow(clippy::cast_precision_loss)] // counts and nanoseconds far below 2^52 per window
    fn measure(&mut self, live: &LiveRun<'_>, now: Instant, keep: bool) -> RunMetrics {
        let raw = RunRaw {
            at: now,
            stages: live.stages.iter().map(StageMeter::raw).collect(),
            held: live
                .meter
                .held_ns
                .iter()
                .map(|h| h.load(Ordering::Relaxed))
                .collect(),
            latency: live.meter.latency.snapshot(),
        };
        let previous = self.previous.as_ref();
        let window = previous
            .map(|p| now.saturating_duration_since(p.at))
            .filter(|w| !w.is_zero());
        let seconds = window.map(|w| w.as_secs_f64());
        let stages = self.stage_metrics(&raw, previous, live.stages, seconds);
        let links = live
            .links
            .iter()
            .enumerate()
            .map(|(n, stats)| {
                let held = raw.held.get(n).copied().unwrap_or(0);
                let before = previous.and_then(|p| p.held.get(n)).copied().unwrap_or(0);
                LinkMetrics {
                    from: self.threads.get(n).cloned().unwrap_or_default(),
                    to: self.threads.get(n + 1).cloned().unwrap_or_default(),
                    capacity: stats.capacity,
                    occupancy: stats.len,
                    fill_percent: stats.fill_percent(),
                    high_water: stats.high_water,
                    delivered: stats.delivered,
                    held: Duration::from_nanos(held),
                    held_percent: seconds
                        .map(|s| held.saturating_sub(before) as f64 / 1e9 / s * 100.0),
                }
            })
            .collect();
        let recent =
            previous.map_or_else(|| raw.latency.clone(), |p| raw.latency.since(&p.latency));
        let window_max = live.meter.latency_max_us.swap(0, Ordering::Relaxed);
        let latency = (window.is_some() && recent.count > 0).then(|| LatencyMetrics {
            count: recent.count,
            mean: Duration::from_micros(recent.mean_us().unwrap_or(0)),
            p95: Duration::from_micros(recent.percentile_us(95).unwrap_or(0)),
            max: Duration::from_micros(window_max),
        });
        let input_samples = raw.stages.first().map_or(0, |s| s.items_in);
        let input_rate = stages.first().and_then(|s| s.items_in_per_second);
        let sample_rate = match live.meter.sample_rate.load(Ordering::Relaxed) {
            0 => None,
            bits => Some(f64::from_bits(bits)),
        };
        let last_output = match live.meter.last_output.load(Ordering::Relaxed) {
            0 => None,
            offset => {
                // The wall time of the origin, from the offset of `now` on the same clock.
                let since_origin = now.saturating_duration_since(live.meter.origin);
                let origin = SystemTime::now().checked_sub(since_origin);
                origin.and_then(|o| o.checked_add(Duration::from_nanos(offset - 1)))
            }
        };
        let run = RunMetrics {
            number: self.runs,
            started: self.started,
            running: true,
            collected: self.policy.enabled,
            window,
            input_samples: Some(input_samples),
            input_samples_per_second: input_rate,
            sample_rate,
            processing_ratio: match (input_rate, sample_rate) {
                (Some(r), Some(s)) if s > 0.0 => Some(r / s),
                _ => None,
            },
            latency,
            time_running: live.time_running,
            last_output,
            outputs: Some(live.meter.outputs.load(Ordering::Relaxed)),
            discarded: live.discarded,
            stages,
            links,
        };
        let run = if self.policy.enabled {
            run
        } else {
            uncollected(&run)
        };
        if keep {
            self.previous = Some(raw);
        }
        run
    }
}

/// A run whose data path was not measured: every measured value absent.
fn uncollected(run: &RunMetrics) -> RunMetrics {
    RunMetrics {
        input_samples: None,
        input_samples_per_second: None,
        sample_rate: None,
        processing_ratio: None,
        latency: None,
        last_output: None,
        outputs: None,
        stages: Vec::new(),
        links: Vec::new(),
        ..run.clone()
    }
}

/// Removes the values computed over a window.
fn clear_rates(run: &mut RunMetrics) {
    run.input_samples_per_second = None;
    run.processing_ratio = None;
    run.latency = None;
    for stage in &mut run.stages {
        stage.units_in_per_second = None;
        stage.units_out_per_second = None;
        stage.items_in_per_second = None;
        stage.items_out_per_second = None;
        stage.batch_time_mean = None;
        stage.batch_time_max = None;
        stage.busy_percent = None;
    }
    for link in &mut run.links {
        link.held_percent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interval_follows_the_profile_and_stretches_with_the_treatment() {
        for id in swr_core::ProfileId::ALL {
            let profile =
                PerformanceProfile::catalog(id, swr_core::SelectionReason::Board, Some(4));
            let policy = MetricsPolicy::from_profile(&profile);
            assert!(policy.enabled);
            assert_eq!(
                policy.interval,
                profile.duration(Parameter::MonitoringIntervalMs)
            );
        }
        assert_eq!(stretch_of(Treatment::Full), 1);
        assert_eq!(stretch_of(Treatment::Reduced), 4);
        assert_eq!(stretch_of(Treatment::Minimal), 10);
        let tiny = MetricsPolicy {
            enabled: true,
            interval: Duration::ZERO,
        };
        assert_eq!(tiny.bounded().interval, Duration::from_millis(10));
    }

    #[test]
    fn a_tally_reaches_its_meter_once_per_batch() {
        let meter = StageMeter::default();
        let mut tally = Tally {
            units_in: 2,
            units_out: 1,
            items_in: 2048,
            items_out: 1024,
            busy_ns: 700,
            discontinuities: 1,
        };
        tally.flush(&meter);
        tally.busy_ns = 300;
        tally.units_in = 1;
        tally.flush(&meter);
        // An empty batch counts nothing.
        tally.flush(&meter);
        let raw = meter.raw();
        assert_eq!(raw.units_in, 3);
        assert_eq!(raw.units_out, 1);
        assert_eq!(raw.items_in, 2048);
        assert_eq!(raw.busy_ns, 1000);
        assert_eq!(raw.batches, 2);
        assert_eq!(raw.discontinuities, 1);
        assert_eq!(meter.batch_max_ns.load(Ordering::Relaxed), 700);
    }

    #[test]
    fn item_units_follow_the_port_kind() {
        assert_eq!(item_unit(DataKind::Iq), "samples");
        assert_eq!(item_unit(DataKind::SoftSymbols), "symbols");
        assert_eq!(item_unit(DataKind::Bits), "bits");
        assert_eq!(item_unit(DataKind::Packets), "bytes");
    }

    #[test]
    fn the_run_meter_measures_latency_and_the_last_output() {
        let meter = RunMeter::new(1);
        let now = Instant::now();
        meter.output(now, now.checked_sub(Duration::from_millis(40)));
        meter.output(now, None);
        assert_eq!(meter.outputs.load(Ordering::Relaxed), 2);
        assert_eq!(meter.latency.snapshot().count, 1);
        assert!(meter.latency_max_us.load(Ordering::Relaxed) >= 40_000);
        assert!(meter.last_output.load(Ordering::Relaxed) > 0);
        meter.sample_rate(f64::NAN);
        assert_eq!(meter.sample_rate.load(Ordering::Relaxed), 0);
        meter.sample_rate(2e6);
        assert_eq!(
            f64::from_bits(meter.sample_rate.load(Ordering::Relaxed)),
            2e6
        );
        meter.held(0, Duration::from_millis(3));
        meter.held(5, Duration::from_millis(3));
        assert_eq!(meter.held_ns[0].load(Ordering::Relaxed), 3_000_000);
    }
}
