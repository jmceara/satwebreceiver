// SPDX-License-Identifier: GPL-3.0-or-later

//! Image renditions (task 219): besides its thumbnail, every image product has a **preview** sized
//! for a screen, made after the thumbnail, and on demand a **tile pyramid** for deep zoom. Both are
//! JPEG files (PNG for a colour image with an alpha channel, task 251) in the regenerable cache
//! (`swr_storage::cache`), made from the original by the thumbnail worker, at its low priority and
//! behind its bounded queue: never on the reception path. The original is only read. Nothing is
//! ever answered with an invented picture: a rendition that is not made yet is `Pending`, one that
//! cannot be made is `Unavailable` with its reason.
//!
//! Pixel pipeline: [`decode`] (the original into 8 bits, through [`display`]: grayscale, or 8-bit
//! RGB and RGBA colour), [`downscale`] (the preview size and the levels of the pyramid), [`encode`]
//! (JPEG, PNG for alpha), [`pyramid`] (the levels, the tiles and the manifest). [`sweep`] deletes
//! the pyramids nobody looks at.

pub mod decode;
pub mod display;
pub mod downscale;
pub mod encode;
pub mod partial;
pub mod pyramid;
pub mod sweep;

use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::StopToken;
use swr_storage::Area;
use swr_storage::cache;
use swr_storage::index::{IndexedProduct, Media};

use crate::IndexEvent;
use crate::coverage::{Coverage, RowMask};
use crate::manager::Shared;
use crate::thumbnail::thumbnail_size;
use crate::thumbnails::{Kind, MAX_ORIGINAL_BYTES, ThumbnailSize};
use pyramid::{BuildError, Manifest};
use sweep::{Access, SweepReport};

/// Installed memory up to which one rendition worker runs; above it, two.
pub const SINGLE_WORKER_MEMORY_BYTES: u64 = 1 << 30;
/// Time between two writes of the due access times to the database.
const FLUSH_INTERVAL: Duration = Duration::from_mins(1);
/// The reason an image that fits in its preview has no tiles.
pub const NOT_LARGER_THAN_PREVIEW: &str = "the image is not larger than its preview";

/// An 8-bit image in memory, row by row: grayscale, or (task 251) RGB or RGBA colour.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Samples per pixel: 1 (grayscale), 3 (RGB) or 4 (RGBA, alpha 255 is opaque).
    pub channels: u8,
    /// `width * height * channels` samples, the channels of a pixel one after the other.
    pub pixels: Vec<u8>,
}

impl Image {
    /// A grayscale image of `width * height` samples.
    #[must_use]
    pub fn gray(width: u32, height: u32, pixels: Vec<u8>) -> Self {
        Self {
            width,
            height,
            channels: 1,
            pixels,
        }
    }

    /// Whether the image is RGB or RGBA.
    #[must_use]
    pub fn is_colour(&self) -> bool {
        self.channels >= 3
    }

    /// Whether the image has an alpha channel.
    #[must_use]
    pub fn has_alpha(&self) -> bool {
        self.channels == 4
    }

    /// The samples of one row.
    pub(crate) fn row(&self, y: usize) -> &[u8] {
        let length = self.width as usize * usize::from(self.channels);
        &self.pixels[y * length..(y + 1) * length]
    }
}

/// Why a rendition was not made from an original.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenditionError {
    /// The original is not a PNG, or it is damaged.
    Corrupt,
    /// A valid image this version does not read (palette, interlaced, 16-bit colour).
    Unsupported,
    /// Over the dimension or memory bound.
    TooLarge,
    /// The JPEG encoder refused the image.
    Encode,
}

impl RenditionError {
    /// Stable reason text.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Corrupt => "the PNG is corrupt",
            Self::Unsupported => {
                "the PNG is not a non-interlaced grayscale, 8-bit RGB or 8-bit RGBA image"
            }
            Self::TooLarge => "the image is over the rendition limits",
            Self::Encode => "the image could not be encoded",
        }
    }
}

/// The settings renditions are made with (`images` section of the configuration).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RenditionSettings {
    /// Longest side of a preview, in pixels.
    pub preview_max_side: u32,
    /// Side of a zoom tile, in pixels.
    pub tile_size: u32,
    /// JPEG quality of previews and tiles.
    pub jpeg_quality: u8,
    /// Days the tiles of a product are kept after their last request.
    pub tiles_keep_days: u32,
}

