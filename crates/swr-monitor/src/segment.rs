// SPDX-License-Identifier: GPL-3.0-or-later

//! The metrics history on the disk (task 406, ADR-044 decision 5): one segment file for each UTC
//! day in `<data>/metrics/`, to which a flush **appends** one checked frame. A frame is
//! `length (u32) | format version (u8) | CRC-32 (u32) | data`; reading stops at the first frame
//! that is cut or fails its CRC and keeps what came before it.
//!
//! Frame data: `minute_from (u64) | minute_count (u32) | five_from (u64) | five_count (u32) |
//! series (u16)`, then for each series `name length (u8) | name | minute cells | five cells`. A
//! cell is `min, mean, max (f32 little endian) | last (f64 little endian)`; a gap is NaN.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use crate::series::{Cell, FIVE_POINTS, FIVE_STEP, MINUTE_POINTS, MINUTE_STEP, MetricsStore, Tier};

/// Version of the frame format.
pub const FORMAT_VERSION: u8 = 1;
/// Name of the directory in the data tree.
pub const METRICS_DIR: &str = "metrics";
/// Extension of a segment file.
pub const SEGMENT_EXTENSION: &str = "swm";
/// Header of a frame: length, version, CRC.
const HEADER_BYTES: usize = 9;
/// A frame larger than this is not read (a corrupt length must not allocate gigabytes).
const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
const CELL_BYTES: usize = 20;
const SECONDS_PER_DAY: u64 = 86_400;

/// The CRC of each byte value, so a month of segments is checked a byte at a time, not a bit.
const CRC_TABLE: [u32; 256] = {
    let mut table = [0_u32; 256];
    let mut index = 0;
    while index < 256 {
        // The index is below 256: nothing is cut.
        #[allow(clippy::cast_possible_truncation)]
        let mut crc = index as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
            bit += 1;
        }
        table[index] = crc;
        index += 1;
    }
    table
};

/// CRC-32 (IEEE) of `data`.
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in data {
        let index = (crc ^ u32::from(*byte)) & 0xFF;
        crc = (crc >> 8) ^ CRC_TABLE[index as usize];
    }
    !crc
}

/// The frame of `data`: length, version and CRC before it. `None` for more than 4 GiB.
pub(crate) fn seal_frame(version: u8, data: &[u8]) -> Option<Vec<u8>> {
    let mut frame = Vec::with_capacity(HEADER_BYTES + data.len());
    frame.extend_from_slice(&u32::try_from(data.len()).ok()?.to_le_bytes());
    frame.push(version);
    frame.extend_from_slice(&crc32(data).to_le_bytes());
    frame.extend_from_slice(data);
    Some(frame)
}

/// What the reading of the bytes of a segment found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Walk {
    /// Frames accepted.
    pub(crate) frames: usize,
    /// Bytes up to the end of the last frame accepted.
    pub(crate) valid: usize,
    /// The reading stopped at a whole frame of another format version: nothing is damaged.
    pub(crate) foreign: bool,
}

/// Gives the data of each frame of `bytes` to `accept`, until the first frame that is cut, fails
/// its CRC, has another version or is refused.
pub(crate) fn walk_frames(
    bytes: &[u8],
    version: u8,
    mut accept: impl FnMut(&[u8]) -> bool,
) -> Walk {
    let mut walk = Walk::default();
    while let Some(header) = bytes.get(walk.valid..walk.valid + HEADER_BYTES) {
        let length = u32::from_le_bytes([header[0], header[1], header[2], header[3]]) as usize;
        let crc = u32::from_le_bytes([header[5], header[6], header[7], header[8]]);
        if length > MAX_FRAME_BYTES {
            break;
        }
        let start = walk.valid + HEADER_BYTES;
        let Some(data) = bytes.get(start..start + length) else {
            break;
        };
        if crc32(data) != crc {
            break;
        }
        if header[4] != version {
            // A block of zeros left by a power cut passes the CRC of no data: it is damage.
            walk.foreign = length > 0;
            break;
        }
        if !accept(data) {
            break;
        }
        walk.frames += 1;
        walk.valid = start + length;
    }
    walk
}

