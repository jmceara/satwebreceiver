// SPDX-License-Identifier: GPL-3.0-or-later

//! Re-indexing from the files (task 088): walks the products directory, rebuilds the file
//! references that are missing and the index rows, then removes the references and rows of files
//! that no longer exist. It only **reads** files, never deletes or changes one, is idempotent
//! (a second run changes nothing), reports its progress and can be cancelled between two files
//! with the index consistent: each file is its own transaction.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{StopToken, ThreadHandle, ThreadRole, ThreadSpec};
use swr_storage::Area;
use swr_storage::files::{self, FileReference};
use swr_storage::index::{self, Upsert};
use swr_storage::layout::{self, LAYOUT_VERSION, NO_SATELLITE, PARTIAL_SUFFIX, RECORD_SUFFIX};

use crate::manager::{IndexEvent, Shared, load_record, read_entry, write_entry};

/// Findings the report lists by name; the counters go on counting past it.
const MAX_LISTED: usize = 100;
/// Files between two short pauses, so a reception in progress is not disturbed.
const BATCH: u64 = 32;
/// The pause between two batches.
const PAUSE: Duration = Duration::from_millis(2);
/// References read from the database per round of the reconciliation.
const REFERENCE_BATCH: u32 = 200;

/// Where a re-indexing is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReindexState {
    /// Walking the files and the references.
    Running,
    /// A cancel was asked; it ends at the next file.
    Cancelling,
    /// Ended normally.
    Finished,
    /// Ended because it was cancelled.
    Cancelled,
    /// Could not run (the products directory cannot be read, or the database failed).
    Failed,
}

impl ReindexState {
    /// Stable name used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Cancelling => "cancelling",
            Self::Finished => "finished",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }
}

/// The step of a running re-indexing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReindexPhase {
    /// Reading the files of the products directory.
    Scanning,
    /// Checking that every reference still has its file.
    Reconciling,
    /// Over.
    Done,
}

impl ReindexPhase {
    /// Stable name used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Scanning => "scanning",
            Self::Reconciling => "reconciling",
            Self::Done => "done",
        }
    }
}

/// Progress and result of a re-indexing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReindexReport {
    /// Where it is.
    pub state: ReindexState,
    /// The step.
    pub phase: ReindexPhase,
    /// Why it failed (a stable code), when it did.
    pub failure: Option<&'static str>,
    /// Product files read.
    pub files_seen: u64,
    /// Rows added.
    pub indexed: u64,
    /// Rows whose attributes changed.
    pub updated: u64,
    /// Rows that were already right.
    pub unchanged: u64,
    /// File references rebuilt (the file had none).
    pub references_added: u64,
    /// Files that could not be read completely, by relative path (the first ones); they are not
    /// removed, and are indexed with what could be read.
    pub unparsable: Vec<String>,
    /// How many files could not be read completely.
    pub unparsable_count: u64,
    /// References whose file no longer exists, by relative path (the first ones); their rows were
    /// removed from the index, no file was touched.
    pub missing: Vec<String>,
    /// How many references had no file.
    pub missing_count: u64,
    /// Database or file errors that skipped a file.
    pub errors: u64,
    /// When it started.
    pub started_at: SystemTime,
    /// When it ended.
    pub finished_at: Option<SystemTime>,
}

impl ReindexReport {
    fn new() -> Self {
        Self {
            state: ReindexState::Running,
            phase: ReindexPhase::Scanning,
            failure: None,
            files_seen: 0,
            indexed: 0,
            updated: 0,
            unchanged: 0,
            references_added: 0,
            unparsable: Vec::new(),
            unparsable_count: 0,
            missing: Vec::new(),
            missing_count: 0,
            errors: 0,
            started_at: SystemTime::now(),
            finished_at: None,
        }
    }
}

struct Job {
    shared: Arc<Shared>,
    report: Mutex<ReindexReport>,
    cancel: AtomicBool,
}

impl Job {
    fn report(&self) -> std::sync::MutexGuard<'_, ReindexReport> {
        self.report.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn cancelled(&self, stop: &StopToken) -> bool {
        self.cancel.load(Ordering::Acquire) || stop.is_stopped()
    }
}

/// A re-indexing job: its thread, its report and its cancel flag.
pub(crate) struct Reindex {
    job: Arc<Job>,
    handle: ThreadHandle,
}