impl Default for RenditionSettings {
    fn default() -> Self {
        Self {
            preview_max_side: 2048,
            tile_size: 512,
            jpeg_quality: 85,
            tiles_keep_days: 7,
        }
    }
}

/// The rendition settings, read each time a rendition is made or asked for (the configuration can
/// change them without a restart).
pub type RenditionSettingsSource = Arc<dyn Fn() -> RenditionSettings + Send + Sync>;

/// What the thumbnail and rendition workers of an [`crate::ImageIndex`] are started with.
#[derive(Clone)]
pub struct WorkerOptions {
    /// The thumbnail size setting.
    pub thumbnail_size: ThumbnailSize,
    /// The rendition settings.
    pub renditions: RenditionSettingsSource,
    /// Worker threads (at least 1): each decodes one original at a time. See [`worker_count`].
    pub workers: usize,
}

impl WorkerOptions {
    /// One worker with a fixed thumbnail size and the default rendition settings.
    #[must_use]
    pub fn fixed(thumbnail_size: u32) -> Self {
        Self {
            thumbnail_size: Arc::new(move || thumbnail_size),
            renditions: Arc::new(RenditionSettings::default),
            workers: 1,
        }
    }
}

/// The number of rendition workers for a machine with this installed memory: one up to 1 GiB (a
/// Raspberry Pi 3, or when the memory is unknown), otherwise two.
#[must_use]
pub fn worker_count(total_memory_bytes: Option<u64>) -> usize {
    match total_memory_bytes {
        Some(bytes) if bytes > SINGLE_WORKER_MEMORY_BYTES => 2,
        _ => 1,
    }
}

/// What a request for a rendition finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup<T> {
    /// The rendition.
    Ready(T),
    /// Not made yet: it is queued and the request can be repeated.
    Pending,
    /// The product is not an image.
    NotAnImage,
    /// There will be none: the reason (a stable text).
    Unavailable(&'static str),
    /// The tile is outside the pyramid.
    OutOfRange,
}

/// The media type of a preview or a tile: PNG for an image with an alpha channel (task 251), else
/// JPEG. Taken from the content, which is how the cache file is told apart (its name keeps `.jpg`).
fn media_type_of(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&crate::thumbnail::SIGNATURE) {
        "image/png"
    } else {
        "image/jpeg"
    }
}

/// The preview of an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    /// The JPEG file (a PNG file for a colour image with an alpha channel).
    pub jpeg: Vec<u8>,
    /// The longest-side setting it was made for.
    pub max_side: u32,
    /// The JPEG quality it was made with.
    pub quality: u8,
}

impl Preview {
    /// The media type of the file: `image/jpeg`, or `image/png` for an image with alpha.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        media_type_of(&self.jpeg)
    }
}

/// One tile of a pyramid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tile {
    /// The JPEG file (a PNG file for a colour image with an alpha channel).
    pub jpeg: Vec<u8>,
    /// The manifest of its pyramid.
    pub manifest: Manifest,
}

impl Tile {
    /// The media type of the file: `image/jpeg`, or `image/png` for an image with alpha.
    #[must_use]
    pub fn content_type(&self) -> &'static str {
        media_type_of(&self.jpeg)
    }
}

/// What the rendition workers counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RenditionStatus {
    /// Previews written.
    pub previews: u64,
    /// Tile pyramids built.
    pub pyramids: u64,
    /// Display renditions made for the viewer.
    pub displays: u64,
    /// Renditions that could not be made.
    pub failed: u64,
    /// Tile pyramids deleted by the sweep.
    pub swept: u64,
    /// Worker threads.
    pub workers: usize,
}

