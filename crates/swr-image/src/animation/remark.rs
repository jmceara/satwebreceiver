// SPDX-License-Identifier: GPL-3.0-or-later

//! Marking an animation that was exported before the watermark was on (task 395, ADR-043): the file
//! is decoded, the mark is drawn on every frame and the frames are written again as a **separate
//! copy**; the original is only read. The back-fill of task 397 uses it.
//!
//! **Regeneration is better.** An export job that still has its series makes the copy from the
//! frames, with no second generation of loss; this is for the animations whose series is gone.
//!
//! - **GIF.** The frames are decoded (the disposal methods and sub-rectangles are composed on the
//!   canvas), marked, and written with one palette built from the marked frames, each frame keeping
//!   its own delay. The first palette of the original is not kept, so the colours of the original
//!   are quantized a second time: the cost is the 256-colour palette of any GIF, not more.
//! - **MP4.** Decoded and encoded again by the configured `ffmpeg` (H.264, constant rate factor 23,
//!   as the export makes it): **a second lossy generation**, a little softer than the original.
//!   Without `ffmpeg` an MP4 cannot be marked.
//! - **What cannot be marked** is a file whose frames cannot be decoded (damaged, too large, no
//!   frame, an MP4 without a program): [`MarkError::CannotBeMarked`] says why, and under a public
//!   watermark scope such an animation is **not publishable**.

use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gif::{ColorOutput, DecodeOptions, DisposalMethod, MemoryLimit};
use swr_image_proc::Facts;
use swr_image_proc::animation::palette::luma;
use swr_image_proc::animation::{AnimationError, GifWriter, Histogram, Palette};
use swr_image_proc::watermark::Overlay;
use swr_storage::index::{IndexedProduct, Media};
use swr_storage::{Area, cache};

use super::mp4::{self, PixelFormat};
use crate::watermark::{Mark, MarkError, marked_file};

/// Longest side of an animation that is marked again, in pixels.
pub const MAX_SIDE: u32 = 4096;
/// Most frames of an animation that is marked again.
pub const MAX_FRAMES: usize = 20_000;
/// Memory the GIF decoder may use for one frame.
const DECODER_MEMORY: u64 = 256 * 1024 * 1024;
/// Frames looked at to build the palette.
const PALETTE_FRAMES: usize = 8;
/// Pixels counted of each sampled frame, at most.
const PALETTE_PIXELS: usize = 16_384;
static SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// What marking an animation needs besides the file.
pub struct Job<'a> {
    /// The mark.
    pub mark: &'a Mark,
    /// The values of the text fields.
    pub facts: &'a Facts,
    /// Raised to stop: ends the work at the next frame.
    pub cancel: &'a Arc<AtomicBool>,
    /// The largest file the copy may be, in octets.
    pub max_bytes: u64,
    /// The `ffmpeg` program, for an MP4.
    pub ffmpeg: Option<&'a Path>,
}

impl Job<'_> {
    fn check(&self) -> Result<(), MarkError> {
        if self.cancel.load(Ordering::Acquire) {
            Err(MarkError::Cancelled)
        } else {
            Ok(())
        }
    }
}

fn cannot(reason: &'static str) -> MarkError {
    MarkError::CannotBeMarked(reason)
}

fn animation_error(error: &AnimationError) -> MarkError {
    match error {
        AnimationError::Cancelled => MarkError::Cancelled,
        AnimationError::TooLarge => MarkError::TooLarge,
        _ => MarkError::Encode,
    }
}

// ---- GIF ---------------------------------------------------------------------------------------

/// The frames of a GIF composed on its canvas, one after the other.
struct GifFrames {
    decoder: gif::Decoder<BufReader<File>>,
    size: (usize, usize),
    canvas: Vec<u8>,
    saved: Option<Vec<u8>>,
    pending: Option<(DisposalMethod, (usize, usize, usize, usize))>,
}