/// Cuts a damaged end off a segment that may still grow (the file of today or of yesterday): a
/// frame appended after a damaged one would never be read again. Other files stay as they are.
pub(crate) fn trim_damaged(path: &Path, day: u64, now: u64, length: usize, walk: Walk) {
    if walk.valid < length && !walk.foreign && (day + 2) * SECONDS_PER_DAY > now {
        // A failure leaves the file as it was: the history after the damage is not read.
        let _ = OpenOptions::new()
            .write(true)
            .open(path)
            .and_then(|file| file.set_len(walk.valid as u64));
    }
}

/// Appends a frame to a segment and syncs it. A write that fails is cut off again, so the frames
/// of a later write are not hidden behind half a frame.
pub(crate) fn append_frame(path: &Path, frame: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o640);
    }
    let mut file = options.open(path)?;
    let before = file.metadata()?.len();
    let written = file.write_all(frame).and_then(|()| file.sync_data());
    if written.is_err() {
        let _ = file.set_len(before);
    }
    written
}

/// What one flush writes: the frames of the days it touches and what they cover.
#[derive(Debug)]
pub struct FlushBatch {
    /// `(UTC day number since the epoch, encoded frame)`, oldest day first.
    pub frames: Vec<(u64, Vec<u8>)>,
    /// Last minute step the frames contain.
    pub minute_through: Option<u64>,
    /// Last five-minute step the frames contain.
    pub five_through: Option<u64>,
    /// Minutes that had left the ring before they could be written.
    pub lost_minutes: u64,
}

impl FlushBatch {
    /// Bytes the batch writes.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(|(_, frame)| frame.len()).sum()
    }
}

fn day_of_minute(step: u64) -> u64 {
    step * MINUTE_STEP / SECONDS_PER_DAY
}

fn day_of_five(step: u64) -> u64 {
    step * FIVE_STEP / SECONDS_PER_DAY
}

impl MetricsStore {
    /// The frames for everything closed and not written yet: minutes up to `minute_through` and
    /// five-minute steps up to `five_through` (inclusive). `None` when nothing is pending.
    #[must_use]
    pub fn plan_flush(&mut self, minute_through: u64, five_through: u64) -> Option<FlushBatch> {
        let mut minute_from = self.flushed_minute.map_or(0, |m| m + 1);
        let mut lost = 0;
        if let Some(oldest) = self.oldest_step(Tier::Minute) {
            // Only what the rings still hold can be written; the rest is counted.
            if minute_from < oldest && self.flushed_minute.is_some() {
                lost = oldest - minute_from;
            }
            minute_from = minute_from.max(oldest);
        } else {
            minute_from = minute_through + 1;
        }
        let mut five_from = self.flushed_five.map_or(0, |f| f + 1);
        five_from = match self.oldest_step(Tier::Five) {
            Some(oldest) => five_from.max(oldest),
            None => five_through + 1,
        };
        let has_minutes = minute_from <= minute_through;
        let has_fives = five_from <= five_through;
        if !has_minutes && !has_fives {
            return None;
        }
        // One frame for each UTC day, so a segment file never holds data of another day.
        let mut days: Vec<u64> = Vec::new();
        if has_minutes {
            days.extend(day_of_minute(minute_from)..=day_of_minute(minute_through));
        }
        if has_fives {
            days.extend(day_of_five(five_from)..=day_of_five(five_through));
        }
        days.sort_unstable();
        days.dedup();
        let mut frames = Vec::new();
        for day in days {
            let day_minutes =
                (day * SECONDS_PER_DAY / MINUTE_STEP)..((day + 1) * SECONDS_PER_DAY / MINUTE_STEP);
            let day_fives =
                (day * SECONDS_PER_DAY / FIVE_STEP)..((day + 1) * SECONDS_PER_DAY / FIVE_STEP);
            let minutes = range_in(minute_from, minute_through, &day_minutes, has_minutes);
            let fives = range_in(five_from, five_through, &day_fives, has_fives);
            if let Some(frame) = self.encode(minutes, fives) {
                frames.push((day, frame));
            }
        }
        Some(FlushBatch {
            frames,
            minute_through: has_minutes.then_some(minute_through),
            five_through: has_fives.then_some(five_through),
            lost_minutes: lost,
        })
    }

