// SPDX-License-Identifier: GPL-3.0-or-later

//! The engine of the export jobs (tasks 222 and 250): a job is a source of frames (the previews of
//! one series, the panels of several product lines, a transition between two renditions), a writer
//! (an animated GIF, or an MP4 through the external program) and the storage of the result as a
//! derived product of its first frame, indexed and recorded with how it was made.
//!
//! A frame that cannot be read (its preview is damaged, will not be made, or has another size or kind
//! of picture than the animation) is **left out and counted**, never replaced by another frame; an
//! animation with no readable frame fails. The temporary file is removed on every way out. The
//! compositions of task 250 are in [`super::compose`]; they are sources of frames like the series.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use swr_image_proc::animation::layout::Plane;
use swr_image_proc::animation::{AnimationError, Format, GifWriter, Histogram, Output, Palette};
use swr_storage::Area;
use swr_storage::derived::{self, DerivedError, NewDerivedFile};
use swr_storage::files::{self, checksum_of};
use swr_storage::index::{self, IndexEntry, IndexedProduct, Media, ReceptionStatus, Upsert};
use swr_storage::layout::{self, PARTIAL_SUFFIX};
use swr_storage::metadata::MetadataField;
use swr_storage::processing::{self, MAX_PARENTS, NewProcessing};

use super::frames::{self, FrameError};
use super::mp4::{self, PixelFormat};
use super::{
    GIF_ENCODER, KIND, MAKER, PREVIEW_WAIT, Request, Settings, State, Work, compose, marked,
};
use crate::rendition::{Image, Lookup};
use crate::thumbnails::Kind;
use crate::{ImageIndex, IndexEvent};

