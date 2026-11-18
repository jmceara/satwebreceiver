// SPDX-License-Identifier: GPL-3.0-or-later

//! The image index at the composition root (task 088): started over the database and the product
//! store, its events written to the log (Image category), and stopped before the store and the
//! database it reads. Starting never stops the application: without a store there is no index
//! (the product resources then answer `not implemented`), and reception goes on regardless.

use std::path::PathBuf;
use std::sync::Arc;

use swr_config::ConfigManager;
use swr_core::{EventBus, Service, ServiceError, ShutdownSignal, Subscription, ThreadManager};
use swr_image::{AutoColour, ColourEvent, ColourSettings, ColourStatus, ImageIndex, IndexEvent};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_storage::db::Database;
use swr_storage::layout::{CACHE_DIR, DERIVED_DIR};
use swr_storage::{Area, ProductRemoved, ProductStore};
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

/// Events the index may queue before it drops (re-indexing finds what was dropped).
const QUEUE_CAPACITY: usize = 256;
/// Index events waiting for the log.
const EVENT_QUEUE: usize = 64;
/// Colour image events waiting for the log.
const COLOUR_EVENT_QUEUE: usize = 64;

/// Scans of the easy mode waiting for their second channel now (task 252).
pub const COLOUR_WAITING: &str = "images.colour.waiting";
/// Colour images the easy mode stored.
pub const COLOUR_DONE: &str = "images.colour.done";
/// Jobs of the easy mode that found their image already stored.
pub const COLOUR_SKIPPED: &str = "images.colour.skipped";
/// Scans the easy mode gave up because the second channel did not complete in time.
pub const COLOUR_GIVEN_UP: &str = "images.colour.given_up";
/// Jobs of the easy mode that ended in an error.
pub const COLOUR_FAILED: &str = "images.colour.failed";
/// Jobs and scans the easy mode dropped because a queue was full.
pub const COLOUR_DROPPED: &str = "images.colour.dropped";

/// The settings of the easy mode the configuration holds now (task 252).
#[must_use]
pub fn colour_settings(configuration: &ConfigManager) -> ColourSettings {
    let snapshot = configuration.snapshot();
    let images = &snapshot.settings().images;
    let mut regions = Vec::new();
    for (enabled, name) in [
        (images.colour_region_fd, "FD"),
        (images.colour_region_m1, "M1"),
        (images.colour_region_m2, "M2"),
    ] {
        if enabled {
            regions.push(name.to_owned());
        }
    }
    ColourSettings {
        false_colour: images.colour_false_colour,
        infrared: images.colour_infrared,
        regions,
        wait: std::time::Duration::from_secs(u64::from(images.colour_wait_minutes) * 60),
    }
}

