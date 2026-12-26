// SPDX-License-Identifier: GPL-3.0-or-later

//! The minutes of the reception quality history (tasks 226 and 423): in RAM until the configured
//! interval, then appended to one segment file for each UTC day in `<data>/metrics/`, with the
//! frames, the CRC and the append of the metrics history (`segment.rs`).
//!
//! These minutes do not live in the rings of `MetricsStore`: they are kept up to a year, carry
//! the count of the samples and of the unavailable ones, and follow their own prefixes and
//! retention. A query reads the files of its days and the minutes still in RAM; nothing is kept
//! twice in memory.
//!
//! Frame data: `UTC day (u32) | series (u16)`, then for each series `name length (u8) | name |
//! bytes (u32) | minutes`. A minute is `flags (u8) | minute of the day (u16) | samples (u32)`,
//! then `unavailable (u32)` when it is not zero, then the values: none, one (the minute was
//! constant) or `min, mean, max, last` (`f64` little endian).

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::segment::{
    Reader, append_frame, dated_files, dated_path, ensure_dir, seal_frame, trim_damaged,
    walk_frames,
};

/// Extension of the segment files of the quality history.
pub const QUALITY_EXTENSION: &str = "swq";
/// Most minutes waiting in RAM: the longest interval between two writes (a day) and an hour. With
/// a disk that refuses every write the oldest are dropped and counted.
pub const MAX_PENDING_MINUTES: usize = 1_500;

const QUALITY_VERSION: u8 = 1;
const MINUTES_PER_DAY: i64 = 1_440;
/// Minutes in one frame, so a long interval never makes a frame too large to be read.
const FRAME_MINUTES: usize = 60;

const HAS_VALUES: u8 = 1;
const CONSTANT: u8 = 2;
const HAS_UNAVAILABLE: u8 = 4;

/// The aggregate of one measurement in one UTC minute.
#[derive(Clone, Debug, PartialEq)]
pub struct QualityMinute {
    /// The measurement name.
    pub name: &'static str,
    /// The minute and its values.
    pub point: QualityPoint,
}

/// The values of a minute, or of a bucket of minutes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct QualityPoint {
    /// The (first) minute, whole minutes since the Unix epoch (UTC).
    pub minute: i64,
    /// The smallest value; `None` when no value was available.
    pub min: Option<f64>,
    /// The mean of the values, weighted by the samples.
    pub mean: Option<f64>,
    /// The largest value.
    pub max: Option<f64>,
    /// The last value of the last minute.
    pub last: Option<f64>,
    /// How many values were folded.
    pub samples: u64,
    /// How many samples were unavailable.
    pub unavailable: u64,
}

/// A name of the history with its newest minute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QualityName {
    /// The measurement name.
    pub name: String,
    /// Its newest minute, whole minutes since the Unix epoch.
    pub last_minute: i64,
}

#[derive(Debug, Default)]
struct State {
    /// The finished minutes that are not on the disk, oldest first.
    pending: VecDeque<Vec<QualityMinute>>,
    /// The newest minute of each name.
    names: BTreeMap<String, i64>,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    state: Mutex<State>,
}

/// The quality history: cheap to clone, every clone is the same history.
#[derive(Clone, Debug)]
pub struct QualityStore {
    inner: Arc<Inner>,
}

fn day_of(minute: i64) -> Option<u64> {
    u64::try_from(minute.div_euclid(MINUTES_PER_DAY)).ok()
}