const FIELD_PREFIX: &str = "animation.";
/// Frames looked at to build the palette of a colour GIF.
const PALETTE_SAMPLE_FRAMES: usize = 8;
/// Pixels counted of each sampled frame, at most.
const PALETTE_SAMPLE_PIXELS: usize = 16_384;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The frames left out: the identifier of each and the reason.
pub(super) type Skips = Vec<(String, &'static str)>;

/// How a job ended badly.
#[derive(Debug)]
pub(super) enum Failure {
    Cancelled,
    Failed(&'static str, String),
}

pub(super) fn failed(code: &'static str, reason: impl Into<String>) -> Failure {
    Failure::Failed(code, reason.into())
}

impl From<AnimationError> for Failure {
    fn from(error: AnimationError) -> Self {
        match error {
            AnimationError::Cancelled => Self::Cancelled,
            AnimationError::TooLarge => failed(
                "image.export_too_large",
                "the animation grew past the largest exported file",
            ),
            AnimationError::TimedOut => failed(
                "image.export_failed",
                "the encoder took longer than its limit and was stopped",
            ),
            AnimationError::Io(kind) => failed(
                "image.export_failed",
                format!("the file could not be written ({kind})"),
            ),
            AnimationError::InvalidFrame => failed(
                "image.export_failed",
                "the picture size does not fit the format",
            ),
            AnimationError::Encoder(message) => failed("image.export_failed", message),
        }
    }
}

pub(super) fn database_failure<T>(_: T) -> Failure {
    failed("image.export_unavailable", "the database does not answer")
}

/// A temporary file that is removed unless it was moved into place.
pub(super) struct Partial(pub(super) PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What the frames agree on: the size of the picture and whether it has colour.
#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub(super) size: (u32, u32),
    pub(super) colour: bool,
}

/// Most frames left out that are named in the record of an animation.
pub(super) const MAX_SKIPS_RECORDED: usize = 20;

/// What a job made.
pub(super) struct Written {
    /// The frames that went into the file, oldest first.
    pub(super) frames: Vec<String>,
    /// The frames left out and why (at most the first [`MAX_SKIPS_RECORDED`] are recorded).
    pub(super) skips: Skips,
    /// Frames that were not in the index any more when the job began.
    pub(super) missing: u32,
    /// The panels or scans that had no picture (task 250), drawn as a gap or left out.
    pub(super) gaps: u32,
    pub(super) encoder: String,
    pub(super) palette: &'static str,
}

impl Written {
    pub(super) fn skipped(&self) -> u32 {
        u32::try_from(self.skips.len())
            .unwrap_or(u32::MAX)
            .saturating_add(self.missing)
            .saturating_add(self.gaps)
    }
}

/// Why a picture was not read.
pub(super) enum Read {
    Cancelled,
    Skip(&'static str),
}

/// Where the frames of a job come from.
pub(super) trait Frames {
    /// How many frames the animation has before any is left out.
    fn len(&self) -> usize;
    /// Called before a pass over the frames starts.
    fn begin(&mut self) {}
    /// Frame `index`: its picture at the size of the plan, or why it is left out.
    fn get(&mut self, index: usize) -> Result<Image, Read>;
    /// The identifier recorded for frame `index` (the product, or the first line's product).
    fn id(&self, index: usize) -> String;
    /// How many panels of the frames drawn since [`begin`](Self::begin) had no picture.
    fn gaps(&self) -> u32 {
        0
    }
    /// The rectangle (left, top, width, height) of the frames a watermark covers: the palette counts
    /// it with its own weight, so a mark smaller than the sampling step keeps its colours (task 395).
    fn mark_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        None
    }
}

/// Runs one job to its end and records the outcome.
pub(super) fn run_one(index: &ImageIndex, id: u64, work: &Work, cancel: &Arc<AtomicBool>) {
    let exports = &index.shared.animations;
    let outcome = if cancel.load(Ordering::Acquire) {
        Err(Failure::Cancelled)
    } else {
        match work {
            Work::Series(request) => execute_series(index, id, request, cancel),
            Work::Panels(panels) => compose::run_panels(index, id, panels, cancel),
            Work::Transition(transition) => compose::run_transition(index, id, transition, cancel),
            Work::Sheet(sheet) => compose::run_sheet(index, id, sheet, cancel),
        }
    };
    exports.update(id, |view| match outcome {
        Ok((product, skipped)) => {
            view.state = State::Done;
            view.product_id = Some(product);
            view.frames_skipped = skipped;
            view.frames_done = view.frames_total;
        }
        Err(Failure::Cancelled) => view.state = State::Cancelled,
        Err(Failure::Failed(code, reason)) => {
            view.state = State::Failed;
            view.code = Some(code);
            view.reason = Some(reason);
        }
    });
}

pub(super) struct Context<'a> {
    pub(super) index: &'a ImageIndex,
    pub(super) id: u64,
    pub(super) cancel: &'a Arc<AtomicBool>,
    pub(super) settings: &'a Settings,
    pub(super) output: Output,
}

impl Context<'_> {
    pub(super) fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// The preview of `product`, decoded; waits for it to be made.
    pub(super) fn decode(&self, product: &IndexedProduct) -> Result<Image, Read> {
        let deadline = Instant::now() + PREVIEW_WAIT;
        let bytes = loop {
            if self.stopped() {
                return Err(Read::Cancelled);
            }
            match self.index.preview(product) {
                Lookup::Ready(preview) => break preview.jpeg,
                Lookup::Pending if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(100));
                }
                Lookup::Pending => return Err(Read::Skip("its preview was not made in time")),
                Lookup::NotAnImage => return Err(Read::Skip("it is not an image")),
                Lookup::Unavailable(_) | Lookup::OutOfRange => {
                    return Err(Read::Skip("it has no preview"));
                }
            }
        };
        frames::decode_preview(bytes).map_err(|error| {
            Read::Skip(match error {
                FrameError::Corrupt => "its preview is damaged",
                FrameError::TooLarge => "its preview is too large",
            })
        })
    }

    /// The product `id` of the index, when it is an image.
    pub(super) fn product(&self, id: &str) -> Result<IndexedProduct, Read> {
        match index::get_blocking(&self.index.shared.database, id) {
            Ok(Some(product)) if product.entry.media == Media::Image => Ok(product),
            Ok(Some(_)) => Err(Read::Skip("it is not an image")),
            Ok(None) => Err(Read::Skip("it is not in the index any more")),
            Err(_) => Err(Read::Skip("the database does not answer")),
        }
    }

    /// The frame of `product` at the size and kind of the plan.
    fn frame(&self, product: &IndexedProduct, plan: Plan) -> Result<Image, Read> {
        let image = self.decode(product)?;
        if frames::is_colour(&image) != plan.colour {
            return Err(Read::Skip(
                "it is not the same kind of picture as the first frame",
            ));
        }
        let fitted = self.output.fitted(image.width, image.height);
        if fitted != plan.size {
            return Err(Read::Skip("it is not the same size as the first frame"));
        }
        Ok(frames::fit(image, plan.size))
    }

    pub(super) fn progress(&self, done: usize, skipped: usize) {
        let done = u32::try_from(done).unwrap_or(u32::MAX);
        let skipped = u32::try_from(skipped).unwrap_or(u32::MAX);
        self.index.shared.animations.update(self.id, |view| {
            view.frames_done = done;
            view.frames_skipped = skipped;
        });
    }

    /// Tells the job its real number of frames (a transition knows it once the lines are matched).
    pub(super) fn total(&self, frames: usize) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.index
            .shared
            .animations
            .update(self.id, |view| view.frames_total = frames);
    }

    /// Calls `sink` with every readable frame, oldest first; returns the identifiers of the frames
    /// that were given and the ones left out.
    fn each(
        &self,
        source: &mut dyn Frames,
        mut sink: impl FnMut(&Image) -> Result<(), Failure>,
    ) -> Result<(Vec<String>, Skips), Failure> {
        source.begin();
        let mut given: Vec<String> = Vec::new();
        let mut skips: Skips = Vec::new();
        for position in 0..source.len() {
            match source.get(position) {
                Ok(image) => {
                    sink(&image)?;
                    let id = source.id(position);
                    if given.last() != Some(&id) {
                        given.push(id);
                    }
                }
                Err(Read::Cancelled) => return Err(Failure::Cancelled),
                Err(Read::Skip(reason)) => skips.push((source.id(position), reason)),
            }
            self.progress(position + 1, skips.len());
        }
        Ok((given, skips))
    }
}