impl GifFrames {
    fn open(path: &Path) -> Result<Self, MarkError> {
        let file = File::open(path).map_err(|_| MarkError::Unreadable)?;
        let mut options = DecodeOptions::new();
        options.set_color_output(ColorOutput::RGBA);
        options.set_memory_limit(MemoryLimit::Bytes(
            std::num::NonZeroU64::new(DECODER_MEMORY).unwrap_or(std::num::NonZeroU64::MIN),
        ));
        let decoder = options
            .read_info(BufReader::new(file))
            .map_err(|_| cannot("the GIF cannot be decoded"))?;
        let size = (usize::from(decoder.width()), usize::from(decoder.height()));
        if size.0 == 0 || size.1 == 0 || size.0.max(size.1) > MAX_SIDE as usize {
            return Err(cannot("the GIF is empty or larger than 4096 pixels"));
        }
        Ok(Self {
            decoder,
            size,
            canvas: vec![0; size.0 * size.1 * 4],
            saved: None,
            pending: None,
        })
    }

    /// Whether the global palette has no colour: every entry gray.
    fn gray_palette(&self) -> bool {
        self.decoder.global_palette().is_some_and(|table| {
            table
                .as_chunks::<3>()
                .0
                .iter()
                .all(|c| c[0] == c[1] && c[1] == c[2])
        })
    }

    /// The next frame as RGB (a transparent pixel is black) and its delay in hundredths of a
    /// second; `None` after the last.
    fn next_rgb(&mut self, rgb: &mut Vec<u8>) -> Result<Option<u16>, MarkError> {
        let (width, height) = self.size;
        match self.pending.take() {
            Some((DisposalMethod::Background, (left, top, w, h))) => {
                for y in top..(top + h).min(height) {
                    let row = (y * width + left) * 4;
                    let end = row + w.min(width - left) * 4;
                    self.canvas[row..end].fill(0);
                }
            }
            Some((DisposalMethod::Previous, _)) => {
                if let Some(saved) = self.saved.take() {
                    self.canvas = saved;
                }
            }
            _ => {}
        }
        let frame = match self.decoder.read_next_frame() {
            Ok(Some(frame)) => frame,
            Ok(None) => return Ok(None),
            Err(_) => return Err(cannot("a frame of the GIF cannot be decoded")),
        };
        let (left, top) = (usize::from(frame.left), usize::from(frame.top));
        let (w, h) = (usize::from(frame.width), usize::from(frame.height));
        if frame.buffer.len() < w * h * 4 {
            return Err(cannot("a frame of the GIF cannot be decoded"));
        }
        if frame.dispose == DisposalMethod::Previous {
            self.saved = Some(self.canvas.clone());
        }
        let columns = w.min(width.saturating_sub(left));
        for y in 0..h.min(height.saturating_sub(top)) {
            for x in 0..columns {
                let from = (y * w + x) * 4;
                if frame.buffer[from + 3] != 0 {
                    let to = ((top + y) * width + left + x) * 4;
                    self.canvas[to..to + 4].copy_from_slice(&frame.buffer[from..from + 4]);
                }
            }
        }
        self.pending = Some((frame.dispose, (left, top, w, h)));
        let delay = frame.delay;
        rgb.clear();
        rgb.extend(
            self.canvas
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2]]),
        );
        Ok(Some(delay))
    }
}

/// Where the frames the palette looks at are: `wanted` positions evenly spaced over `count` frames.
fn sampled(count: usize, position: usize) -> bool {
    let wanted = PALETTE_FRAMES.min(count);
    if wanted <= 1 {
        return position == 0;
    }
    (0..wanted).any(|n| n * (count - 1) / (wanted - 1) == position)
}