pub(crate) struct Renditions {
    settings: RenditionSettingsSource,
    pub(crate) access: Access,
    previews: AtomicU64,
    pyramids: AtomicU64,
    pub(crate) displays: AtomicU64,
    failures: AtomicU64,
    swept: AtomicU64,
    pub(crate) workers: usize,
    next_flush: Mutex<Instant>,
    last_sweep: Mutex<Option<Instant>>,
    /// The decoded original of the last pixel request (task 244).
    pub(crate) originals: Mutex<crate::pixel::Originals>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Renditions {
    pub(crate) fn new(settings: RenditionSettingsSource, workers: usize) -> Self {
        Self {
            settings,
            access: Access::default(),
            previews: AtomicU64::new(0),
            pyramids: AtomicU64::new(0),
            displays: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            swept: AtomicU64::new(0),
            workers,
            next_flush: Mutex::new(Instant::now()),
            last_sweep: Mutex::new(None),
            originals: Mutex::new(crate::pixel::Originals::default()),
        }
    }

    /// The settings, kept inside what the pipeline can do whatever the source answers.
    pub(crate) fn settings(&self) -> RenditionSettings {
        let settings = (self.settings)();
        RenditionSettings {
            preview_max_side: settings.preview_max_side.clamp(1, encode::MAX_SIDE),
            tile_size: settings.tile_size.clamp(16, encode::MAX_SIDE),
            jpeg_quality: settings.jpeg_quality.clamp(1, 100),
            tiles_keep_days: settings.tiles_keep_days.max(1),
        }
    }
}

/// Whether `manifest` describes the pyramid the current settings and original would give. A file
/// the lossless compaction stored again (task 223) has the same pixels as the bytes that were
/// received, so a pyramid made from those is still current.
fn is_current(manifest: &Manifest, settings: RenditionSettings, product: &IndexedProduct) -> bool {
    manifest.tile_size == settings.tile_size
        && manifest.quality == settings.jpeg_quality
        && (manifest.source_checksum == product.checksum
            || product.received_checksum.as_deref() == Some(manifest.source_checksum.as_str()))
}

impl crate::ImageIndex {
    /// The preview of `product`, or the reason there is none yet. A preview that is not in the
    /// cache is queued (it is made after the renditions already waiting).
    #[must_use]
    pub fn preview(&self, product: &IndexedProduct) -> Lookup<Preview> {
        if product.entry.media != Media::Image {
            return Lookup::NotAnImage;
        }
        let id = &product.entry.id;
        let settings = self.shared.renditions.settings();
        let directory = (self.shared.directories)(Area::Cache);
        let (max_side, quality) = (settings.preview_max_side, settings.jpeg_quality);
        if let Some(jpeg) = cache::preview_path(&directory, id, max_side, quality)
            .and_then(|path| cache::read(&path))
        {
            return Lookup::Ready(Preview {
                jpeg,
                max_side,
                quality,
            });
        }
        if let Some(reason) = self.shared.thumbnails.failure_of(id, Kind::Preview) {
            return Lookup::Unavailable(reason);
        }
        self.shared.thumbnails.demand(id, Kind::Preview);
        Lookup::Pending
    }

    /// The small preview of `product`. While it is being made the preview already in the cache stands
    /// in for it, so a card never waits for an image the station can show at once.
    #[must_use]
    pub fn card_preview(&self, product: &IndexedProduct) -> Lookup<Preview> {
        if product.entry.media != Media::Image {
            return Lookup::NotAnImage;
        }
        let id = &product.entry.id;
        let directory = (self.shared.directories)(Area::Cache);
        if let Some(jpeg) = cache::preview_path(&directory, id, CARD_SIDE, CARD_QUALITY)
            .and_then(|path| cache::read(&path))
        {
            return Lookup::Ready(Preview {
                jpeg,
                max_side: CARD_SIDE,
                quality: CARD_QUALITY,
            });
        }
        if self
            .shared
            .thumbnails
            .failure_of(id, Kind::CardPreview)
            .is_none()
        {
            self.shared.thumbnails.demand(id, Kind::CardPreview);
        }
        self.preview(product)
    }

    /// The manifest of the tile pyramid of `product`, or the reason there is none yet. A pyramid
    /// that is not in the cache (or was made with other settings) is queued. An image that is not
    /// larger than its preview has no tiles.
    #[must_use]
    pub fn tiles_manifest(&self, product: &IndexedProduct) -> Lookup<Manifest> {
        if product.entry.media != Media::Image {
            return Lookup::NotAnImage;
        }
        let id = &product.entry.id;
        let renditions = &self.shared.renditions;
        let settings = renditions.settings();
        if let (Some(width), Some(height)) = (product.entry.width, product.entry.height)
            && width.max(height) <= settings.preview_max_side
        {
            return Lookup::Unavailable(NOT_LARGER_THAN_PREVIEW);
        }
        renditions.access.touch(id, SystemTime::now());
        let directory = (self.shared.directories)(Area::Cache);
        if let Some(manifest) = pyramid::manifest(&directory, id)
            && is_current(&manifest, settings, product)
        {
            return Lookup::Ready(manifest);
        }
        if let Some(reason) = self.shared.thumbnails.failure_of(id, Kind::Tiles) {
            return Lookup::Unavailable(reason);
        }
        self.shared.thumbnails.demand(id, Kind::Tiles);
        Lookup::Pending
    }

