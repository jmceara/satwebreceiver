// SPDX-License-Identifier: GPL-3.0-or-later

//! One export job (task 222): reads the previews of the frames one at a time, writes the GIF or
//! feeds the encoder, stores the file as a derived product of its first frame, indexes it and
//! records how it was made.
//!
//! A frame that cannot be read (its preview is damaged, will not be made, or has another size or
//! kind of picture than the animation) is **left out and counted**, never replaced by another
//! frame; an animation with no readable frame fails. The temporary file is removed on every way out.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime};

use serde_json::json;
use swr_image_proc::animation::{AnimationError, Format, GifWriter, Histogram, Palette};
use swr_storage::Area;
use swr_storage::derived::{self, DerivedError, NewDerivedFile};
use swr_storage::files::{self, checksum_of};
use swr_storage::index::{self, IndexEntry, IndexedProduct, Media, ReceptionStatus, Upsert};
use swr_storage::layout::{self, PARTIAL_SUFFIX};
use swr_storage::metadata::MetadataField;
use swr_storage::processing::{self, MAX_PARENTS, NewProcessing};

use super::frames::{self, FrameError};
use super::mp4::{self, PixelFormat};
use super::{GIF_ENCODER, KIND, MAKER, PREVIEW_WAIT, Request, Settings, State};
use crate::rendition::{Image, Lookup};
use crate::{ImageIndex, IndexEvent};

