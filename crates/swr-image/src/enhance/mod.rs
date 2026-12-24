// SPDX-License-Identifier: GPL-3.0-or-later

//! Image enhancement (task 096): the Image Manager's side of the enhancement framework of
//! `swr-image-proc`. It reads an original, runs an operation chain on it, and either answers a
//! **preview** (the chain on the image reduced to the size of a screen, as an 8-bit picture for the
//! browser) or stores a **derived version** (the chain on the full image at the bit depth it was
//! transmitted with, written to the `derived/` area with its parent and its chain as metadata,
//! [`swr_storage::derived`]). The original is only read and never modified. A chain that ends in a
//! colour operation (task 103) is stored like any other, as an 8-bit RGB or RGBA PNG (task 251); the
//! metadata says the channel count (`enhance.channels`).
//!
//! Work never runs on the reception path or on a runtime worker: jobs go to **one** low-priority
//! thread (`swr-image-enhance`) behind a bounded queue ([`QUEUE_CAPACITY`]); a caller that finds the
//! queue full is told so at once ([`EnhanceError::Busy`]), never kept waiting, and under load the
//! reception and the storage keep their priority because this thread yields to them. One image is
//! worked on at a time, so the memory is that of one decoded original and one result (two bytes
//! per pixel each: 118 MiB for a 5424 x 5424 full disk). The decoded and reduced original of the
//! last preview is kept for [`KEEP`], so moving a slider costs one chain on a small image, not one
//! decoding of the original.

pub mod compose;
pub mod composite;
pub mod png;

use std::collections::VecDeque;
use std::fs::File;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use swr_core::StopToken;
use swr_image_proc::{Chain, ChainError, Histogram, Image, Info, Registry, ValueScale, to_milli};
use swr_storage::Area;
use swr_storage::derived::{self, DerivedError, NewDerived};
use swr_storage::files::{self, FileReference, checksum_of};
use swr_storage::index::{self, IndexEntry, IndexedProduct, Media, Upsert};
use swr_storage::layout;
use swr_storage::metadata::{self, MetadataField};

use crate::IndexEvent;
use crate::calibration::Calibration;
use crate::manager::{Shared, load_record};
use crate::rendition::RenditionError;
use crate::rendition::decode::{decode_samples, decode_samples_any};
use crate::thumbnails::{Kind, MAX_ORIGINAL_BYTES};

/// The product type of an enhanced derived version: the kind a client is told, and the folder.
pub const KIND: &str = "enhanced";
/// What made the derived file: the `plugin` of its reference.
pub const MAKER: &str = "swr-image-proc";
/// Jobs waiting for the worker, at most; one more is refused with [`EnhanceError::Busy`].
pub const QUEUE_CAPACITY: usize = 8;
/// Smallest and largest side a preview can have, in pixels.
pub const PREVIEW_SIDES: (u32, u32) = (64, 2_048);
/// How long the reduced original of the last preview stays in memory.
pub const KEEP: Duration = Duration::from_secs(120);
/// Longest a preview request waits for the worker.
const PREVIEW_WAIT: Duration = Duration::from_secs(60);
/// Longest a request to store a version waits for the worker.
const SAVE_WAIT: Duration = Duration::from_secs(600);
/// How often the worker looks at its queue and its stop request.
const POLL: Duration = Duration::from_millis(250);
/// The keys of the metadata of a derived version.
const FIELD_PREFIX: &str = "enhance.";

/// Why an enhancement was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnhanceError {
    /// The product is not an image.
    NotAnImage,
    /// The original cannot be used: the reason (a stable text).
    Unavailable(&'static str),
    /// The chain is not valid, or a step could not be applied.
    Chain(ChainError),
    /// The worker has its queue full; try again in a moment.
    Busy,
    /// The worker did not answer in time; the work is dropped if it has not begun.
    TimedOut,
    /// The index is stopped.
    Stopped,
    /// The original already has as many derived versions as can be listed.
    TooManyVersions,
    /// The derived file could not be stored: the reason (a stable text).
    NotStored(&'static str),
    /// The derived version does not belong to the product.
    NoSuchVersion,
}

/// A picture of the result of a chain for the browser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnhancedPreview {
    /// A PNG of the display values: 8-bit grayscale, or 8-bit RGB or RGBA for the result of a
    /// colour operation.
    pub png: Vec<u8>,
    /// Width of the picture in pixels.
    pub width: u32,
    /// Height of the picture in pixels.
    pub height: u32,
    /// Significant bits of the image the picture shows (the transmitted depth).
    pub bits: u8,
    /// Channels of the picture: 1 grayscale, 3 RGB, 4 RGBA.
    pub channels: u8,
    /// Width of the full image the picture was made from.
    pub source_width: u32,
    /// Height of the full image the picture was made from.
    pub source_height: u32,
    /// Whether the picture was reduced to fit the requested side.
    pub reduced: bool,
}

/// What the legend and the caption of a picture are made of (task 248).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LegendView {
    /// The legend of the colours, when a gradient or a colour map made them.
    pub legend: Option<swr_image_proc::Legend>,
    /// The values a caption can use.
    pub facts: Option<swr_image_proc::Facts>,
}

/// The side of the reduction of the original the legend is read from.
const LEGEND_SIDE: u32 = 256;