    /// The tile `x`, `y` of level `z` of `product`. Before the pyramid is built the answer is
    /// `Pending` whatever the numbers are (and the build is queued); once it is, a tile outside it
    /// is `OutOfRange`.
    #[must_use]
    pub fn tile(&self, product: &IndexedProduct, z: u32, x: u32, y: u32) -> Lookup<Tile> {
        let manifest = match self.tiles_manifest(product) {
            Lookup::Ready(manifest) => manifest,
            Lookup::Pending => return Lookup::Pending,
            Lookup::NotAnImage => return Lookup::NotAnImage,
            Lookup::Unavailable(reason) => return Lookup::Unavailable(reason),
            Lookup::OutOfRange => return Lookup::OutOfRange,
        };
        if manifest.geometry().tile_size_at(z, x, y).is_none() {
            return Lookup::OutOfRange;
        }
        let id = &product.entry.id;
        let directory = (self.shared.directories)(Area::Cache);
        if let Some(jpeg) =
            cache::tile_path(&directory, id, z, x, y).and_then(|path| cache::read(&path))
        {
            return Lookup::Ready(Tile { jpeg, manifest });
        }
        // The manifest promises a tile the cache lost: the pyramid is not complete any more, so
        // its manifest goes and the build is queued again.
        if let Some(path) = cache::tiles_manifest_path(&directory, id) {
            let _ = std::fs::remove_file(path);
        }
        self.shared.thumbnails.demand(id, Kind::Tiles);
        Lookup::Pending
    }

    /// The settings renditions are made with now.
    #[must_use]
    pub fn rendition_settings(&self) -> RenditionSettings {
        self.shared.renditions.settings()
    }

    /// What the rendition workers counted.
    #[must_use]
    pub fn rendition_status(&self) -> RenditionStatus {
        let renditions = &self.shared.renditions;
        RenditionStatus {
            previews: renditions.previews.load(Ordering::Relaxed),
            pyramids: renditions.pyramids.load(Ordering::Relaxed),
            displays: renditions.displays.load(Ordering::Relaxed),
            failed: renditions.failures.load(Ordering::Relaxed),
            swept: renditions.swept.load(Ordering::Relaxed),
            workers: renditions.workers,
        }
    }

    /// Runs the tile sweep now, as if the time were `now`: the worker runs it once a day. It waits
    /// for the database: for a dedicated thread, never a runtime worker.
    ///
    /// # Errors
    ///
    /// The code of the database error.
    pub fn sweep_tiles(&self, now: SystemTime) -> Result<SweepReport, &'static str> {
        run_sweep(&self.shared, now)
    }
}

fn run_sweep(shared: &Shared, now: SystemTime) -> Result<SweepReport, &'static str> {
    let renditions = &shared.renditions;
    let report = sweep::sweep(
        &shared.database,
        &(shared.directories)(Area::Cache),
        &renditions.access,
        renditions.settings().tiles_keep_days,
        now,
    )
    .map_err(|error| error.code())?;
    renditions
        .swept
        .fetch_add(report.deleted, Ordering::Relaxed);
    Ok(report)
}

/// The periodic work of the first rendition worker, between two renditions: the due access times
/// are written every minute and the tile sweep runs once a day (the first one soon after start, so
/// a station restarted every day still sweeps). A database that does not answer is tried again at
/// the next turn.
pub(crate) fn housekeeping(shared: &Shared) {
    let renditions = &shared.renditions;
    let now = Instant::now();
    lock(&renditions.originals).release_idle(now);
    {
        let mut next = lock(&renditions.next_flush);
        if now < *next {
            return;
        }
        *next = now + FLUSH_INTERVAL;
    }
    let _ = renditions.access.flush(&shared.database, false);
    let due = lock(&renditions.last_sweep)
        .is_none_or(|last| now.duration_since(last) >= sweep::SWEEP_INTERVAL);
    if due && run_sweep(shared, SystemTime::now()).is_ok() {
        *lock(&renditions.last_sweep) = Some(now);
    }
}

fn fail(shared: &Shared, id: &str, kind: Kind, reason: &'static str) {
    shared.renditions.failures.fetch_add(1, Ordering::Relaxed);
    shared.thumbnails.remember_failure(id, kind, reason);
    shared.events.publish(IndexEvent::RenditionFailed {
        id: id.to_owned(),
        kind: kind.name(),
        reason,
    });
}