    /// Marks a batch as written.
    pub fn commit_flush(&mut self, batch: &FlushBatch) {
        if let Some(minute) = batch.minute_through {
            self.flushed_minute = Some(minute);
        }
        if let Some(five) = batch.five_through {
            self.flushed_five = Some(five);
        }
        self.note_lost_minutes(batch.lost_minutes);
    }

    fn encode(&self, minutes: Option<(u64, u64)>, fives: Option<(u64, u64)>) -> Option<Vec<u8>> {
        let minute_cells = minutes.map(|(a, b)| self.cells(Tier::Minute, a, b));
        let five_cells = fives.map(|(a, b)| self.cells(Tier::Five, a, b));
        let (minute_from, minute_count) = minutes.map_or((0, 0), |(a, b)| (a, b - a + 1));
        let (five_from, five_count) = fives.map_or((0, 0), |(a, b)| (a, b - a + 1));
        let mut names: Vec<&str> = Vec::new();
        for (name, _) in minute_cells
            .iter()
            .flatten()
            .chain(five_cells.iter().flatten())
        {
            if !names.contains(name) {
                names.push(*name);
            }
        }
        if names.is_empty() {
            return None;
        }
        let mut data = Vec::new();
        data.extend_from_slice(&minute_from.to_le_bytes());
        data.extend_from_slice(&u32::try_from(minute_count).ok()?.to_le_bytes());
        data.extend_from_slice(&five_from.to_le_bytes());
        data.extend_from_slice(&u32::try_from(five_count).ok()?.to_le_bytes());
        data.extend_from_slice(&u16::try_from(names.len()).ok()?.to_le_bytes());
        for name in names {
            data.push(u8::try_from(name.len()).ok()?);
            data.extend_from_slice(name.as_bytes());
            push_cells(&mut data, minute_cells.as_deref(), name, minute_count);
            push_cells(&mut data, five_cells.as_deref(), name, five_count);
        }
        seal_frame(FORMAT_VERSION, &data)
    }

    /// Applies the data of one frame to the store, skipping cells older than the rings hold or
    /// than `keep_after` (Unix seconds). Returns whether the data was well formed.
    pub fn apply_frame(&mut self, data: &[u8], now: u64, keep_after: u64) -> bool {
        let mut reader = Reader { data, at: 0 };
        let Some(header) = read_header(&mut reader) else {
            return false;
        };
        let minute_floor = (now / MINUTE_STEP).saturating_sub(MINUTE_POINTS as u64 - 1);
        let five_floor = (now / FIVE_STEP).saturating_sub(FIVE_POINTS as u64 - 1);
        let mut parsed: Vec<(String, Vec<Cell>, Vec<Cell>)> = Vec::new();
        for _ in 0..header.series {
            let Some(name_len) = reader.u8() else {
                return false;
            };
            let Some(name) = reader.take(usize::from(name_len)) else {
                return false;
            };
            let Ok(name) = std::str::from_utf8(name) else {
                return false;
            };
            let (Some(minutes), Some(fives)) = (
                reader.cells(header.minute_count),
                reader.cells(header.five_count),
            ) else {
                return false;
            };
            parsed.push((name.to_owned(), minutes, fives));
        }
        // Only a whole frame is applied.
        for (name, minutes, fives) in parsed {
            for (offset, cell) in minutes.into_iter().enumerate() {
                let step = header.minute_from + offset as u64;
                if cell.has_value() && step >= minute_floor && step * MINUTE_STEP >= keep_after {
                    self.restore_cell(&name, Tier::Minute, step, cell);
                }
            }
            for (offset, cell) in fives.into_iter().enumerate() {
                let step = header.five_from + offset as u64;
                if cell.has_value() && step >= five_floor && step * FIVE_STEP >= keep_after {
                    self.restore_cell(&name, Tier::Five, step, cell);
                }
            }
        }
        if header.minute_count > 0 {
            let last = header.minute_from + u64::from(header.minute_count) - 1;
            self.flushed_minute = Some(self.flushed_minute.map_or(last, |m| m.max(last)));
        }
        if header.five_count > 0 {
            let last = header.five_from + u64::from(header.five_count) - 1;
            self.flushed_five = Some(self.flushed_five.map_or(last, |f| f.max(last)));
        }
        true
    }
}

