// SPDX-License-Identifier: GPL-3.0-or-later

//! The image index at the composition root (task 088): started over the database and the product
//! store, its events written to the log (Image category), and stopped before the store and the
//! database it reads. Starting never stops the application: without a store there is no index
//! (the product resources then answer `not implemented`), and reception goes on regardless.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use swr_config::ConfigManager;
use swr_core::{EventBus, Service, ServiceError, ShutdownSignal, Subscription, ThreadManager};
use swr_image::rules::Rule;
use swr_image::{
    AutoProducts, ImageIndex, IndexEvent, ProductEvent, ProductSettings, ProductStatus,
};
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
/// Events of the automatic enhanced products waiting for the log.
const COLOUR_EVENT_QUEUE: usize = 64;

// The measurements keep the names of the easy mode of task 252, which the rules of task 249 absorb.
/// Scans waiting for the other channels of a rule now.
pub const COLOUR_WAITING: &str = "images.colour.waiting";
/// Products the rules stored.
pub const COLOUR_DONE: &str = "images.colour.done";
/// Jobs that found their product already stored.
pub const COLOUR_SKIPPED: &str = "images.colour.skipped";
/// Scans given up because a channel did not complete in time.
pub const COLOUR_GIVEN_UP: &str = "images.colour.given_up";
/// Jobs that ended in an error.
pub const COLOUR_FAILED: &str = "images.colour.failed";
/// Jobs and scans dropped because a queue was full.
pub const COLOUR_DROPPED: &str = "images.colour.dropped";

/// The settings of the automatic enhanced products the configuration holds now (task 249): the
/// master switch and every rule, read as the Image Manager reads them. A rule the Image Manager cannot
/// read (the configuration checked its shape, so this does not happen) is left out.
#[must_use]
pub fn product_settings(configuration: &ConfigManager) -> ProductSettings {
    let snapshot = configuration.snapshot();
    let images = &snapshot.settings().images;
    ProductSettings {
        enabled: images.enhanced_products,
        rules: images
            .enhancement_rules
            .iter()
            .filter_map(|(id, rule)| Rule::from_value(id, &rule.to_value()).ok())
            .collect(),
    }
}

/// The watermark of the animations (task 395): the mark of the last settings, kept so the logo is
/// read from the disk when the settings change and not at every job. A mark that could not be made is
/// not kept: the next job tries again (the logo may have been uploaded since).
#[derive(Default)]
pub struct AnimationMarks {
    last: Mutex<
        Option<(
            swr_config::Watermark,
            String,
            Arc<swr_image::watermark::Mark>,
        )>,
    >,
}

impl AnimationMarks {
    fn of(
        &self,
        settings: &swr_config::Watermark,
        station: &str,
        logos: &Path,
    ) -> swr_image::animation::Watermarking {
        use swr_image::animation::Watermarking;
        // Every scope but `off` covers the animations: the public gallery serves them and the
        // station exports them.
        if settings.scope == swr_config::WatermarkScope::Off {
            return Watermarking::Off;
        }
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((kept, name, mark)) = last.as_ref()
            && kept == settings
            && name == station
        {
            return Watermarking::On(Arc::clone(mark));
        }
        match swr_image::watermark::Mark::new(settings, station, logos) {
            Ok(mark) => {
                let mark = Arc::new(mark);
                *last = Some((settings.clone(), station.to_owned(), Arc::clone(&mark)));
                Watermarking::On(mark)
            }
            Err(error) => Watermarking::Unavailable(error.reason()),
        }
    }
}

/// The settings of the animation export the configuration holds now (task 222). `logos` is the
/// directory of the stored logos of the watermark.
#[must_use]
pub fn animation_settings(
    configuration: &ConfigManager,
    total_memory_bytes: Option<u64>,
    marks: &AnimationMarks,
    logos: &Path,
) -> swr_image::animation::Settings {
    let snapshot = configuration.snapshot();
    let settings = snapshot.settings();
    let images = &settings.images;
    let station = settings.antenna.station.name.as_deref().unwrap_or_default();
    swr_image::animation::Settings {
        ffmpeg_path: images.animation_ffmpeg_path.clone(),
        max_export_bytes: u64::from(images.animation_max_export_mib) * 1024 * 1024,
        preview_max_side: images.preview_max_side,
        composition_max_side: composition_max_side(total_memory_bytes),
        watermark: marks.of(&images.watermark, station, logos),
    }
}

