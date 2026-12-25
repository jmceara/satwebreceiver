// SPDX-License-Identifier: GPL-3.0-or-later

//! The thumbnail worker (task 089): makes one thumbnail per image product after it is indexed, on a
//! low-priority thread behind a bounded queue, and writes it to the regenerable cache through
//! `swr_storage::cache`. The original is only read. Thumbnails yield first under load: the queue
//! drops what it cannot hold (a dropped one is made when it is first asked for), and nothing in
//! reception, storage or indexing waits for it.
//!
//! The same worker and the same queue make the renditions of task 219 (the preview and the zoom
//! tiles, [`crate::rendition`]): a queued job is a product and a kind. On a machine with more than
//! 1 GiB of memory a second worker thread takes jobs from the same queue; each worker has one
//! original decoded at a time, and a job a worker is doing is not queued again.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use swr_core::StopToken;
use swr_storage::Area;
use swr_storage::cache;
use swr_storage::index::{IndexedProduct, Media};

use crate::IndexEvent;
use crate::manager::Shared;
use crate::thumbnail;

/// Thumbnails and renditions waiting to be made, at most.
pub const QUEUE_CAPACITY: usize = 256;

/// What a queued job makes for its product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The gallery thumbnail (task 089).
    Thumbnail,
    /// The preview (task 219).
    Preview,
    /// The small preview of a card on a phone.
    CardPreview,
    /// The tile pyramid (task 219).
    Tiles,
    /// The display rendition of the image viewer (task 090), at this longest side in pixels (`0`:
    /// the full size).
    Display(u32),
    /// The display rendition of an image some of whose lines were not received (task 094): grayscale
    /// with alpha, transparent where nothing was received, at this longest side (`0`: full size).
    PartialDisplay(u32),
}

impl Kind {
    /// Stable name, for events and the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Thumbnail => "thumbnail",
            Self::Preview | Self::CardPreview => "preview",
            Self::Tiles => "tiles",
            Self::Display(_) | Self::PartialDisplay(_) => "display",
        }
    }
}

type Job = (String, Kind);
/// Products remembered as not thumbnailable, at most (the oldest is forgotten first).
const FAILED_CAPACITY: usize = 1_024;
/// Largest original the worker reads, in octets.
pub const MAX_ORIGINAL_BYTES: u64 = 96 * 1024 * 1024;
/// How long the worker sleeps when the queue is empty.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// The length of the longer side of a thumbnail, read each time one is made (the configuration can
/// change it without a restart).
pub type ThumbnailSize = Arc<dyn Fn() -> u32 + Send + Sync>;

/// What a request for the thumbnail of a product finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThumbnailLookup {
    /// The thumbnail, a PNG, at this size.
    Ready {
        /// The PNG file.
        png: Vec<u8>,
        /// The size setting it was made for.
        size: u32,
    },
    /// Not made yet: it is queued and the request can be repeated.
    Pending,
    /// There will be none: the reason (a stable text).
    Unavailable(&'static str),
}

/// What the worker counted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThumbnailStatus {
    /// Thumbnails written.
    pub made: u64,
    /// Products that could not be thumbnailed.
    pub failed: u64,
    /// Requests the full queue did not take.
    pub dropped: u64,
    /// Thumbnails waiting.
    pub queued: usize,
}

