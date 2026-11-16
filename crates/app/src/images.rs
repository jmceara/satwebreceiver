// SPDX-License-Identifier: GPL-3.0-or-later

//! The image index at the composition root (task 088): started over the database and the product
//! store, its events written to the log (Image category), and stopped before the store and the
//! database it reads. Starting never stops the application: without a store there is no index
//! (the product resources then answer `not implemented`), and reception goes on regardless.

use std::path::PathBuf;
use std::sync::Arc;

use swr_config::ConfigManager;
use swr_core::{EventBus, Service, ServiceError, ShutdownSignal, Subscription, ThreadManager};
use swr_image::{ImageIndex, IndexEvent};
use swr_storage::db::Database;
use swr_storage::layout::{CACHE_DIR, DERIVED_DIR};
use swr_storage::{Area, ProductRemoved, ProductStore};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Events the index may queue before it drops (re-indexing finds what was dropped).
const QUEUE_CAPACITY: usize = 256;
/// Index events waiting for the log.
const EVENT_QUEUE: usize = 64;

/// Starts the index over `database` and `store`. `data_dir` is the data root the derived and cache
/// areas live in; the products directory is read from the store each time, because it can change.
#[must_use]
pub fn start(
    database: &Database,
    store: &ProductStore,
    data_dir: PathBuf,
    configuration: &Arc<ConfigManager>,
    total_memory_bytes: Option<u64>,
    threads: &ThreadManager,
) -> Option<ImageService> {
    // The thumbnail size and the rendition settings are read from the configuration each time a
    // thumbnail or a rendition is made; one worker up to 1 GiB of memory, otherwise two (task 219).
    let thumbnail_configuration = Arc::clone(configuration);
    let rendition_configuration = Arc::clone(configuration);
    let options = swr_image::WorkerOptions {
        thumbnail_size: Arc::new(move || {
            thumbnail_configuration.snapshot().settings().images.thumbnail_size
        }),
        renditions: Arc::new(move || {
            let snapshot = rendition_configuration.snapshot();
            let images = &snapshot.settings().images;
            swr_image::RenditionSettings {
                preview_max_side: images.preview_max_side,
                tile_size: images.tile_size,
                jpeg_quality: images.jpeg_quality,
                tiles_keep_days: images.tiles_keep_days,
            }
        }),
        workers: swr_image::worker_count(total_memory_bytes),
    };
    let directory_store = store.clone();
    let directories: swr_image::Directories = Arc::new(move |area| match area {
        Area::Products => directory_store.directory(),
        Area::Derived => data_dir.join(DERIVED_DIR),
        Area::Cache => data_dir.join(CACHE_DIR),
    });
    // The retention (task 171) publishes here when it exists; nothing removes a product yet.
    let removed = EventBus::<ProductRemoved>::new();
    match ImageIndex::start(
        database.clone(),
        directories,
        &store.stored_events(),
        &removed,
        QUEUE_CAPACITY,
        options,
        threads,
    ) {
        Ok(index) => {
            let events = index.events().subscribe(EVENT_QUEUE);
            Some(ImageService {
                index,
                events: Some(events),
                _removed: removed,
                task: None,
            })
        }
        Err(error) => {
            swr_logging::image!(warn, %error, "the image index could not start");
            None
        }
    }
}

/// The service that logs the index events and stops the index.
pub struct ImageService {
    index: ImageIndex,
    events: Option<Subscription<IndexEvent>>,
    /// Kept alive so the index's subscription stays open until the retention publishes on it.
    _removed: EventBus<ProductRemoved>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ImageService {
    /// The index, for the Web API.
    #[must_use]
    pub fn index(&self) -> ImageIndex {
        self.index.clone()
    }
}

/// The log entry of an event: whether it is a warning, and its text (never a path); `None` for an
/// event that is not worth a line (one per product would flood the log).
#[must_use]
pub fn describe(event: &IndexEvent) -> Option<(bool, String)> {
    match event {
        IndexEvent::Failed { code, .. } => Some((
            true,
            format!("a product could not be indexed ({code}); re-indexing will find it"),
        )),
        IndexEvent::Dropped { count } => Some((
            true,
            format!(
                "{count} product notices were not received by the index; re-indexing will find them"
            ),
        )),
        IndexEvent::HistoryDropped { count } => Some((
            true,
            format!("{count} product history entries were lost because the history queue was full"),
        )),
        IndexEvent::ReindexStarted => Some((false, "re-indexing started".to_owned())),
        IndexEvent::ReindexFinished { cancelled } => Some((
            false,
            if *cancelled {
                "re-indexing cancelled".to_owned()
            } else {
                "re-indexing finished".to_owned()
            },
        )),
        IndexEvent::ThumbnailFailed { reason, .. } => Some((
            true,
            format!("a thumbnail could not be made ({reason}); the gallery shows a placeholder"),
        )),
        IndexEvent::RenditionFailed { kind, reason, .. } => Some((
            true,
            format!("the {kind} of an image could not be made ({reason})"),
        )),
        IndexEvent::Indexed { .. } | IndexEvent::Updated { .. } | IndexEvent::Removed { .. } => {
            None
        }
    }
}

impl Service for ImageService {
    fn name(&self) -> &'static str {
        "images"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the image service must start inside the runtime"))?;
        let events = self
            .events
            .take()
            .ok_or_else(|| ServiceError::new("the image service is already started"))?;
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { return };
                        if let Some((warning, text)) = describe(&delivery.event) {
                            if warning {
                                swr_logging::image!(warn, "{text}");
                            } else {
                                swr_logging::image!(info, "{text}");
                            }
                        }
                    }
                }
            }
        });
        self.task = Some((runtime, task));
        Ok(())
    }

    fn stop(&mut self) {
        if !self.index.shutdown() {
            swr_logging::image!(warn, "the image index threads did not stop in time");
        }
        if let Some((runtime, task)) = self.task.take() {
            let _ = runtime.block_on(task);
        }
    }
}