fn range_in(
    from: u64,
    through: u64,
    day: &std::ops::Range<u64>,
    present: bool,
) -> Option<(u64, u64)> {
    if !present {
        return None;
    }
    let start = from.max(day.start);
    let end = through.min(day.end - 1);
    (start <= end).then_some((start, end))
}

/// The cells of one series in a range, by name.
type NamedCells<'a> = (&'a str, Vec<Option<Cell>>);

fn push_cells(data: &mut Vec<u8>, cells: Option<&[NamedCells<'_>]>, name: &str, count: u64) {
    let found = cells.and_then(|all| all.iter().find(|(n, _)| *n == name));
    for offset in 0..usize::try_from(count).unwrap_or(0) {
        let cell = found.and_then(|(_, cells)| cells.get(offset).copied().flatten());
        let (min, mean, max, last) = cell.map_or((f32::NAN, f32::NAN, f32::NAN, f64::NAN), |c| {
            (c.min, c.mean, c.max, c.last)
        });
        data.extend_from_slice(&min.to_le_bytes());
        data.extend_from_slice(&mean.to_le_bytes());
        data.extend_from_slice(&max.to_le_bytes());
        data.extend_from_slice(&last.to_le_bytes());
    }
}

struct FrameHeader {
    minute_from: u64,
    minute_count: u32,
    five_from: u64,
    five_count: u32,
    series: u16,
}

fn read_header(reader: &mut Reader<'_>) -> Option<FrameHeader> {
    Some(FrameHeader {
        minute_from: reader.u64()?,
        minute_count: reader.u32()?,
        five_from: reader.u64()?,
        five_count: reader.u32()?,
        series: reader.u16()?,
    })
}

pub(crate) struct Reader<'a> {
    pub(crate) data: &'a [u8],
    pub(crate) at: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(count)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }

    pub(crate) fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub(crate) fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    pub(crate) fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    fn cells(&mut self, count: u32) -> Option<Vec<Cell>> {
        let count = usize::try_from(count).ok()?;
        // The remaining bytes bound the allocation.
        if count.checked_mul(CELL_BYTES)? > self.data.len() - self.at {
            return None;
        }
        let mut cells = Vec::with_capacity(count);
        for _ in 0..count {
            let raw = self.take(CELL_BYTES)?;
            let f32_at =
                |i: usize| f32::from_le_bytes([raw[i], raw[i + 1], raw[i + 2], raw[i + 3]]);
            let mut last = [0_u8; 8];
            last.copy_from_slice(&raw[12..20]);
            cells.push(Cell {
                min: f32_at(0),
                mean: f32_at(4),
                max: f32_at(8),
                last: f64::from_le_bytes(last),
            });
        }
        Some(cells)
    }
}

/// Path of the segment of a UTC day (days since the epoch).
#[must_use]
pub fn segment_path(dir: &Path, day: u64) -> PathBuf {
    dated_path(dir, day, SEGMENT_EXTENSION)
}

/// Path of the file of a UTC day with an extension.
pub(crate) fn dated_path(dir: &Path, day: u64, extension: &str) -> PathBuf {
    let (year, month, date) = civil_from_days(day);
    dir.join(format!("{year:04}{month:02}{date:02}.{extension}"))
}