/// A derived version that was stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedEnhancement {
    /// The identifier of the version (the identifier of its file reference).
    pub id: String,
    /// `false` when the same chain on the same original had been stored before.
    pub created: bool,
    /// The reference of the file.
    pub reference: FileReference,
    /// Width of the image in pixels.
    pub width: u32,
    /// Height of the image in pixels.
    pub height: u32,
    /// Significant bits of the image (8 for a colour image).
    pub bits: u8,
    /// Channels of the image: 1 grayscale, 3 RGB, 4 RGBA.
    pub channels: u8,
    /// The short digest of the canonical chain that is part of the file name.
    pub digest: String,
}

/// The rule of automatic enhanced products (task 249) a version is made by: its identifier (the
/// product line of the index) and the product kind of its outputs (`enhanced`, `false-colour`,
/// `composite`), both written in the metadata (`enhance.rule`, `enhance.rule_kind`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleTag {
    /// The identifier of the rule.
    pub id: String,
    /// The product kind of its outputs.
    pub kind: String,
}

/// The operations a chain applied **after the combination** of several sources may have (task 273:
/// what the operator adds to a composition or a composite; the rules of task 249 use the same two):
/// the map overlay and the legend and caption band. Both accept a colour image and leave its pixels
/// where they are.
pub const POST_OPERATIONS: [&str; 2] = ["overlay", "annotate"];

/// Why a chain applied after the combination is refused (task 273).
#[derive(Clone, Debug, PartialEq)]
pub enum PostError {
    /// The chain is not valid (the step and the reason, as for any chain).
    Chain(ChainError),
    /// The step is valid but is not one of [`POST_OPERATIONS`].
    NotAllowed {
        /// The place of the step in the chain.
        step: usize,
    },
}

/// Reads the chain applied after the combination of several sources (task 273): the steps of
/// [`POST_OPERATIONS`] only; an empty list is no chain (`None`).
///
/// # Errors
///
/// [`PostError`] naming the step.
pub fn post_chain(value: &Value) -> Result<Option<Chain>, PostError> {
    if value.as_array().is_some_and(Vec::is_empty) {
        return Ok(None);
    }
    let chain = Chain::from_json(value, &Registry::standard()).map_err(PostError::Chain)?;
    if let Some(step) = chain
        .steps()
        .iter()
        .position(|step| !POST_OPERATIONS.contains(&step.id()))
    {
        return Err(PostError::NotAllowed { step });
    }
    Ok(Some(chain))
}

/// The size an image of `full` pixels has once reduced to at most `side` pixels on its longer side:
/// the arithmetic of [`Image::reduced`] (never enlarged).
pub(crate) fn reduction_of(full: (u32, u32), side: u32) -> (u32, u32) {
    let longer = full.0.max(full.1);
    if side == 0 || longer <= side {
        return full;
    }
    let scale = |n: u32| -> u32 {
        let value = (u64::from(n) * u64::from(side) + u64::from(longer) / 2) / u64::from(longer);
        u32::try_from(value).unwrap_or(1).max(1)
    };
    (scale(full.0), scale(full.1))
}

/// How a version of several sources is finished and labelled (task 249): `post` is a chain applied
/// to the colour result (the map overlay and the legend band of a rule; it must accept a colour
/// image), and `rule` the rule that makes it. The default is what the screens store: nothing more.
#[derive(Clone, Debug, Default)]
pub struct Output {
    /// Steps applied to the result, with the georeference of the source of its size.
    pub post: Option<Chain>,
    /// The rule that makes the version.
    pub rule: Option<RuleTag>,
    /// How far apart the scan times of the sources may be when the rule accepts the neighbouring scan (task
    /// 446); `None`: the sources are of one scan.
    pub neighbour: Option<Duration>,
}

impl Output {
    /// How far apart the scan times of the sources may be, in seconds.
    pub(crate) fn tolerance_seconds(&self) -> i64 {
        self.neighbour
            .and_then(|d| i64::try_from(d.as_secs()).ok())
            .unwrap_or(swr_image_proc::compose::SCAN_TOLERANCE_SECONDS)
    }

    /// The digest of the version with the post chain in it, so another overlay is another file.
    pub(crate) fn digest(&self, digest: String) -> String {
        match &self.post {
            Some(post) if !post.is_empty() => {
                checksum_of(format!("{digest}|{}", post.canonical()).as_bytes())
                    [..digest.len().min(64)]
                    .to_owned()
            }
            _ => digest,
        }
    }

    /// The recipe as the processing history records it: with the post chain under `post`.
    pub(crate) fn recorded(&self, mut recipe: Value) -> Value {
        if let (Some(post), Some(map)) = (&self.post, recipe.as_object_mut())
            && !post.is_empty()
        {
            map.insert("post".to_owned(), post.to_json());
        }
        recipe
    }

    /// The metadata fields of the rule.
    pub(crate) fn fields(&self) -> Vec<MetadataField> {
        let mut fields = Vec::new();
        if let Some(rule) = &self.rule {
            for (name, value) in [("rule", &rule.id), ("rule_kind", &rule.kind)] {
                fields.push(MetadataField {
                    name: format!("{FIELD_PREFIX}{name}"),
                    value: value.clone(),
                    flags: 0,
                });
            }
        }
        if let Some(post) = self.post.as_ref().filter(|post| !post.is_empty()) {
            fields.push(MetadataField {
                name: format!("{FIELD_PREFIX}post"),
                value: post.to_json().to_string(),
                flags: 0,
            });
        }
        fields
    }