fn put_count(data: &mut Vec<u8>, count: u64) {
    data.extend_from_slice(&u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
}

fn encode_point(data: &mut Vec<u8>, point: &QualityPoint) {
    let values = match (point.min, point.mean, point.max, point.last) {
        (Some(min), Some(mean), Some(max), Some(last)) => Some([min, mean, max, last]),
        _ => None,
    };
    let constant = values.filter(|v| v.iter().all(|x| x.to_bits() == v[0].to_bits()));
    let mut flags = 0;
    if values.is_some() {
        flags |= HAS_VALUES;
    }
    if constant.is_some() {
        flags |= CONSTANT;
    }
    if point.unavailable > 0 {
        flags |= HAS_UNAVAILABLE;
    }
    data.push(flags);
    let of_day = u16::try_from(point.minute.rem_euclid(MINUTES_PER_DAY)).unwrap_or(0);
    data.extend_from_slice(&of_day.to_le_bytes());
    put_count(data, point.samples);
    if point.unavailable > 0 {
        put_count(data, point.unavailable);
    }
    let count = if constant.is_some() { 1 } else { 4 };
    for value in values.iter().flatten().take(count) {
        data.extend_from_slice(&value.to_le_bytes());
    }
}

fn read_f64(reader: &mut Reader<'_>) -> Option<f64> {
    Some(f64::from_le_bytes(reader.take(8)?.try_into().ok()?))
}

fn decode_point(reader: &mut Reader<'_>, day: u32) -> Option<QualityPoint> {
    let flags = reader.u8()?;
    let of_day = reader.u16()?;
    let samples = reader.u32()?;
    let unavailable = if flags & HAS_UNAVAILABLE == 0 {
        0
    } else {
        reader.u32()?
    };
    let values = if flags & HAS_VALUES == 0 {
        None
    } else if flags & CONSTANT == 0 {
        let mut values = [0.0; 4];
        for value in &mut values {
            *value = read_f64(reader)?;
        }
        Some(values)
    } else {
        Some([read_f64(reader)?; 4])
    };
    Some(QualityPoint {
        minute: i64::from(day) * MINUTES_PER_DAY + i64::from(of_day),
        min: values.map(|v| v[0]),
        mean: values.map(|v| v[1]),
        max: values.map(|v| v[2]),
        last: values.map(|v| v[3]),
        samples: u64::from(samples),
        unavailable: u64::from(unavailable),
    })
}

/// The frame of the rows of one UTC day.
fn encode_frame(day: u64, rows: &[&QualityMinute]) -> Option<Vec<u8>> {
    let mut series: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for row in rows {
        encode_point(series.entry(row.name).or_default(), &row.point);
    }
    let mut data = Vec::new();
    data.extend_from_slice(&u32::try_from(day).ok()?.to_le_bytes());
    data.extend_from_slice(&u16::try_from(series.len()).ok()?.to_le_bytes());
    for (name, points) in series {
        data.push(u8::try_from(name.len()).ok()?);
        data.extend_from_slice(name.as_bytes());
        data.extend_from_slice(&u32::try_from(points.len()).ok()?.to_le_bytes());
        data.extend_from_slice(&points);
    }
    seal_frame(QUALITY_VERSION, &data)
}

/// Gives the day, the name and the encoded minutes of each series of a frame to `visit`. Returns
/// whether the frame was well formed.
fn visit_frame(data: &[u8], mut visit: impl FnMut(u32, &str, &[u8])) -> bool {
    let mut reader = Reader { data, at: 0 };
    let (Some(day), Some(count)) = (reader.u32(), reader.u16()) else {
        return false;
    };
    for _ in 0..count {
        let Some(name) = reader
            .u8()
            .and_then(|length| reader.take(usize::from(length)))
            .and_then(|name| std::str::from_utf8(name).ok())
        else {
            return false;
        };
        let Some(points) = reader.u32().and_then(|length| reader.take(length as usize)) else {
            return false;
        };
        visit(day, name, points);
    }
    true
}

/// The minutes of a series, decoded until the first that is not whole.
fn points_of(bytes: &[u8], day: u32) -> impl Iterator<Item = QualityPoint> + '_ {
    let mut reader = Reader { data: bytes, at: 0 };
    std::iter::from_fn(move || {
        if reader.at >= reader.data.len() {
            None
        } else {
            decode_point(&mut reader, day)
        }
    })
}

fn smaller(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    a.map_or(b, |a| Some(b.map_or(a, |b| a.min(b))))
}

fn larger(a: Option<f64>, b: Option<f64>) -> Option<f64> {
    a.map_or(b, |a| Some(b.map_or(a, |b| a.max(b))))
}