/// A failure that is not remembered: the next request tries again.
fn fail_once(shared: &Shared, id: &str, kind: Kind, reason: &'static str) {
    shared.renditions.failures.fetch_add(1, Ordering::Relaxed);
    shared.events.publish(IndexEvent::RenditionFailed {
        id: id.to_owned(),
        kind: kind.name(),
        reason,
    });
}

/// Reads and decodes the original of `product`: one original in memory per worker.
fn load(shared: &Shared, product: &IndexedProduct) -> Result<Image, &'static str> {
    const UNREADABLE: &str = "the original cannot be read";
    let original = (shared.directories)(product.area).join(&product.path);
    let file = File::open(&original).map_err(|_| UNREADABLE)?;
    let mut bytes = Vec::new();
    file.take(MAX_ORIGINAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
        return Err(RenditionError::TooLarge.reason());
    }
    // A GIF, a JPEG or a palette, interlaced or 16-bit colour PNG is read through an 8-bit PNG (task 308).
    let bytes =
        crate::normalize::readable(bytes).map_err(|error| RenditionError::from(error).reason())?;
    decode::decode(bytes).map_err(RenditionError::reason)
}

/// The coverage of `product` from the fields stored with its index row.
pub(crate) fn coverage_of(shared: &Shared, product: &IndexedProduct) -> Coverage {
    let fields = swr_storage::metadata::list_blocking(&shared.database, &product.entry.id)
        .unwrap_or_default();
    Coverage::of(&product.entry, &fields)
}

/// The lines of `product` that hold no received data, none when its coverage is not known.
pub(crate) fn row_mask_of(shared: &Shared, product: &IndexedProduct) -> RowMask {
    let coverage = coverage_of(shared, product);
    match (coverage.known, coverage.height) {
        (true, Some(height)) => RowMask::new(height, &coverage.missing_rows()),
        _ => RowMask::none(),
    }
}

/// The image product `id`, when it is one.
fn image_product(shared: &Shared, id: &str) -> Option<IndexedProduct> {
    // A marked view of a public product (task 397) before the index row of an original.
    crate::watermark::resolve(shared, id).filter(|product| product.entry.media == Media::Image)
}

/// Longest side and JPEG quality of the small preview a card shows: about a tenth of the preview's
/// bytes, and sharp enough for a card on a phone.
pub const CARD_SIDE: u32 = 768;
const CARD_QUALITY: u8 = 70;

/// Makes the preview of product `id`: the image reduced so that its longest side is the setting
/// (never enlarged), as a JPEG.
pub(crate) fn make_preview(shared: &Shared, id: &str) {
    let settings = shared.renditions.settings();
    make_reduced(
        shared,
        id,
        Kind::Preview,
        settings.preview_max_side,
        settings.jpeg_quality,
    );
}

/// Makes the small preview of product `id`.
pub(crate) fn make_card_preview(shared: &Shared, id: &str) {
    make_reduced(shared, id, Kind::CardPreview, CARD_SIDE, CARD_QUALITY);
}

fn write_card(cache_dir: &std::path::Path, id: &str, image: Image) {
    let Some(target) = cache::preview_path(cache_dir, id, CARD_SIDE, CARD_QUALITY) else {
        return;
    };
    let (width, height) = thumbnail_size(image.width, image.height, CARD_SIDE);
    let image = if (width, height) == (image.width, image.height) {
        image
    } else {
        downscale::resize(&image, width, height)
    };
    // Best effort: a card that is missing is made when it is asked for.
    if let Ok(jpeg) = encode::preview(&image, CARD_QUALITY) {
        let _ = cache::write(&target, &jpeg);
    }
}