    /// Applies the post chain to `result`, a colour image of the scan of `sources`: the georeference
    /// is that of the first source whose navigation describes an image of this size, the caption facts
    /// those of the first source.
    pub(crate) fn finish(
        &self,
        shared: &Shared,
        result: Image,
        sources: &[&IndexedProduct],
    ) -> Result<Image, EnhanceError> {
        let size = (result.width(), result.height());
        self.finish_within(shared, result, sources, size)
    }

    /// [`finish`](Self::finish) for a picture that may be a **reduction** of a result of `full` pixels
    /// (a preview, task 273): the georeference is that of the first source whose navigation describes
    /// an image of `full` pixels, attached only when `result` has the size `full` reduces to (the
    /// georeference speaks of the full-size pixels and an operation scales them). A picture of another
    /// size (a finish chain of the recipe cropped it) has none, as the stored version would not.
    pub(crate) fn finish_within(
        &self,
        shared: &Shared,
        result: Image,
        sources: &[&IndexedProduct],
        full: (u32, u32),
    ) -> Result<Image, EnhanceError> {
        let Some(post) = self.post.as_ref().filter(|post| !post.is_empty()) else {
            return Ok(result);
        };
        let size = (result.width(), result.height());
        let georeference = if reduction_of(full, size.0.max(size.1)) == size {
            sources
                .iter()
                .find_map(|product| georeference_of(shared, product, full))
        } else {
            None
        };
        let facts = sources
            .first()
            .map(|product| Arc::new(caption_facts(product)));
        let image = result.with_georeference(georeference).with_facts(facts);
        post.apply_until(image, &|| shared.enhancer.stopped.load(Ordering::Acquire))
            .map_err(|error| match error {
                ChainError::Cancelled => EnhanceError::Stopped,
                error => EnhanceError::Chain(error),
            })
    }
}

/// A stored derived version with what its metadata says about how it was made.
#[derive(Clone, Debug, PartialEq)]
pub struct Enhancement {
    /// The identifier of the version.
    pub id: String,
    /// The reference of the file.
    pub reference: FileReference,
    /// Width of the image, from the metadata.
    pub width: Option<u32>,
    /// Height of the image, from the metadata.
    pub height: Option<u32>,
    /// Significant bits of the image, from the metadata.
    pub bits: Option<u8>,
    /// Channels of the image (1 grayscale, 3 RGB, 4 RGBA), from the metadata; a version stored
    /// before colour versions existed has no such field and is grayscale (1).
    pub channels: u8,
    /// The chain, rebuilt from the metadata (`None` when the metadata is missing).
    pub chain: Option<Value>,
    /// The digest of the canonical chain.
    pub digest: Option<String>,
}

/// What the enhancement worker counted since it started.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EnhanceStatus {
    /// Previews made.
    pub previews: u64,
    /// Derived versions stored (the same version found again is not counted).
    pub saved: u64,
    /// Jobs that ended in an error.
    pub failed: u64,
    /// Requests refused because the queue was full.
    pub refused: u64,
    /// Jobs waiting.
    pub queued: usize,
}

type Job = Box<dyn FnOnce(&Shared, &mut Working) + Send>;

/// The queue and the counters of the worker.
#[derive(Default)]
pub(crate) struct Enhancer {
    queue: Mutex<VecDeque<Job>>,
    wake: Condvar,
    stopped: AtomicBool,
    previews: AtomicU64,
    saved: AtomicU64,
    failed: AtomicU64,
    refused: AtomicU64,
    /// The folder of the imported two-dimensional tables (task 105), once the API has said where it is.
    tables: Mutex<Option<std::path::PathBuf>>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Enhancer {
    /// Ends the worker's wait and drops the jobs that did not begin, so their callers are told the
    /// index stopped.
    pub(crate) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        lock(&self.queue).clear();
        self.wake.notify_all();
    }

    fn status(&self) -> EnhanceStatus {
        EnhanceStatus {
            previews: self.previews.load(Ordering::Relaxed),
            saved: self.saved.load(Ordering::Relaxed),
            failed: self.failed.load(Ordering::Relaxed),
            refused: self.refused.load(Ordering::Relaxed),
            queued: lock(&self.queue).len(),
        }
    }