impl QualityPoint {
    /// Joins `later` to this point: the smallest and the largest value, the mean weighted by the
    /// samples, the last value of `later`, and the sums of the counts.
    #[allow(clippy::cast_precision_loss)] // sample counts far below 2^52
    pub fn join(&mut self, later: &Self) {
        self.mean = match (self.mean, later.mean) {
            (Some(a), Some(b)) => {
                let (left, right) = (self.samples as f64, later.samples as f64);
                Some(if left + right > 0.0 {
                    (a * left + b * right) / (left + right)
                } else {
                    b
                })
            }
            (a, b) => a.or(b),
        };
        self.min = smaller(self.min, later.min);
        self.max = larger(self.max, later.max);
        self.last = later.last;
        self.samples += later.samples;
        self.unavailable += later.unavailable;
    }
}

/// The minutes joined in buckets of `bucket` minutes counted from `from`.
fn buckets(minutes: BTreeMap<i64, QualityPoint>, from: i64, bucket: i64) -> Vec<QualityPoint> {
    if bucket <= 1 {
        return minutes.into_values().collect();
    }
    let mut points: Vec<QualityPoint> = Vec::new();
    for (minute, mut point) in minutes {
        point.minute = from + (minute - from) / bucket * bucket;
        match points.last_mut() {
            Some(open) if open.minute == point.minute => open.join(&point),
            _ => points.push(point),
        }
    }
    points
}

impl QualityStore {
    /// A history that keeps its files in `dir` (`<data>/metrics`). Nothing is read or written
    /// until [`Self::open`] or the first [`Self::flush`].
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                dir,
                state: Mutex::new(State::default()),
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn note_name(state: &mut State, name: &str, minute: i64) {
        match state.names.get_mut(name) {
            Some(newest) => *newest = minute.max(*newest),
            None => {
                state.names.insert(name.to_owned(), minute);
            }
        }
    }

    /// Reads the names the files hold and cuts a damaged end (a power cut during a write) off the
    /// file that is still growing. `now` is in Unix seconds. Blocks on the file system.
    pub fn open(&self, now: u64) {
        for (day, path) in dated_files(&self.inner.dir, QUALITY_EXTENSION) {
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            let mut newest: BTreeMap<String, i64> = BTreeMap::new();
            let walk = walk_frames(&bytes, QUALITY_VERSION, |data| {
                visit_frame(data, |day, name, points| {
                    if let Some(last) = points_of(points, day).map(|p| p.minute).max() {
                        match newest.get_mut(name) {
                            Some(found) => *found = last.max(*found),
                            None => {
                                newest.insert(name.to_owned(), last);
                            }
                        }
                    }
                })
            });
            trim_damaged(&path, day, now, bytes.len(), walk);
            let mut state = self.state();
            for (name, minute) in newest {
                Self::note_name(&mut state, &name, minute);
            }
        }
    }

    /// Adds a finished minute (all its names) in RAM; never touches the disk. Returns how many
    /// old minutes were dropped because too many wait.
    #[allow(clippy::must_use_candidate)] // The count is only for the counters.
    pub fn push(&self, rows: Vec<QualityMinute>) -> usize {
        if rows.is_empty() {
            return 0;
        }
        let mut state = self.state();
        for row in &rows {
            Self::note_name(&mut state, row.name, row.point.minute);
        }
        state.pending.push_back(rows);
        let excess = state.pending.len().saturating_sub(MAX_PENDING_MINUTES);
        state.pending.drain(..excess);
        excess
    }

    /// Minutes waiting in RAM.
    #[must_use]
    pub fn pending_minutes(&self) -> usize {
        self.state().pending.len()
    }

