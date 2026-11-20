// SPDX-License-Identifier: GPL-3.0-or-later

//! The streamed scan of the rotated files, the paged search and the export.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read};
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::buffer::Entry;
use crate::query::filter::{Filter, parse_line};
use crate::writer::{FILE_STEM, console_line, json_line};

/// Most entries one page holds.
pub const MAX_LIMIT: usize = 500;
/// Deepest page offset; with the limit it bounds the entries kept in memory.
pub const MAX_OFFSET: usize = 10_000;
/// Longest stored line read; a longer one is skipped (the writer never produces one).
pub const MAX_LINE_BYTES: usize = 64 * 1024;
/// How many lines are read between two looks at the clock.
const CLOCK_EVERY: u32 = 512;

/// The log files, oldest first: `satwebreceiver.<n>.log` from the highest `n` down to 1, then the
/// current `satwebreceiver.log`.
///
/// # Errors
/// Returns the error of reading the directory; a missing directory is no file at all.
pub fn files(directory: &Path) -> io::Result<Vec<PathBuf>> {
    let read = match std::fs::read_dir(directory) {
        Ok(read) => read,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut rotated: Vec<(usize, PathBuf)> = Vec::new();
    let mut current = None;
    for item in read {
        let item = item?;
        let name = item.file_name();
        let Some(name) = name.to_str() else { continue };
        let Some(rest) = name.strip_prefix(FILE_STEM) else {
            continue;
        };
        if rest == ".log" {
            current = Some(item.path());
        } else if let Some(index) = rest
            .strip_prefix('.')
            .and_then(|r| r.strip_suffix(".log"))
            .and_then(|r| r.parse::<usize>().ok())
            .filter(|index| *index > 0)
        {
            rotated.push((index, item.path()));
        }
    }
    rotated.sort_by_key(|(index, _)| std::cmp::Reverse(*index));
    let mut all: Vec<PathBuf> = rotated.into_iter().map(|(_, path)| path).collect();
    all.extend(current);
    Ok(all)
}

enum Line {
    Eof,
    Text,
    Oversized,
}

/// Reads one line into `buffer` without ever holding more than [`MAX_LINE_BYTES`] of it.
fn read_line(reader: &mut impl BufRead, buffer: &mut Vec<u8>) -> io::Result<Line> {
    buffer.clear();
    let limit = MAX_LINE_BYTES as u64 + 1;
    let read = reader.by_ref().take(limit).read_until(b'\n', buffer)?;
    if read == 0 {
        return Ok(Line::Eof);
    }
    if buffer.last() == Some(&b'\n') {
        buffer.pop();
        return Ok(Line::Text);
    }
    if buffer.len() <= MAX_LINE_BYTES {
        // The last line of the file, without its terminator.
        return Ok(Line::Text);
    }
    // Longer than any line the writer produces: discard the rest of it.
    let mut sink = Vec::new();
    loop {
        sink.clear();
        let read = reader.by_ref().take(limit).read_until(b'\n', &mut sink)?;
        if read == 0 || sink.last() == Some(&b'\n') {
            return Ok(Line::Oversized);
        }
    }
}

/// Streams the entries that match `filter` to `visit`, oldest first. Returns `false` when the
/// time budget ended the scan before the last file.
fn scan(
    directory: &Path,
    filter: &Filter,
    budget: Duration,
    mut visit: impl FnMut(Entry) -> ControlFlow<()>,
) -> io::Result<bool> {
    let started = Instant::now();
    let prepared = filter.prepared();
    let mut buffer = Vec::new();
    let mut lines: u32 = 0;
    for path in files(directory)? {
        // A file rotated away while the scan runs is simply gone.
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let mut reader = BufReader::new(file);
        loop {
            match read_line(&mut reader, &mut buffer)? {
                Line::Eof => break,
                Line::Oversized => {}
                Line::Text => {
                    if let Some(entry) = std::str::from_utf8(&buffer).ok().and_then(parse_line)
                        && prepared.matches(&entry)
                        && visit(entry).is_break()
                    {
                        return Ok(true);
                    }
                }
            }
            lines = lines.wrapping_add(1);
            if lines.is_multiple_of(CLOCK_EVERY) && started.elapsed() >= budget {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// One page of the search.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    /// The entries of the page, newest first.
    pub entries: Vec<Entry>,
    /// Entries that matched (all of them when `complete`).
    pub total: u64,
    /// Whether the whole history was read; `false` when the time budget ended the scan.
    pub complete: bool,
    /// Whether older entries follow this page.
    pub more: bool,
}

/// The `limit` entries after the first `offset` of the matches, newest first.
///
/// `limit` is clamped to [`MAX_LIMIT`] and `offset` to [`MAX_OFFSET`]. Memory is bounded by
/// `offset + limit` entries whatever the size of the history.
///
/// # Errors
/// Returns the error of reading the files.
pub fn search(
    directory: &Path,
    filter: &Filter,
    offset: usize,
    limit: usize,
    budget: Duration,
) -> io::Result<Page> {
    let limit = limit.clamp(1, MAX_LIMIT);
    let offset = offset.min(MAX_OFFSET);
    let keep = offset + limit;
    let mut newest: VecDeque<Entry> = VecDeque::with_capacity(keep.min(1024));
    let mut total: u64 = 0;
    let complete = scan(directory, filter, budget, |entry| {
        total += 1;
        if newest.len() == keep {
            newest.pop_front();
        }
        newest.push_back(entry);
        ControlFlow::Continue(())
    })?;
    let entries: Vec<Entry> = newest.into_iter().rev().skip(offset).take(limit).collect();
    let more = total > (offset + entries.len()) as u64;
    Ok(Page {
        entries,
        total,
        complete,
        more,
    })
}

/// Most entries [`latest`] returns.
pub const MAX_LATEST: usize = 5000;

/// The newest `count` matching entries (at most [`MAX_LATEST`]), oldest first, and whether the
/// whole history was read. Memory is bounded by `count` entries.
///
/// # Errors
/// Returns the error of reading the files.
pub fn latest(
    directory: &Path,
    filter: &Filter,
    count: usize,
    budget: Duration,
) -> io::Result<(Vec<Entry>, bool)> {
    let count = count.clamp(1, MAX_LATEST);
    let mut newest: VecDeque<Entry> = VecDeque::with_capacity(count.min(1024));
    let complete = scan(directory, filter, budget, |entry| {
        if newest.len() == count {
            newest.pop_front();
        }
        newest.push_back(entry);
        ControlFlow::Continue(())
    })?;
    Ok((newest.into(), complete))
}

/// Format of an export.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    /// The lines of the console.
    Text,
    /// One JSON object per line, as stored.
    JsonLines,
}

/// The result of an export.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exported {
    /// The exported text, oldest entry first.
    pub bytes: Vec<u8>,
    /// Entries in it.
    pub entries: u64,
    /// Whether more matched than fit in the size limit or the time budget.
    pub truncated: bool,
}

/// The matching entries as text, oldest first, at most `max_bytes` long (a line that does not fit
/// ends the export).
///
/// # Errors
/// Returns the error of reading the files.
pub fn export(
    directory: &Path,
    filter: &Filter,
    format: ExportFormat,
    max_bytes: usize,
    budget: Duration,
) -> io::Result<Exported> {
    let mut bytes = Vec::new();
    let mut entries: u64 = 0;
    let mut full = false;
    let complete = scan(directory, filter, budget, |entry| {
        let line = match format {
            ExportFormat::Text => console_line(&entry),
            ExportFormat::JsonLines => json_line(&entry),
        };
        if bytes.len() + line.len() + 1 > max_bytes {
            full = true;
            return ControlFlow::Break(());
        }
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        entries += 1;
        ControlFlow::Continue(())
    })?;
    Ok(Exported {
        bytes,
        entries,
        truncated: full || !complete,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Category;
    use std::fs;
    use tracing::Level;

    fn line(seq: u64, time: &str, level: &str, category: &str, message: &str) -> String {
        format!(
            r#"{{"seq":{seq},"time":"{time}","level":"{level}","category":"{category}","message":"{message}","fields":{{"device":"airspy"}}}}"#
        )
    }

    /// Two rotated files and the current one, ten entries in all, one per second.
    fn sample() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, range: std::ops::Range<u64>| {
            let mut text = String::new();
            for i in range {
                let (level, category) = if i % 3 == 0 {
                    ("error", "SDR")
                } else {
                    ("information", "Image")
                };
                text.push_str(&line(
                    i,
                    &format!("2026-11-11T10:00:{i:02}Z"),
                    level,
                    category,
                    &format!("event {i}"),
                ));
                text.push('\n');
            }
            fs::write(dir.path().join(name), text).unwrap();
        };
        write("satwebreceiver.2.log", 1..4);
        write("satwebreceiver.1.log", 4..8);
        write("satwebreceiver.log", 8..11);
        dir
    }

    const BUDGET: Duration = Duration::from_secs(5);

    #[test]
    fn files_are_listed_oldest_first_and_a_missing_directory_is_empty() {
        let dir = sample();
        fs::write(dir.path().join("other.log"), "x").unwrap();
        let names: Vec<_> = files(dir.path())
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            names,
            [
                "satwebreceiver.2.log",
                "satwebreceiver.1.log",
                "satwebreceiver.log"
            ]
        );
        assert_eq!(files(&dir.path().join("none")).unwrap().len(), 0);
    }

    #[test]
    fn pages_come_newest_first_across_the_rotated_files() {
        let dir = sample();
        let first = search(dir.path(), &Filter::default(), 0, 4, BUDGET).unwrap();
        assert_eq!(
            first.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [10, 9, 8, 7]
        );
        assert_eq!((first.total, first.complete, first.more), (10, true, true));
        let last = search(dir.path(), &Filter::default(), 8, 4, BUDGET).unwrap();
        assert_eq!(
            last.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [2, 1]
        );
        assert!(!last.more);
    }

    #[test]
    fn filters_apply_to_the_history() {
        let dir = sample();
        let errors = Filter {
            min_level: Some(Level::ERROR),
            categories: vec![Category::Sdr],
            ..Filter::default()
        };
        let page = search(dir.path(), &errors, 0, 50, BUDGET).unwrap();
        assert_eq!(
            page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [9, 6, 3]
        );
        let range = Filter {
            from: Some("2026-11-11T10:00:05Z".to_owned()),
            to: Some("2026-11-11T10:00:07Z".to_owned()),
            text: Some("EVENT".to_owned()),
            ..Filter::default()
        };
        let page = search(dir.path(), &range, 0, 50, BUDGET).unwrap();
        assert_eq!(
            page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [7, 6, 5]
        );
    }

    #[test]
    fn limits_are_clamped_and_memory_stays_bounded() {
        let dir = sample();
        let page = search(dir.path(), &Filter::default(), 0, 0, BUDGET).unwrap();
        assert_eq!(page.entries.len(), 1);
        let page = search(
            dir.path(),
            &Filter::default(),
            usize::MAX,
            usize::MAX,
            BUDGET,
        )
        .unwrap();
        assert_eq!(page.entries.len(), 0);
        assert_eq!(page.total, 10);
    }

    #[test]
    fn a_spent_budget_ends_the_scan_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let mut text = String::new();
        for i in 0..2000 {
            text.push_str(&line(
                i,
                "2026-11-11T10:00:00Z",
                "information",
                "System",
                "x",
            ));
            text.push('\n');
        }
        fs::write(dir.path().join("satwebreceiver.log"), text).unwrap();
        let page = search(dir.path(), &Filter::default(), 0, 10, Duration::ZERO).unwrap();
        assert!(!page.complete);
        assert!(page.total < 2000);
    }

    #[test]
    fn bad_and_oversized_lines_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let huge = "x".repeat(MAX_LINE_BYTES * 2);
        let text = format!(
            "{}\nnot json\n{huge}\n\u{0}\u{1}\n{}",
            line(1, "2026-11-11T10:00:00Z", "information", "System", "first"),
            line(2, "2026-11-11T10:00:01Z", "information", "System", "last")
        );
        fs::write(dir.path().join("satwebreceiver.log"), text).unwrap();
        let page = search(dir.path(), &Filter::default(), 0, 10, BUDGET).unwrap();
        assert_eq!(
            page.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [2, 1]
        );
    }

    #[test]
    fn the_latest_entries_come_oldest_first_and_bounded() {
        let dir = sample();
        let (entries, complete) = latest(dir.path(), &Filter::default(), 3, BUDGET).unwrap();
        assert!(complete);
        assert_eq!(
            entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
            [8, 9, 10]
        );
        let (entries, _) = latest(dir.path(), &Filter::default(), usize::MAX, BUDGET).unwrap();
        assert_eq!(entries.len(), 10);
    }

    #[test]
    fn export_is_oldest_first_and_respects_the_size_limit() {
        let dir = sample();
        let all = export(
            dir.path(),
            &Filter::default(),
            ExportFormat::JsonLines,
            1 << 20,
            BUDGET,
        )
        .unwrap();
        assert_eq!((all.entries, all.truncated), (10, false));
        let text = String::from_utf8(all.bytes).unwrap();
        let seqs: Vec<u64> = text
            .lines()
            .map(|l| {
                serde_json::from_str::<serde_json::Value>(l).unwrap()["seq"]
                    .as_u64()
                    .unwrap()
            })
            .collect();
        assert_eq!(seqs, (1..=10).collect::<Vec<_>>());
        let cut = export(
            dir.path(),
            &Filter::default(),
            ExportFormat::Text,
            300,
            BUDGET,
        )
        .unwrap();
        assert!(cut.truncated);
        assert!(cut.bytes.len() <= 300);
        assert!(cut.entries > 0 && cut.entries < 10);
        let plain = String::from_utf8(cut.bytes).unwrap();
        assert!(plain.starts_with("2026-11-11T10:00:01Z INFORMATION [Image] event 1"));
    }

    #[test]
    fn a_stored_secret_does_not_leave_through_the_search_or_the_export() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("satwebreceiver.log"),
            r#"{"seq":1,"time":"2026-11-11T10:00:00Z","level":"warning","category":"Security","message":"m","fields":{"password":"hunter2"}}"#,
        )
        .unwrap();
        let page = search(dir.path(), &Filter::default(), 0, 10, BUDGET).unwrap();
        assert!(!format!("{:?}", page.entries).contains("hunter2"));
        let out = export(
            dir.path(),
            &Filter::default(),
            ExportFormat::Text,
            4096,
            BUDGET,
        )
        .unwrap();
        assert!(!String::from_utf8(out.bytes).unwrap().contains("hunter2"));
    }
}
