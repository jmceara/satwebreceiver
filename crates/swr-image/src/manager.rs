// SPDX-License-Identifier: GPL-3.0-or-later

//! The image index service (task 088): indexes each product when it is stored, forgets the
//! products the retention removes, and runs the cancellable re-indexing from the files. Everything
//! runs on low-priority threads of its own, behind the bounded subscriptions of the event buses:
//! reception never waits for it ([data-flow.md](../../docs/architecture/data-flow.md)).

use std::fs::File;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{
    EventBus, StandardState, StateReason, StopToken, Subscription, ThreadHandle, ThreadManager,
    ThreadRole, ThreadSpec,
};
use swr_storage::db::{Database, DbError};
use swr_storage::files::{self, FileReference};
use swr_storage::index::{self, IndexEntry, Media, Upsert};
use swr_storage::{Area, ProductRemoved, ProductStored};

use crate::extract::{HEAD_BYTES, MAX_RECORD_BYTES, Record, extract};
use crate::reindex::{Reindex, ReindexReport};
use crate::rendition::{Renditions, WorkerOptions};
use crate::thumbnails::{Kind, Thumbnails};

/// Directory of an area, read each time a file is opened (the products directory can change).
pub type Directories = Arc<dyn Fn(Area) -> PathBuf + Send + Sync>;

/// How long the worker sleeps when both queues are empty.
const POLL_INTERVAL: Duration = Duration::from_millis(25);
/// Longest wait for the threads at shutdown.
const JOIN_DEADLINE: Duration = Duration::from_secs(5);

/// What the index did, published on [`ImageIndex::events`] (the log and the `products.indexed`
/// channel subscribe). Never carries a path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexEvent {
    /// A new row.
    Indexed {
        /// The product identifier.
        id: String,
    },
    /// A row whose attributes changed.
    Updated {
        /// The product identifier.
        id: String,
    },
    /// A row deleted because its product was removed.
    Removed {
        /// The product identifier.
        id: String,
    },
    /// A product could not be indexed; the file is intact and re-indexing will find it.
    Failed {
        /// The product identifier, when known.
        id: Option<String>,
        /// The error code (`storage.database_busy`, …).
        code: &'static str,
    },
    /// Events the index did not receive because its queue was full; re-indexing finds them.
    Dropped {
        /// How many.
        count: u64,
    },
    /// A thumbnail could not be made; the product is listed with a placeholder.
    ThumbnailFailed {
        /// The product identifier.
        id: String,
        /// Why (a stable text).
        reason: &'static str,
    },
    /// A preview or a tile pyramid could not be made; the product has no such rendition.
    RenditionFailed {
        /// The product identifier.
        id: String,
        /// Which rendition: `preview` or `tiles`.
        kind: &'static str,
        /// Why (a stable text).
        reason: &'static str,
    },
    /// Re-indexing began.
    ReindexStarted,
    /// Re-indexing ended (or was cancelled).
    ReindexFinished {
        /// Whether it was cancelled.
        cancelled: bool,
    },
}

/// What the index counted since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct IndexStatus {
    /// Rows added on arrival.
    pub indexed: u64,
    /// Rows updated.
    pub updated: u64,
    /// Rows deleted for a removed product.
    pub removed: u64,
    /// Products that could not be indexed.
    pub failed: u64,
    /// Events lost to a full queue.
    pub dropped: u64,
    /// Whether the worker has something to do or is doing it.
    pub busy: bool,
}

/// Why a re-indexing was not started.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReindexRefused {
    /// One is already running.
    Running,
    /// The index is stopped, or its thread could not be created.
    Unavailable,
}

#[derive(Default)]
struct Counters {
    indexed: AtomicU64,
    updated: AtomicU64,
    removed: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
    busy: AtomicBool,
    /// The last operation failed and none succeeded since.
    failing: AtomicBool,
}

pub(crate) struct Shared {
    pub(crate) database: Database,
    pub(crate) directories: Directories,
    pub(crate) events: EventBus<IndexEvent>,
    counters: Counters,
    pub(crate) threads: ThreadManager,
    worker: Mutex<Option<ThreadHandle>>,
    thumbnail_workers: Mutex<Vec<ThreadHandle>>,
    pub(crate) thumbnails: Thumbnails,
    pub(crate) renditions: Renditions,
    pub(crate) reindex: Mutex<Option<Reindex>>,
    stopped: AtomicBool,
}