/// The longest side of a multi-panel picture, a transition or a contact sheet (task 250) by the
/// memory of the station, as the rendition workers are: up to 1 GiB (a Raspberry Pi 3, or when the
/// memory is unknown) 1 024 pixels, up to 4 GiB 1 536, above that 2 048.
#[must_use]
pub fn composition_max_side(total_memory_bytes: Option<u64>) -> u32 {
    const GIB: u64 = 1 << 30;
    match total_memory_bytes {
        None => 1024,
        Some(memory) if memory <= GIB => 1024,
        Some(memory) if memory <= 4 * GIB => 1536,
        Some(_) => 2048,
    }
}

/// Probes the MP4 program of the configuration on a short-lived thread (at most five seconds) and
/// logs what it found: nothing is logged above debug level when none is configured.
fn probe_animation_encoder(index: &ImageIndex) {
    if index.animation_settings().ffmpeg_path.trim().is_empty() {
        swr_logging::image!(
            debug,
            "no ffmpeg program is configured: MP4 export is unsupported"
        );
        return;
    }
    let index = index.clone();
    let _ = std::thread::Builder::new()
        .name("swr-animation-probe".to_owned())
        .spawn(move || {
            let support = index.animation_refresh_capabilities().mp4;
            match (support.available, support.encoder, support.reason) {
                (true, Some(encoder), _) => {
                    swr_logging::image!(info, %encoder, "the MP4 export program works");
                }
                (_, _, reason) => {
                    let reason = reason.unwrap_or_default();
                    swr_logging::image!(warn, %reason, "the MP4 export program cannot be used");
                }
            }
        });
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
            thumbnail_configuration
                .snapshot()
                .settings()
                .images
                .thumbnail_size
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
    let logos = data_dir.join(swr_image::watermark::LOGO_DIRECTORY);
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
            // The animation export (task 222) reads its settings at each request. The MP4 program,
            // when one is configured, is probed once now (a bounded `-version` run) so the state
            // of MP4 is in the log from the start; a change of the path is probed when asked.
            let animation_configuration = Arc::clone(configuration);
            let marks = AnimationMarks::default();
            // The marked files of the public gallery (task 397): made by a low-priority thread when
            // the scope covers the gallery, never by a request.
            index.set_marking_source(swr_api::marking_source(
                Arc::clone(configuration),
                logos.clone(),
            ));
            index.set_animation_settings(Arc::new(move || {
                animation_settings(&animation_configuration, total_memory_bytes, &marks, &logos)
            }));
            probe_animation_encoder(&index);
            // The automatic enhanced products (task 249): off unless the configuration says so; the
            // runner reads the settings at each event, so a change applies at once.
            let colour = match AutoProducts::start(
                &index,
                Arc::new(move || product_settings(&colour_configuration)),
                threads,
            ) {
                Ok(colour) => Some(colour),
                Err(error) => {
                    swr_logging::image!(warn, %error, "the enhanced products runner could not start");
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
    colour: Option<AutoProducts>,
    colour_events: Option<Subscription<ProductEvent>>,
    task: Option<(Handle, JoinHandle<()>)>,
}

impl ImageService {
    /// The index, for the Web API.
    #[must_use]
    pub fn index(&self) -> ImageIndex {
        self.index.clone()
    }

    /// The counters of the automatic enhanced products as monitoring measurements; `None` when the
    /// runner did not start.
    #[must_use]
    pub fn colour_source(&self) -> Option<ColourSource> {
        self.colour.clone().map(ColourSource)
    }

    /// The runner of the automatic enhanced products, for the Web API (task 249).
    #[must_use]
    pub fn products(&self) -> Option<AutoProducts> {
        self.colour.clone()
    }
}

/// The automatic enhanced products as monitoring measurements (task 249; task 252 named them).
pub struct ColourSource(AutoProducts);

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
            MeasurementSpec::new(COLOUR_DONE, "images", true).counter(),
            MeasurementSpec::new(COLOUR_SKIPPED, "jobs", true).counter(),
            MeasurementSpec::new(COLOUR_GIVEN_UP, "scans", true).counter(),
            MeasurementSpec::new(COLOUR_FAILED, "jobs", true).counter(),
            MeasurementSpec::new(COLOUR_DROPPED, "jobs", true).counter(),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let ProductStatus {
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

/// The log entry of an event of the automatic enhanced products: whether it is a warning, and its
/// text (never a path); `None` for the event that is not worth a line.
#[must_use]
pub fn describe_colour(event: &ProductEvent) -> Option<(bool, String)> {
    match event {
        ProductEvent::Made { rule, .. } => {
            Some((false, format!("the rule {rule} made an enhanced product")))
        }
        ProductEvent::AlreadyStored { .. } => None,
        ProductEvent::Replaced { rule, count } => Some((
            false,
            format!("the rule {rule} changed: {count} earlier output(s) replaced"),
        )),
        ProductEvent::GivenUp { rule, reason, .. } => {
            Some((true, format!("the rule {rule} gave a scan up: {reason}")))
        }
        ProductEvent::Dropped { reason } => {
            Some((true, format!("enhanced product work was dropped: {reason}")))
        }
        ProductEvent::Failed { rule, reason } => Some((
            true,
            format!("the rule {rule} could not make a product: {reason}"),
        )),
        ProductEvent::NotCombined { rule, reason } => Some((
            false,
            format!("the rule {rule} did not combine a scan: {reason}"),
        )),
        ProductEvent::Invalid { rule, reason } => {
            Some((true, format!("the rule {rule} cannot run: {reason}")))
        }
        ProductEvent::BackfillEnded { status } => Some((
            false,
            format!(
                "the back-fill of the rule {} {}: {} of {} originals worked on, {} made, {} skipped, {} failed",
                status.rule,
                if status.cancelled {
                    "was cancelled"
                } else {
                    "ended"
                },
                status.processed,
                status.total,
                status.made,
                status.skipped,
                status.failed
            ),
        )),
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
        IndexEvent::MarkingFailed { reason, .. } => Some((
            true,
            format!(
                "a marked file could not be made ({reason}); the product is not shown in the public gallery until it is"
            ),
        )),
        IndexEvent::MarkingDropped { count } => Some((
            true,
            format!("{count} products were not queued for marking; the next pass finds them"),
        )),
        IndexEvent::MarkingPass {
            made,
            failed,
            unmarkable,
        } => Some((
            *failed > 0,
            format!(
                "a marking pass ended: {made} marked files made since start, {failed} to retry, {unmarkable} that cannot be marked"
            ),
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
        // The runner of the rules first: it uses the index.
        if let Some(colour) = &self.colour
            && !colour.shutdown()
        {
            swr_logging::image!(warn, "the enhanced products runner did not stop in time");
        }
        if !self.index.shutdown() {
            swr_logging::image!(warn, "the image index threads did not stop in time");
        }
        if let Some((runtime, task)) = self.task.take() {
            let _ = runtime.block_on(task);
        }
    }
}

#[cfg(test)]
mod tests {
    use swr_image::animation::Watermarking;

    use super::*;

    #[test]
    fn the_animations_are_marked_under_every_scope_but_off_and_the_mark_is_kept_until_it_changes() {
        let marks = AnimationMarks::default();
        let logos = Path::new("no-such-directory");
        let mut settings = swr_config::Watermark::default();
        assert_eq!(marks.of(&settings, "S", logos), Watermarking::Off);
        settings.scope = swr_config::WatermarkScope::PublicGallery;
        let Watermarking::On(first) = marks.of(&settings, "S", logos) else {
            panic!("a text mark")
        };
        let Watermarking::On(again) = marks.of(&settings, "S", logos) else {
            panic!("a text mark")
        };
        assert!(Arc::ptr_eq(&first, &again), "kept");
        settings.text.content = "other".to_owned();
        let Watermarking::On(changed) = marks.of(&settings, "S", logos) else {
            panic!("a text mark")
        };
        assert_ne!(first.hash(), changed.hash());
        for scope in [
            swr_config::WatermarkScope::Exports,
            swr_config::WatermarkScope::All,
        ] {
            settings.scope = scope;
            assert!(matches!(
                marks.of(&settings, "S", logos),
                Watermarking::On(_)
            ));
        }
        // A logo that is not there: no mark, and the reason, tried again at the next job.
        settings.mode = swr_config::WatermarkMode::Logo;
        settings.logo.file = "logo-0123456789abcdef.png".to_owned();
        assert!(matches!(
            marks.of(&settings, "S", logos),
            Watermarking::Unavailable(_)
        ));
    }
}