/// The frames of one series: its products, at the size and kind of the first readable one.
struct SeriesFrames<'a> {
    context: &'a Context<'a>,
    products: Vec<IndexedProduct>,
    plan: Plan,
    /// The offset of [`Request::stamp`](super::Request::stamp).
    stamp: Option<i16>,
}

/// `2026-12-26 14:00 UTC`, followed by the local time (with its day when that is another one).
fn stamp_text(time: SystemTime, offset_minutes: i16) -> String {
    let utc = layout::utc_timestamp(time);
    let text = format!("{} {} UTC", &utc[..10], &utc[11..16]);
    if offset_minutes == 0 {
        return text;
    }
    let shift = Duration::from_secs(u64::from(offset_minutes.unsigned_abs()) * 60);
    let local = layout::utc_timestamp(if offset_minutes < 0 {
        time.checked_sub(shift).unwrap_or(time)
    } else {
        time.checked_add(shift).unwrap_or(time)
    });
    let (hours, minutes) = (
        offset_minutes.unsigned_abs() / 60,
        offset_minutes.unsigned_abs() % 60,
    );
    let day = if local[..10] == utc[..10] {
        String::new()
    } else {
        format!("{} ", &local[5..10])
    };
    let sign = if offset_minutes < 0 { '-' } else { '+' };
    let part = if minutes == 0 {
        String::new()
    } else {
        format!(":{minutes:02}")
    };
    format!("{text}  {day}{} GMT{sign}{hours}{part}", &local[11..16])
}

impl Frames for SeriesFrames<'_> {
    fn len(&self) -> usize {
        self.products.len()
    }

    fn get(&mut self, index: usize) -> Result<Image, Read> {
        let product = &self.products[index];
        let image = self.context.frame(product, self.plan)?;
        let Some(offset) = self.stamp else {
            return Ok(image);
        };
        let mut plane = Plane {
            width: image.width,
            height: image.height,
            channels: image.channels,
            pixels: image.pixels,
        };
        plane.stamp(&stamp_text(product.entry.product_time, offset));
        Ok(Image {
            width: plane.width,
            height: plane.height,
            channels: plane.channels,
            pixels: plane.pixels,
        })
    }

    fn id(&self, index: usize) -> String {
        self.products[index].entry.id.clone()
    }
}

