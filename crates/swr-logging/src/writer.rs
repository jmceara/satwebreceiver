// SPDX-License-Identifier: GPL-3.0-or-later

//! The dedicated writer: a bounded queue, the console and the size-rotated JSON Lines files.
//!
//! Callers only push into the queue. When it is full the entry is dropped and counted; the
//! caller is never delayed by disk or console speed.

use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::buffer::{Entry, level_name};

/// Base name of the log files.
pub const FILE_STEM: &str = "satwebreceiver";

struct QueueState {
    items: VecDeque<Arc<Entry>>,
    closed: bool,
}

/// Bounded queue between the callers and the writer thread.
pub(crate) struct Queue {
    capacity: usize,
    state: Mutex<QueueState>,
    ready: Condvar,
    dropped: AtomicU64,
}

impl Queue {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            state: Mutex::new(QueueState {
                items: VecDeque::new(),
                closed: false,
            }),
            ready: Condvar::new(),
            dropped: AtomicU64::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, QueueState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Queues an entry; drops and counts it when the queue is full or closed.
    pub(crate) fn push(&self, entry: Arc<Entry>) {
        let mut state = self.lock();
        if state.closed || state.items.len() >= self.capacity {
            drop(state);
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        state.items.push_back(entry);
        drop(state);
        self.ready.notify_one();
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    fn close(&self) {
        self.lock().closed = true;
        self.ready.notify_all();
    }

    /// Takes everything queued; `None` once closed and empty.
    fn take_batch(&self) -> Option<Vec<Arc<Entry>>> {
        let mut state = self.lock();
        loop {
            if !state.items.is_empty() {
                return Some(state.items.drain(..).collect());
            }
            if state.closed {
                return None;
            }
            state = self
                .ready
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

/// Human-readable console line.
#[must_use]
pub fn console_line(entry: &Entry) -> String {
    let mut line = format!(
        "{} {} [{}] {}",
        entry.timestamp,
        level_name(entry.level).to_uppercase(),
        entry.category,
        entry.message
    );
    for (key, value) in &entry.fields {
        line.push(' ');
        line.push_str(key);
        line.push('=');
        line.push_str(value);
    }
    line
}

/// One JSON object per entry, without the trailing newline.
#[must_use]
pub fn json_line(entry: &Entry) -> String {
    let fields: serde_json::Map<String, serde_json::Value> = entry
        .fields
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::Value::String(v.clone())))
        .collect();
    serde_json::json!({
        "seq": entry.seq,
        "time": entry.timestamp,
        "level": level_name(entry.level),
        "category": entry.category.name(),
        "message": entry.message,
        "fields": fields,
    })
    .to_string()
}

/// Size-rotated log file: `satwebreceiver.log`, then `satwebreceiver.1.log` (newest rotated) up
/// to `satwebreceiver.<max_files - 1>.log`. The total size never exceeds
/// `max_files * max_file_bytes`.
pub(crate) struct RotatingFile {
    directory: PathBuf,
    max_bytes: u64,
    max_files: usize,
    file: File,
    size: u64,
}

impl RotatingFile {
    pub(crate) fn open(directory: &Path, max_bytes: u64, max_files: usize) -> io::Result<Self> {
        create_directory(directory)?;
        let path = Self::path(directory, 0);
        let file = open_append(&path)?;
        let size = file.metadata()?.len();
        Ok(Self {
            directory: directory.to_path_buf(),
            max_bytes,
            max_files,
            file,
            size,
        })
    }

    fn path(directory: &Path, index: usize) -> PathBuf {
        if index == 0 {
            directory.join(format!("{FILE_STEM}.log"))
        } else {
            directory.join(format!("{FILE_STEM}.{index}.log"))
        }
    }

    pub(crate) fn write_line(&mut self, line: &str) -> io::Result<()> {
        let needed = line.len() as u64 + 1;
        if self.size > 0 && self.size + needed > self.max_bytes {
            self.rotate()?;
        }
        self.file.write_all(line.as_bytes())?;
        self.file.write_all(b"\n")?;
        self.size += needed;
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file.flush()?;
        if self.max_files == 1 {
            self.file = OpenOptions::new()
                .write(true)
                .truncate(true)
                .open(Self::path(&self.directory, 0))?;
            self.size = 0;
            return Ok(());
        }
        let oldest = Self::path(&self.directory, self.max_files - 1);
        if oldest.exists() {
            fs::remove_file(&oldest)?;
        }
        for index in (0..self.max_files - 1).rev() {
            let from = Self::path(&self.directory, index);
            if from.exists() {
                fs::rename(&from, Self::path(&self.directory, index + 1))?;
            }
        }
        self.file = open_append(&Self::path(&self.directory, 0))?;
        self.size = 0;
        Ok(())
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(unix)]
fn create_directory(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o750)
        .create(path)
}

#[cfg(not(unix))]
fn create_directory(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)
}

#[cfg(unix)]
fn open_append(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o640)
        .open(path)
}

#[cfg(not(unix))]
fn open_append(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

/// Output side of the writer thread.
pub(crate) struct Sink {
    pub(crate) console: bool,
    pub(crate) file: Option<RotatingFile>,
}

impl Sink {
    fn write(&mut self, entry: &Entry) {
        if self.console {
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "{}", console_line(entry));
        }
        if let Some(file) = &mut self.file
            && let Err(error) = file.write_line(&json_line(entry))
        {
            // File output stops; the console goes on. Reported once, on the console.
            self.file = None;
            let mut err = io::stderr().lock();
            let _ = writeln!(err, "error: log file output stopped: {error}");
        }
    }

    fn flush(&mut self) {
        if let Some(file) = &mut self.file {
            let _ = file.flush();
        }
        let _ = io::stdout().flush();
    }
}

/// Handle on the writer thread.
pub(crate) struct Writer {
    queue: Arc<Queue>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl Writer {
    pub(crate) fn start(queue: Arc<Queue>, mut sink: Sink) -> io::Result<Self> {
        let worker_queue = Arc::clone(&queue);
        let handle = thread::Builder::new()
            .name("swr-log-writer".to_owned())
            .spawn(move || {
                while let Some(batch) = worker_queue.take_batch() {
                    for entry in &batch {
                        sink.write(entry);
                    }
                    sink.flush();
                }
            })?;
        Ok(Self {
            queue,
            thread: Mutex::new(Some(handle)),
        })
    }

    /// Closes the queue and waits up to `timeout` for the pending entries to be written.
    /// Returns `false` when the timeout expired first.
    pub(crate) fn shutdown(&self, timeout: Duration) -> bool {
        self.queue.close();
        let handle = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        let Some(handle) = handle else {
            return true;
        };
        let (done_tx, done_rx) = mpsc::channel();
        let joiner = thread::Builder::new()
            .name("swr-log-join".to_owned())
            .spawn(move || {
                let _ = handle.join();
                let _ = done_tx.send(());
            });
        joiner.is_ok() && done_rx.recv_timeout(timeout).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Category;
    use tracing::Level;

    fn entry(seq: u64, message: &str) -> Entry {
        Entry {
            seq,
            timestamp: "2026-11-11T00:00:00Z".to_owned(),
            level: Level::WARN,
            category: Category::Sdr,
            message: message.to_owned(),
            fields: vec![("device".to_owned(), "airspy".to_owned())],
        }
    }

    #[test]
    fn console_line_format() {
        assert_eq!(
            console_line(&entry(1, "hello")),
            "2026-11-11T00:00:00Z WARNING [SDR] hello device=airspy"
        );
    }

    #[test]
    fn json_line_is_parseable_and_escaped() {
        let line = json_line(&entry(7, "say \"hi\"\nnow"));
        let value: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(value["seq"], 7);
        assert_eq!(value["level"], "warning");
        assert_eq!(value["category"], "SDR");
        assert_eq!(value["message"], "say \"hi\"\nnow");
        assert_eq!(value["fields"]["device"], "airspy");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn rotation_creates_new_files_and_never_exceeds_the_count() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = RotatingFile::open(dir.path(), 200, 3).unwrap();
        for i in 0..50 {
            file.write_line(&format!("{i:0>60}")).unwrap();
        }
        file.flush().unwrap();
        let mut names: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "satwebreceiver.1.log",
                "satwebreceiver.2.log",
                "satwebreceiver.log"
            ]
        );
        for name in &names {
            assert!(fs::metadata(dir.path().join(name)).unwrap().len() <= 200);
        }
        let newest = fs::read_to_string(dir.path().join("satwebreceiver.log")).unwrap();
        assert!(newest.contains(&format!("{:0>60}", 49)));
    }