const FIELD_PREFIX: &str = "animation.";
/// Frames looked at to build the palette of a colour GIF.
const PALETTE_SAMPLE_FRAMES: usize = 8;
/// Pixels counted of each sampled frame, at most.
const PALETTE_SAMPLE_PIXELS: usize = 16_384;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// The frames left out: the identifier of each and the reason.
type Skips = Vec<(String, &'static str)>;

/// How a job ended badly.
#[derive(Debug)]
enum Failure {
    Cancelled,
    Failed(&'static str, String),
}

fn failed(code: &'static str, reason: impl Into<String>) -> Failure {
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

/// A temporary file that is removed unless it was moved into place.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What the frames agree on: the size of the picture and whether it has colour.
#[derive(Clone, Copy)]
struct Plan {
    size: (u32, u32),
    colour: bool,
}

/// Most frames left out that are named in the record of an animation.
const MAX_SKIPS_RECORDED: usize = 20;

/// What a job made.
struct Written {
    /// The frames that went into the file, oldest first.
    frames: Vec<String>,
    /// The frames left out and why (at most the first [`MAX_SKIPS_RECORDED`] are recorded).
    skips: Skips,
    /// Frames that were not in the index any more when the job began.
    missing: u32,
    encoder: String,
    palette: &'static str,
}

impl Written {
    fn skipped(&self) -> u32 {
        u32::try_from(self.skips.len())
            .unwrap_or(u32::MAX)
            .saturating_add(self.missing)
    }
}

/// Runs one job to its end and records the outcome.
pub(super) fn run_one(index: &ImageIndex, id: u64, request: &Request, cancel: &Arc<AtomicBool>) {
    let exports = &index.shared.animations;
    let outcome = if cancel.load(Ordering::Acquire) {
        Err(Failure::Cancelled)
    } else {
        execute(index, id, request, cancel)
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

struct Context<'a> {
    index: &'a ImageIndex,
    id: u64,
    cancel: &'a Arc<AtomicBool>,
    request: &'a Request,
    settings: &'a Settings,
}

enum Read {
    Cancelled,
    Skip(&'static str),
}

impl Context<'_> {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Acquire)
    }

    /// The preview of `product`, decoded; waits for it to be made.
    fn decode(&self, product: &IndexedProduct) -> Result<Image, Read> {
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

    /// The frame of `product` at the size and kind of the plan.
    fn frame(&self, product: &IndexedProduct, plan: Plan) -> Result<Image, Read> {
        let image = self.decode(product)?;
        if frames::is_colour(&image) != plan.colour {
            return Err(Read::Skip(
                "it is not the same kind of picture as the first frame",
            ));
        }
        let fitted = self.request.output.fitted(image.width, image.height);
        if fitted != plan.size {
            return Err(Read::Skip("it is not the same size as the first frame"));
        }
        Ok(frames::fit(image, plan.size))
    }

    fn progress(&self, done: usize, skipped: u32) {
        let done = u32::try_from(done).unwrap_or(u32::MAX);
        self.index.shared.animations.update(self.id, |view| {
            view.frames_done = done;
            view.frames_skipped = skipped;
        });
    }

    /// Calls `sink` with every readable frame, oldest first; returns the identifiers of the frames
    /// that were given and how many were left out.
    fn each(
        &self,
        products: &[IndexedProduct],
        plan: Plan,
        mut sink: impl FnMut(&Image) -> Result<(), Failure>,
    ) -> Result<(Vec<String>, Skips), Failure> {
        let mut given = Vec::new();
        let mut skips: Skips = Vec::new();
        for (position, product) in products.iter().enumerate() {
            match self.frame(product, plan) {
                Ok(image) => {
                    sink(&image)?;
                    given.push(product.entry.id.clone());
                }
                Err(Read::Cancelled) => return Err(Failure::Cancelled),
                Err(Read::Skip(reason)) => skips.push((product.entry.id.clone(), reason)),
            }
            self.progress(position + 1, u32::try_from(skips.len()).unwrap_or(u32::MAX));
        }
        Ok((given, skips))
    }
}

fn database_failure<T>(_: T) -> Failure {
    failed("image.export_unavailable", "the database does not answer")
}

fn execute(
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
        request,
        settings: &settings,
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
    let directory = (shared.directories)(Area::Derived);
    std::fs::create_dir_all(&directory).map_err(|e| {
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
    let mut written = match request.output.format {
        Format::Gif => write_gif(&context, &products, plan, &partial.0)?,
        Format::Mp4 => write_mp4(&context, &products, plan, &partial.0)?,
    };
    written.missing = missing;
    if written.frames.is_empty() {
        return Err(failed(
            "image.export_no_frames",
            "no frame could be read, so there is nothing to animate",
        ));
    }
    let size = std::fs::metadata(&partial.0)
        .map_err(|e| {
            failed(
                "image.export_failed",
                format!("the file is missing ({})", e.kind()),
            )
        })?
        .len();
    if size > settings.max_export_bytes {
        return Err(AnimationError::TooLarge.into());
    }
    let product = store(index, request, &products, plan, &written, &partial)?;
    Ok((product, written.skipped()))
}

/// The size and kind of the animation: those of the first frame that can be read.
fn plan_of(context: &Context<'_>, products: &[IndexedProduct]) -> Result<Plan, Failure> {
    for product in products {
        match context.decode(product) {
            Ok(image) => {
                return Ok(Plan {
                    size: context.request.output.fitted(image.width, image.height),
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
    products: &[IndexedProduct],
    plan: Plan,
) -> Result<Palette, Failure> {
    if !plan.colour {
        return Ok(Palette::gray());
    }
    let mut histogram = Histogram::default();
    let wanted = PALETTE_SAMPLE_FRAMES.min(products.len());
    for n in 0..wanted {
        let position = if wanted == 1 {
            0
        } else {
            n * (products.len() - 1) / (wanted - 1)
        };
        match context.frame(&products[position], plan) {
            Ok(image) => {
                let samples = frames::samples(&image);
                let step = (samples.len() / 3 / PALETTE_SAMPLE_PIXELS).max(1);
                histogram.add_rgb(&samples, step);
            }
            Err(Read::Cancelled) => return Err(Failure::Cancelled),
            Err(Read::Skip(_)) => {}
        }
    }
    Ok(histogram.palette(256))
}

fn write_gif(
    context: &Context<'_>,
    products: &[IndexedProduct],
    plan: Plan,
    path: &Path,
) -> Result<Written, Failure> {
    let output = context.request.output;
    let palette = palette_for(context, products, plan)?;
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
    let (frames, skips) = context.each(products, plan, |image| {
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
    products: &[IndexedProduct],
    plan: Plan,
    path: &Path,
) -> Result<Written, Failure> {
    let output = context.request.output;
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
    let result = context.each(products, plan, |image| {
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
        encoder: encoder_name,
        palette: if plan.colour { "rgb24" } else { "gray" },
    })
}

/// The file name of an animation: the stem of its first frame, `_anim-`, the digest of its
/// parameters, and the extension.
fn derived_name(first_path: &str, digest: &str, extension: &str) -> String {
    let file = first_path.rsplit('/').next().unwrap_or(first_path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}_anim-{digest}.{extension}")
}

/// The parents recorded for a processing record: at most [`MAX_PARENTS`], the first and last
/// frame always among them, evenly spaced between.
fn parents_of(frames: &[String]) -> Vec<(&'static str, &str)> {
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
            (role, frames[position].as_str())
        })
        .collect()
}

#[allow(
    clippy::too_many_lines,
    reason = "one block per record that describes the product"
)]
fn store(
    index: &ImageIndex,
    request: &Request,
    products: &[IndexedProduct],
    plan: Plan,
    written: &Written,
    partial: &Partial,
) -> Result<String, Failure> {
    let shared = &index.shared;
    let output = request.output;
    let first = products
        .iter()
        .find(|p| p.entry.id == written.frames[0])
        .ok_or_else(|| failed("image.export_failed", "the first frame left the index"))?;
    let parent = files::find_blocking(&shared.database, first.area, &first.path)
        .map_err(database_failure)?
        .ok_or_else(|| {
            failed(
                "image.export_failed",
                "the first frame has no stored reference",
            )
        })?;
    let now = SystemTime::now();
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
        "width": plan.size.0,
        "height": plan.size.1,
        "encoder": written.encoder,
        "palette": written.palette,
        "frames": written.frames,
        "framesSkipped": written.skipped(),
        "skipped": written.skips.iter().take(MAX_SKIPS_RECORDED)
            .map(|(id, reason)| json!({"id": id, "reason": reason})).collect::<Vec<_>>(),
    });
    let text = params.to_string();
    let digest: String = checksum_of(text.as_bytes()).chars().take(8).collect();
    let name = derived_name(&first.path, &digest, output.format.name());
    let stored = derived::store_file_blocking(
        &shared.database,
        &(shared.directories)(Area::Derived),
        &NewDerivedFile {
            parent_id: &first.entry.id,
            parent: &parent,
            kind: KIND,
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
    let fields: Vec<MetadataField> = [
        ("engine", "swr-image".to_owned()),
        ("parent", first.entry.id.clone()),
        ("created", layout::utc_timestamp(now)),
        ("format", output.format.name().to_owned()),
        ("fps", output.fps.to_string()),
        ("max_side", output.max_side.to_string()),
        ("dwell_last_ms", output.dwell_last_ms.to_string()),
        ("width", plan.size.0.to_string()),
        ("height", plan.size.1.to_string()),
        ("frame_count", written.frames.len().to_string()),
        ("frames_skipped", written.skipped().to_string()),
        ("encoder", written.encoder.clone()),
        ("palette", written.palette.to_owned()),
        ("parameters", text.clone()),
    ]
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
        product_type: KIND.to_owned(),
        format: Some(output.format.name().to_owned()),
        status: ReceptionStatus::Complete,
        media: Media::Image,
        product_time: first.entry.product_time,
        time_from_reception: first.entry.time_from_reception,
        width: Some(plan.size.0),
        height: Some(plan.size.1),
        bit_depth: Some(8),
        reception: parent.reception.clone(),
        indexed_at: now,
        rule: None,
    };
    let (upsert, _) = index::upsert_detailed_blocking(&shared.database, &entry)
        .map_err(|_| failed("image.export_failed", "the animation could not be indexed"))?;
    match upsert {
        Upsert::Inserted => {
            shared.note(
                &stored.id,
                "indexed",
                &json!({ "status": entry.status.name() }),
            );
            shared.events.publish(IndexEvent::Indexed {
                id: stored.id.clone(),
            });
        }
        Upsert::Updated => shared.events.publish(IndexEvent::Updated {
            id: stored.id.clone(),
        }),
        Upsert::Unchanged => {}
    }
    processing::record_blocking(
        &shared.database,
        &NewProcessing {
            derived_id: &stored.id,
            kind: KIND,
            chain: "[]",
            recipe: Some(&text),
            parents: &parents_of(&written.frames),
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
            "kind": KIND,
            "format": output.format.name(),
            "frames": written.frames.len(),
        });
        let _ = shared
            .history
            .append(&first.entry.id, now, "derived_created", &detail);
        let own = json!({
            "parent": first.entry.id,
            "kind": KIND,
            "format": output.format.name(),
            "frames": written.frames.len(),
        });
        let _ = shared
            .history
            .append(&stored.id, now, "derived_created", &own);
    }
    Ok(stored.id)
}