fn make_reduced(shared: &Shared, id: &str, kind: Kind, max_side: u32, quality: u8) {
    let Some(product) = image_product(shared, id) else {
        return;
    };
    let cache_dir = (shared.directories)(Area::Cache);
    let Some(target) = cache::preview_path(&cache_dir, id, max_side, quality) else {
        return;
    };
    if cache::read(&target).is_some() {
        return;
    }
    let image = match load(shared, &product) {
        Ok(image) => image,
        Err(reason) => return fail(shared, id, kind, reason),
    };
    let (width, height) = thumbnail_size(image.width, image.height, max_side);
    let image = if (width, height) == (image.width, image.height) {
        image
    } else {
        downscale::resize(&image, width, height)
    };
    let jpeg = match encode::preview(&image, quality) {
        Ok(jpeg) => jpeg,
        Err(error) => return fail(shared, id, kind, error.reason()),
    };
    if cache::write(&target, &jpeg).is_err() {
        return fail_once(shared, id, kind, "the cache cannot be written");
    }
    // The card's picture comes from the pixels already decoded: no second read of the original.
    if kind == Kind::Preview {
        write_card(&cache_dir, id, image);
    }
    shared.renditions.previews.fetch_add(1, Ordering::Relaxed);
    shared.note(
        id,
        "rendition_created",
        &serde_json::json!({ "kind": "preview", "maxSide": max_side }),
    );
}

/// Makes the display rendition of product `id` (task 090): the pixels of the original mapped to 8
/// bits, reduced to `max_side` on the longer side (`0`: not reduced), as a PNG. Nothing is
/// enhanced: it is the original as a browser can show it.
pub(crate) fn make_display(shared: &Shared, id: &str, max_side: u32) {
    let Some(product) = image_product(shared, id) else {
        return;
    };
    let kind = Kind::Display(max_side);
    let cache_dir = (shared.directories)(Area::Cache);
    let Some(target) = cache::display_path(&cache_dir, id, max_side) else {
        return;
    };
    if cache::read_display(&target).is_some() {
        return;
    }
    let image = match load(shared, &product) {
        Ok(image) => image,
        Err(reason) => return fail(shared, id, kind, reason),
    };
    let image = if max_side == 0 {
        image
    } else {
        let (width, height) = thumbnail_size(image.width, image.height, max_side);
        if (width, height) == (image.width, image.height) {
            image
        } else {
            downscale::resize(&image, width, height)
        }
    };
    let png = match encode::png_channels(&image.pixels, image.width, image.height, image.channels) {
        Ok(png) => png,
        Err(error) => return fail(shared, id, kind, error.reason()),
    };
    drop(image);
    if cache::write(&target, &png).is_err() {
        return fail_once(shared, id, kind, "the cache cannot be written");
    }
    shared.renditions.displays.fetch_add(1, Ordering::Relaxed);
    shared.note(
        id,
        "rendition_created",
        &serde_json::json!({ "kind": "display", "maxSide": max_side }),
    );
}

/// Builds the tile pyramid of product `id`, unless a current one exists or the image is not larger
/// than its preview.
pub(crate) fn make_tiles(shared: &Shared, id: &str, stop: &StopToken) {
    let Some(product) = image_product(shared, id) else {
        return;
    };
    let settings = shared.renditions.settings();
    let cache_dir = (shared.directories)(Area::Cache);
    if pyramid::manifest(&cache_dir, id)
        .is_some_and(|manifest| is_current(&manifest, settings, &product))
    {
        return;
    }
    let image = match load(shared, &product) {
        Ok(image) => image,
        Err(reason) => return fail(shared, id, Kind::Tiles, reason),
    };
    if image.width.max(image.height) <= settings.preview_max_side {
        return fail(shared, id, Kind::Tiles, NOT_LARGER_THAN_PREVIEW);
    }
    match pyramid::write(
        &cache_dir,
        id,
        image,
        settings.tile_size,
        settings.jpeg_quality,
        &product.checksum,
        &|| stop.is_stopped(),
    ) {
        Ok(_) => {
            shared.renditions.pyramids.fetch_add(1, Ordering::Relaxed);
            // The pyramid exists from now: the sweep must know it even if nobody asks again.
            shared.renditions.access.touch(id, SystemTime::now());
            shared.note(
                id,
                "rendition_created",
                &serde_json::json!({ "kind": "tiles" }),
            );
        }
        Err(BuildError::Rendition(error)) => fail(shared, id, Kind::Tiles, error.reason()),
        Err(BuildError::Write(_)) => {
            fail_once(shared, id, Kind::Tiles, "the cache cannot be written");
        }
        Err(BuildError::Cancelled) => {}
    }
}