    /// Puts `work` in the queue and waits for its answer up to `wait`.
    fn submit<T: Send + 'static>(
        &self,
        wait: Duration,
        work: impl FnOnce(&Shared, &mut Working) -> Result<T, EnhanceError> + Send + 'static,
    ) -> Result<T, EnhanceError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        let abandoned = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&abandoned);
        let job: Job = Box::new(move |shared, working| {
            if flag.load(Ordering::Acquire) {
                return;
            }
            let _ = sender.send(work(shared, working));
        });
        {
            let mut queue = lock(&self.queue);
            if self.stopped.load(Ordering::Acquire) {
                return Err(EnhanceError::Stopped);
            }
            if queue.len() >= QUEUE_CAPACITY {
                self.refused.fetch_add(1, Ordering::Relaxed);
                return Err(EnhanceError::Busy);
            }
            queue.push_back(job);
        }
        self.wake.notify_one();
        match receiver.recv_timeout(wait) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                abandoned.store(true, Ordering::Release);
                Err(EnhanceError::TimedOut)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(EnhanceError::Stopped),
        }
    }

    /// A job that does nothing, for the tests of the queue.
    #[cfg(test)]
    pub(crate) fn submit_for_test(&self, wait: Duration) -> Result<(), EnhanceError> {
        self.submit(wait, |_, _| Ok(()))
    }

    /// A job that tells `started` when the worker has taken it and keeps the worker busy until
    /// `release` is sent to (or dropped), for the tests of the queue.
    #[cfg(test)]
    pub(crate) fn submit_hold_for_test(
        &self,
        wait: Duration,
        started: mpsc::Sender<()>,
        release: mpsc::Receiver<()>,
    ) -> Result<(), EnhanceError> {
        self.submit(wait, move |_, _| {
            let _ = started.send(());
            let _ = release.recv_timeout(Duration::from_secs(30));
            Ok(())
        })
    }

    fn next(&self) -> Option<Job> {
        let mut queue = lock(&self.queue);
        if queue.is_empty() && !self.stopped.load(Ordering::Acquire) {
            queue = self
                .wake
                .wait_timeout(queue, POLL)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        queue.pop_front()
    }
}

/// What the worker keeps between jobs: the decoded original of the last preview, reduced.
#[derive(Default)]
pub(crate) struct Working {
    source: Option<Source>,
    /// The reduced sources of the last composition preview (task 104).
    composed: compose::Planes,
}

struct Source {
    id: String,
    checksum: String,
    side: u32,
    image: Image,
    full: (u32, u32),
    last: Instant,
}

impl Working {
    fn release_idle(&mut self, now: Instant) {
        if self
            .source
            .as_ref()
            .is_some_and(|s| now.duration_since(s.last) >= KEEP)
        {
            self.source = None;
        }
        self.composed.release_idle(now);
    }

    /// The original of `product` reduced to `side`, from memory or read and decoded now.
    fn source_for(
        &mut self,
        shared: &Shared,
        product: &IndexedProduct,
        side: u32,
    ) -> Result<&Source, EnhanceError> {
        let current = self.source.as_ref().is_some_and(|s| {
            s.id == product.entry.id && s.checksum == product.checksum && s.side == side
        });
        if !current {
            // The previous one is released before the next is decoded: one original at a time.
            self.source = None;
            let full = load_original(shared, product)?;
            let source = Source {
                id: product.entry.id.clone(),
                checksum: product.checksum.clone(),
                side,
                full: (full.width(), full.height()),
                image: full.reduced(side),
                last: Instant::now(),
            };
            self.source = Some(source);
        }
        let source = self.source.as_mut().ok_or(EnhanceError::Stopped)?;
        source.last = Instant::now();
        Ok(source)
    }
}

pub(crate) fn run(shared: &Shared, stop: &StopToken) {
    let mut working = Working::default();
    loop {
        if let Some(job) = shared.enhancer.next() {
            job(shared, &mut working);
        }
        working.release_idle(Instant::now());
        if stop.is_stopped() || shared.enhancer.stopped.load(Ordering::Acquire) {
            return;
        }
    }
}

fn unavailable(error: RenditionError) -> EnhanceError {
    EnhanceError::Unavailable(error.reason())
}

/// Reads the file at `path`, at most [`MAX_ORIGINAL_BYTES`].
fn read_bytes(path: &std::path::Path) -> Result<Vec<u8>, EnhanceError> {
    const UNREADABLE: EnhanceError = EnhanceError::Unavailable("the original cannot be read");
    let file = File::open(path).map_err(|_| UNREADABLE)?;
    let mut bytes = Vec::new();
    file.take(MAX_ORIGINAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
        return Err(unavailable(RenditionError::TooLarge));
    }
    Ok(bytes)
}

/// Decodes `bytes` at their own bit depth. A colour PNG is read only when `colour` is set (the
/// picture of a stored colour version): the chain starts from a grayscale image.
fn image_of(bytes: Vec<u8>, colour: bool) -> Result<Image, EnhanceError> {
    let samples = if colour {
        decode_samples_any(bytes)
    } else {
        decode_samples(bytes)
    }
    .map_err(|error| match error {
        RenditionError::Unsupported if !colour => EnhanceError::Unavailable(
            "the image is not a grayscale PNG: an enhancement starts from a grayscale image",
        ),
        other => unavailable(other),
    })?;
    let made = if samples.channels > 1 {
        Image::new_color(
            samples.width,
            samples.height,
            samples.channels,
            samples.samples,
        )
    } else {
        Image::new(samples.width, samples.height, samples.bits, samples.samples)
    };
    made.map_err(|_| EnhanceError::Unavailable("the original is over the size limits"))
}

/// Reads the file at `path` (at most [`MAX_ORIGINAL_BYTES`]) and decodes it at its own bit depth.
/// A colour PNG is read only when `colour` is set (the picture of a stored colour version): the
/// chain starts from a grayscale image.
fn load_file(path: &std::path::Path, colour: bool) -> Result<Image, EnhanceError> {
    image_of(read_bytes(path)?, colour)
}

