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
use swr_storage::index::{self, IndexEntry, Media, ReceptionStatus, Upsert};
use swr_storage::metadata::{self, MetadataField};
use swr_storage::{Area, ProductRemoved, ProductStored};

use crate::extract::{HEAD_BYTES, MAX_RECORD_BYTES, Record, extract};
use crate::history::{History, HistoryRefused, QUEUE_CAPACITY};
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
    /// History entries lost because their queue was full (counted; the products are intact).
    HistoryDropped {
        /// How many since the last notice.
        count: u64,
    },
    /// A marked file could not be made (task 397); the product is not shown in the public gallery
    /// until it is.
    MarkingFailed {
        /// The product identifier.
        id: String,
        /// Why (a stable text).
        reason: &'static str,
    },
    /// Products the marking queue did not take; the next pass finds them (task 397).
    MarkingDropped {
        /// How many.
        count: u64,
    },
    /// A pass of the marking ended (task 397).
    MarkingPass {
        /// Files made since the thread started.
        made: u64,
        /// Products that failed and are tried again.
        failed: u64,
        /// Products that cannot be marked.
        unmarkable: u64,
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
    /// History entries written to the database.
    pub history_written: u64,
    /// History entries lost to a full queue.
    pub history_dropped: u64,
    /// History entries the database refused (their product has no reference).
    pub history_failed: u64,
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
    pub(crate) history: History,
    pub(crate) enhancer: crate::enhance::Enhancer,
    pub(crate) animations: crate::animation::Exports,
    pub(crate) reindex: Mutex<Option<Reindex>>,
    /// The marked views of the products the public gallery serves (task 397).
    pub(crate) views: crate::watermark::Views,
    /// The state of the marking thread (task 397).
    pub(crate) marking: crate::watermark::Marking,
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
                history: History::new(QUEUE_CAPACITY),
                enhancer: crate::enhance::Enhancer::default(),
                animations: crate::animation::Exports::default(),
                reindex: Mutex::new(None),
                views: crate::watermark::Views::default(),
                marking: crate::watermark::Marking::default(),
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
                .spawn(
                    ThreadSpec::new(name, ThreadRole::LowPriority),
                    move |stop| {
                        crate::thumbnails::run(&shared, stop, worker == 0);
                        Ok(())
                    },
                )
                .map_err(|e| e.to_string())?;
            lock(&index.shared.thumbnail_workers).push(handle);
        }
        // The enhancement worker (task 096): one thread, one image at a time, at low priority.
        let shared = Arc::clone(&index.shared);
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-image-enhance", ThreadRole::LowPriority),
                move |stop| {
                    crate::enhance::run(&shared, stop);
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        lock(&index.shared.thumbnail_workers).push(handle);
        // The animation export (task 222): one thread, one job at a time, at low priority.
        let exporter = index.clone();
        let handle = threads
            .spawn(
                ThreadSpec::new("swr-image-animation", ThreadRole::LowPriority),
                move |stop| {
                    crate::animation::run(&exporter, stop);
                    Ok(())
                },
            )
            .map_err(|e| e.to_string())?;
        lock(&index.shared.thumbnail_workers).push(handle);
        // The marking of the public gallery (task 397): idle until a source says what to make.
        let handle = index.start_marker()?;
        lock(&index.shared.thumbnail_workers).push(handle);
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
            history_written: self.shared.history.written.load(Ordering::Relaxed),
            history_dropped: self.shared.history.dropped.load(Ordering::Relaxed),
            history_failed: self.shared.history.failed.load(Ordering::Relaxed),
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
        self.shutdown_within(JOIN_DEADLINE)
    }

    /// [`ImageIndex::shutdown`] with the wait of each thread bounded by `deadline` (the tests bound
    /// a hang with a long one: a thread in the middle of a job ends when the job does).
    #[must_use = "tells whether the threads ended in time"]
    pub fn shutdown_within(&self, deadline: Duration) -> bool {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.enhancer.stop();
        self.shared.animations.stop();
        let mut ended = true;
        if let Some(job) = lock(&self.shared.reindex).as_ref() {
            ended &= job.stop(deadline);
        }
        let mut handles: Vec<ThreadHandle> = lock(&self.shared.worker).take().into_iter().collect();
        handles.append(&mut lock(&self.shared.thumbnail_workers));
        // Every thread is asked to stop before any is waited for.
        for handle in &handles {
            handle.stop();
        }
        for handle in handles {
            ended &= handle.join_timeout(deadline).is_some();
        }
        ended
    }

    /// Appends an entry to the history of a product (task 093): checked, queued and returned at
    /// once; the thread of the index writes it to the database in a batch, so the caller (a
    /// worker, a request, the reception chain) never waits for the database. `at` is when it
    /// happened (UTC) and `detail` a small JSON object (at most 1 024 octets). The table is
    /// append-only. An entry that does not fit in a full queue is counted
    /// ([`IndexStatus::history_dropped`]) and reported ([`IndexEvent::HistoryDropped`]).
    ///
    /// # Errors
    ///
    /// [`HistoryRefused`].
    pub fn append_history(
        &self,
        id: &str,
        at: SystemTime,
        kind: &str,
        detail: &serde_json::Value,
    ) -> Result<(), HistoryRefused> {
        if self.shared.stopped.load(Ordering::Acquire) {
            return Err(HistoryRefused::Stopped);
        }
        self.shared.history.append(id, at, kind, detail)
    }

    /// Changes the reception status of an indexed product and records the change in its history.
    /// Returns whether the product exists.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn change_status(&self, id: &str, status: ReceptionStatus) -> Result<bool, DbError> {
        let Some(previous) = index::get_blocking(&self.shared.database, id)? else {
            return Ok(false);
        };
        if !index::set_status_blocking(&self.shared.database, id, status)? {
            return Ok(false);
        }
        if previous.entry.status != status {
            self.shared
                .status_changed(id, previous.entry.status, status);
            // The viewers of an image in reception learn that it ended (task 094).
            self.shared
                .events
                .publish(IndexEvent::Updated { id: id.to_owned() });
        }
        Ok(true)
    }

    /// Writes the queued history entries, in batches. Entries of products that have no reference
    /// are refused by the database one by one and counted.
    fn flush_history(&self) {
        let history = &self.shared.history;
        loop {
            let batch = history.drain();
            if batch.is_empty() {
                break;
            }
            if write_batch(&self.shared.database, &batch).is_ok() {
                history
                    .written
                    .fetch_add(batch.len() as u64, Ordering::Relaxed);
                continue;
            }
            for entry in batch {
                if write_batch(&self.shared.database, std::slice::from_ref(&entry)).is_ok() {
                    history.written.fetch_add(1, Ordering::Relaxed);
                } else {
                    history.failed.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        let lost = history.take_unreported();
        if lost > 0 {
            self.shared
                .events
                .publish(IndexEvent::HistoryDropped { count: lost });
        }
    }

    fn run(
        &self,
        stored: &Subscription<ProductStored>,
        removed: &Subscription<ProductRemoved>,
        stop: &StopToken,
    ) {
        self.run_events(stored, removed, stop);
        // What was queued before the stop is written if the database still serves.
        self.flush_history();
    }

    fn run_events(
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
            self.flush_history();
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
        let shared = &self.shared;
        let mut received = serde_json::json!({ "plugin": event.file.plugin });
        if let (Some(reception), Some(map)) = (&event.file.reception, received.as_object_mut()) {
            map.insert("reception".to_owned(), serde_json::json!(reception));
        }
        let _ = shared
            .history
            .append(&event.id, event.received, "received", &received);
        let _ = shared.history.append(
            &event.id,
            event.file.stored_at,
            "stored",
            &serde_json::json!({ "sizeBytes": event.file.size }),
        );
        let outcome = self.index_reference(&event.file, !event.referenced);
        if let Ok((_, Media::Image)) = outcome {
            // The thumbnail first, then the preview (task 219); the tiles wait for a request.
            self.shared.thumbnails.enqueue(&event.id, Kind::Thumbnail);
            self.shared.thumbnails.enqueue(&event.id, Kind::Preview);
        }
        if let Ok((written, _)) = &outcome {
            match (written.upsert, written.previous.as_ref()) {
                (Upsert::Inserted, _) => {
                    let _ = shared.history.append(
                        &event.id,
                        SystemTime::now(),
                        "indexed",
                        &serde_json::json!({ "status": written.status.name() }),
                    );
                }
                (Upsert::Updated, Some(previous)) if previous.status != written.status => {
                    shared.status_changed(&event.id, previous.status, written.status);
                }
                _ => {}
            }
        }
        match outcome.map(|(written, _)| written.upsert) {
            Ok(Upsert::Inserted) => {
                self.shared.counters.indexed.fetch_add(1, Ordering::Relaxed);
                self.succeeded();
                self.shared.events.publish(IndexEvent::Indexed {
                    id: event.id.clone(),
                });
            }
            Ok(Upsert::Updated) => {
                self.shared.invalidate_derived(&event.id);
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
            Ok(_) => {
                // The retention (task 171) deletes the row with the reference in one transaction,
                // so the row is usually gone already: the product is removed either way, and the
                // interface is told.
                self.succeeded();
                self.shared.counters.removed.fetch_add(1, Ordering::Relaxed);
                self.shared.events.publish(IndexEvent::Removed {
                    id: event.id.clone(),
                });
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
    ) -> Result<(Written, Media), &'static str> {
        index_reference(&self.shared, reference, record, SystemTime::now()).map_err(|e| e.code())
    }
}

/// Writes a batch of history entries, trying again while the database is busy.
fn write_batch(
    database: &Database,
    batch: &[swr_storage::history::NewEntry],
) -> Result<(), DbError> {
    let mut attempts = 0;
    loop {
        match swr_storage::history::append_blocking(database, batch) {
            Err(DbError::Busy) if attempts < 3 => {
                attempts += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            other => return other,
        }
    }
}

impl Shared {
    /// Queues a history entry of the product `id`, timed now. A refusal is already counted by the
    /// queue and nothing here can do more: the history never stops a worker.
    pub(crate) fn note(&self, id: &str, kind: &str, detail: &serde_json::Value) {
        if !self.stopped.load(Ordering::Acquire) {
            let _ = self.history.append(id, SystemTime::now(), kind, detail);
        }
    }

    /// Deletes the thumbnail and the renditions of a product whose row or coverage changed (task
    /// 094: an image in reception grows, a status becomes final) and queues them again, so they
    /// are made from what the product holds now. They are cache files: nothing is lost.
    pub(crate) fn invalidate_derived(&self, id: &str) {
        let cache = (self.directories)(Area::Cache);
        let size = self.thumbnails.size();
        if let Some(path) = swr_storage::cache::thumbnail_path(&cache, id, size) {
            let _ = std::fs::remove_file(path);
        }
        let _ = swr_storage::cache::remove_renditions(&cache, id);
        self.thumbnails.forget_failures(id);
        self.thumbnails.enqueue(id, Kind::Thumbnail);
        self.thumbnails.enqueue(id, Kind::Preview);
    }

    /// Queues the entry of a change of reception status.
    pub(crate) fn status_changed(&self, id: &str, from: ReceptionStatus, to: ReceptionStatus) {
        self.invalidate_derived(id);
        self.note(
            id,
            "status_changed",
            &serde_json::json!({ "from": from.name(), "to": to.name() }),
        );
    }
}

/// What writing the row and the headers of a product did.
#[derive(Clone, Debug)]
pub(crate) struct Written {
    /// What happened to the row.
    pub(crate) upsert: Upsert,
    /// The row the write replaced.
    pub(crate) previous: Option<IndexEntry>,
    /// The status of the row now.
    pub(crate) status: ReceptionStatus,
    /// Whether the stored source headers changed.
    pub(crate) metadata_changed: bool,
}

/// Writes the row and the source headers of a product.
pub(crate) fn write_entry(
    shared: &Shared,
    entry: &IndexEntry,
    fields: &[MetadataField],
) -> Result<Written, DbError> {
    let (upsert, previous) = index::upsert_detailed_blocking(&shared.database, entry)?;
    let metadata_changed = metadata::replace_blocking(&shared.database, &entry.id, fields)?;
    Ok(Written {
        upsert,
        previous,
        status: entry.status,
        metadata_changed,
    })
}

/// See [`ImageIndex::index_reference`]; also used by the re-indexing thread.
pub(crate) fn index_reference(
    shared: &Shared,
    reference: &FileReference,
    record_reference: bool,
    now: SystemTime,
) -> Result<(Written, Media), DbError> {
    if record_reference {
        files::record_blocking(&shared.database, reference)?;
    }
    let (entry, _, fields) = read_entry(shared, reference, now);
    write_entry(shared, &entry, &fields).map(|written| (written, entry.media))
}

/// What reading the files of a product found wrong, for the report of the re-indexing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Problem {
    /// The product file could not be read.
    Unreadable,
    /// The metadata record exists but is not a record this version reads.
    RecordUnparsable,
}

/// The index row of `reference` from its files, the problem found reading them and its source
/// headers. A product whose record is missing or unreadable is still indexed, with the attributes
/// it can give.
pub(crate) fn read_entry(
    shared: &Shared,
    reference: &FileReference,
    now: SystemTime,
) -> (IndexEntry, Option<Problem>, Vec<MetadataField>) {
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
    let fields = crate::metadata::capture(record.as_ref());
    let mut entry = extract(reference, record.as_ref(), &head, now);
    // A reduced original (task 224) is a JPEG or WebP of other dimensions than the record says:
    // its row keeps the status, the format and the size of what is stored now.
    if let Ok(Some(reduction)) =
        swr_storage::compaction::reduction_blocking(&shared.database, &entry.id)
    {
        entry.status = ReceptionStatus::Reduced;
        entry.format = Some(reduction.format);
        entry.width = Some(reduction.width);
        entry.height = Some(reduction.height);
        entry.bit_depth = Some(8);
    }
    (entry, problem, fields)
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