    #[test]
    fn single_file_mode_truncates() {
        let dir = tempfile::tempdir().unwrap();
        let mut file = RotatingFile::open(dir.path(), 100, 1).unwrap();
        for i in 0..20 {
            file.write_line(&format!("{i:0>60}")).unwrap();
        }
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        assert!(
            fs::metadata(dir.path().join("satwebreceiver.log"))
                .unwrap()
                .len()
                <= 100
        );
    }

    #[test]
    fn reopening_appends_to_the_existing_file() {
        let dir = tempfile::tempdir().unwrap();
        RotatingFile::open(dir.path(), 4096, 2)
            .unwrap()
            .write_line("first")
            .unwrap();
        let mut again = RotatingFile::open(dir.path(), 4096, 2).unwrap();
        again.write_line("second").unwrap();
        let text = fs::read_to_string(dir.path().join("satwebreceiver.log")).unwrap();
        assert_eq!(text, "first\nsecond\n");
    }

    #[test]
    fn full_queue_drops_and_counts_without_blocking() {
        let queue = Queue::new(2);
        for i in 0..5 {
            queue.push(Arc::new(entry(i, "x")));
        }
        assert_eq!(queue.dropped(), 3);
        assert_eq!(queue.take_batch().map(|b| b.len()), Some(2));
    }

    #[test]
    fn closed_queue_drains_then_ends() {
        let queue = Queue::new(4);
        queue.push(Arc::new(entry(1, "x")));
        queue.close();
        assert_eq!(queue.take_batch().map(|b| b.len()), Some(1));
        assert!(queue.take_batch().is_none());
    }
}