#[cfg(test)]
fn day_of_file_name(name: &str) -> Option<u64> {
    day_of_dated_name(name, SEGMENT_EXTENSION)
}

/// The day number (since the epoch) of the name of a file of a day, `None` for any other name.
fn day_of_dated_name(name: &str, extension: &str) -> Option<u64> {
    let stem = name.strip_suffix(extension)?.strip_suffix('.')?;
    if stem.len() != 8 || !stem.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let year: i64 = stem[0..4].parse().ok()?;
    let month: u32 = stem[4..6].parse().ok()?;
    let date: u32 = stem[6..8].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    u64::try_from(days_from_civil(year, month, date)).ok()
}

// Calendar conversions (proleptic Gregorian, UTC), after Howard Hinnant's public-domain
// algorithms.
fn days_from_civil(year: i64, month: u32, day: u32) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let month = i64::from(month);
    let shifted = if month > 2 { month - 3 } else { month + 9 };
    let day_of_year = (153 * shifted + 2) / 5 + i64::from(day) - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: u64) -> (i64, u32, u32) {
    let days = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = days.div_euclid(146_097);
    let day_of_era = days.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted = (5 * day_of_year + 2) / 153;
    let day = u32::try_from(day_of_year - (153 * shifted + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    })
    .unwrap_or(1);
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// Creates the metrics directory (`0750` on Unix) when it does not exist.
///
/// # Errors
/// The error of the file system.
pub fn ensure_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o750)
            .create(dir)
    }
    #[cfg(not(unix))]
    {
        fs::create_dir_all(dir)
    }
}

/// Appends the frames of a batch to the segments of their days and syncs each file once.
///
/// # Errors
/// The first error of the file system; frames written before it stay written (the caller does
/// not commit the batch, so the next flush writes the whole range again; a repeated frame only
/// repeats cells that a later restore ignores because steps must grow).
pub fn write_batch(dir: &Path, batch: &FlushBatch) -> io::Result<()> {
    ensure_dir(dir)?;
    for (day, frame) in &batch.frames {
        append_frame(&segment_path(dir, *day), frame)?;
    }
    Ok(())
}

/// What a restore found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RestoreReport {
    /// Segment files read.
    pub files: usize,
    /// Frames applied.
    pub frames: usize,
    /// Files whose reading ended early on a cut or corrupt frame.
    pub damaged_files: usize,
    /// Files that could not be opened.
    pub unreadable_files: usize,
}

/// Reads the segments in date order into `store`. A missing directory is an empty history; a file
/// that cannot be read is skipped.
pub fn restore(store: &mut MetricsStore, dir: &Path, now: u64, keep_days: u32) -> RestoreReport {
    let mut report = RestoreReport::default();
    let keep_after = now.saturating_sub(u64::from(keep_days) * SECONDS_PER_DAY);
    let mut files = segment_files(dir);
    files.sort_unstable_by_key(|(day, _)| *day);
    for (day, path) in files {
        if (day + 1) * SECONDS_PER_DAY <= keep_after {
            continue;
        }
        let mut bytes = Vec::new();
        if File::open(&path)
            .and_then(|mut file| file.read_to_end(&mut bytes))
            .is_err()
        {
            report.unreadable_files += 1;
            continue;
        }
        report.files += 1;
        let walk = walk_frames(&bytes, FORMAT_VERSION, |data| {
            store.apply_frame(data, now, keep_after)
        });
        report.frames += walk.frames;
        if walk.valid < bytes.len() {
            report.damaged_files += 1;
            trim_damaged(&path, day, now, bytes.len(), walk);
        }
    }
    report
}

fn segment_files(dir: &Path) -> Vec<(u64, PathBuf)> {
    dated_files(dir, SEGMENT_EXTENSION)
}

/// The files of a UTC day with an extension, in no order.
pub(crate) fn dated_files(dir: &Path, extension: &str) -> Vec<(u64, PathBuf)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let day = day_of_dated_name(name.to_str()?, extension)?;
            Some((day, entry.path()))
        })
        .collect()
}