/// The image index. Cloning shares it.
#[derive(Clone)]
pub struct ImageIndex {
    pub(crate) shared: Arc<Shared>,
}

impl std::fmt::Debug for ImageIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageIndex")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ImageIndex {
    /// Starts the index and the thumbnail and rendition workers: subscribes to `product stored` and `product removed` (with queues of
    /// `queue_capacity` events) and starts the worker threads (`options.workers` of them make the
    /// thumbnails and renditions). A started index never fails the
    /// caller: a store that is down is reported by [`ImageIndex::state`].
    ///
    /// # Errors
    ///
    /// The text of the error when the worker thread cannot be created.
    pub fn start(
        database: Database,
        directories: Directories,
        stored: &EventBus<ProductStored>,
        removed: &EventBus<ProductRemoved>,
        queue_capacity: usize,
        options: WorkerOptions,
        threads: &ThreadManager,
    ) -> Result<Self, String> {
        let stored = stored.subscribe(queue_capacity);
        let removed = removed.subscribe(queue_capacity);
        let workers = options.workers.max(1);
        let index = Self {
            shared: Arc::new(Shared {
                database,
                directories,
                events: EventBus::new(),
                counters: Counters::default(),
                threads: threads.clone(),
                worker: Mutex::new(None),
                thumbnail_workers: Mutex::new(Vec::new()),
                thumbnails: Thumbnails::new(options.thumbnail_size),
                renditions: Renditions::new(options.renditions, workers),
                reindex: Mutex::new(None),
                stopped: AtomicBool::new(false),
            }),
        };
        let worker = index.clone();
        let mut subscriptions = Some((stored, removed));
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-image-index", ThreadRole::LowPriority),
                move |stop| {
                    if let Some((stored, removed)) = subscriptions.take() {
                        worker.run(&stored, &removed, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        *lock(&index.shared.worker) = Some(handle);
        for worker in 0..workers {
            let shared = Arc::clone(&index.shared);
            let name = if worker == 0 {
                "swr-image-thumbs".to_owned()
            } else {
                format!("swr-image-thumbs-{}", worker + 1)
            };
            let handle = threads
                .spawn(ThreadSpec::new(name, ThreadRole::LowPriority), move |stop| {
                    crate::thumbnails::run(&shared, stop, worker == 0);
                    Ok(())
                })
                .map_err(|e| e.to_string())?;
            lock(&index.shared.thumbnail_workers).push(handle);
        }
        Ok(index)
    }

    /// The bus of the index events.
    #[must_use]
    pub fn events(&self) -> EventBus<IndexEvent> {
        self.shared.events.clone()
    }

    /// What the index counted (memory only).
    #[must_use]
    pub fn status(&self) -> IndexStatus {
        let c = &self.shared.counters;
        IndexStatus {
            indexed: c.indexed.load(Ordering::Relaxed),
            updated: c.updated.load(Ordering::Relaxed),
            removed: c.removed.load(Ordering::Relaxed),
            failed: c.failed.load(Ordering::Relaxed),
            dropped: c.dropped.load(Ordering::Relaxed),
            busy: c.busy.load(Ordering::Relaxed),
        }
    }

    /// The standard state: `Running` while indexing or re-indexing, `Available` when idle,
    /// `Warning` while the last product failed to index, `Error` while the database does not
    /// serve, `Stopped` after shutdown.
    #[must_use]
    pub fn state(&self) -> StandardState {
        if self.shared.stopped.load(Ordering::Acquire) {
            return StandardState::Stopped;
        }
        match self.shared.database.state() {
            StandardState::Running => {}
            other => {
                let message = other.reason().map_or_else(
                    || "the database does not serve".to_owned(),
                    |r| r.message().to_owned(),
                );
                return StandardState::Error(StateReason::new(
                    "image.database_unavailable",
                    message,
                ));
            }
        }
        if self.shared.counters.failing.load(Ordering::Relaxed) {
            return StandardState::Warning(StateReason::new(
                "image.indexing_failing",
                "the last product could not be indexed; re-indexing will find it",
            ));
        }
        if self.shared.counters.busy.load(Ordering::Relaxed) || self.reindex_running() {
            StandardState::Running
        } else {
            StandardState::Available
        }
    }

    fn reindex_running(&self) -> bool {
        lock(&self.shared.reindex)
            .as_ref()
            .is_some_and(Reindex::running)
    }

    /// Starts the re-indexing from the files, on a thread of its own.
    ///
    /// # Errors
    ///
    /// [`ReindexRefused`].
    pub fn reindex(&self) -> Result<(), ReindexRefused> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Err(ReindexRefused::Unavailable);
        }
        let mut slot = lock(&self.shared.reindex);
        if slot.as_ref().is_some_and(Reindex::running) {
            return Err(ReindexRefused::Running);
        }
        let job = Reindex::start(&self.shared).ok_or(ReindexRefused::Unavailable)?;
        *slot = Some(job);
        Ok(())
    }

    /// Asks the running re-indexing to stop; it ends at the next file, with the index consistent.
    /// Returns whether one was running.
    pub fn cancel_reindex(&self) -> bool {
        lock(&self.shared.reindex)
            .as_ref()
            .is_some_and(Reindex::cancel)
    }

    /// The report of the last re-indexing (running or finished); `None` before the first.
    #[must_use]
    pub fn reindex_report(&self) -> Option<ReindexReport> {
        lock(&self.shared.reindex).as_ref().map(Reindex::report)
    }

    /// Stops the threads (re-indexing is cancelled) and waits up to the deadline. Returns whether
    /// they all ended.
    #[must_use = "tells whether the threads ended in time"]
    pub fn shutdown(&self) -> bool {
        self.shared.stopped.store(true, Ordering::Release);
        let mut ended = true;
        if let Some(job) = lock(&self.shared.reindex).as_ref() {
            ended &= job.stop(JOIN_DEADLINE);
        }
        let mut handles: Vec<ThreadHandle> = lock(&self.shared.worker).take().into_iter().collect();
        handles.append(&mut lock(&self.shared.thumbnail_workers));
        // Every thread is asked to stop before any is waited for.
        for handle in &handles {
            handle.stop();
        }
        for handle in handles {
            ended &= handle.join_timeout(JOIN_DEADLINE).is_some();
        }
        ended
    }

    fn run(
        &self,
        stored: &Subscription<ProductStored>,
        removed: &Subscription<ProductRemoved>,
        stop: &StopToken,
    ) {
        let counters = &self.shared.counters;
        loop {
            let mut worked = false;
            while let Some(delivery) = stored.try_recv() {
                worked = true;
                counters.busy.store(true, Ordering::Relaxed);
                self.note_dropped(delivery.dropped);
                self.on_stored(&delivery.event);
                if stop.is_stopped() {
                    return;
                }
            }
            while let Some(delivery) = removed.try_recv() {
                worked = true;
                counters.busy.store(true, Ordering::Relaxed);
                self.note_dropped(delivery.dropped);
                self.on_removed(&delivery.event);
            }
            if !worked {
                counters.busy.store(false, Ordering::Relaxed);
                if stop.wait_timeout(POLL_INTERVAL) {
                    return;
                }
            }
        }
    }

    fn note_dropped(&self, count: u64) {
        if count > 0 {
            self.shared
                .counters
                .dropped
                .fetch_add(count, Ordering::Relaxed);
            self.shared.events.publish(IndexEvent::Dropped { count });
        }
    }

    fn on_stored(&self, event: &ProductStored) {
        let outcome = self.index_reference(&event.file, !event.referenced);
        if let Ok((_, Media::Image)) = outcome {
            // The thumbnail first, then the preview (task 219); the tiles wait for a request.
            self.shared.thumbnails.enqueue(&event.id, Kind::Thumbnail);
            self.shared.thumbnails.enqueue(&event.id, Kind::Preview);
        }
        match outcome.map(|(upsert, _)| upsert) {
            Ok(Upsert::Inserted) => {
                self.shared.counters.indexed.fetch_add(1, Ordering::Relaxed);
                self.succeeded();
                self.shared.events.publish(IndexEvent::Indexed {
                    id: event.id.clone(),
                });
            }
            Ok(Upsert::Updated) => {
                self.shared.counters.updated.fetch_add(1, Ordering::Relaxed);
                self.succeeded();
                self.shared.events.publish(IndexEvent::Updated {
                    id: event.id.clone(),
                });
            }
            Ok(Upsert::Unchanged) => self.succeeded(),
            Err(code) => self.failed(Some(event.id.clone()), code),
        }
    }

    fn on_removed(&self, event: &ProductRemoved) {
        // The renditions of a removed product go with it (task 219): they are cache files of an
        // original that no longer exists. A failure leaves files the operator can clear.
        let cache = (self.shared.directories)(Area::Cache);
        let _ = swr_storage::cache::remove_renditions(&cache, &event.id);
        self.shared.renditions.access.forget(&event.id);
        match index::remove_blocking(&self.shared.database, &event.id) {
            Ok(existed) => {
                self.succeeded();
                if existed {
                    self.shared.counters.removed.fetch_add(1, Ordering::Relaxed);
                    self.shared
                        .events
                        .publish(IndexEvent::Removed { id: event.id.clone() });
                }
            }
            Err(error) => self.failed(Some(event.id.clone()), error.code()),
        }
    }

    fn succeeded(&self) {
        self.shared.counters.failing.store(false, Ordering::Relaxed);
    }

    fn failed(&self, id: Option<String>, code: &'static str) {
        self.shared.counters.failed.fetch_add(1, Ordering::Relaxed);
        self.shared.counters.failing.store(true, Ordering::Relaxed);
        self.shared.events.publish(IndexEvent::Failed { id, code });
    }

    /// Indexes one stored file: makes sure its reference exists (`record` when the store could not
    /// write it), reads its record and header, and writes the row. The file is only read.
    pub(crate) fn index_reference(
        &self,
        reference: &FileReference,
        record: bool,
    ) -> Result<(Upsert, Media), &'static str> {
        index_reference(&self.shared, reference, record, SystemTime::now()).map_err(|e| e.code())
    }
}

