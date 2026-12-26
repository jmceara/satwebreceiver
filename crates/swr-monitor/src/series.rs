// SPDX-License-Identifier: GPL-3.0-or-later

//! The time series of the station metrics, in RAM (task 406, ADR-044 decision 5).
//!
//! A series has three rings allocated once, so its memory never grows: `fine` (5 s, 2 h, the last
//! value), `minute` (1 min, 48 h) and `five` (5 min, 7 d), the last two with the minimum, the mean
//! and the maximum of the step and its last value. A moment without a value is a gap, kept as a
//! gap. Time is a parameter of every function (Unix seconds): the store never reads a clock, so
//! the tests need no sleep.

use std::collections::HashMap;

use crate::source::{MeasurementKind, Provenance, Thresholds};

/// Most series the store keeps; more are counted and not kept.
pub const MAX_SERIES: usize = 96;
/// Seconds of a step of the `fine` tier.
pub const FINE_STEP: u64 = 5;
/// Points of the `fine` tier (2 hours).
pub const FINE_POINTS: usize = 1_440;
/// Seconds of a step of the `minute` tier.
pub const MINUTE_STEP: u64 = 60;
/// Points of the `minute` tier (48 hours).
pub const MINUTE_POINTS: usize = 2_880;
/// Seconds of a step of the `five` tier.
pub const FIVE_STEP: u64 = 300;
/// Points of the `five` tier (7 days).
pub const FIVE_POINTS: usize = 2_016;
/// Bytes of the rings of one series: 8 per `fine` point, 20 per other point.
pub const SERIES_BYTES: usize = FINE_POINTS * 8 + (MINUTE_POINTS + FIVE_POINTS) * 20;
/// Most names of one history request.
pub const MAX_QUERY_NAMES: usize = 24;
/// Fewest points a request may ask for.
pub const MIN_QUERY_POINTS: usize = 10;
/// Most points a request may ask for.
pub const MAX_QUERY_POINTS: usize = 2_000;

const SECONDS_PER_DAY: u64 = 86_400;

/// Which ring answers a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// 5 seconds, the last 2 hours of this run.
    Fine,
    /// 1 minute, the last 48 hours.
    Minute,
    /// 5 minutes, the last 7 days.
    Five,
}

impl Tier {
    /// Stable name used in the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fine => "fine",
            Self::Minute => "minute",
            Self::Five => "five",
        }
    }

    /// Seconds of one step.
    #[must_use]
    pub fn step(self) -> u64 {
        match self {
            Self::Fine => FINE_STEP,
            Self::Minute => MINUTE_STEP,
            Self::Five => FIVE_STEP,
        }
    }
}

/// One value of a series at one step: the three statistics of the step and its last value. A gap
/// has `last` equal to NaN.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// Smallest value of the step.
    pub min: f32,
    /// Mean of the values of the step.
    pub mean: f32,
    /// Largest value of the step.
    pub max: f32,
    /// Last value of the step.
    pub last: f64,
}

impl Cell {
    /// Whether the cell holds a value.
    #[must_use]
    pub fn has_value(&self) -> bool {
        !self.last.is_nan()
    }

    /// The statistics as numbers.
    #[must_use]
    pub fn stats(&self) -> Stats {
        Stats {
            min: f64::from(self.min),
            mean: f64::from(self.mean),
            max: f64::from(self.max),
            last: self.last,
        }
    }
}

/// The statistics of a step, as numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    /// Smallest value.
    pub min: f64,
    /// Mean.
    pub mean: f64,
    /// Largest value.
    pub max: f64,
    /// Last value.
    pub last: f64,
}

/// A ring of cells indexed by absolute step. Memory is allocated once.
#[derive(Debug)]
struct Ring {
    stats: Vec<[f32; 3]>,
    last: Vec<f64>,
    /// Step of the newest cell written.
    head: Option<u64>,
    /// Step of the oldest cell ever written (a ring is never read before it).
    first: Option<u64>,
}

impl Ring {
    fn new(points: usize) -> Self {
        Self {
            stats: vec![[f32::NAN; 3]; points],
            last: vec![f64::NAN; points],
            head: None,
            first: None,
        }
    }

    fn len(&self) -> usize {
        self.last.len()
    }

    #[allow(clippy::cast_possible_truncation)]
    fn slot(&self, step: u64) -> usize {
        // The remainder is below the length, which is a `usize`.
        (step % self.len() as u64) as usize
    }

    /// Writes the cell of `step`; steps must grow. Steps skipped since the previous write become
    /// gaps. Returns whether the cell was kept.
    fn put(&mut self, step: u64, cell: Cell) -> bool {
        let len = self.len() as u64;
        if let Some(head) = self.head {
            if step <= head {
                return false;
            }
            let skipped = step - head - 1;
            if skipped >= len {
                self.stats.fill([f32::NAN; 3]);
                self.last.fill(f64::NAN);
            } else {
                for gap in head + 1..step {
                    let slot = self.slot(gap);
                    self.stats[slot] = [f32::NAN; 3];
                    self.last[slot] = f64::NAN;
                }
            }
        }
        let slot = self.slot(step);
        self.stats[slot] = [cell.min, cell.mean, cell.max];
        self.last[slot] = cell.last;
        self.head = Some(step);
        if self.first.is_none() {
            self.first = Some(step);
        }
        true
    }