/// Writes the copy of the GIF `source` with the mark to `destination`, which must not exist.
///
/// # Errors
///
/// [`MarkError`]; the destination may be left half written, and is the caller's to delete.
#[allow(
    clippy::too_many_lines,
    reason = "three passes over the frames: count, palette, write"
)]
pub fn mark_gif(source: &Path, destination: &Path, job: &Job<'_>) -> Result<(), MarkError> {
    let mut frames = GifFrames::open(source)?;
    // `open` refused a canvas of more than MAX_SIDE pixels a side.
    let (width, height) = (
        u32::try_from(frames.size.0).unwrap_or(0),
        u32::try_from(frames.size.1).unwrap_or(0),
    );
    let gray_source = frames.gray_palette();
    let overlay = job.mark.overlay(job.facts, width, height)?;
    // Pass 1: how many frames, and their delays; proves that every frame decodes.
    let mut rgb = Vec::new();
    let mut delays: Vec<u16> = Vec::new();
    while let Some(delay) = frames.next_rgb(&mut rgb)? {
        job.check()?;
        delays.push(delay);
        if delays.len() > MAX_FRAMES {
            return Err(cannot("the GIF has more than 20000 frames"));
        }
    }
    if delays.is_empty() {
        return Err(cannot("the GIF has no frame"));
    }
    let palette = if gray_source && overlay.is_neutral() {
        Palette::gray()
    } else {
        // Pass 2: the palette of evenly spaced marked frames, the mark counted once more with its
        // own weight so a small mark keeps its colours.
        let mut frames = GifFrames::open(source)?;
        let mut histogram = Histogram::default();
        let mut position = 0;
        while frames.next_rgb(&mut rgb)?.is_some() {
            job.check()?;
            if sampled(delays.len(), position) {
                overlay
                    .blend(&mut rgb, 3, 255)
                    .map_err(MarkError::Watermark)?;
                histogram.add_rgb(&rgb, (rgb.len() / 3 / PALETTE_PIXELS).max(1));
                add_region(&mut histogram, &rgb, &overlay, (width, height));
            }
            position += 1;
        }
        histogram.palette(256)
    };
    // Pass 3: the frames, each with its delay.
    let file = File::create_new(destination).map_err(|_| MarkError::Write)?;
    let mut writer = GifWriter::new(BufWriter::new(file), width, height, &palette, 1)
        .map_err(|e| animation_error(&e))?;
    let mut frames = GifFrames::open(source)?;
    let mut indices = Vec::new();
    let mut position = 0;
    while let Some(delay) = frames.next_rgb(&mut rgb)? {
        job.check()?;
        overlay
            .blend(&mut rgb, 3, 255)
            .map_err(MarkError::Watermark)?;
        if palette.is_gray() {
            indices.clear();
            indices.extend(
                rgb.as_chunks::<3>()
                    .0
                    .iter()
                    .map(|p| luma(p[0], p[1], p[2])),
            );
        } else {
            palette.map_rgb(&rgb, &mut indices);
        }
        writer
            .write_frame_delay(&indices, delay)
            .map_err(|e| animation_error(&e))?;
        if writer.bytes_written() > job.max_bytes {
            return Err(MarkError::TooLarge);
        }
        position += 1;
    }
    if position != delays.len() {
        return Err(cannot("the GIF changed while it was being marked"));
    }
    let mut buffered = writer.finish().map_err(|e| animation_error(&e))?;
    buffered.flush().map_err(|_| MarkError::Write)?;
    buffered
        .into_inner()
        .map_err(|_| MarkError::Write)?
        .sync_all()
        .map_err(|_| MarkError::Write)
}

/// Counts the rectangle of the mark once more in the histogram, sampled up to [`PALETTE_PIXELS`].
fn add_region(histogram: &mut Histogram, rgb: &[u8], overlay: &Overlay, size: (u32, u32)) {
    let (left, top, w, h) = overlay.bounds();
    let (width, height) = (size.0 as usize, size.1 as usize);
    let (left, top) = ((left as usize).min(width), (top as usize).min(height));
    let (w, h) = (
        (w as usize).min(width - left),
        (h as usize).min(height - top),
    );
    if w == 0 || h == 0 {
        return;
    }
    let mut region = Vec::with_capacity(w * h * 3);
    for row in top..top + h {
        let start = (row * width + left) * 3;
        region.extend_from_slice(&rgb[start..start + w * 3]);
    }
    histogram.add_rgb(&region, (w * h / PALETTE_PIXELS).max(1));
}