fn execute_series(
    index: &ImageIndex,
    id: u64,
    request: &Request,
    cancel: &Arc<AtomicBool>,
) -> Result<(String, u32), Failure> {
    let shared = &index.shared;
    let settings = shared.animations.settings();
    let context = Context {
        index,
        id,
        cancel,
        settings: &settings,
        output: request.output,
    };
    // The frames: the products of the request that are still in the index.
    let mut products = Vec::new();
    let mut missing = 0_u32;
    for frame in &request.frames {
        match index::get_blocking(&shared.database, frame).map_err(database_failure)? {
            Some(product) if product.entry.media == Media::Image => products.push(product),
            _ => missing += 1,
        }
    }
    if products.is_empty() {
        return Err(failed(
            "image.export_no_frames",
            "none of the frames is in the index any more",
        ));
    }
    let plan = plan_of(&context, &products)?;
    let mut source = SeriesFrames {
        context: &context,
        products,
        plan,
        stamp: request.stamp,
    };
    let (partial, mut written) = make_file(&context, &mut source, plan)?;
    written.missing = missing;
    let first = source
        .products
        .iter()
        .find(|p| p.entry.id == written.frames[0])
        .cloned()
        .ok_or_else(|| failed("image.export_failed", "the first frame left the index"))?;
    let first = &first;
    let output = request.output;
    let series = &request.series;
    let params = json!({
        "series": {
            "satellite": series.satellite,
            "productType": series.product_type,
            "channel": series.channel,
            "region": series.region,
            "rule": series.rule,
            "from": layout::utc_timestamp(series.from),
            "to": layout::utc_timestamp(series.to),
        },
        "format": output.format.name(),
        "fps": output.fps,
        "maxSide": output.max_side,
        "dwellLastMs": output.dwell_last_ms,
        "timeWritten": request.stamp.is_some(),
        "width": plan.size.0,
        "height": plan.size.1,
        "encoder": written.encoder,
        "palette": written.palette,
        "frames": written.frames,
        "framesSkipped": written.skipped(),
        "skipped": skips_json(&written),
    });
    let parents = parents_of(&written.frames);
    let title = crate::extract::series_title(
        series.rule.as_deref(),
        series.channel.as_deref(),
        first.entry.title.as_deref(),
        series.region.as_deref(),
    );
    let described = Described {
        first,
        title,
        rule: request.automatic.then(|| series.rule.clone()).flatten(),
        kind: KIND,
        tag: "anim",
        format: output.format,
        size: plan.size,
        params,
        parents,
        frames: written.frames.len(),
        fields: vec![
            ("fps".to_owned(), output.fps.to_string()),
            ("max_side".to_owned(), output.max_side.to_string()),
            ("dwell_last_ms".to_owned(), output.dwell_last_ms.to_string()),
            ("frame_count".to_owned(), written.frames.len().to_string()),
            ("frames_skipped".to_owned(), written.skipped().to_string()),
            ("encoder".to_owned(), written.encoder.clone()),
            ("palette".to_owned(), written.palette.to_owned()),
        ],
        thumbnails: false,
    };
    let copy = marked::prepare(&context, &mut source, plan, &written, &described)?;
    let product = store_product(index, &described, &partial)?;
    marked::finish(index, id, &product, copy);
    Ok((product, written.skipped()))
}

/// The frames left out of a job, as the record names them.
pub(super) fn skips_json(written: &Written) -> Value {
    Value::Array(
        written
            .skips
            .iter()
            .take(MAX_SKIPS_RECORDED)
            .map(|(id, reason)| json!({"id": id, "reason": reason}))
            .collect(),
    )
}

/// The size and kind of the animation: those of the first frame that can be read.
fn plan_of(context: &Context<'_>, products: &[IndexedProduct]) -> Result<Plan, Failure> {
    for product in products {
        match context.decode(product) {
            Ok(image) => {
                return Ok(Plan {
                    size: context.output.fitted(image.width, image.height),
                    colour: frames::is_colour(&image),
                });
            }
            Err(Read::Cancelled) => return Err(Failure::Cancelled),
            Err(Read::Skip(_)) => {}
        }
    }
    Err(failed(
        "image.export_no_frames",
        "no frame could be read, so there is nothing to animate",
    ))
}