    /// The cell of `step`; `None` for a gap or a step the ring does not hold.
    fn get(&self, step: u64) -> Option<Cell> {
        let head = self.head?;
        if step > head || head - step >= self.len() as u64 {
            return None;
        }
        let slot = self.slot(step);
        let last = self.last[slot];
        if last.is_nan() {
            return None;
        }
        let [min, mean, max] = self.stats[slot];
        Some(Cell {
            min,
            mean,
            max,
            last,
        })
    }

    /// Oldest step the ring can still answer.
    fn oldest(&self) -> Option<u64> {
        let head = self.head?;
        let floor = (head + 1).saturating_sub(self.len() as u64);
        Some(self.first?.max(floor))
    }
}

/// The values of a step being collected.
#[derive(Debug, Clone, Copy)]
struct Accumulator {
    step: Option<u64>,
    min: f64,
    max: f64,
    sum: f64,
    count: u32,
    last: f64,
}

impl Accumulator {
    const EMPTY: Self = Self {
        step: None,
        min: f64::INFINITY,
        max: f64::NEG_INFINITY,
        sum: 0.0,
        count: 0,
        last: f64::NAN,
    };

    fn add(&mut self, min: f64, mean: f64, max: f64, last: f64) {
        self.min = self.min.min(min);
        self.max = self.max.max(max);
        self.sum += mean;
        self.count += 1;
        self.last = last;
    }

    #[allow(clippy::cast_possible_truncation)]
    fn cell(&self) -> Option<Cell> {
        (self.count > 0).then(|| Cell {
            min: self.min as f32,
            mean: (self.sum / f64::from(self.count)) as f32,
            max: self.max as f32,
            last: self.last,
        })
    }
}

/// What the store knows about a series from the monitor.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesMeta {
    /// Unit of the measurement.
    pub unit: String,
    /// Level or count.
    pub kind: MeasurementKind,
    /// Where the latest value comes from.
    pub provenance: Provenance,
    /// Warning and error thresholds, when the measurement has them.
    pub thresholds: Option<Thresholds>,
}

/// One sample of a measurement, given to [`MetricsStore::record`].
#[derive(Debug, Clone)]
pub struct Sample<'a> {
    /// Name of the measurement.
    pub name: &'a str,
    /// Its description.
    pub meta: SampleMeta<'a>,
    /// The value; `None` when unavailable (a gap).
    pub value: Option<f64>,
}

/// The description carried by a [`Sample`].
#[derive(Debug, Clone, Copy)]
pub struct SampleMeta<'a> {
    /// Unit.
    pub unit: &'a str,
    /// Level or count.
    pub kind: MeasurementKind,
    /// Provenance of this value.
    pub provenance: Provenance,
    /// Thresholds.
    pub thresholds: Option<Thresholds>,
}

#[derive(Debug)]
struct Series {
    name: String,
    meta: Option<SeriesMeta>,
    fine: Vec<f64>,
    fine_head: Option<u64>,
    minute: Ring,
    five: Ring,
    minute_acc: Accumulator,
    five_acc: Accumulator,
}

impl Series {
    fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            meta: None,
            fine: vec![f64::NAN; FINE_POINTS],
            fine_head: None,
            minute: Ring::new(MINUTE_POINTS),
            five: Ring::new(FIVE_POINTS),
            minute_acc: Accumulator::EMPTY,
            five_acc: Accumulator::EMPTY,
        }
    }

    #[allow(clippy::cast_possible_truncation)]
    fn fine_slot(step: u64) -> usize {
        (step % FINE_POINTS as u64) as usize
    }

    fn put_fine(&mut self, step: u64, value: f64) {
        if let Some(head) = self.fine_head {
            if step < head {
                return;
            }
            let skipped = step.saturating_sub(head + 1);
            if skipped >= FINE_POINTS as u64 {
                self.fine.fill(f64::NAN);
            } else {
                for gap in head + 1..step {
                    self.fine[Self::fine_slot(gap)] = f64::NAN;
                }
            }
        }
        self.fine[Self::fine_slot(step)] = value;
        self.fine_head = Some(step);
    }

    /// Closes the open five-minute step into its ring.
    fn close_five(&mut self) {
        if let (Some(step), Some(cell)) = (self.five_acc.step, self.five_acc.cell()) {
            self.five.put(step, cell);
        }
        self.five_acc = Accumulator::EMPTY;
    }

    /// Closes the open minute into its ring and feeds the five-minute step.
    fn close_minute(&mut self) {
        let acc = self.minute_acc;
        self.minute_acc = Accumulator::EMPTY;
        let (Some(step), Some(cell)) = (acc.step, acc.cell()) else {
            return;
        };
        self.minute.put(step, cell);
        let five_step = step * MINUTE_STEP / FIVE_STEP;
        if self.five_acc.step.is_some_and(|open| open != five_step) {
            self.close_five();
        }
        self.five_acc.step = Some(five_step);
        self.five_acc.add(
            f64::from(cell.min),
            f64::from(cell.mean),
            f64::from(cell.max),
            cell.last,
        );
    }

    fn advance(&mut self, now: u64) {
        let minute = now / MINUTE_STEP;
        if self.minute_acc.step.is_some_and(|open| open != minute) {
            self.close_minute();
        }
        let five = now / FIVE_STEP;
        if self.five_acc.step.is_some_and(|open| open != five) {
            self.close_five();
        }
    }

    fn info(&self) -> Option<SeriesInfo> {
        let meta = self.meta.as_ref()?;
        let oldest = [
            self.minute.oldest().map(|s| s * MINUTE_STEP),
            self.five.oldest().map(|s| s * FIVE_STEP),
        ]
        .into_iter()
        .flatten()
        .min();
        Some(SeriesInfo {
            name: self.name.clone(),
            meta: meta.clone(),
            oldest,
        })
    }
}