pub(crate) struct Thumbnails {
    queue: Mutex<VecDeque<Job>>,
    /// The jobs the workers are doing now.
    active: Mutex<Vec<Job>>,
    failed: Mutex<VecDeque<(String, Kind, &'static str)>>,
    size: ThumbnailSize,
    made: AtomicU64,
    failures: AtomicU64,
    dropped: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Thumbnails {
    pub(crate) fn new(size: ThumbnailSize) -> Self {
        Self {
            queue: Mutex::new(VecDeque::new()),
            active: Mutex::new(Vec::new()),
            failed: Mutex::new(VecDeque::new()),
            size,
            made: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
        }
    }

    pub(crate) fn size(&self) -> u32 {
        (self.size)().max(1)
    }

    pub(crate) fn status(&self) -> ThumbnailStatus {
        ThumbnailStatus {
            made: self.made.load(Ordering::Relaxed),
            failed: self.failures.load(Ordering::Relaxed),
            dropped: self.dropped.load(Ordering::Relaxed),
            queued: lock(&self.queue).len(),
        }
    }

    /// Queues the job `kind` of `id`; a full queue drops it (counted), and a job that is queued or
    /// being done is not queued twice.
    pub(crate) fn enqueue(&self, id: &str, kind: Kind) {
        let same = |job: &Job| job.0 == id && job.1 == kind;
        let mut queue = lock(&self.queue);
        if queue.iter().any(same) || lock(&self.active).iter().any(same) {
            return;
        }
        if queue.len() >= QUEUE_CAPACITY {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        queue.push_back((id.to_owned(), kind));
    }

    /// Puts the job `kind` of `id` first: somebody is waiting for it, so it does not stand behind
    /// the images that are being prepared by themselves (a back-fill queues hundreds). A full queue
    /// gives up its last job for it.
    pub(crate) fn demand(&self, id: &str, kind: Kind) {
        let same = |job: &Job| job.0 == id && job.1 == kind;
        let mut queue = lock(&self.queue);
        if lock(&self.active).iter().any(same) {
            return;
        }
        if let Some(at) = queue.iter().position(same) {
            queue.remove(at);
        } else if queue.len() >= QUEUE_CAPACITY {
            queue.pop_back();
            self.dropped.fetch_add(1, Ordering::Relaxed);
        }
        queue.push_front((id.to_owned(), kind));
    }

    /// The next job, marked as being done until [`Thumbnails::finish`].
    fn next(&self) -> Option<Job> {
        let mut queue = lock(&self.queue);
        let job = queue.pop_front()?;
        lock(&self.active).push(job.clone());
        Some(job)
    }

    /// Nothing is waiting and no worker is in the middle of a job.
    pub(crate) fn is_idle(&self) -> bool {
        lock(&self.queue).is_empty() && lock(&self.active).is_empty()
    }

    fn finish(&self, job: &Job) {
        lock(&self.active).retain(|active| active != job);
    }

    pub(crate) fn failure_of(&self, id: &str, kind: Kind) -> Option<&'static str> {
        lock(&self.failed)
            .iter()
            .find(|(failed, of, _)| failed == id && *of == kind)
            .map(|(_, _, reason)| *reason)
    }

    /// Forgets the failures remembered for `id` (its row changed, so a job may now succeed).
    pub(crate) fn forget_failures(&self, id: &str) {
        lock(&self.failed).retain(|(known, _, _)| known != id);
    }

    /// Remembers that the job `kind` of `id` cannot be done, so it is not tried at every request.
    pub(crate) fn remember_failure(&self, id: &str, kind: Kind, reason: &'static str) {
        if kind == Kind::Thumbnail {
            self.failures.fetch_add(1, Ordering::Relaxed);
        }
        let mut failed = lock(&self.failed);
        failed.retain(|(known, of, _)| !(known == id && *of == kind));
        if failed.len() >= FAILED_CAPACITY {
            failed.pop_front();
        }
        failed.push_back((id.to_owned(), kind, reason));
    }
}

impl crate::ImageIndex {
    /// The thumbnail of `product`, or the reason there is none yet. A product whose thumbnail is
    /// not in the cache is queued (it is made after the ones already waiting).
    #[must_use]
    pub fn thumbnail(&self, product: &IndexedProduct) -> ThumbnailLookup {
        if product.entry.media != Media::Image {
            return ThumbnailLookup::Unavailable("not an image");
        }
        let thumbnails = &self.shared.thumbnails;
        let size = thumbnails.size();
        let directory = (self.shared.directories)(Area::Cache);
        if let Some(png) = cache::thumbnail_path(&directory, &product.entry.id, size)
            .and_then(|path| cache::read(&path))
        {
            return ThumbnailLookup::Ready { png, size };
        }
        if let Some(reason) = thumbnails.failure_of(&product.entry.id, Kind::Thumbnail) {
            return ThumbnailLookup::Unavailable(reason);
        }
        thumbnails.demand(&product.entry.id, Kind::Thumbnail);
        ThumbnailLookup::Pending
    }

    /// The size setting thumbnails are made at now.
    #[must_use]
    pub fn thumbnail_size(&self) -> u32 {
        self.shared.thumbnails.size()
    }

    /// Whether the thumbnail and rendition workers have nothing queued and nothing in hand: what
    /// they write is complete, so a test can touch the cache without racing them.
    #[must_use]
    pub fn renditions_idle(&self) -> bool {
        self.shared.thumbnails.is_idle()
    }

    /// What the thumbnail worker counted.
    #[must_use]
    pub fn thumbnail_status(&self) -> ThumbnailStatus {
        self.shared.thumbnails.status()
    }
}

/// A thumbnail and rendition worker: one job at a time until `stop`. The `housekeeper` (the first
/// worker) also writes the tile access times and runs the daily tile sweep between two jobs.
pub(crate) fn run(shared: &Shared, stop: &StopToken, housekeeper: bool) {
    loop {
        if housekeeper {
            crate::rendition::housekeeping(shared);
        }
        if let Some(job) = shared.thumbnails.next() {
            match job.1 {
                Kind::Thumbnail => make_one(shared, &job.0),
                Kind::Preview => crate::rendition::make_preview(shared, &job.0),
                Kind::CardPreview => crate::rendition::make_card_preview(shared, &job.0),
                Kind::Tiles => crate::rendition::make_tiles(shared, &job.0, stop),
                Kind::Display(side) => crate::rendition::make_display(shared, &job.0, side),
                Kind::PartialDisplay(side) => {
                    crate::rendition::make_display_partial(shared, &job.0, side);
                }
            }
            shared.thumbnails.finish(&job);
        } else if stop.wait_timeout(POLL_INTERVAL) {
            return;
        }
        if stop.is_stopped() {
            return;
        }
    }
}

fn fail(shared: &Shared, id: &str, reason: &'static str) {
    shared
        .thumbnails
        .remember_failure(id, Kind::Thumbnail, reason);
    shared.events.publish(IndexEvent::ThumbnailFailed {
        id: id.to_owned(),
        reason,
    });
}

fn make_one(shared: &Shared, id: &str) {
    let Some(product) = crate::watermark::resolve(shared, id) else {
        return;
    };
    if product.entry.media != Media::Image {
        return;
    }
    let size = shared.thumbnails.size();
    let cache_dir = (shared.directories)(Area::Cache);
    let Some(target) = cache::thumbnail_path(&cache_dir, id, size) else {
        return;
    };
    if cache::read(&target).is_some() {
        return;
    }
    let original = (shared.directories)(product.area).join(&product.path);
    let Ok(file) = File::open(&original) else {
        fail(shared, id, "the original cannot be read");
        return;
    };
    let mut bytes = Vec::new();
    if file
        .take(MAX_ORIGINAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
    {
        fail(shared, id, "the original cannot be read");
        return;
    }
    if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
        fail(shared, id, thumbnail::ThumbnailError::TooLarge.reason());
        return;
    }
    // Lines that were never received add nothing to the thumbnail and are transparent in it.
    let mask = crate::rendition::row_mask_of(shared, &product);
    // A compacted original (task 223) is WebP: the thumbnailer reads PNG, so it gets the same
    // picture as an 8-bit PNG made in memory.
    if crate::compaction::is_webp(&bytes) {
        match crate::compaction::display_png(&bytes) {
            Ok(png) => bytes = png,
            Err(error) => {
                fail(
                    shared,
                    id,
                    crate::rendition::RenditionError::from(error).reason(),
                );
                return;
            }
        }
    }
    // A GIF graphic (NWS, EMWIN) is read as its first frame, as an RGBA PNG made in memory.
    if crate::gif_source::is_gif(&bytes) {
        match crate::gif_source::first_frame_png(&bytes) {
            Ok(png) => bytes = png,
            Err(error) => {
                fail(shared, id, error.reason());
                return;
            }
        }
    }
    // A JPEG (EMWIN graphics) is decoded to an 8-bit PNG in memory.
    if crate::normalize::is_jpeg(&bytes) {
        match crate::normalize::jpeg_to_png(std::mem::take(&mut bytes)) {
            Ok(png) => bytes = png,
            Err(error) => {
                fail(shared, id, error.reason());
                return;
            }
        }
    }
    let mut result = thumbnail::make_masked(&bytes, size, &mask);
    // A palette, Adam7 or 16-bit colour PNG is first written as a plain 8-bit one.
    if result == Err(thumbnail::ThumbnailError::Unsupported) {
        result = crate::normalize::png_to_octets(&bytes)
            .and_then(|plain| thumbnail::make_masked(&plain, size, &mask));
    }
    let made = match result {
        Ok(made) => made,
        Err(error) => {
            fail(shared, id, error.reason());
            return;
        }
    };
    drop(bytes);
    if cache::write(&target, &made.png).is_err() {
        // The cache cannot be written: a later request tries again.
        shared.thumbnails.failures.fetch_add(1, Ordering::Relaxed);
        shared.events.publish(IndexEvent::ThumbnailFailed {
            id: id.to_owned(),
            reason: "the cache cannot be written",
        });
        return;
    }
    shared.thumbnails.made.fetch_add(1, Ordering::Relaxed);
    shared.note(
        id,
        "rendition_created",
        &serde_json::json!({ "kind": "thumbnail" }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_for_goes_before_what_was_queued_by_itself() {
        let thumbnails = Thumbnails::new(Arc::new(|| 256));
        for n in 0..QUEUE_CAPACITY {
            thumbnails.enqueue(&format!("{n:032x}"), Kind::Preview);
        }
        let asked = format!("{:032x}", QUEUE_CAPACITY + 1);
        thumbnails.demand(&asked, Kind::Thumbnail);
        thumbnails.demand(&format!("{:032x}", 7), Kind::Preview);
        assert_eq!(thumbnails.status().queued, QUEUE_CAPACITY);
        assert_eq!(thumbnails.next().unwrap().0, format!("{:032x}", 7));
        assert_eq!(thumbnails.next().unwrap(), (asked, Kind::Thumbnail));
    }

    #[test]
    fn the_queue_is_bounded_never_holds_an_identifier_twice_and_counts_what_it_drops() {
        let thumbnails = Thumbnails::new(Arc::new(|| 256));
        for n in 0..QUEUE_CAPACITY + 44 {
            thumbnails.enqueue(&format!("{n:032x}"), Kind::Thumbnail);
        }
        thumbnails.enqueue(&format!("{:032x}", 0), Kind::Thumbnail);
        let status = thumbnails.status();
        assert_eq!((status.queued, status.dropped), (QUEUE_CAPACITY, 44));
        // The oldest comes out first, and the room it leaves takes a dropped one again.
        let first = thumbnails.next().unwrap();
        assert_eq!(first, (format!("{:032x}", 0), Kind::Thumbnail));
        thumbnails.enqueue(&format!("{:032x}", QUEUE_CAPACITY + 1), Kind::Thumbnail);
        assert_eq!(thumbnails.status().queued, QUEUE_CAPACITY);
    }

    #[test]
    fn a_product_is_queued_once_per_kind_and_not_again_while_a_worker_does_it() {
        let thumbnails = Thumbnails::new(Arc::new(|| 256));
        let id = format!("{:032x}", 7);
        for kind in [
            Kind::Thumbnail,
            Kind::Preview,
            Kind::Tiles,
            Kind::Preview,
            Kind::Tiles,
        ] {
            thumbnails.enqueue(&id, kind);
        }
        assert_eq!(thumbnails.status().queued, 3);
        // The thumbnail comes first, then the preview: the order they were asked in.
        let thumbnail = thumbnails.next().unwrap();
        assert_eq!(thumbnail.1, Kind::Thumbnail);
        let preview = thumbnails.next().unwrap();
        assert_eq!(preview.1, Kind::Preview);
        // While a worker makes the preview a second request for it queues nothing.
        thumbnails.enqueue(&id, Kind::Preview);
        assert_eq!(thumbnails.status().queued, 1);
        thumbnails.finish(&preview);
        thumbnails.enqueue(&id, Kind::Preview);
        assert_eq!(thumbnails.status().queued, 2);
        // A failure is remembered for its kind only.
        thumbnails.remember_failure(&id, Kind::Tiles, "no tiles");
        assert_eq!(thumbnails.failure_of(&id, Kind::Tiles), Some("no tiles"));
        assert_eq!(thumbnails.failure_of(&id, Kind::Preview), None);
        assert_eq!(
            thumbnails.status().failed,
            0,
            "the thumbnail counter counts thumbnails"
        );
    }

    #[test]
    fn failures_are_remembered_within_a_bound() {
        let thumbnails = Thumbnails::new(Arc::new(|| 256));
        for n in 0..FAILED_CAPACITY + 5 {
            thumbnails.remember_failure(&format!("{n:032x}"), Kind::Thumbnail, "bad");
        }
        assert_eq!(
            thumbnails.failure_of(&format!("{:032x}", 0), Kind::Thumbnail),
            None,
            "the oldest was forgotten"
        );
        assert_eq!(
            thumbnails.failure_of(&format!("{:032x}", FAILED_CAPACITY + 4), Kind::Thumbnail),
            Some("bad")
        );
    }
}