/// The global palette of a colour animation, from a histogram of evenly spaced frames; the gray
/// palette for a single-channel one.
fn palette_for(
    context: &Context<'_>,
    source: &mut dyn Frames,
    plan: Plan,
) -> Result<Palette, Failure> {
    if !plan.colour {
        return Ok(Palette::gray());
    }
    let mut histogram = Histogram::default();
    let count = source.len();
    let wanted = PALETTE_SAMPLE_FRAMES.min(count);
    source.begin();
    for n in 0..wanted {
        let position = if wanted == 1 {
            0
        } else {
            n * (count - 1) / (wanted - 1)
        };
        match source.get(position) {
            Ok(image) => {
                let samples = frames::samples(&image);
                let step = (samples.len() / 3 / PALETTE_SAMPLE_PIXELS).max(1);
                histogram.add_rgb(&samples, step);
                if let Some(bounds) = source.mark_bounds() {
                    add_region(&mut histogram, &samples, plan.size, bounds);
                }
            }
            Err(Read::Cancelled) => return Err(Failure::Cancelled),
            Err(Read::Skip(_)) => {}
        }
        if context.stopped() {
            return Err(Failure::Cancelled);
        }
    }
    Ok(histogram.palette(256))
}

/// Counts the rectangle `bounds` (left, top, width, height) of the RGB `samples` of a frame of `size`
/// once more, fully sampled up to [`PALETTE_SAMPLE_PIXELS`] pixels: the colours of a mark are in the
/// palette in proportion to the mark and not to the picture under it.
fn add_region(
    histogram: &mut Histogram,
    samples: &[u8],
    size: (u32, u32),
    bounds: (u32, u32, u32, u32),
) {
    let (width, height) = (size.0 as usize, size.1 as usize);
    let left = (bounds.0 as usize).min(width);
    let top = (bounds.1 as usize).min(height);
    let (w, h) = (
        (bounds.2 as usize).min(width - left),
        (bounds.3 as usize).min(height - top),
    );
    if w == 0 || h == 0 || samples.len() != width * height * 3 {
        return;
    }
    let mut region = Vec::with_capacity(w * h * 3);
    for row in top..top + h {
        let start = (row * width + left) * 3;
        region.extend_from_slice(&samples[start..start + w * 3]);
    }
    histogram.add_rgb(&region, (w * h / PALETTE_SAMPLE_PIXELS).max(1));
}