/// A series as listed by the API.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesInfo {
    /// Name of the measurement.
    pub name: String,
    /// Its description.
    pub meta: SeriesMeta,
    /// Start (Unix seconds) of the oldest point kept in the `minute` or `five` tier.
    pub oldest: Option<u64>,
}

/// A request for the history of some series.
#[derive(Debug, Clone)]
pub struct Query<'a> {
    /// Names of the series (the caller checks the count).
    pub names: &'a [&'a str],
    /// Start of the range, Unix seconds.
    pub from: u64,
    /// End of the range, Unix seconds, after `from`.
    pub to: u64,
    /// Most points of an answer, between [`MIN_QUERY_POINTS`] and [`MAX_QUERY_POINTS`].
    pub max_points: usize,
    /// Also answer the period of the same length just before.
    pub compare: bool,
}

/// One point of an answer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    /// Start of the step, Unix seconds.
    pub time: u64,
    /// The statistics; `None` for a gap.
    pub stats: Option<Stats>,
}

/// Summary of a series over a range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Summary {
    /// Smallest value; `None` without a value.
    pub min: Option<f64>,
    /// Mean of the means of the steps.
    pub mean: Option<f64>,
    /// Largest value.
    pub max: Option<f64>,
    /// Last minus first for a gauge, the sum of the increases for a counter (a drop is a reset).
    pub change: Option<f64>,
}

/// The same length of time just before the range, with its own times.
#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    /// The points.
    pub points: Vec<Point>,
    /// Their summary.
    pub summary: Summary,
}

/// The newest value of a series.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Latest {
    /// Start of its step, Unix seconds.
    pub time: u64,
    /// The value.
    pub value: f64,
}

/// The answer for one series.
#[derive(Debug, Clone, PartialEq)]
pub struct SeriesHistory {
    /// Name asked for.
    pub name: String,
    /// Unit; empty for an unknown name.
    pub unit: String,
    /// Level or count; `None` for an unknown name.
    pub kind: Option<MeasurementKind>,
    /// The points; all series of an answer have the same times (none for an unknown name).
    pub points: Vec<Point>,
    /// The newest value of the `fine` tier.
    pub latest: Option<Latest>,
    /// Summary of the points.
    pub summary: Summary,
    /// The period before, when asked for and stored.
    pub previous: Option<Period>,
}

/// The answer of a request.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryAnswer {
    /// Start of the first step, Unix seconds.
    pub from: u64,
    /// End of the last step.
    pub to: u64,
    /// Seconds of a point.
    pub step_seconds: u64,
    /// The tier that answered.
    pub tier: Tier,
    /// One entry for each name asked, in order.
    pub series: Vec<SeriesHistory>,
}

/// Counters of the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StoreStats {
    /// Series kept.
    pub series: usize,
    /// Measurements not kept because the store was full.
    pub dropped_series: usize,
    /// Minutes that left the ring before they reached the disk.
    pub lost_minutes: u64,
    /// Samples ignored because the clock went back.
    pub clock_regressions: u64,
}

/// The series store.
#[derive(Debug)]
pub struct MetricsStore {
    series: Vec<Series>,
    index: HashMap<String, usize>,
    started_at: u64,
    last_now: u64,
    /// Last minute step written to the disk.
    pub(crate) flushed_minute: Option<u64>,
    /// Last five-minute step written to the disk.
    pub(crate) flushed_five: Option<u64>,
    dropped: Vec<String>,
    lost_minutes: u64,
    clock_regressions: u64,
}

impl MetricsStore {
    /// An empty store started at `now` (Unix seconds).
    #[must_use]
    pub fn new(now: u64) -> Self {
        Self {
            series: Vec::new(),
            index: HashMap::new(),
            started_at: now,
            last_now: 0,
            flushed_minute: None,
            flushed_five: None,
            dropped: Vec::new(),
            lost_minutes: 0,
            clock_regressions: 0,
        }
    }

    /// When the store started, Unix seconds.
    #[must_use]
    pub fn started_at(&self) -> u64 {
        self.started_at
    }

    /// The counters.
    #[must_use]
    pub fn stats(&self) -> StoreStats {
        StoreStats {
            series: self.series.len(),
            dropped_series: self.dropped.len(),
            lost_minutes: self.lost_minutes,
            clock_regressions: self.clock_regressions,
        }
    }

    /// Names of the measurements that did not fit, in the order they appeared.
    #[must_use]
    pub fn dropped_names(&self) -> &[String] {
        &self.dropped
    }