/// See [`ImageIndex::index_reference`]; also used by the re-indexing thread.
pub(crate) fn index_reference(
    shared: &Shared,
    reference: &FileReference,
    record_reference: bool,
    now: SystemTime,
) -> Result<(Upsert, Media), DbError> {
    if record_reference {
        files::record_blocking(&shared.database, reference)?;
    }
    let (entry, _) = read_entry(shared, reference, now);
    index::upsert_blocking(&shared.database, &entry).map(|upsert| (upsert, entry.media))
}

/// What reading the files of a product found wrong, for the report of the re-indexing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The product file could not be read.
    Unreadable,
    /// The metadata record exists but is not a record this version reads.
    RecordUnparsable,
}

/// The index row of `reference` from its files, and the problem found reading them. A product
/// whose record is missing or unreadable is still indexed, with the attributes it can give.
pub(crate) fn read_entry(
    shared: &Shared,
    reference: &FileReference,
    now: SystemTime,
) -> (IndexEntry, Option<Problem>) {
    let directory = (shared.directories)(reference.area);
    let file = directory.join(&reference.path);
    let mut problem = None;
    let mut head = Vec::with_capacity(HEAD_BYTES);
    match File::open(&file) {
        Ok(f) => {
            if f.take(HEAD_BYTES as u64).read_to_end(&mut head).is_err() {
                problem = Some(Problem::Unreadable);
            }
        }
        Err(_) => problem = Some(Problem::Unreadable),
    }
    let (record, unparsable) = load_record(&file);
    if unparsable {
        problem.get_or_insert(Problem::RecordUnparsable);
    }
    (extract(reference, record.as_ref(), &head, now), problem)
}

/// The metadata record beside `file` (`<name>.record`): the record, and whether one exists that
/// this version cannot read. A product without a record (a lone file) has no metadata to read.
pub(crate) fn load_record(file: &std::path::Path) -> (Option<Record>, bool) {
    let mut name = file.as_os_str().to_owned();
    name.push(swr_storage::layout::RECORD_SUFFIX);
    let Ok(f) = File::open(PathBuf::from(name)) else {
        return (None, false);
    };
    let mut text = Vec::new();
    if f.take(MAX_RECORD_BYTES).read_to_end(&mut text).is_err() {
        return (None, true);
    }
    match String::from_utf8(text).ok().and_then(|t| Record::parse(&t)) {
        Some(record) => (Some(record), false),
        None => (None, true),
    }
}