/// Writes the animation of `source` to a temporary file in the derived area and checks its size.
pub(super) fn make_file(
    context: &Context<'_>,
    source: &mut dyn Frames,
    plan: Plan,
) -> Result<(Partial, Written), Failure> {
    let directory = (context.index.shared.directories)(Area::Derived);
    swr_core::permissions::create_data_dirs(&directory).map_err(|e| {
        failed(
            "image.export_failed",
            format!("the derived area is not writable ({})", e.kind()),
        )
    })?;
    let partial = Partial(directory.join(format!(
        ".animation-{}-{}{PARTIAL_SUFFIX}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )));
    let mut written = match context.output.format {
        Format::Gif => write_gif(context, source, plan, &partial.0)?,
        Format::Mp4 => write_mp4(context, source, plan, &partial.0)?,
        Format::Png | Format::Jpeg => {
            return Err(failed(
                "image.export_failed",
                "an animation is a gif or an mp4",
            ));
        }
    };
    written.gaps = source.gaps();
    if written.frames.is_empty() {
        return Err(failed(
            "image.export_no_frames",
            "no frame could be read, so there is nothing to animate",
        ));
    }
    check_size(context, &partial)?;
    Ok((partial, written))
}

/// Refuses a file larger than the limit of the station.
pub(super) fn check_size(context: &Context<'_>, partial: &Partial) -> Result<(), Failure> {
    let size = std::fs::metadata(&partial.0)
        .map_err(|e| {
            failed(
                "image.export_failed",
                format!("the file is missing ({})", e.kind()),
            )
        })?
        .len();
    if size > context.settings.max_export_bytes {
        return Err(AnimationError::TooLarge.into());
    }
    Ok(())
}

fn write_gif(
    context: &Context<'_>,
    source: &mut dyn Frames,
    plan: Plan,
    path: &Path,
) -> Result<Written, Failure> {
    let output = context.output;
    let palette = palette_for(context, source, plan)?;
    let file = File::create_new(path).map_err(|e| {
        failed(
            "image.export_failed",
            format!("the file could not be created ({})", e.kind()),
        )
    })?;
    let mut writer = GifWriter::new(
        BufWriter::new(file),
        plan.size.0,
        plan.size.1,
        &palette,
        output.fps,
    )?;
    let (mut held, mut current) = (Vec::new(), Vec::new());
    let mut have_held = false;
    let limit = context.settings.max_export_bytes;
    let (frames, skips) = context.each(source, |image| {
        if plan.colour {
            palette.map_rgb(&frames::samples(image), &mut current);
        } else {
            current.clear();
            current.extend_from_slice(&image.pixels);
        }
        if have_held {
            writer.write_frame(&held, 0)?;
            if writer.bytes_written() > limit {
                return Err(AnimationError::TooLarge.into());
            }
        }
        std::mem::swap(&mut held, &mut current);
        have_held = true;
        Ok(())
    })?;
    if have_held {
        // The last frame stays on screen a little longer.
        writer.write_frame(&held, output.dwell_last_ms)?;
    }
    let mut buffered = writer.finish()?;
    buffered.flush().map_err(|e| AnimationError::Io(e.kind()))?;
    buffered
        .into_inner()
        .map_err(|e| AnimationError::Io(e.error().kind()))?
        .sync_all()
        .map_err(|e| AnimationError::Io(e.kind()))?;
    Ok(Written {
        frames,
        skips,
        missing: 0,
        gaps: 0,
        encoder: GIF_ENCODER.to_owned(),
        palette: if plan.colour {
            "global-256"
        } else {
            "gray-256"
        },
    })
}

fn write_mp4(
    context: &Context<'_>,
    source: &mut dyn Frames,
    plan: Plan,
    path: &Path,
) -> Result<Written, Failure> {
    let output = context.output;
    let program = mp4::check_path(&context.settings.ffmpeg_path)
        .map_err(|reason| failed("image.export_unsupported", reason))?;
    let encoder_name = mp4::probe(&program, mp4::PROBE_TIMEOUT)
        .map_err(|reason| failed("image.export_unsupported", reason))?;
    let format = if plan.colour {
        PixelFormat::Rgb24
    } else {
        PixelFormat::Gray
    };
    let arguments = mp4::arguments(format, plan.size.0, plan.size.1, output.fps, path);
    let mut encoder = mp4::Encoder::spawn(
        &program,
        &arguments,
        // The job flag itself: a cancel kills the program even while a write is blocked.
        Arc::clone(context.cancel),
        mp4::ENCODE_TIMEOUT,
    )?;
    let mut held: Vec<u8> = Vec::new();
    let mut have_held = false;
    let result = context.each(source, |image| {
        let samples = frames::samples(image);
        if have_held {
            encoder.write_frame(&held)?;
        }
        held = samples;
        have_held = true;
        Ok(())
    });
    let (frames, skips) = match result {
        Ok(done) => done,
        Err(failure) => {
            drop(encoder);
            return Err(failure);
        }
    };
    if have_held {
        // The hold of the last frame is that frame repeated for the time asked.
        let repeats = 1 + (u64::from(output.dwell_last_ms) * u64::from(output.fps) + 500) / 1000;
        for _ in 0..repeats {
            encoder.write_frame(&held)?;
        }
    }
    encoder.finish()?;
    Ok(Written {
        frames,
        skips,
        missing: 0,
        gaps: 0,
        encoder: encoder_name,
        palette: if plan.colour { "rgb24" } else { "gray" },
    })
}

/// The file name of a derived picture: the stem of its first frame, `_<tag>-`, the digest of its
/// parameters, and the extension.
fn derived_name(first_path: &str, tag: &str, digest: &str, extension: &str) -> String {
    let file = first_path.rsplit('/').next().unwrap_or(first_path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}_{tag}-{digest}.{extension}")
}

/// The parents recorded for a processing record: at most [`MAX_PARENTS`], the first and last
/// frame always among them, evenly spaced between.
fn parents_of(frames: &[String]) -> Vec<(String, String)> {
    let last = frames.len() - 1;
    let positions: Vec<usize> = if frames.len() <= MAX_PARENTS {
        (0..frames.len()).collect()
    } else {
        let mut positions: Vec<usize> = (0..MAX_PARENTS)
            .map(|n| n * last / (MAX_PARENTS - 1))
            .collect();
        positions.dedup();
        positions
    };
    positions
        .into_iter()
        .map(|position| {
            let role = if position == 0 {
                "first"
            } else if position == last {
                "last"
            } else {
                "frame"
            };
            (role.to_owned(), frames[position].clone())
        })
        .collect()
}

/// What a stored derived picture is: the product it is a version of and how it was made.
pub(super) struct Described<'a> {
    /// The product it is a derived version of (its first frame).
    pub(super) first: &'a IndexedProduct,
    /// The product type and folder (`animation` or `contact-sheet`).
    pub(super) kind: &'static str,
    /// The word in the file name after the stem of the first frame.
    pub(super) tag: &'static str,
    /// The format of the file.
    pub(super) format: Format,
    /// Width and height of the picture.
    pub(super) size: (u32, u32),
    /// The parameters, recorded as the recipe of the processing record.
    pub(super) params: Value,
    /// The parents recorded: role and identifier, at most [`MAX_PARENTS`].
    pub(super) parents: Vec<(String, String)>,
    /// How many frames or pictures it holds.
    pub(super) frames: usize,
    /// The metadata fields of the product (`animation.<name>`), besides the common ones.
    pub(super) fields: Vec<(String, String)>,
    /// The title the product is listed under (task 270); `None` when nothing names its line.
    pub(super) title: Option<String>,
    /// The rule of automatic products that asked for it (task 392); `None` for an export a person
    /// asked for.
    pub(super) rule: Option<String>,
    /// Whether the product gets a thumbnail and a preview (a PNG picture does; a GIF or an MP4 has
    /// none, the thumbnail reader reads PNG only).
    pub(super) thumbnails: bool,
}

/// Moves the finished file into the derived area, lists it beside its first frame and records how it
/// was made.
#[allow(
    clippy::too_many_lines,
    reason = "one block per record that describes the product"
)]
pub(super) fn store_product(
    index: &ImageIndex,
    described: &Described<'_>,
    partial: &Partial,
) -> Result<String, Failure> {
    let shared = &index.shared;
    let first = described.first;
    let parent = files::find_blocking(&shared.database, first.area, &first.path)
        .map_err(database_failure)?
        .ok_or_else(|| {
            failed(
                "image.export_failed",
                "the first frame has no stored reference",
            )
        })?;
    let now = SystemTime::now();
    let text = described.params.to_string();
    let digest: String = checksum_of(text.as_bytes()).chars().take(8).collect();
    let name = derived_name(
        &first.path,
        described.tag,
        &digest,
        described.format.extension(),
    );
    let stored = derived::store_file_blocking(
        &shared.database,
        &(shared.directories)(Area::Derived),
        &NewDerivedFile {
            parent_id: &first.entry.id,
            parent: &parent,
            kind: described.kind,
            maker: MAKER,
            name: &name,
            source: &partial.0,
            now,
        },
    )
    .map_err(|error| match error {
        DerivedError::TooMany => failed(
            "image.export_failed",
            "the first frame already has the most derived versions",
        ),
        DerivedError::Database(_) => database_failure(()),
        DerivedError::Io(kind) => failed(
            "image.export_failed",
            format!("the file could not be stored ({kind:?})"),
        ),
        DerivedError::NameTaken => failed("image.export_failed", "no free name for the file"),
    })?;
    let mut fields = vec![
        ("engine".to_owned(), "swr-image".to_owned()),
        ("parent".to_owned(), first.entry.id.clone()),
        ("created".to_owned(), layout::utc_timestamp(now)),
        ("kind".to_owned(), described.kind.to_owned()),
        ("format".to_owned(), described.format.name().to_owned()),
        ("width".to_owned(), described.size.0.to_string()),
        ("height".to_owned(), described.size.1.to_string()),
    ];
    fields.extend(described.fields.iter().cloned());
    fields.push(("parameters".to_owned(), text.clone()));
    let fields: Vec<MetadataField> = fields
        .into_iter()
        .map(|(name, value)| MetadataField {
            name: format!("{FIELD_PREFIX}{name}"),
            value,
            flags: 0,
        })
        .collect();
    derived::set_metadata_blocking(&shared.database, &stored.id, &fields)
        .map_err(|_| failed("image.export_failed", "the metadata could not be stored"))?;
    let entry = IndexEntry {
        id: stored.id.clone(),
        satellite: first.entry.satellite.clone(),
        channel: first.entry.channel.clone(),
        region: first.entry.region.clone(),
        product_type: described.kind.to_owned(),
        format: Some(described.format.extension().to_owned()),
        status: ReceptionStatus::Complete,
        media: Media::Image,
        product_time: first.entry.product_time,
        time_from_reception: first.entry.time_from_reception,
        width: Some(described.size.0),
        height: Some(described.size.1),
        bit_depth: Some(8),
        reception: parent.reception.clone(),
        indexed_at: now,
        rule: described.rule.clone(),
        title: described.title.clone(),
    };
    let (upsert, _) = index::upsert_detailed_blocking(&shared.database, &entry)
        .map_err(|_| failed("image.export_failed", "the product could not be indexed"))?;
    match upsert {
        Upsert::Inserted => {
            shared.note(
                &stored.id,
                "indexed",
                &json!({ "status": entry.status.name() }),
            );
            if described.thumbnails {
                shared.thumbnails.enqueue(&stored.id, Kind::Thumbnail);
                shared.thumbnails.enqueue(&stored.id, Kind::Preview);
            }
            shared.events.publish(IndexEvent::Indexed {
                id: stored.id.clone(),
            });
        }
        Upsert::Updated => shared.events.publish(IndexEvent::Updated {
            id: stored.id.clone(),
        }),
        Upsert::Unchanged => {}
    }
    let parents: Vec<(&str, &str)> = described
        .parents
        .iter()
        .map(|(role, id)| (role.as_str(), id.as_str()))
        .collect();
    processing::record_blocking(
        &shared.database,
        &NewProcessing {
            derived_id: &stored.id,
            kind: described.kind,
            chain: "[]",
            recipe: Some(&text),
            parents: &parents,
            created_at: now,
            software_version: crate::processing::SOFTWARE_VERSION,
        },
    )
    .map_err(|_| {
        failed(
            "image.export_failed",
            "the processing history could not be stored",
        )
    })?;
    if stored.created {
        let detail = json!({
            "version": stored.id,
            "kind": described.kind,
            "format": described.format.name(),
            "frames": described.frames,
        });
        let _ = shared
            .history
            .append(&first.entry.id, now, "derived_created", &detail);
        let own = json!({
            "parent": first.entry.id,
            "kind": described.kind,
            "format": described.format.name(),
            "frames": described.frames,
        });
        let _ = shared
            .history
            .append(&stored.id, now, "derived_created", &own);
    }
    Ok(stored.id)
}

#[cfg(test)]
mod stamp_tests {
    use super::*;

    #[test]
    fn a_stamp_names_utc_and_the_local_time_with_its_day_when_it_differs() {
        // 2026-11-14 01:00:00 UTC
        let time = SystemTime::UNIX_EPOCH + Duration::from_hours(498_505);
        assert_eq!(stamp_text(time, 0), "2026-11-14 01:00 UTC");
        assert_eq!(
            stamp_text(time, -180),
            "2026-11-14 01:00 UTC  11-13 22:00 GMT-3"
        );
        assert_eq!(
            stamp_text(time, 330),
            "2026-11-14 01:00 UTC  06:30 GMT+5:30"
        );
    }
}