    /// Whether a series has a place.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.index.contains_key(name)
    }

    pub(crate) fn note_lost_minutes(&mut self, count: u64) {
        self.lost_minutes += count;
    }

    /// Bytes of the rings of the series kept.
    #[must_use]
    pub fn ring_bytes(&self) -> usize {
        self.series.len() * SERIES_BYTES
    }

    fn series_index(&mut self, name: &str) -> Option<usize> {
        if let Some(&position) = self.index.get(name) {
            return Some(position);
        }
        if self.series.len() >= MAX_SERIES {
            if !self.dropped.iter().any(|dropped| dropped == name) {
                self.dropped.push(name.to_owned());
            }
            return None;
        }
        let position = self.series.len();
        self.series.push(Series::new(name));
        self.index.insert(name.to_owned(), position);
        Some(position)
    }

    /// Gives a place to every name of `wanted` when the store is full (the series read back from the
    /// disk may already take every place): each one that has none replaces the last series that is
    /// not wanted, whose points leave the memory and which counts as dropped.
    pub fn make_room(&mut self, wanted: &[&str]) {
        for name in wanted {
            if self.series.len() < MAX_SERIES || self.index.contains_key(*name) {
                continue;
            }
            let Some(position) = self
                .series
                .iter()
                .rposition(|series| !wanted.contains(&series.name.as_str()))
            else {
                return;
            };
            let old = std::mem::replace(&mut self.series[position], Series::new(name));
            self.index.remove(&old.name);
            self.index.insert((*name).to_owned(), position);
            self.dropped.retain(|dropped| dropped != name);
            self.dropped.push(old.name);
        }
    }

    /// Records one sampling moment: every sample of `samples` at `now`. A clock that went back
    /// ignores the moment.
    pub fn record<'a>(&mut self, now: u64, samples: impl IntoIterator<Item = Sample<'a>>) {
        if now < self.last_now {
            self.clock_regressions += 1;
            return;
        }
        self.last_now = now;
        let fine = now / FINE_STEP;
        let minute = now / MINUTE_STEP;
        for sample in samples {
            let Some(position) = self.series_index(sample.name) else {
                continue;
            };
            let series = &mut self.series[position];
            series.advance(now);
            update_meta(series, &sample);
            series.put_fine(fine, sample.value.unwrap_or(f64::NAN));
            if let Some(value) = sample.value {
                let acc = &mut series.minute_acc;
                acc.step = Some(minute);
                acc.add(value, value, value, value);
            }
        }
        // Series that were not sampled this time still close their steps.
        for series in &mut self.series {
            series.advance(now);
        }
    }

    /// Closes the open minute and five-minute steps as they are, for an orderly shutdown.
    pub fn finish_open_steps(&mut self) {
        for series in &mut self.series {
            series.close_minute();
            series.close_five();
        }
    }

    /// Puts a cell of a stored tier, for the restore from disk. Returns whether it was kept.
    pub(crate) fn restore_cell(&mut self, name: &str, tier: Tier, step: u64, cell: Cell) -> bool {
        let Some(position) = self.series_index(name) else {
            return false;
        };
        let series = &mut self.series[position];
        match tier {
            Tier::Minute => series.minute.put(step, cell),
            Tier::Five => series.five.put(step, cell),
            Tier::Fine => false,
        }
    }

    /// The cells of a stored tier between two steps, for the flush: `(name, cells)` of the series
    /// that have at least one value there.
    pub(crate) fn cells(&self, tier: Tier, from: u64, to: u64) -> Vec<(&str, Vec<Option<Cell>>)> {
        let mut out = Vec::new();
        for series in &self.series {
            let ring = match tier {
                Tier::Minute => &series.minute,
                Tier::Five => &series.five,
                Tier::Fine => continue,
            };
            let cells: Vec<Option<Cell>> = (from..=to).map(|step| ring.get(step)).collect();
            if cells.iter().any(Option::is_some) {
                out.push((series.name.as_str(), cells));
            }
        }
        out
    }

    /// Oldest step of a stored tier that any series still holds.
    pub(crate) fn oldest_step(&self, tier: Tier) -> Option<u64> {
        self.series
            .iter()
            .filter_map(|series| match tier {
                Tier::Minute => series.minute.oldest(),
                Tier::Five => series.five.oldest(),
                Tier::Fine => None,
            })
            .min()
    }

    /// The series that have a description, in the order they appeared.
    #[must_use]
    pub fn list(&self) -> Vec<SeriesInfo> {
        self.series.iter().filter_map(Series::info).collect()
    }

    /// The tier that answers a range ending near `now`, and the seconds of a point after
    /// joining whole steps so that at most `max_points` remain.
    #[must_use]
    pub fn plan(&self, now: u64, from: u64, to: u64, max_points: usize) -> (Tier, u64) {
        let range = to.saturating_sub(from).max(1);
        let fine_span = FINE_POINTS as u64 * FINE_STEP;
        let minute_span = MINUTE_POINTS as u64 * MINUTE_STEP;
        let tier = if range <= fine_span && from + fine_span >= now && self.started_at <= from {
            Tier::Fine
        } else if from + minute_span >= now {
            Tier::Minute
        } else {
            Tier::Five
        };
        let step = tier.step();
        let raw = range.div_ceil(step);
        let max_points = max_points.clamp(MIN_QUERY_POINTS, MAX_QUERY_POINTS) as u64;
        let join = raw.div_ceil(max_points).max(1);
        (tier, step * join)
    }

    /// The history of some series. `now` decides the tier and the retention horizon
    /// (`keep_days`).
    #[must_use]
    pub fn query(&self, now: u64, keep_days: u32, query: &Query<'_>) -> HistoryAnswer {
        let (tier, step) = self.plan(now, query.from, query.to, query.max_points);
        let mut from = query.from / step * step;
        let to = query.to.div_ceil(step) * step;
        // Aligned steps can add one to the count: the oldest one is dropped, so `max_points`
        // always holds.
        let most = query.max_points.clamp(MIN_QUERY_POINTS, MAX_QUERY_POINTS) as u64;
        let count = (to - from) / step;
        if count > most {
            from += (count - most) * step;
        }
        let horizon = now.saturating_sub(u64::from(keep_days.clamp(1, 7)) * SECONDS_PER_DAY);
        let length = to - from;
        let series = query
            .names
            .iter()
            .map(|name| {
                let Some(&position) = self.index.get(*name) else {
                    return unknown(name);
                };
                let series = &self.series[position];
                let Some(meta) = series.meta.as_ref() else {
                    return unknown(name);
                };
                let points = collect(series, tier, step, from, to, horizon);
                let previous = query
                    .compare
                    .then(|| {
                        let before = collect(
                            series,
                            tier,
                            step,
                            from.saturating_sub(length),
                            from,
                            horizon,
                        );
                        before.iter().any(|p| p.stats.is_some()).then(|| Period {
                            summary: summarize(&before, meta.kind),
                            points: before,
                        })
                    })
                    .flatten();
                SeriesHistory {
                    name: (*name).to_owned(),
                    unit: meta.unit.clone(),
                    kind: Some(meta.kind),
                    summary: summarize(&points, meta.kind),
                    latest: latest(series),
                    points,
                    previous,
                }
            })
            .collect();
        HistoryAnswer {
            from,
            to,
            step_seconds: step,
            tier,
            series,
        }
    }
}

