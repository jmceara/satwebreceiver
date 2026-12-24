// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked copy of an animation (task 395, ADR-043): the second output of an export job when the
//! watermark scope covers animations. The original is made as always; the copy is made from the same
//! frames by the same writer, with the mark composed on every frame **after the layout and before
//! the palette is built** (GIF) or **before the encoder** (MP4), so the palette of a GIF holds the
//! colours of the mark. The copy is a rendition of the animation product
//! (`<cache>/renditions/<xx>/<id>/marked-<hash>.<gif|mp4>`), moved into place whole or not at all.
//!
//! Cancelling the job while the copy is made cancels the job and stores nothing. Any other failure of
//! the copy (the size limit, the encoder, the logo) leaves the original stored and valid and is
//! reported in the job as [`Marked::Failed`]: the animation then has no marked file and a public
//! gallery under a watermark does not show it.

use std::sync::Arc;

use swr_image_proc::animation::Format;
use swr_image_proc::watermark::Overlay;
use swr_storage::{Area, cache};

use super::job::{Context, Described, Failure, Frames, Partial, Plan, Read, Written, make_file};
use super::{Marked, SHEET_KIND};
use crate::ImageIndex;
use crate::rendition::Image;
use crate::watermark::Mark;

/// Whether the export jobs make the marked copy, and with which mark.
#[derive(Clone, Debug, Default)]
pub enum Watermarking {
    /// No copy: the scope of the watermark is `off`.
    #[default]
    Off,
    /// The copy is made with this mark.
    On(Arc<Mark>),
    /// The scope covers animations but the mark cannot be made (a missing logo, a value that is not
    /// valid): the job stores the original and reports why there is no copy.
    Unavailable(&'static str),
}

impl PartialEq for Watermarking {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Off, Self::Off) => true,
            (Self::On(a), Self::On(b)) => a.hash() == b.hash(),
            (Self::Unavailable(a), Self::Unavailable(b)) => a == b,
            _ => false,
        }
    }
}

impl Eq for Watermarking {}

/// A marked copy waiting for the product it belongs to.
pub(super) struct Pending {
    partial: Partial,
    extension: &'static str,
    hash: String,
}

/// What the second stage of a job made.
pub(super) enum Outcome {
    /// The scope does not cover the job.
    NotAsked,
    /// The copy, whole, in a temporary file.
    Ready(Pending),
    /// Why there is no copy.
    Failed(String),
}

/// Draws the mark into one frame. A gray frame under a mark with colour becomes an RGB frame.
fn draw(overlay: &Overlay, image: &mut Image) -> Result<(), &'static str> {
    if image.channels == 1 && !overlay.is_neutral() {
        image.pixels = image.pixels.iter().flat_map(|&v| [v, v, v]).collect();
        image.channels = 3;
    }
    overlay
        .blend(&mut image.pixels, usize::from(image.channels), 255)
        .map_err(|_| "the mark could not be drawn on a frame")
}

/// The frames of a job with the mark on every one.
struct MarkedFrames<'a> {
    inner: &'a mut dyn Frames,
    overlay: Overlay,
}

impl Frames for MarkedFrames<'_> {
    fn len(&self) -> usize {
        self.inner.len()
    }

    fn begin(&mut self) {
        self.inner.begin();
    }

    fn get(&mut self, index: usize) -> Result<Image, Read> {
        let mut image = self.inner.get(index)?;
        draw(&self.overlay, &mut image).map_err(Read::Skip)?;
        Ok(image)
    }

    fn id(&self, index: usize) -> String {
        self.inner.id(index)
    }

    fn gaps(&self) -> u32 {
        self.inner.gaps()
    }

    fn mark_bounds(&self) -> Option<(u32, u32, u32, u32)> {
        Some(self.overlay.bounds())
    }
}

/// The mark and the overlay for the output of `described`, or why there is none.
fn overlay_for(
    context: &Context<'_>,
    described: &Described<'_>,
    size: (u32, u32),
) -> Option<Result<(Arc<Mark>, Overlay), String>> {
    let mark = match &context.settings.watermark {
        super::Watermarking::Off => return None,
        super::Watermarking::Unavailable(reason) => return Some(Err((*reason).to_owned())),
        super::Watermarking::On(mark) => mark,
    };
    let entry = &described.first.entry;
    let product = described
        .title
        .as_deref()
        .or(described.rule.as_deref())
        .unwrap_or(described.kind);
    let facts = mark.facts_of(
        entry.satellite.as_deref(),
        product,
        entry.channel.as_deref(),
        entry.region.as_deref(),
        entry.product_time,
    );
    Some(
        mark.overlay(&facts, size.0, size.1)
            .map(|overlay| (Arc::clone(mark), overlay))
            .map_err(|error| error.reason().to_owned()),
    )
}