impl Reindex {
    pub(crate) fn start(shared: &Arc<Shared>) -> Option<Self> {
        let job = Arc::new(Job {
            shared: Arc::clone(shared),
            report: Mutex::new(ReindexReport::new()),
            cancel: AtomicBool::new(false),
        });
        let runner = Arc::clone(&job);
        let mut once = Some(());
        let handle = shared
            .threads
            .spawn(
                ThreadSpec::new("swr-image-reindex", ThreadRole::LowPriority),
                move |stop| {
                    if once.take().is_some() {
                        run(&runner, stop);
                    }
                    Ok(())
                },
            )
            .ok()?;
        shared.events.publish(IndexEvent::ReindexStarted);
        Some(Self { job, handle })
    }

    pub(crate) fn running(&self) -> bool {
        matches!(
            self.job.report().state,
            ReindexState::Running | ReindexState::Cancelling
        )
    }

    pub(crate) fn report(&self) -> ReindexReport {
        self.job.report().clone()
    }

    /// Asks for the end; returns whether it was running.
    pub(crate) fn cancel(&self) -> bool {
        let mut report = self.job.report();
        if report.state == ReindexState::Running {
            report.state = ReindexState::Cancelling;
            self.job.cancel.store(true, Ordering::Release);
            true
        } else {
            false
        }
    }

    /// Cancels and waits; returns whether the thread ended.
    pub(crate) fn stop(&self, deadline: Duration) -> bool {
        self.job.cancel.store(true, Ordering::Release);
        self.handle.stop();
        self.handle.join_timeout(deadline).is_some() || self.handle.info().is_none()
    }
}

fn run(job: &Job, stop: &StopToken) {
    let outcome = scan(job, stop).and_then(|()| {
        if job.cancelled(stop) {
            Ok(())
        } else {
            reconcile(job, stop)
        }
    });
    let cancelled = job.cancelled(stop);
    {
        let mut report = job.report();
        report.phase = ReindexPhase::Done;
        report.finished_at = Some(SystemTime::now());
        match outcome {
            Err(code) => {
                report.state = ReindexState::Failed;
                report.failure = Some(code);
            }
            Ok(()) if cancelled => report.state = ReindexState::Cancelled,
            Ok(()) => report.state = ReindexState::Finished,
        }
    }
    job.shared
        .events
        .publish(IndexEvent::ReindexFinished { cancelled });
}

/// A product file's name: records, partial writes and hidden files are not products.
fn is_product_name(name: &str) -> bool {
    !name.starts_with('.') && !name.ends_with(RECORD_SUFFIX) && !name.ends_with(PARTIAL_SUFFIX)
}

fn scan(job: &Job, stop: &StopToken) -> Result<(), &'static str> {
    let root = (job.shared.directories)(Area::Products);
    // A directory that cannot be read at all (an unplugged volume) must never look like an empty
    // store: nothing is reconciled then, and the run is reported as failed.
    if fs::read_dir(&root).is_err() {
        return Err("image.products_directory_unreadable");
    }
    let mut pending = vec![root.clone()];
    let mut walked_all = true;
    let mut count = 0_u64;
    while let Some(directory) = pending.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            walked_all = false;
            job.report().errors += 1;
            continue;
        };
        for entry in entries.flatten() {
            if job.cancelled(stop) {
                return Ok(());
            }
            let Ok(kind) = entry.file_type() else {
                job.report().errors += 1;
                continue;
            };
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() && is_product_name(&entry.file_name().to_string_lossy()) {
                if let Some(relative) = relative_path(&root, &path) {
                    scan_file(job, &path, &relative);
                }
                count += 1;
                if count.is_multiple_of(BATCH) {
                    let _ = stop.wait_timeout(PAUSE);
                }
            }
        }
    }
    if walked_all {
        Ok(())
    } else {
        // The files of a directory that could not be listed were not seen: do not reconcile.
        Err("image.products_directory_incomplete")
    }
}