/// Starts the index over `database` and `store`. `data_dir` is the data root the derived and cache
/// areas live in; the products directory is read from the store each time, because it can change.
#[must_use]
pub fn start(
    database: &Database,
    store: &ProductStore,
    data_dir: PathBuf,
    configuration: &Arc<ConfigManager>,
    removed: &EventBus<ProductRemoved>,
    total_memory_bytes: Option<u64>,
    threads: &ThreadManager,
) -> Option<ImageService> {
    // The thumbnail size and the rendition settings are read from the configuration each time a
    // thumbnail or a rendition is made; one worker up to 1 GiB of memory, otherwise two (task 219).
    let thumbnail_configuration = Arc::clone(configuration);
    let rendition_configuration = Arc::clone(configuration);
    let colour_configuration = Arc::clone(configuration);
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
    // The retention (task 171) publishes the products it removes on `removed`.
    match ImageIndex::start(
        database.clone(),
        directories,
        &store.stored_events(),
        removed,
        QUEUE_CAPACITY,
        options,
        threads,
    ) {
        Ok(index) => {
            let events = index.events().subscribe(EVENT_QUEUE);
            // The easy mode of the colour images (task 252): off unless the configuration says so;
            // the runner reads the settings at each event, so a change applies at once.
            let colour = match AutoColour::start(
                &index,
                Arc::new(move || colour_settings(&colour_configuration)),
                threads,
            ) {
                Ok(colour) => Some(colour),
                Err(error) => {
                    swr_logging::image!(warn, %error, "the colour image runner could not start");
                    None
                }
            };
            let colour_events = colour
                .as_ref()
                .map(|colour| colour.events().subscribe(COLOUR_EVENT_QUEUE));
            Some(ImageService {
                index,
                events: Some(events),
                colour,
                colour_events,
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
    colour: Option<AutoColour>,
    colour_events: Option<Subscription<ColourEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ImageService {
    /// The index, for the Web API.
    #[must_use]
    pub fn index(&self) -> ImageIndex {
        self.index.clone()
    }

    /// The counters of the easy mode of the colour images as monitoring measurements; `None` when
    /// the runner did not start.
    #[must_use]
    pub fn colour_source(&self) -> Option<ColourSource> {
        self.colour.clone().map(ColourSource)
    }
}

/// The easy mode of the colour images as monitoring measurements (task 252).
pub struct ColourSource(AutoColour);

impl MeasurementSource for ColourSource {
    fn id(&self) -> &'static str {
        "image-colour"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(COLOUR_WAITING, "scans", false),
            MeasurementSpec::new(COLOUR_DONE, "images", true),
            MeasurementSpec::new(COLOUR_SKIPPED, "jobs", true),
            MeasurementSpec::new(COLOUR_GIVEN_UP, "scans", true),
            MeasurementSpec::new(COLOUR_FAILED, "jobs", true),
            MeasurementSpec::new(COLOUR_DROPPED, "jobs", true),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let ColourStatus {
            waiting,
            done,
            skipped,
            given_up,
            failed,
            dropped,
        } = self.0.status();
        let count = |value: u64| Value::Integer(value);
        Ok(vec![
            Reading::measured(COLOUR_WAITING, count(waiting)),
            Reading::measured(COLOUR_DONE, count(done)),
            Reading::measured(COLOUR_SKIPPED, count(skipped)),
            Reading::measured(COLOUR_GIVEN_UP, count(given_up)),
            Reading::measured(COLOUR_FAILED, count(failed)),
            Reading::measured(COLOUR_DROPPED, count(dropped)),
        ])
    }
}

/// The log entry of an event of the easy mode: whether it is a warning, and its text (never a
/// path); `None` for the event that is not worth a line.
#[must_use]
pub fn describe_colour(event: &ColourEvent) -> Option<(bool, String)> {
    match event {
        ColourEvent::Made { product, .. } => Some((false, format!("a {product} image was made"))),
        ColourEvent::AlreadyStored { .. } => None,
        ColourEvent::GivenUp { reason, .. } => {
            Some((true, format!("a colour image scan was given up: {reason}")))
        }
        ColourEvent::Dropped { reason } => {
            Some((true, format!("colour image work was dropped: {reason}")))
        }
        ColourEvent::Failed { product, reason } => Some((
            true,
            format!("a {product} image could not be made: {reason}"),
        )),
        ColourEvent::NotCombined { reason } => {
            Some((false, format!("a scan was not combined: {reason}")))
        }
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
        let colour_events = self.colour_events.take();
        let task = runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    delivery = async {
                        match &colour_events {
                            Some(colour) => colour.recv().await,
                            None => std::future::pending().await,
                        }
                    } => {
                        let Some(delivery) = delivery else { continue };
                        if let Some((warning, text)) = describe_colour(&delivery.event) {
                            if warning {
                                swr_logging::image!(warn, "{text}");
                            } else {
                                swr_logging::image!(info, "{text}");
                            }
                        }
                    }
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
        // The easy mode first: it uses the index.
        if let Some(colour) = &self.colour
            && !colour.shutdown()
        {
            swr_logging::image!(warn, "the colour image runner did not stop in time");
        }
        if !self.index.shutdown() {
            swr_logging::image!(warn, "the image index threads did not stop in time");
        }
        if let Some((runtime, task)) = self.task.take() {
            let _ = runtime.block_on(task);
        }
    }
}