    /// Appends the minutes that wait in RAM to the files of their days and syncs each file once
    /// for each hour of data. Returns how many rows were written. Only one thread flushes.
    ///
    /// # Errors
    /// The first error of the file system; the minutes not written stay in RAM.
    pub fn flush(&self) -> io::Result<u64> {
        let mut written = 0;
        loop {
            // The lock is not held during the write: a reader and the recorder never wait for it.
            let (minutes, day, frame, rows) = {
                let state = self.state();
                let Some(day) = state.pending.front().map(|rows| day_of_rows(rows)) else {
                    return Ok(written);
                };
                let batch: Vec<&Vec<QualityMinute>> = state
                    .pending
                    .iter()
                    .take(FRAME_MINUTES)
                    .take_while(|rows| day_of_rows(rows) == day)
                    .collect();
                let rows: Vec<&QualityMinute> = batch.iter().flat_map(|rows| rows.iter()).collect();
                let frame = day.and_then(|day| encode_frame(day, &rows));
                (batch.len(), day, frame, rows.len())
            };
            // A minute before the epoch, or a name too long, cannot be stored: it is left out.
            if let (Some(day), Some(frame)) = (day, frame) {
                ensure_dir(&self.inner.dir)?;
                append_frame(&dated_path(&self.inner.dir, day, QUALITY_EXTENSION), &frame)?;
                written += rows as u64;
            }
            let mut state = self.state();
            let end = minutes.min(state.pending.len());
            state.pending.drain(..end);
        }
    }

    /// The names of the history, sorted, with their newest minute.
    #[must_use]
    pub fn names(&self) -> Vec<QualityName> {
        self.state()
            .names
            .iter()
            .map(|(name, last_minute)| QualityName {
                name: name.clone(),
                last_minute: *last_minute,
            })
            .collect()
    }

    /// The minutes `[from, to)` of each name, joined in buckets of `bucket` minutes counted from
    /// `from`, oldest first; an empty list for a name without any. Blocks on the file system.
    #[must_use]
    pub fn query(
        &self,
        names: &[String],
        from: i64,
        to: i64,
        bucket: u32,
    ) -> Vec<Vec<QualityPoint>> {
        // RAM first: a minute written meanwhile is then found on the disk, never in neither.
        let mut waiting: Vec<(usize, QualityPoint)> = Vec::new();
        for row in self.state().pending.iter().flatten() {
            if (from..to).contains(&row.point.minute)
                && let Some(index) = names.iter().position(|name| name == row.name)
            {
                waiting.push((index, row.point));
            }
        }
        let mut found: Vec<BTreeMap<i64, QualityPoint>> = vec![BTreeMap::new(); names.len()];
        let days = day_of(from.max(0)).unwrap_or(0)..=day_of(to.max(1) - 1).unwrap_or(0);
        let mut files = dated_files(&self.inner.dir, QUALITY_EXTENSION);
        files.retain(|(day, _)| days.contains(day));
        files.sort_unstable_by_key(|(day, _)| *day);
        for (_, path) in files {
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            walk_frames(&bytes, QUALITY_VERSION, |data| {
                visit_frame(data, |day, name, points| {
                    if let Some(index) = names.iter().position(|wanted| wanted == name) {
                        // A minute written again (a restart within it) replaces the earlier one.
                        found[index].extend(
                            points_of(points, day)
                                .filter(|point| (from..to).contains(&point.minute))
                                .map(|point| (point.minute, point)),
                        );
                    }
                })
            });
        }
        for (index, point) in waiting {
            found[index].insert(point.minute, point);
        }
        found
            .into_iter()
            .map(|minutes| buckets(minutes, from, i64::from(bucket)))
            .collect()
    }

    /// Deletes the files whose whole day is before `cutoff` (a minute) and forgets the names
    /// whose newest minute is older. Returns how many files were deleted.
    #[allow(clippy::must_use_candidate)] // The count is only for the counters.
    pub fn prune(&self, cutoff: i64) -> usize {
        self.state().names.retain(|_, newest| *newest >= cutoff);
        let Some(first_kept) = day_of(cutoff) else {
            return 0;
        };
        dated_files(&self.inner.dir, QUALITY_EXTENSION)
            .into_iter()
            .filter(|(day, _)| *day < first_kept)
            .filter(|(_, path)| fs::remove_file(path).is_ok())
            .count()
    }
}

fn day_of_rows(rows: &[QualityMinute]) -> Option<u64> {
    rows.first().and_then(|row| day_of(row.point.minute))
}

#[cfg(test)]
#[path = "quality_tests.rs"]
mod tests;