/// Deletes the segments whose whole day is older than the retention. Returns how many.
pub fn delete_expired(dir: &Path, now: u64, keep_days: u32) -> usize {
    let keep_after = now.saturating_sub(u64::from(keep_days) * SECONDS_PER_DAY);
    segment_files(dir)
        .into_iter()
        .filter(|(day, _)| (day + 1) * SECONDS_PER_DAY <= keep_after)
        .filter(|(_, path)| fs::remove_file(path).is_ok())
        .count()
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::duration_suboptimal_units)]
mod tests {
    use super::*;
    use crate::series::{Sample, SampleMeta};
    use crate::source::{MeasurementKind, Provenance};

    const DAY: u64 = 20_000;
    const START: u64 = DAY * SECONDS_PER_DAY + 3_600;

    fn fill(store: &mut MetricsStore, from: u64, to: u64) {
        let mut now = from;
        while now < to {
            store.record(
                now,
                ["cpu", "pkts"].into_iter().map(|name| Sample {
                    name,
                    meta: SampleMeta {
                        unit: "u",
                        kind: if name == "pkts" {
                            MeasurementKind::Counter
                        } else {
                            MeasurementKind::Gauge
                        },
                        provenance: Provenance::Measured,
                        thresholds: None,
                    },
                    value: Some((now - from) as f64),
                }),
            );
            now += 5;
        }
    }

    /// What the service does at `now`: close the steps, then plan the flush of what is closed.
    fn plan(store: &mut MetricsStore, now: u64) -> Option<FlushBatch> {
        store.record(now, []);
        store.plan_flush(now / 60 - 1, now / 300 - 1)
    }

    #[test]
    fn crc32_matches_the_standard_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn day_names_round_trip() {
        for day in [0_u64, 19_000, DAY, 25_000] {
            let path = segment_path(Path::new("m"), day);
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            assert_eq!(day_of_file_name(&name), Some(day), "{name}");
        }
        assert_eq!(
            segment_path(Path::new("m"), 0).file_name().unwrap(),
            "19700101.swm"
        );
        for bad in [
            "x.swm",
            "20250101.txt",
            "2025010.swm",
            "20251301.swm",
            "20250132.swm",
        ] {
            assert_eq!(day_of_file_name(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_flush_then_a_restore_gives_the_same_history() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 1_800);
        let now = START + 1_800;
        let batch = plan(&mut store, now).expect("something to write");
        assert_eq!(batch.frames.len(), 1);
        write_batch(dir.path(), &batch).unwrap();
        store.commit_flush(&batch);
        assert!(plan(&mut store, now).is_none());

        let mut restored = MetricsStore::new(now);
        let report = restore(&mut restored, dir.path(), now, 7);
        assert_eq!(report.frames, 1);
        assert_eq!(report.damaged_files, 0);
        let first = START / 60;
        for step in first..first + 29 {
            for (a, b) in store
                .cells(Tier::Minute, step, step)
                .into_iter()
                .zip(restored.cells(Tier::Minute, step, step))
            {
                assert_eq!(a, b);
            }
        }
        assert_eq!(restored.flushed_minute, Some(now / 60 - 1));
        let five = restored.cells(Tier::Five, START / 300, START / 300);
        assert_eq!(five.len(), 2);
    }

    #[test]
    fn frames_are_appended_to_the_segment_of_their_day() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 1_200);
        let first = plan(&mut store, START + 1_200).unwrap();
        write_batch(dir.path(), &first).unwrap();
        store.commit_flush(&first);
        fill(&mut store, START + 1_200, START + 2_400);
        let second = plan(&mut store, START + 2_400).unwrap();
        write_batch(dir.path(), &second).unwrap();
        store.commit_flush(&second);
        let bytes = fs::read(segment_path(dir.path(), DAY)).unwrap();
        let mut scratch = MetricsStore::new(START);
        let walk = walk_frames(&bytes, FORMAT_VERSION, |data| {
            scratch.apply_frame(data, START + 2_400, 0)
        });
        let (frames, clean) = (walk.frames, walk.valid == bytes.len());
        assert!(clean);
        assert_eq!(frames, 2);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        // The second frame starts where the first ended: no cell is written twice.
        assert_eq!(second.minute_through, Some((START + 2_400) / 60 - 1));
    }