// ---- MP4 ---------------------------------------------------------------------------------------

/// Longest the program may take to describe a file.
const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(15);

/// The size and speed of the video of `source`, read from what `ffmpeg -i` prints.
fn describe(program: &Path, source: &Path) -> Result<(u32, u32, u32), MarkError> {
    let mut child = mp4::command(program)
        .args(["-hide_banner", "-i"])
        .arg(source)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| cannot("the ffmpeg program could not be started"))?;
    let mut stderr = child.stderr.take();
    let reader = std::thread::spawn(move || {
        let mut text = Vec::new();
        if let Some(pipe) = stderr.as_mut() {
            let _ = pipe.take(mp4::STDERR_LIMIT as u64).read_to_end(&mut text);
        }
        text
    });
    let deadline = Instant::now() + DESCRIBE_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break;
            }
        }
    }
    let text = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
    parse_video(&text).ok_or_else(|| cannot("the video cannot be described by ffmpeg"))
}

/// Width, height and frames per second of the first video stream in the text `ffmpeg -i` printed.
pub(crate) fn parse_video(text: &str) -> Option<(u32, u32, u32)> {
    let line = text.lines().find(|line| line.contains("Video:"))?;
    let words: Vec<&str> = line.split_whitespace().collect();
    let size = words.iter().find_map(|word| {
        let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
        let (w, h) = word.split_once('x')?;
        let (w, h) = (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?);
        (w >= 16 && h >= 16).then_some((w, h))
    })?;
    let fps = words.iter().enumerate().find_map(|(n, word)| {
        if word.trim_end_matches(',') == "fps" && n > 0 {
            words[n - 1].parse::<f64>().ok()
        } else {
            None
        }
    })?;
    if !(0.5..=60.0).contains(&fps) {
        return None;
    }
    // 0.5 to 60: the conversion cannot overflow or go negative.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let fps = (fps.round() as u32).max(1);
    Some((size.0, size.1, fps))
}