/// Makes the partial display rendition of product `id` (task 094): the received data of the image
/// as grayscale with alpha, transparent where nothing was received, reduced to `max_side` (`0`:
/// full size). It is named after the coverage it was made from; older ones are deleted.
pub(crate) fn make_display_partial(shared: &Shared, id: &str, max_side: u32) {
    let Some(product) = image_product(shared, id) else {
        return;
    };
    let kind = Kind::PartialDisplay(max_side);
    let coverage = coverage_of(shared, &product);
    let cache_dir = (shared.directories)(Area::Cache);
    let token = coverage.token();
    let Some(target) = cache::partial_display_path(&cache_dir, id, max_side, &token) else {
        return;
    };
    if cache::read_display(&target).is_some() {
        return;
    }
    let image = match load(shared, &product) {
        Ok(image) => image,
        Err(reason) => return fail(shared, id, kind, reason),
    };
    if coverage.height != Some(image.height) || !coverage.is_partial() {
        return fail(
            shared,
            id,
            kind,
            "the coverage does not describe this image",
        );
    }
    let mask = RowMask::new(image.height, &coverage.missing_rows());
    let (width, height) = if max_side == 0 {
        (image.width, image.height)
    } else {
        thumbnail_size(image.width, image.height, max_side)
    };
    let png = match partial::png(&image, &mask, width, height) {
        Ok(png) => png,
        Err(error) => return fail(shared, id, kind, error.reason()),
    };
    drop(image);
    if cache::write(&target, &png).is_err() {
        return fail_once(shared, id, kind, "the cache cannot be written");
    }
    let _ = cache::remove_stale_partial_displays(&cache_dir, id, &token);
    shared.renditions.displays.fetch_add(1, Ordering::Relaxed);
    shared.note(
        id,
        "rendition_created",
        &serde_json::json!({ "kind": "display", "maxSide": max_side, "partial": true }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_worker_up_to_one_gibibyte_of_memory_and_two_above() {
        assert_eq!(worker_count(None), 1);
        assert_eq!(worker_count(Some(906 << 20)), 1, "a Raspberry Pi 3");
        assert_eq!(worker_count(Some(1 << 30)), 1);
        assert_eq!(worker_count(Some((1 << 30) + 1)), 2);
        assert_eq!(worker_count(Some(8 << 30)), 2);
    }

    fn product(checksum: &str, received: Option<&str>) -> IndexedProduct {
        IndexedProduct {
            entry: swr_storage::index::IndexEntry {
                id: "a".repeat(32),
                satellite: None,
                channel: None,
                region: None,
                product_type: "image".to_owned(),
                format: Some("png".to_owned()),
                status: swr_storage::index::ReceptionStatus::Complete,
                media: Media::Image,
                product_time: SystemTime::UNIX_EPOCH,
                time_from_reception: false,
                width: Some(1),
                height: Some(1),
                bit_depth: Some(8),
                reception: None,
                indexed_at: SystemTime::UNIX_EPOCH,
                rule: None,
                title: None,
            },
            area: Area::Products,
            path: "a/b.png".to_owned(),
            size: 1,
            checksum: checksum.to_owned(),
            plugin: "p".to_owned(),
            received_checksum: received.map(str::to_owned),
            reception_satellite: None,
            parent_id: None,
        }
    }

    #[test]
    fn a_manifest_of_other_settings_or_another_original_is_not_current() {
        let settings = RenditionSettings::default();
        let manifest = Manifest {
            width: 5424,
            height: 5424,
            tile_size: 512,
            levels: 5,
            quality: 85,
            alpha: false,
            source_checksum: "aa".to_owned(),
        };
        assert!(is_current(&manifest, settings, &product("aa", None)));
        assert!(!is_current(&manifest, settings, &product("bb", None)));
        let other = RenditionSettings {
            tile_size: 256,
            ..settings
        };
        assert!(!is_current(&manifest, other, &product("aa", None)));
        let other = RenditionSettings {
            jpeg_quality: 90,
            ..settings
        };
        assert!(!is_current(&manifest, other, &product("aa", None)));
    }

    #[test]
    fn a_pyramid_made_from_the_received_bytes_stays_current_after_the_compaction() {
        let settings = RenditionSettings::default();
        let manifest = Manifest {
            width: 5424,
            height: 5424,
            tile_size: 512,
            levels: 5,
            quality: 85,
            alpha: false,
            source_checksum: "received".to_owned(),
        };
        // The compacted file has another checksum and the same pixels: the pyramid is kept.
        assert!(is_current(
            &manifest,
            settings,
            &product("compacted", Some("received"))
        ));
        assert!(!is_current(
            &manifest,
            settings,
            &product("compacted", Some("other"))
        ));
    }
}