fn unknown(name: &str) -> SeriesHistory {
    SeriesHistory {
        name: name.to_owned(),
        unit: String::new(),
        kind: None,
        points: Vec::new(),
        latest: None,
        summary: Summary {
            min: None,
            mean: None,
            max: None,
            change: None,
        },
        previous: None,
    }
}

fn update_meta(series: &mut Series, sample: &Sample<'_>) {
    let meta = sample.meta;
    let same = series.meta.as_ref().is_some_and(|known| {
        known.unit == meta.unit
            && known.kind == meta.kind
            && known.provenance == meta.provenance
            && known.thresholds == meta.thresholds
    });
    if !same {
        series.meta = Some(SeriesMeta {
            unit: meta.unit.to_owned(),
            kind: meta.kind,
            provenance: meta.provenance,
            thresholds: meta.thresholds,
        });
    }
}

fn latest(series: &Series) -> Option<Latest> {
    let head = series.fine_head?;
    (0..FINE_POINTS as u64)
        .take_while(|back| *back <= head)
        .find_map(|back| {
            let step = head - back;
            let value = series.fine[Series::fine_slot(step)];
            (!value.is_nan()).then_some(Latest {
                time: step * FINE_STEP,
                value,
            })
        })
}

/// The points of `[from, to)` joined in steps of `step` seconds (a multiple of the tier step).
fn collect(series: &Series, tier: Tier, step: u64, from: u64, to: u64, horizon: u64) -> Vec<Point> {
    let tier_step = tier.step();
    let mut points = Vec::new();
    let mut start = from;
    while start < to {
        let mut joined = Accumulator::EMPTY;
        let mut lo = start / tier_step;
        let hi = (start + step).div_ceil(tier_step);
        while lo < hi {
            if lo * tier_step >= horizon
                && let Some(cell) = cell_of(series, tier, lo)
            {
                joined.add(
                    f64::from(cell.min),
                    f64::from(cell.mean),
                    f64::from(cell.max),
                    cell.last,
                );
            }
            lo += 1;
        }
        points.push(Point {
            time: start,
            stats: joined.cell().map(|cell| cell.stats()),
        });
        start += step;
    }
    points
}

#[allow(clippy::cast_possible_truncation)]
fn cell_of(series: &Series, tier: Tier, step: u64) -> Option<Cell> {
    match tier {
        Tier::Minute => series.minute.get(step),
        Tier::Five => series.five.get(step),
        Tier::Fine => {
            let head = series.fine_head?;
            if step > head || head - step >= FINE_POINTS as u64 {
                return None;
            }
            let value = series.fine[Series::fine_slot(step)];
            (!value.is_nan()).then_some(Cell {
                min: value as f32,
                mean: value as f32,
                max: value as f32,
                last: value,
            })
        }
    }
}

fn summarize(points: &[Point], kind: MeasurementKind) -> Summary {
    let mut min: Option<f64> = None;
    let mut max: Option<f64> = None;
    let mut sum = 0.0;
    let mut count = 0_u32;
    let mut first: Option<f64> = None;
    let mut previous: Option<f64> = None;
    let mut change = 0.0;
    let mut last = None;
    for stats in points.iter().filter_map(|p| p.stats) {
        min = Some(min.map_or(stats.min, |m| m.min(stats.min)));
        max = Some(max.map_or(stats.max, |m| m.max(stats.max)));
        sum += stats.mean;
        count += 1;
        first.get_or_insert(stats.last);
        if let Some(before) = previous {
            // A drop of a counter is a reset: the new value counts from 0.
            change += if stats.last >= before {
                stats.last - before
            } else {
                stats.last
            };
        }
        previous = Some(stats.last);
        last = Some(stats.last);
    }
    let mean = (count > 0).then(|| sum / f64::from(count));
    let change = match (kind, first, last) {
        (MeasurementKind::Counter, Some(_), Some(_)) => Some(change),
        (MeasurementKind::Gauge, Some(first), Some(last)) => Some(last - first),
        _ => None,
    };
    Summary {
        min,
        mean,
        max,
        change,
    }
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::duration_suboptimal_units)]
mod tests {
    use super::*;