/// Writes the copy of the MP4 `source` with the mark to `destination` through `ffmpeg`: decoded to
/// raw frames, marked, and encoded again as the export encodes (a second lossy generation).
///
/// # Errors
///
/// [`MarkError`]; the destination may be left half written, and is the caller's to delete.
pub fn mark_mp4(source: &Path, destination: &Path, job: &Job<'_>) -> Result<(), MarkError> {
    let program = job.ffmpeg.ok_or(cannot(
        "an MP4 can be marked only through ffmpeg, which is not configured",
    ))?;
    let (width, height, fps) = describe(program, source)?;
    if width.max(height) > MAX_SIDE {
        return Err(cannot("the video is larger than 4096 pixels"));
    }
    let overlay = job.mark.overlay(job.facts, width, height)?;
    let mut decoder = mp4::command(program)
        .args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(source)
        .args(["-an", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| cannot("the ffmpeg program could not be started"))?;
    let Some(mut pipe) = decoder.stdout.take() else {
        let _ = decoder.kill();
        return Err(cannot("the video cannot be decoded"));
    };
    let result = encode_marked(
        program,
        destination,
        job,
        &overlay,
        (width, height, fps),
        &mut pipe,
    );
    let _ = decoder.kill();
    let _ = decoder.wait();
    result
}

fn encode_marked(
    program: &Path,
    destination: &Path,
    job: &Job<'_>,
    overlay: &Overlay,
    (width, height, fps): (u32, u32, u32),
    pipe: &mut impl Read,
) -> Result<(), MarkError> {
    let arguments = mp4::arguments(PixelFormat::Rgb24, width, height, fps, destination);
    let mut encoder = mp4::Encoder::spawn(
        program,
        &arguments,
        Arc::clone(job.cancel),
        mp4::ENCODE_TIMEOUT,
    )
    .map_err(|e| animation_error(&e))?;
    let mut frame = vec![0_u8; width as usize * height as usize * 3];
    let mut count = 0_usize;
    loop {
        job.check()?;
        let mut filled = 0;
        while filled < frame.len() {
            match pipe.read(&mut frame[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(_) => return Err(cannot("the video cannot be decoded")),
            }
        }
        if filled == 0 {
            break;
        }
        if filled < frame.len() {
            return Err(cannot("the video ends in the middle of a frame"));
        }
        count += 1;
        if count > MAX_FRAMES {
            return Err(cannot("the video has more than 20000 frames"));
        }
        overlay
            .blend(&mut frame, 3, 255)
            .map_err(MarkError::Watermark)?;
        encoder
            .write_frame(&frame)
            .map_err(|e| animation_error(&e))?;
    }
    if count == 0 {
        return Err(cannot("the video has no frame"));
    }
    encoder.finish().map_err(|e| animation_error(&e))?;
    if std::fs::metadata(destination).map_or(0, |m| m.len()) > job.max_bytes {
        return Err(MarkError::TooLarge);
    }
    Ok(())
}

// ---- the product -------------------------------------------------------------------------------

/// A temporary file that is deleted unless it was moved into place.
struct Partial(PathBuf);

impl Drop for Partial {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl crate::ImageIndex {
    /// Makes the marked copy of the exported animation `product` by decoding it
    /// ([the module](self)): the copy is the marked file of the product, whole or not at all, and the
    /// original is only read. A copy that exists is returned as it is. It decodes and encodes the
    /// whole animation: for a low-priority thread, never for a request.
    ///
    /// # Errors
    ///
    /// [`MarkError::CannotBeMarked`] when the file cannot be decoded (it is then not publishable under
    /// a public watermark scope), [`MarkError::Cancelled`], [`MarkError::TooLarge`] and the others.
    pub fn mark_animation(
        &self,
        product: &IndexedProduct,
        mark: &Mark,
        cancel: &Arc<AtomicBool>,
    ) -> Result<PathBuf, MarkError> {
        let cache_directory = (self.shared.directories)(Area::Cache);
        if let Some(path) = marked_file(&cache_directory, &product.entry.id, mark) {
            self.shared
                .marking
                .note_ready(mark.hash(), &product.entry.id);
            return Ok(path);
        }
        let format = product.entry.format.as_deref().unwrap_or_default();
        if product.entry.media != Media::Image
            || product.entry.product_type != super::KIND
            || !matches!(format, "gif" | "mp4")
        {
            return Err(cannot("the product is not an exported animation"));
        }
        let settings = self.shared.animations.settings();
        let ffmpeg = mp4::check_path(&settings.ffmpeg_path).ok();
        let source = (self.shared.directories)(product.area).join(&product.path);
        let target = cache::marked_path(&cache_directory, &product.entry.id, mark.hash(), format)
            .ok_or(MarkError::Write)?;
        let parent = target.parent().ok_or(MarkError::Write)?;
        swr_core::permissions::create_data_dirs(parent).map_err(|_| MarkError::Write)?;
        let partial = Partial(parent.join(format!(
            ".marking-{}-{}{}",
            std::process::id(),
            SEQUENCE.fetch_add(1, Ordering::Relaxed),
            swr_storage::layout::PARTIAL_SUFFIX
        )));
        let facts = mark.facts(&product.entry);
        let job = Job {
            mark,
            facts: &facts,
            cancel,
            max_bytes: settings.max_export_bytes,
            ffmpeg: ffmpeg.as_deref(),
        };
        if format == "gif" {
            mark_gif(&source, &partial.0, &job)?;
        } else {
            mark_mp4(&source, &partial.0, &job)?;
        }
        std::fs::rename(&partial.0, &target).map_err(|_| MarkError::Write)?;
        let _ = cache::remove_stale_marked(&cache_directory, &product.entry.id, Some(mark.hash()));
        self.shared
            .marking
            .note_ready(mark.hash(), &product.entry.id);
        Ok(target)
    }
}