/// The scale of the counts of `product` (task 244), from the image data function of its record:
/// `None` when it has none, when the function cannot be used, or when its bit depth is not the one
/// of the decoded image (the counts would not be the transmitted ones). An operation defined in
/// physical units then says the image has no physical value, never invents one.
fn scale_of(shared: &Shared, product: &IndexedProduct, bits: u8) -> Option<Arc<ValueScale>> {
    let file = (shared.directories)(product.area).join(&product.path);
    let (record, _) = load_record(&file);
    let calibration = Calibration::from_record(record.as_ref()?).ok().flatten()?;
    if calibration.bits() != bits {
        return None;
    }
    let milli = calibration
        .table()
        .into_iter()
        .map(|value| value.and_then(to_milli))
        .collect();
    Some(Arc::new(ValueScale::new(calibration.unit(), milli)))
}

fn load_original(shared: &Shared, product: &IndexedProduct) -> Result<Image, EnhanceError> {
    if product.entry.media != Media::Image {
        return Err(EnhanceError::NotAnImage);
    }
    let image = load_file(
        &(shared.directories)(product.area).join(&product.path),
        false,
    )?;
    let scale = scale_of(shared, product, image.bits());
    let fill = fill_of(shared, product);
    let georeference = georeference_of(shared, product, (image.width(), image.height()));
    Ok(image
        .with_scale(scale)
        .with_fill(fill)
        .with_georeference(georeference)
        .with_facts(Some(Arc::new(caption_facts(product)))))
}

/// The values a caption can use (task 248), from the index row of `product`: the satellite, the
/// product type, the channel, the region and the time in UTC to the minute. The recipe and the
/// station name are not known to the index and are left out (a caption field with no value is empty).
fn caption_facts(product: &IndexedProduct) -> swr_image_proc::Facts {
    let entry = &product.entry;
    let stamp = swr_storage::layout::utc_timestamp(entry.product_time);
    let time = stamp
        .get(..16)
        .map(|minute| format!("{} UTC", minute.replace('T', " ")))
        .unwrap_or_default();
    swr_image_proc::Facts::new([
        (
            "satellite".to_owned(),
            entry.satellite.clone().unwrap_or_default(),
        ),
        ("product".to_owned(), entry.product_type.clone()),
        (
            "channel".to_owned(),
            entry.channel.clone().unwrap_or_default(),
        ),
        (
            "region".to_owned(),
            entry.region.clone().unwrap_or_default(),
        ),
        ("time".to_owned(), time),
    ])
}

/// The native navigation of `product` (task 245) as the georeference of its image (task 246), when its
/// record has one **and** it is the navigation of an image of this size (a record that says another size
/// does not describe these pixels).
fn georeference_of(
    shared: &Shared,
    product: &IndexedProduct,
    size: (u32, u32),
) -> Option<Arc<dyn swr_image_proc::Georeference>> {
    let file = (shared.directories)(product.area).join(&product.path);
    let (record, _) = load_record(&file);
    match crate::navigation::Navigation::from_record(record.as_ref()?) {
        crate::navigation::NavigationLookup::Georeferenced(navigation)
            if navigation.size() == size =>
        {
            Some(Arc::new(navigation))
        }
        _ => None,
    }
}

/// The count that stands for "no data" in `product` when it is an incomplete image whose lines
/// that were never received are known (task 099): the `image.fill_value` of its metadata. `None` for
/// a complete image or one whose coverage is not known, so every sample of those counts.
fn fill_of(shared: &Shared, product: &IndexedProduct) -> Option<u16> {
    if !crate::rendition::row_mask_of(shared, product).any() {
        return None;
    }
    let fields = metadata::list_blocking(&shared.database, &product.entry.id).ok()?;
    fields
        .iter()
        .find(|f| f.name == "image.fill_value")?
        .value
        .trim()
        .parse()
        .ok()
}

fn preview_of(source: &Source, chain: &Chain) -> Result<EnhancedPreview, EnhanceError> {
    let result = if chain.is_empty() {
        source.image.clone()
    } else {
        chain
            .apply(source.image.clone())
            .map_err(EnhanceError::Chain)?
    };
    picture(
        &result,
        source.full,
        source.image.width() != source.full.0 || source.image.height() != source.full.1,
    )
}

fn picture(
    image: &Image,
    full: (u32, u32),
    reduced: bool,
) -> Result<EnhancedPreview, EnhanceError> {
    let png = if image.is_color() {
        png::encode(image, None)
    } else {
        crate::rendition::encode::png(&image.display_samples(), image.width(), image.height())
            .map_err(|_| EnhanceError::NotStored("the picture could not be encoded"))?
    };
    Ok(EnhancedPreview {
        png,
        width: image.width(),
        height: image.height(),
        bits: image.bits(),
        channels: image.channels(),
        source_width: full.0,
        source_height: full.1,
        reduced,
    })
}

/// The short digest of a chain that names its derived file.
#[must_use]
pub fn chain_digest(chain: &Chain) -> String {
    checksum_of(chain.canonical().as_bytes())[..8].to_owned()
}