    const START: u64 = 1_800_000_000 / 3600 * 3600;

    fn meta(kind: MeasurementKind) -> SampleMeta<'static> {
        SampleMeta {
            unit: "percent",
            kind,
            provenance: Provenance::Measured,
            thresholds: None,
        }
    }

    fn feed(
        store: &mut MetricsStore,
        now: u64,
        name: &str,
        value: Option<f64>,
        kind: MeasurementKind,
    ) {
        store.record(
            now,
            [Sample {
                name,
                meta: meta(kind),
                value,
            }],
        );
    }

    fn ask(
        store: &MetricsStore,
        now: u64,
        name: &'static str,
        from: u64,
        to: u64,
        compare: bool,
    ) -> HistoryAnswer {
        store.query(
            now,
            7,
            &Query {
                names: &[name],
                from,
                to,
                max_points: 720,
                compare,
            },
        )
    }

    #[test]
    fn memory_per_series_is_fixed() {
        assert_eq!(SERIES_BYTES, 109_440);
        assert_eq!(MAX_SERIES * SERIES_BYTES, 10_506_240);
    }

    #[test]
    fn a_minute_closes_with_min_mean_max_and_last() {
        let mut store = MetricsStore::new(START);
        for (i, value) in [10.0, 20.0, 30.0].into_iter().enumerate() {
            feed(
                &mut store,
                START + 5 * i as u64,
                "cpu",
                Some(value),
                MeasurementKind::Gauge,
            );
        }
        // Still open: nothing in the minute tier.
        assert!(store.series[0].minute.get(START / 60).is_none());
        feed(
            &mut store,
            START + 60,
            "cpu",
            Some(99.0),
            MeasurementKind::Gauge,
        );
        let cell = store.series[0].minute.get(START / 60).unwrap();
        assert!((cell.min - 10.0).abs() < f32::EPSILON);
        assert!((cell.mean - 20.0).abs() < f32::EPSILON);
        assert!((cell.max - 30.0).abs() < f32::EPSILON);
        assert!((cell.last - 30.0).abs() < f64::EPSILON);
    }

    #[test]
    fn five_minutes_are_built_from_whole_minutes() {
        let mut store = MetricsStore::new(START);
        for minute in 0..6_u64 {
            feed(
                &mut store,
                START + minute * 60,
                "cpu",
                Some(minute as f64),
                MeasurementKind::Gauge,
            );
        }
        // Minutes 0 to 4 are one five-minute step; it closes when minute 5 arrives... after the
        // minute 4 is closed by minute 5, and the five by the tick that crosses the boundary.
        feed(
            &mut store,
            START + 6 * 60,
            "cpu",
            Some(6.0),
            MeasurementKind::Gauge,
        );
        let five = store.series[0].five.get(START / 300).unwrap();
        assert!((five.min - 0.0).abs() < f32::EPSILON);
        assert!((five.max - 4.0).abs() < f32::EPSILON);
        assert!((five.mean - 2.0).abs() < f32::EPSILON);
        assert!((five.last - 4.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_missing_value_is_a_gap_never_zero() {
        let mut store = MetricsStore::new(START);
        feed(&mut store, START, "cpu", Some(5.0), MeasurementKind::Gauge);
        feed(&mut store, START + 5, "cpu", None, MeasurementKind::Gauge);
        feed(
            &mut store,
            START + 10,
            "cpu",
            Some(7.0),
            MeasurementKind::Gauge,
        );
        let history = ask(&store, START + 10, "cpu", START, START + 15, false);
        assert_eq!(history.tier, Tier::Fine);
        let points = &history.series[0].points;
        assert_eq!(points.len(), 3);
        assert!(points[0].stats.is_some());
        assert!(points[1].stats.is_none());
        assert!((points[2].stats.unwrap().last - 7.0).abs() < f64::EPSILON);
    }

    #[test]
    fn a_long_silence_leaves_a_gap_in_the_minute_tier() {
        let mut store = MetricsStore::new(START);
        feed(&mut store, START, "cpu", Some(1.0), MeasurementKind::Gauge);
        feed(
            &mut store,
            START + 600,
            "cpu",
            Some(2.0),
            MeasurementKind::Gauge,
        );
        let ring = &store.series[0].minute;
        assert!(ring.get(START / 60).is_some());
        for gap in 1..10 {
            assert!(ring.get(START / 60 + gap).is_none(), "{gap}");
        }
    }

    #[test]
    fn rings_do_not_grow_and_keep_the_newest() {
        let mut store = MetricsStore::new(START);
        let days = 9 * SECONDS_PER_DAY;
        let mut now = START;
        while now < START + days {
            feed(
                &mut store,
                now,
                "cpu",
                Some((now % 100) as f64),
                MeasurementKind::Gauge,
            );
            now += 60;
        }
        let series = &store.series[0];
        assert_eq!(series.minute.len(), MINUTE_POINTS);
        assert_eq!(series.five.len(), FIVE_POINTS);
        assert_eq!(series.fine.len(), FINE_POINTS);
        let head = series.minute.head.unwrap();
        assert!(series.minute.get(head).is_some());
        assert!(series.minute.get(head - MINUTE_POINTS as u64).is_none());
        let five_head = series.five.head.unwrap();
        assert!(series.five.get(five_head - 2_015).is_some());
        assert!(series.five.get(five_head - 2_016).is_none());
    }

    #[test]
    fn at_most_ninety_six_series_and_the_rest_are_counted() {
        let mut store = MetricsStore::new(START);
        let names: Vec<String> = (0..100).map(|i| format!("m.s{i}")).collect();
        store.record(
            START,
            names.iter().map(|name| Sample {
                name,
                meta: meta(MeasurementKind::Gauge),
                value: Some(1.0),
            }),
        );
        assert_eq!(store.stats().series, MAX_SERIES);
        assert_eq!(store.stats().dropped_series, 4);
        assert_eq!(store.dropped_names()[0], "m.s96");
        assert_eq!(store.ring_bytes(), MAX_SERIES * SERIES_BYTES);
    }

    #[test]
    fn a_wanted_series_takes_the_place_of_the_last_one_that_is_not() {
        let mut store = MetricsStore::new(START);
        let names: Vec<String> = (0..MAX_SERIES).map(|i| format!("m.s{i}")).collect();
        for name in &names {
            store.restore_cell(
                name,
                Tier::Minute,
                START / 60 - 1,
                Cell {
                    min: 1.0,
                    mean: 1.0,
                    max: 1.0,
                    last: 1.0,
                },
            );
        }
        let last = names[MAX_SERIES - 1].as_str();
        store.make_room(&[last, "new.a", "m.s0"]);
        assert_eq!(store.series.len(), MAX_SERIES);
        assert!(store.index.contains_key(last), "a wanted one stays");
        assert_eq!(store.dropped_names(), [format!("m.s{}", MAX_SERIES - 2)]);
        feed(
            &mut store,
            START,
            "new.a",
            Some(2.0),
            MeasurementKind::Gauge,
        );
        let position = store.index["new.a"];
        assert!((latest(&store.series[position]).unwrap().value - 2.0).abs() < f64::EPSILON);
        // With every place wanted nothing is taken away.
        let wanted: Vec<&str> = store.index.keys().map(String::as_str).collect::<Vec<_>>();
        let mut wanted: Vec<String> = wanted.into_iter().map(str::to_owned).collect();
        wanted.push("new.b".to_owned());
        let wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
        store.make_room(&wanted);
        assert!(!store.index.contains_key("new.b"));
    }

    #[test]
    fn a_clock_that_goes_back_is_ignored() {
        let mut store = MetricsStore::new(START);
        feed(
            &mut store,
            START + 100,
            "cpu",
            Some(1.0),
            MeasurementKind::Gauge,
        );
        feed(
            &mut store,
            START + 50,
            "cpu",
            Some(2.0),
            MeasurementKind::Gauge,
        );
        assert_eq!(store.stats().clock_regressions, 1);
        assert!((latest(&store.series[0]).unwrap().value - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn the_tier_follows_the_range() {
        let store = MetricsStore::new(START);
        let now = START + 7 * SECONDS_PER_DAY;
        // Running for a week: the fine tier holds the last 15 minutes.
        assert_eq!(store.plan(now, now - 900, now, 720).0, Tier::Fine);
        // Started 10 minutes ago: the fine tier does not cover 15 minutes, the minute tier does.
        let new = MetricsStore::new(now - 600);
        assert_eq!(new.plan(now, now - 900, now, 720).0, Tier::Minute);
        let young = MetricsStore::new(now - 4_000);
        assert_eq!(young.plan(now, now - 900, now, 720).0, Tier::Fine);
        assert_eq!(young.plan(now, now - 3_600, now, 720), (Tier::Fine, 5));
        assert_eq!(young.plan(now, now - 6 * 3_600, now, 720).0, Tier::Minute);
        assert_eq!(
            young.plan(now, now - 24 * 3_600, now, 720),
            (Tier::Minute, 120)
        );
        assert_eq!(
            young.plan(now, now - 7 * SECONDS_PER_DAY, now, 720),
            (Tier::Five, 900)
        );
        assert_eq!(young.plan(now, now - 3_600, now, 2_000).1, 5);
    }

    #[test]
    fn joined_steps_are_whole_steps_aligned_in_time() {
        let mut store = MetricsStore::new(START - 10_000);
        for i in 0..(2 * 3600 / 5) {
            feed(
                &mut store,
                START + i * 5,
                "cpu",
                Some(i as f64),
                MeasurementKind::Gauge,
            );
        }
        let now = START + 7_195;
        let history = store.query(
            now,
            7,
            &Query {
                names: &["cpu"],
                from: now - 7_200 + 5,
                to: now,
                max_points: 720,
                compare: false,
            },
        );
        assert_eq!(history.tier, Tier::Fine);
        assert_eq!(history.step_seconds, 10);
        assert_eq!(history.from % 10, 0);
        let first = history.series[0].points[0];
        assert_eq!(first.time, history.from);
        let stats = first.stats.unwrap();
        assert!(stats.min <= stats.mean && stats.mean <= stats.max);
    }

    #[test]
    fn counters_sum_their_increases_and_a_drop_is_a_reset() {
        let mut store = MetricsStore::new(START - 10_000);
        for (i, value) in [10.0, 15.0, 20.0, 3.0, 8.0].into_iter().enumerate() {
            feed(
                &mut store,
                START + 5 * i as u64,
                "pkts",
                Some(value),
                MeasurementKind::Counter,
            );
        }
        let history = ask(&store, START + 20, "pkts", START, START + 25, false);
        let summary = history.series[0].summary;
        // 5 + 5 + (reset: 3) + 5
        assert_eq!(summary.change, Some(18.0));
        assert_eq!(summary.min, Some(3.0));
        assert_eq!(summary.max, Some(20.0));
    }

    #[test]
    fn a_gauge_changes_by_last_minus_first() {
        let mut store = MetricsStore::new(START - 10_000);
        for (i, value) in [50.0, 70.0, 40.0].into_iter().enumerate() {
            feed(
                &mut store,
                START + 5 * i as u64,
                "cpu",
                Some(value),
                MeasurementKind::Gauge,
            );
        }
        let history = ask(&store, START + 10, "cpu", START, START + 15, false);
        assert_eq!(history.series[0].summary.change, Some(-10.0));
        let mean = history.series[0].summary.mean.unwrap();
        assert!((mean - 160.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn the_previous_period_has_its_own_times_and_is_null_when_empty() {
        let mut store = MetricsStore::new(START - 10_000);
        for i in 0..40_u64 {
            feed(
                &mut store,
                START + 5 * i,
                "cpu",
                Some(i as f64),
                MeasurementKind::Gauge,
            );
        }
        let now = START + 195;
        let with = ask(&store, now, "cpu", START + 100, START + 200, true);
        let previous = with.series[0].previous.as_ref().unwrap();
        assert_eq!(previous.points.len(), with.series[0].points.len());
        assert_eq!(previous.points[0].time, with.from - (with.to - with.from));
        assert!(previous.summary.mean.is_some());
        let empty = ask(&store, now, "cpu", START - 5_000, START - 4_900, true);
        assert!(empty.series[0].previous.is_none());
        let without = ask(&store, now, "cpu", START + 100, START + 200, false);
        assert!(without.series[0].previous.is_none());
    }

    #[test]
    fn an_answer_never_has_more_points_than_asked_even_when_the_range_is_not_aligned() {
        let mut store = MetricsStore::new(START - 10_000);
        for i in 0..800_u64 {
            feed(
                &mut store,
                START + 5 * i,
                "cpu",
                Some(1.0),
                MeasurementKind::Gauge,
            );
        }
        let now = START + 3_999;
        for max_points in [10, 100, 720] {
            let history = store.query(
                now,
                7,
                &Query {
                    names: &["cpu"],
                    from: now - 3_600,
                    to: now,
                    max_points,
                    compare: true,
                },
            );
            let series = &history.series[0];
            assert!(series.points.len() <= max_points, "{max_points}");
            assert_eq!(history.step_seconds % 5, 0);
            assert!(
                series
                    .points
                    .iter()
                    .all(|p| p.time % history.step_seconds == 0)
            );
            if let Some(previous) = &series.previous {
                assert_eq!(previous.points.len(), series.points.len());
            }
        }
    }

    #[test]
    fn an_unknown_name_is_an_empty_series_without_a_kind() {
        let store = MetricsStore::new(START);
        let history = ask(&store, START + 100, "nope", START, START + 50, false);
        let series = &history.series[0];
        assert_eq!(series.kind, None);
        assert!(series.points.is_empty());
        assert_eq!(series.summary.mean, None);
    }

    #[test]
    fn data_older_than_the_retention_is_not_served() {
        let mut store = MetricsStore::new(START - 10_000);
        for minute in 0..30_u64 {
            feed(
                &mut store,
                START + minute * 60,
                "cpu",
                Some(1.0),
                MeasurementKind::Gauge,
            );
        }
        // The same data seen 2 days later with a retention of one day: hidden.
        let later = START + 2 * SECONDS_PER_DAY + 3_600;
        let history = store.query(
            later,
            1,
            &Query {
                names: &["cpu"],
                from: START,
                to: START + 1_800,
                max_points: 720,
                compare: false,
            },
        );
        assert_eq!(history.tier, Tier::Five);
        assert!(history.series[0].points.iter().all(|p| p.stats.is_none()));
    }

    #[test]
    fn finishing_the_open_steps_keeps_the_partial_minute() {
        let mut store = MetricsStore::new(START);
        feed(&mut store, START, "cpu", Some(4.0), MeasurementKind::Gauge);
        feed(
            &mut store,
            START + 5,
            "cpu",
            Some(6.0),
            MeasurementKind::Gauge,
        );
        store.finish_open_steps();
        let cell = store.series[0].minute.get(START / 60).unwrap();
        assert!((cell.mean - 5.0).abs() < f32::EPSILON);
        assert!(store.series[0].five.get(START / 300).is_some());
    }

    #[test]
    fn the_listing_has_the_oldest_point_and_the_description() {
        let mut store = MetricsStore::new(START);
        feed(&mut store, START, "cpu", Some(1.0), MeasurementKind::Gauge);
        feed(
            &mut store,
            START + 60,
            "cpu",
            Some(2.0),
            MeasurementKind::Gauge,
        );
        let list = store.list();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].meta.unit, "percent");
        assert_eq!(list[0].oldest, Some(START / 60 * 60));
    }
}