fn relative_path(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        parts.push(component.as_os_str().to_str()?.to_owned());
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn scan_file(job: &Job, path: &Path, relative: &str) {
    job.report().files_seen += 1;
    let shared = &job.shared;
    let (reference, rebuilt) =
        match files::find_blocking(&shared.database, Area::Products, relative) {
            Ok(Some(reference)) => (reference, false),
            Ok(None) => {
                let Some(reference) = rebuild_reference(path, relative) else {
                    note_unparsable(job, relative);
                    return;
                };
                let Ok(added) = files::record_blocking(&shared.database, &reference) else {
                    job.report().errors += 1;
                    return;
                };
                if added {
                    job.report().references_added += 1;
                }
                (reference, true)
            }
            Err(_) => {
                job.report().errors += 1;
                return;
            }
        };
    let (entry, problem, fields) = read_entry(shared, &reference, SystemTime::now());
    if problem.is_some() {
        note_unparsable(job, relative);
    }
    match write_entry(shared, &entry, &fields) {
        Ok(written) => {
            match written.upsert {
                Upsert::Inserted => job.report().indexed += 1,
                Upsert::Updated => job.report().updated += 1,
                Upsert::Unchanged => job.report().unchanged += 1,
            }
            // The history is kept; a run that changed something adds one entry (a run that
            // changed nothing adds none, so repeating it never grows the history).
            if let Some(previous) = written.previous.as_ref()
                && previous.status != written.status
            {
                shared.status_changed(&entry.id, previous.status, written.status);
            }
            if written.upsert == Upsert::Updated || written.metadata_changed {
                shared.invalidate_derived(&entry.id);
            }
            let change = if rebuilt || written.upsert == Upsert::Inserted {
                Some("rebuilt")
            } else if written.upsert == Upsert::Updated {
                Some("updated")
            } else if written.metadata_changed {
                Some("headers")
            } else {
                None
            };
            if let Some(change) = change {
                shared.note(
                    &entry.id,
                    "reindexed",
                    &serde_json::json!({ "change": change }),
                );
            }
        }
        Err(_) => job.report().errors += 1,
    }
}

fn note_unparsable(job: &Job, relative: &str) {
    let mut report = job.report();
    report.unparsable_count += 1;
    if report.unparsable.len() < MAX_LISTED {
        report.unparsable.push(relative.to_owned());
    }
}

/// The reference of a file that has none, from the file and the layout it sits in:
/// `<satellite>/<YYYY>/<MM>/<DD>/<product type>/<name>`. What the layout cannot tell stays
/// unknown (the plugin), and a product with no time of its own gets the time of the file.
fn rebuild_reference(path: &Path, relative: &str) -> Option<FileReference> {
    let metadata = fs::metadata(path).ok()?;
    let checksum = files::checksum_of_file(path).ok()?;
    let parts: Vec<&str> = relative.split('/').collect();
    let satellite = (parts.len() > 1 && parts[0] != NO_SATELLITE).then(|| parts[0].to_owned());
    let product_type = if parts.len() >= 2 {
        parts[parts.len() - 2].to_owned()
    } else {
        "unknown".to_owned()
    };
    let modified = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    let (record, _) = load_record(path);
    let carried = record
        .as_ref()
        .and_then(|r| r.get("image.time_utc"))
        .and_then(layout::parse_utc_timestamp);
    Some(FileReference {
        area: Area::Products,
        path: relative.to_owned(),
        size: metadata.len(),
        checksum,
        layout_version: LAYOUT_VERSION,
        satellite,
        plugin: "unknown".to_owned(),
        product_type,
        product_time: carried.unwrap_or(modified),
        time_from_reception: carried.is_none(),
        stored_at: modified,
        reception: None,
        parent_id: None,
    })
}

fn reconcile(job: &Job, stop: &StopToken) -> Result<(), &'static str> {
    job.report().phase = ReindexPhase::Reconciling;
    let shared = &job.shared;
    let root: PathBuf = (shared.directories)(Area::Products);
    let mut after = String::new();
    loop {
        let batch = index::references_after_blocking(&shared.database, &after, REFERENCE_BATCH)
            .map_err(|e| e.code())?;
        let Some(last) = batch.last() else {
            return Ok(());
        };
        after.clone_from(&last.0);
        for (id, area, relative) in &batch {
            if job.cancelled(stop) {
                return Ok(());
            }
            if *area != Area::Products {
                continue;
            }
            let present = relative_is_safe(relative)
                && fs::symlink_metadata(root.join(relative)).is_ok_and(|m| m.is_file());
            if present {
                continue;
            }
            match index::forget_blocking(&shared.database, id) {
                Ok(_) => {
                    let mut report = job.report();
                    report.missing_count += 1;
                    if report.missing.len() < MAX_LISTED {
                        report.missing.push(relative.clone());
                    }
                    drop(report);
                    shared
                        .events
                        .publish(IndexEvent::Removed { id: id.clone() });
                }
                Err(_) => job.report().errors += 1,
            }
        }
    }
}

/// A stored path is always relative, with normal components only; anything else is treated as a
/// file that is not there rather than joined to the root.
fn relative_is_safe(relative: &str) -> bool {
    !relative.is_empty()
        && relative
            .split('/')
            .all(|c| !c.is_empty() && c != "." && c != ".." && !c.contains(['\\', ':']))
}