/// The name of the derived file of `chain` made from the file at `path`.
fn derived_name(path: &str, digest: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}_enh-{digest}.png")
}

impl crate::ImageIndex {
    /// The operations the build knows, with their parameters.
    #[must_use]
    pub fn enhancement_operations() -> Vec<Info> {
        Registry::standard().infos()
    }

    /// Reads a chain from JSON and checks it against the operations of the build.
    ///
    /// # Errors
    ///
    /// [`ChainError`].
    pub fn enhancement_chain(value: &Value) -> Result<Chain, ChainError> {
        Chain::from_json(value, &Registry::standard())
    }

    /// What the enhancement worker counted.
    #[must_use]
    pub fn enhance_status(&self) -> EnhanceStatus {
        self.shared.enhancer.status()
    }

    /// The picture of the result of `chain` on the original of `product`, reduced to at most
    /// `max_side` pixels (a side between [`PREVIEW_SIDES`]). The chain runs on the **reduced**
    /// image, so the cost is that of a small image; the geometry of its steps is in fractions of the
    /// image, so it shows the area the stored version will have. An empty chain shows the original.
    /// Blocks until the worker has answered: meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhance_preview(
        &self,
        product: &IndexedProduct,
        chain: &Chain,
        max_side: u32,
    ) -> Result<EnhancedPreview, EnhanceError> {
        let side = max_side.clamp(PREVIEW_SIDES.0, PREVIEW_SIDES.1);
        let (product, chain) = (product.clone(), chain.clone());
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(PREVIEW_WAIT, move |shared, working| {
            let source = working.source_for(shared, &product, side)?;
            preview_of(source, &chain)
        });
        match &result {
            Ok(_) => enhancer.previews.fetch_add(1, Ordering::Relaxed),
            Err(EnhanceError::Busy | EnhanceError::Stopped) => 0,
            Err(_) => enhancer.failed.fetch_add(1, Ordering::Relaxed),
        };
        result
    }

    /// The legend and the caption facts of the result of `chain` on `product` (task 248): what the
    /// colours of the picture mean and the values a caption can use. The chain (without its
    /// `annotate` steps, which only add the band) runs on a small reduction of the original, so the
    /// legend is the one of the gradient or colour map the chain ends in, never a copy of it. The
    /// legend is `None` for a chain that makes no gradient or colour map picture.
    /// Blocks until the worker has answered.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhance_legend(
        &self,
        product: &IndexedProduct,
        chain: &Value,
    ) -> Result<LegendView, EnhanceError> {
        let steps: Vec<Value> = chain
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter(|step| step.get("id").and_then(Value::as_str) != Some("annotate"))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let chain = Chain::from_json(&Value::Array(steps), &Registry::standard())
            .map_err(EnhanceError::Chain)?;
        let product = product.clone();
        self.shared
            .enhancer
            .submit(PREVIEW_WAIT, move |shared, working| {
                let source = working.source_for(shared, &product, LEGEND_SIDE)?;
                let image = if chain.is_empty() {
                    source.image.clone()
                } else {
                    chain
                        .apply(source.image.clone())
                        .map_err(EnhanceError::Chain)?
                };
                Ok(LegendView {
                    legend: image.legend().map(|l| (**l).clone()),
                    facts: image.facts().map(|f| (**f).clone()),
                })
            })
    }

    /// The histogram of the result of `chain` on `product`, made on the original reduced to at most
    /// `max_side` pixels (as for [`enhance_preview`](Self::enhance_preview)); an empty chain gives
    /// the histogram of the image itself. The samples that stand for lines never received are left
    /// out ([`Histogram::excluded`]). Blocks until the worker has answered.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhance_histogram(
        &self,
        product: &IndexedProduct,
        chain: &Chain,
        max_side: u32,
    ) -> Result<Histogram, EnhanceError> {
        let side = max_side.clamp(PREVIEW_SIDES.0, PREVIEW_SIDES.1);
        let (product, chain) = (product.clone(), chain.clone());
        self.shared
            .enhancer
            .submit(PREVIEW_WAIT, move |shared, working| {
                let source = working.source_for(shared, &product, side)?;
                let result = if chain.is_empty() {
                    Histogram::of(&source.image)
                } else {
                    let image = chain
                        .apply(source.image.clone())
                        .map_err(EnhanceError::Chain)?;
                    Histogram::of(&image)
                };
                Ok(result)
            })
    }

    /// Runs `chain` on the full original of `product` and stores the result as a derived version
    /// (kind [`KIND`]) with its parent and chain as metadata, a `derived_created` entry in the
    /// history of the original, and a name made of the original's and the digest of the chain: the
    /// same chain on the same original is the same version and is not stored twice. The result of a
    /// colour operation is stored as an 8-bit RGB or RGBA PNG, in the same way as a grayscale one.
    /// Blocks until the worker has finished: meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhance_save(
        &self,
        product: &IndexedProduct,
        chain: &Chain,
    ) -> Result<SavedEnhancement, EnhanceError> {
        self.enhance_save_as(product, chain, None)
    }

    /// [`enhance_save`](Self::enhance_save) for a rule of automatic enhanced products (task 249):
    /// the version is listed with the rule (its own product line) and its metadata names the rule and
    /// the product kind.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhance_save_as(
        &self,
        product: &IndexedProduct,
        chain: &Chain,
        rule: Option<&RuleTag>,
    ) -> Result<SavedEnhancement, EnhanceError> {
        if chain.is_empty() {
            return Err(EnhanceError::Chain(ChainError::Empty));
        }
        let (product, chain) = (product.clone(), chain.clone());
        let output = Output {
            post: None,
            rule: rule.cloned(),
            neighbour: None,
        };
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(SAVE_WAIT, move |shared, working| {
            // The reduced original of a preview is not the original: free its memory first.
            working.source = None;
            save(shared, &product, &chain, &output)
        });
        match &result {
            Ok(saved) => {
                if saved.created {
                    enhancer.saved.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(EnhanceError::Busy | EnhanceError::Stopped) => {}
            Err(_) => {
                enhancer.failed.fetch_add(1, Ordering::Relaxed);
            }
        }
        result
    }

    /// The picture of a stored derived version, reduced to at most `max_side` pixels (`0`: full
    /// size), for the browser. Blocks until the worker has answered.
    ///
    /// # Errors
    ///
    /// [`EnhanceError`].
    pub fn enhancement_picture(
        &self,
        reference: &FileReference,
        max_side: u32,
    ) -> Result<EnhancedPreview, EnhanceError> {
        let path = (self.shared.directories)(reference.area).join(&reference.path);
        let enhancer = &self.shared.enhancer;
        enhancer.submit(PREVIEW_WAIT, move |_, working| {
            working.source = None;
            let full = load_file(&path, true)?;
            let size = (full.width(), full.height());
            let image = if max_side == 0 {
                full
            } else {
                full.reduced(max_side)
            };
            let reduced = (image.width(), image.height()) != size;
            picture(&image, size, reduced)
        })
    }

    /// Describes the stored derived file `reference` (identifier `id`): what its metadata says about
    /// how it was made. Reads the database: meant for a thread that may block.
    #[must_use]
    pub fn describe_enhancement(&self, id: &str, reference: &FileReference) -> Enhancement {
        let fields = metadata::list_blocking(&self.shared.database, id).unwrap_or_default();
        let get = |name: &str| {
            fields
                .iter()
                .find(|f| f.name.strip_prefix(FIELD_PREFIX) == Some(name))
                .map(|f| f.value.as_str())
        };
        let count: usize = get("step_count").and_then(|v| v.parse().ok()).unwrap_or(0);
        let steps: Vec<Value> = (1..=count)
            .filter_map(|n| get(&format!("step.{n}")).and_then(|v| serde_json::from_str(v).ok()))
            .collect();
        let chain = (count > 0 && steps.len() == count).then_some(Value::Array(steps));
        Enhancement {
            id: id.to_owned(),
            reference: reference.clone(),
            width: get("width").and_then(|v| v.parse().ok()),
            height: get("height").and_then(|v| v.parse().ok()),
            bits: get("bit_depth").and_then(|v| v.parse().ok()),
            channels: get("channels")
                .and_then(|v| v.parse().ok())
                .filter(|channels| matches!(channels, 1 | 3 | 4))
                .unwrap_or(1),
            chain,
            digest: get("chain_digest").map(str::to_owned),
        }
    }

    /// Whether `id` is a derived version of the original `product_id`. Reads the database.
    #[must_use]
    pub fn is_enhancement_of(&self, id: &str, product_id: &str) -> bool {
        derived::is_derived_of_blocking(&self.shared.database, id, product_id).unwrap_or(false)
    }
}

fn save(
    shared: &Shared,
    product: &IndexedProduct,
    chain: &Chain,
    output: &Output,
) -> Result<SavedEnhancement, EnhanceError> {
    let parent = files::find_blocking(&shared.database, product.area, &product.path)
        .map_err(|_| EnhanceError::NotStored("the database does not answer"))?
        .ok_or(EnhanceError::Unavailable(
            "the original has no stored reference",
        ))?;
    let original = load_original(shared, product)?;
    // A stop of the index ends a long filter inside its step, not after it.
    let result = chain
        .apply_until(original, &|| {
            shared.enhancer.stopped.load(Ordering::Acquire)
        })
        .map_err(|error| match error {
            swr_image_proc::ChainError::Cancelled => EnhanceError::Stopped,
            error => EnhanceError::Chain(error),
        })?;
    let digest = chain_digest(chain);
    let chain_json = chain.to_json();
    let text = serde_json::to_string(&chain_json).unwrap_or_default();
    let bytes = png::encode(&result, Some(&text));
    let name = derived_name(&product.path, &digest);
    let now = SystemTime::now();
    let stored = derived::store_blocking(
        &shared.database,
        &(shared.directories)(Area::Derived),
        &NewDerived {
            parent_id: &product.entry.id,
            parent: &parent,
            kind: KIND,
            maker: MAKER,
            name: &name,
            bytes: &bytes,
            now,
        },
    )
    .map_err(|error| match error {
        DerivedError::TooMany => EnhanceError::TooManyVersions,
        DerivedError::Database(_) => EnhanceError::NotStored("the database does not answer"),
        DerivedError::Io(_) => EnhanceError::NotStored("the file could not be written"),
        DerivedError::NameTaken => EnhanceError::NotStored("no free name for the file"),
    })?;
    let mut fields = fields_of(product, chain, &result, &digest, now);
    fields.extend(output.fields());
    derived::set_metadata_blocking(&shared.database, &stored.id, &fields)
        .map_err(|_| EnhanceError::NotStored("the metadata could not be stored"))?;
    let rule = output.rule.as_ref().map(|rule| rule.id.as_str());
    index_version(shared, product, &stored.id, &result, &parent, rule, now)?;
    crate::processing::record_chain(shared, product, chain, &stored.id, now)?;
    if stored.created {
        let operations: Vec<&str> = chain.steps().iter().map(swr_image_proc::Step::id).collect();
        let detail = json!({
            "version": stored.id,
            "kind": KIND,
            "digest": digest,
            "operations": operations,
        });
        let _ = shared
            .history
            .append(&product.entry.id, now, "derived_created", &detail);
        let own = json!({
            "parent": product.entry.id,
            "digest": digest,
            "operations": operations,
        });
        let _ = shared
            .history
            .append(&stored.id, now, "derived_created", &own);
    }
    Ok(SavedEnhancement {
        id: stored.id,
        created: stored.created,
        reference: stored.reference,
        width: result.width(),
        height: result.height(),
        bits: result.bits(),
        channels: result.channels(),
        digest,
    })
}

/// Lists the derived version in the product index, beside its original (the gallery, the viewer and
/// the renditions then treat it like any image product): the attributes of the original, the product
/// type [`KIND`], and the size and bit depth of the result. The row has the identifier of the
/// version. Writing it twice changes nothing. A version found again after its row was lost is listed
/// again by the same request.
fn index_version(
    shared: &Shared,
    product: &IndexedProduct,
    id: &str,
    result: &Image,
    parent: &FileReference,
    rule: Option<&str>,
    now: SystemTime,
) -> Result<(), EnhanceError> {
    let source = &product.entry;
    let entry = IndexEntry {
        id: id.to_owned(),
        satellite: source.satellite.clone(),
        channel: source.channel.clone(),
        region: source.region.clone(),
        product_type: KIND.to_owned(),
        format: Some("png".to_owned()),
        status: source.status,
        media: Media::Image,
        product_time: source.product_time,
        time_from_reception: source.time_from_reception,
        width: Some(result.width()),
        height: Some(result.height()),
        bit_depth: Some(u32::from(result.bits())),
        reception: parent.reception.clone(),
        indexed_at: now,
        rule: rule.map(str::to_owned),
        // The name of the source carries over; a composition names itself before it gets here.
        title: source.title.clone(),
    };
    let (upsert, _) = index::upsert_detailed_blocking(&shared.database, &entry)
        .map_err(|_| EnhanceError::NotStored("the version could not be indexed"))?;
    match upsert {
        Upsert::Inserted => {
            shared.note(id, "indexed", &json!({ "status": entry.status.name() }));
            shared.thumbnails.enqueue(id, Kind::Thumbnail);
            shared.thumbnails.enqueue(id, Kind::Preview);
            shared
                .events
                .publish(IndexEvent::Indexed { id: id.to_owned() });
        }
        Upsert::Updated => {
            shared.invalidate_derived(id);
            shared
                .events
                .publish(IndexEvent::Updated { id: id.to_owned() });
        }
        Upsert::Unchanged => {}
    }
    Ok(())
}

/// The metadata fields that say how a derived version was made: the parent, the chain (one field
/// per step, as JSON) and the shape of the result.
fn fields_of(
    product: &IndexedProduct,
    chain: &Chain,
    result: &Image,
    digest: &str,
    now: SystemTime,
) -> Vec<MetadataField> {
    let mut fields = Vec::new();
    let mut add = |name: String, value: String| {
        fields.push(MetadataField {
            name: format!("{FIELD_PREFIX}{name}"),
            value,
            flags: 0,
        });
    };
    add("engine".to_owned(), "swr-image-proc".to_owned());
    add("parent".to_owned(), product.entry.id.clone());
    add("parent_checksum".to_owned(), product.checksum.clone());
    add(
        "parent_status".to_owned(),
        product.entry.status.name().to_owned(),
    );
    add("chain_digest".to_owned(), digest.to_owned());
    add("created".to_owned(), layout::utc_timestamp(now));
    add("width".to_owned(), result.width().to_string());
    add("height".to_owned(), result.height().to_string());
    add("bit_depth".to_owned(), result.bits().to_string());
    add("channels".to_owned(), result.channels().to_string());
    add("step_count".to_owned(), chain.steps().len().to_string());
    for (n, step) in chain.steps().iter().enumerate() {
        add(format!("step.{}", n + 1), step.to_json().to_string());
    }
    fields
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_derived_name_keeps_the_original_stem_and_the_digest() {
        assert_eq!(
            derived_name(
                "goes-19/2026/11/14/image-abi/OR_ABI-L1b-FD-M6C13_G19.png",
                "ab12cd34"
            ),
            "OR_ABI-L1b-FD-M6C13_G19_enh-ab12cd34.png"
        );
        assert_eq!(derived_name("noext", "00000000"), "noext_enh-00000000.png");
    }
}