    #[test]
    fn a_batch_across_midnight_has_one_frame_for_each_day() {
        let mut store = MetricsStore::new(START);
        let midnight = (DAY + 1) * SECONDS_PER_DAY;
        fill(&mut store, midnight - 600, midnight + 600);
        let now = midnight + 600;
        let batch = plan(&mut store, now).unwrap();
        let days: Vec<u64> = batch.frames.iter().map(|(day, _)| *day).collect();
        assert_eq!(days, [DAY, DAY + 1]);
    }

    #[test]
    fn a_cut_frame_keeps_what_came_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 900);
        let first = plan(&mut store, START + 900).unwrap();
        write_batch(dir.path(), &first).unwrap();
        store.commit_flush(&first);
        fill(&mut store, START + 900, START + 1_800);
        let second = plan(&mut store, START + 1_800).unwrap();
        write_batch(dir.path(), &second).unwrap();
        let path = segment_path(dir.path(), DAY);
        let mut bytes = fs::read(&path).unwrap();
        bytes.truncate(bytes.len() - 7);
        fs::write(&path, &bytes).unwrap();

        let mut restored = MetricsStore::new(START + 1_800);
        let report = restore(&mut restored, dir.path(), START + 1_800, 7);
        assert_eq!(report.frames, 1);
        assert_eq!(report.damaged_files, 1);
        let step = START / 60;
        assert!(restored.cells(Tier::Minute, step, step)[0].1[0].is_some());
        let late = (START + 1_700) / 60;
        assert!(restored.cells(Tier::Minute, late, late).is_empty());
    }

    #[test]
    fn what_is_written_after_a_cut_frame_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 900);
        let first = plan(&mut store, START + 900).unwrap();
        write_batch(dir.path(), &first).unwrap();
        // A power cut in the middle of the second write.
        let path = segment_path(dir.path(), DAY);
        let whole = fs::read(&path).unwrap();
        for tail in [
            whole[..whole.len() / 2].to_vec(),
            vec![0; 4_096],
            vec![0; 5],
        ] {
            let mut bytes = whole.clone();
            bytes.extend_from_slice(&tail);
            fs::write(&path, &bytes).unwrap();

            let mut second = MetricsStore::new(START + 1_000);
            assert_eq!(
                restore(&mut second, dir.path(), START + 1_000, 7).damaged_files,
                1
            );
            fill(&mut second, START + 1_020, START + 1_900);
            let batch = plan(&mut second, START + 1_900).unwrap();
            write_batch(dir.path(), &batch).unwrap();

            let mut third = MetricsStore::new(START + 1_900);
            let report = restore(&mut third, dir.path(), START + 1_900, 7);
            assert_eq!((report.frames, report.damaged_files), (2, 0));
            let late = (START + 1_500) / 60;
            assert!(!third.cells(Tier::Minute, late, late).is_empty());
        }
    }

    #[test]
    fn a_file_of_a_later_format_or_of_an_old_day_is_left_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let path = segment_path(dir.path(), DAY);
        let later = seal_frame(99, b"data of a later version").unwrap();
        fs::write(&path, &later).unwrap();
        let mut store = MetricsStore::new(START);
        restore(&mut store, dir.path(), START, 7);
        assert_eq!(fs::read(&path).unwrap(), later);
        fs::write(&path, [1, 2, 3]).unwrap();
        restore(&mut store, dir.path(), START + 3 * 86_400, 7);
        assert_eq!(fs::read(&path).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn a_flipped_byte_fails_the_crc_and_stops_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 900);
        let batch = plan(&mut store, START + 900).unwrap();
        write_batch(dir.path(), &batch).unwrap();
        let path = segment_path(dir.path(), DAY);
        let mut bytes = fs::read(&path).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0xFF;
        fs::write(&path, &bytes).unwrap();
        let mut restored = MetricsStore::new(START + 900);
        let report = restore(&mut restored, dir.path(), START + 900, 7);
        assert_eq!((report.frames, report.damaged_files), (0, 1));
        assert!(
            restored
                .cells(Tier::Minute, START / 60, START / 60 + 10)
                .is_empty()
        );
    }

    #[test]
    fn garbage_and_unknown_versions_never_panic_or_allocate() {
        let dir = tempfile::tempdir().unwrap();
        let path = segment_path(dir.path(), DAY);
        for junk in [
            vec![],
            vec![1, 2, 3],
            vec![0xFF; 64],
            {
                let mut v = u32::MAX.to_le_bytes().to_vec();
                v.extend_from_slice(&[FORMAT_VERSION, 0, 0, 0, 0]);
                v
            },
            {
                let mut v = 4_u32.to_le_bytes().to_vec();
                v.extend_from_slice(&[99, 0, 0, 0, 0, 1, 2, 3, 4]);
                v
            },
        ] {
            fs::write(&path, &junk).unwrap();
            let mut store = MetricsStore::new(START);
            let report = restore(&mut store, dir.path(), START, 7);
            assert_eq!(report.frames, 0);
        }
        let mut store = MetricsStore::new(START);
        let report = restore(&mut store, &dir.path().join("missing"), START, 7);
        assert_eq!(report, RestoreReport::default());
    }

    #[test]
    fn data_older_than_the_retention_is_not_restored_and_its_file_is_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = MetricsStore::new(START);
        fill(&mut store, START, START + 900);
        let batch = plan(&mut store, START + 900).unwrap();
        write_batch(dir.path(), &batch).unwrap();
        let later = START + 9 * SECONDS_PER_DAY;
        let mut restored = MetricsStore::new(later);
        assert_eq!(restore(&mut restored, dir.path(), later, 7).files, 0);
        assert_eq!(delete_expired(dir.path(), later, 7), 1);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
        // One day later than the data, the file is still inside a retention of 7 days.
        fs::write(segment_path(dir.path(), DAY), b"").unwrap();
        assert_eq!(delete_expired(dir.path(), START + SECONDS_PER_DAY, 7), 0);
        // Other files are left alone.
        fs::write(dir.path().join("notes.txt"), b"x").unwrap();
        assert_eq!(delete_expired(dir.path(), later, 7), 1);
        assert!(dir.path().join("notes.txt").exists());
    }

    #[test]
    fn minutes_that_left_the_ring_are_counted_as_lost() {
        let mut store = MetricsStore::new(START);
        store.flushed_minute = Some(START / 60 - 1);
        fill(&mut store, START, START + 3 * SECONDS_PER_DAY);
        let now = START + 3 * SECONDS_PER_DAY;
        let batch = plan(&mut store, now).unwrap();
        assert!(batch.lost_minutes > 0);
        store.commit_flush(&batch);
        assert_eq!(store.stats().lost_minutes, batch.lost_minutes);
    }

    #[test]
    fn a_frame_of_ten_minutes_is_about_what_the_adr_calculated() {
        let mut store = MetricsStore::new(START);
        let names: Vec<String> = (0..96).map(|i| format!("m.series_{i:02}")).collect();
        let mut now = START;
        while now < START + 1_200 {
            store.record(
                now,
                names.iter().map(|name| Sample {
                    name,
                    meta: SampleMeta {
                        unit: "u",
                        kind: MeasurementKind::Gauge,
                        provenance: Provenance::Measured,
                        thresholds: None,
                    },
                    value: Some(1.0),
                }),
            );
            now += 5;
        }
        let batch = plan(&mut store, START + 600).unwrap();
        // 10 minutes and 2 five-minute steps of 96 series: 96 * (14 + 12 * 20) = about 24 kB.
        assert!(
            (20_000..30_000).contains(&batch.bytes()),
            "{}",
            batch.bytes()
        );
    }
}