/// Makes the marked copy of the animation `source` wrote as `written`, when the scope asks for one.
/// The frames are read a second time (the previews are cached files, so the cost is the decode and
/// the encode).
///
/// # Errors
///
/// [`Failure::Cancelled`] only; every other failure is an [`Outcome::Failed`].
pub(super) fn prepare(
    context: &Context<'_>,
    source: &mut dyn Frames,
    plan: Plan,
    written: &Written,
    described: &Described<'_>,
) -> Result<Outcome, Failure> {
    if !described.format.is_animation() {
        return Ok(Outcome::NotAsked);
    }
    let (mark, overlay) = match overlay_for(context, described, plan.size) {
        None => return Ok(Outcome::NotAsked),
        Some(Err(reason)) => return Ok(Outcome::Failed(reason)),
        Some(Ok(pair)) => pair,
    };
    context.index.shared.animations.update(context.id, |view| {
        view.marked = Marked::Encoding;
        view.frames_done = 0;
        view.frames_skipped = 0;
    });
    let marked_plan = Plan {
        colour: plan.colour || !overlay.is_neutral(),
        ..plan
    };
    let mut marked = MarkedFrames {
        inner: source,
        overlay,
    };
    match make_file(context, &mut marked, marked_plan) {
        Ok((partial, made)) if made.frames == written.frames => Ok(Outcome::Ready(Pending {
            partial,
            extension: described.format.extension(),
            hash: mark.hash().to_owned(),
        })),
        Ok(_) => Ok(Outcome::Failed(
            "the marked copy has other frames than the original".to_owned(),
        )),
        Err(Failure::Cancelled) => Err(Failure::Cancelled),
        Err(Failure::Failed(_, reason)) => Ok(Outcome::Failed(reason)),
    }
}

/// Makes the marked copy of a contact sheet (a still picture) from its canvas: `pixels` of `width`
/// by `height` pixels and `channels` (1 or 3), as they were encoded for the original.
pub(super) fn prepare_sheet(
    context: &Context<'_>,
    pixels: &[u8],
    size: (u32, u32),
    channels: u8,
    described: &Described<'_>,
) -> Outcome {
    debug_assert_eq!(described.kind, SHEET_KIND);
    let (mark, overlay) = match overlay_for(context, described, size) {
        None => return Outcome::NotAsked,
        Some(Err(reason)) => return Outcome::Failed(reason),
        Some(Ok(pair)) => pair,
    };
    context.index.shared.animations.update(context.id, |view| {
        view.marked = Marked::Encoding;
    });
    let mut picture = Image {
        width: size.0,
        height: size.1,
        channels,
        pixels: pixels.to_vec(),
    };
    if let Err(reason) = draw(&overlay, &mut picture) {
        return Outcome::Failed(reason.to_owned());
    }
    let bytes = match described.format {
        Format::Jpeg => crate::rendition::encode::jpeg_channels(
            &picture.pixels,
            size.0,
            size.1,
            picture.channels,
            90,
        ),
        _ => crate::rendition::encode::png_channels(
            &picture.pixels,
            size.0,
            size.1,
            picture.channels,
        ),
    };
    let Ok(bytes) = bytes else {
        return Outcome::Failed("the marked picture could not be encoded".to_owned());
    };
    let directory = (context.index.shared.directories)(Area::Derived);
    let partial = Partial(directory.join(format!(
        ".sheet-marked-{}-{}{}",
        std::process::id(),
        context.id,
        swr_storage::layout::PARTIAL_SUFFIX
    )));
    if std::fs::write(&partial.0, &bytes).is_err() {
        return Outcome::Failed("the marked picture could not be written".to_owned());
    }
    if let Ok(metadata) = std::fs::metadata(&partial.0)
        && metadata.len() > context.settings.max_export_bytes
    {
        return Outcome::Failed(
            "the marked copy is larger than the largest exported file".to_owned(),
        );
    }
    Outcome::Ready(Pending {
        partial,
        extension: described.format.extension(),
        hash: mark.hash().to_owned(),
    })
}

/// Puts the copy in place under the product `product` (its id), whole or not at all, deletes the
/// copies of other marks and tells the job. A copy that cannot be put in place is reported, never
/// half there.
pub(super) fn finish(index: &ImageIndex, job: u64, product: &str, outcome: Outcome) {
    let state = match outcome {
        Outcome::NotAsked => return,
        Outcome::Failed(reason) => Marked::Failed(reason),
        Outcome::Ready(pending) => match place(index, product, &pending) {
            Ok(()) => Marked::Made,
            Err(reason) => Marked::Failed(reason.to_owned()),
        },
    };
    index
        .shared
        .animations
        .update(job, |view| view.marked = state);
}

fn place(index: &ImageIndex, product: &str, pending: &Pending) -> Result<(), &'static str> {
    let cache_directory = (index.shared.directories)(Area::Cache);
    let path = cache::marked_path(&cache_directory, product, &pending.hash, pending.extension)
        .ok_or("the marked copy has no place in the cache")?;
    let parent = path
        .parent()
        .ok_or("the marked copy has no place in the cache")?;
    swr_core::permissions::create_data_dirs(parent).map_err(|_| "the cache is not writable")?;
    std::fs::rename(&pending.partial.0, &path)
        .map_err(|_| "the marked copy could not be stored")?;
    let _ = cache::remove_stale_marked(&cache_directory, product, Some(&pending.hash));
    Ok(())
}
