// SPDX-License-Identifier: GPL-3.0-or-later

//! The marked files (task 394, ADR-043): a copy of an image with the watermark of
//! `images.watermark` burned in, written as a **separate file**. The original is only read.
//!
//! A [`Mark`] is the watermark of the configuration ready to be drawn, with its hash. The marked file
//! of a product is a rendition: it is in the rendition directory of the product
//! (`marked-<hash>.<extension>`, [`swr_storage::cache::marked_path`]), so it is never a product of its
//! own and is deleted when the product is removed or its image changes. [`marked_file`] is the one
//! question a server has to ask: the marked file of the current watermark, or nothing.

mod download;
mod logo;
mod mark_cache;
mod marker;
mod preview;
mod views;

use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use image_webp::{ColorType, WebPEncoder};
use swr_config::{Watermark, WatermarkAlign, WatermarkLogoPosition, WatermarkMode};
use swr_image_proc::watermark::{
    Align, Anchor, Font, Logo, LogoPosition, LogoStyle, Mode, Outline, Overlay, Placement, Profile,
    Shadow, Text, WatermarkError,
};
use swr_image_proc::{Facts, Image};
use swr_storage::files::checksum_of;
use swr_storage::index::{IndexEntry, IndexedProduct, Media};
use swr_storage::{Area, cache};

pub use download::DownloadError;
pub use logo::{
    LOGO_DIRECTORY, LogoError, MAX_LOGO_BYTES, MAX_STORED_LOGOS, decode_logo, prune_logos,
    store_logo,
};
pub use mark_cache::MarkCache;
pub(crate) use marker::Marking;
pub use marker::{
    DEFAULT_PER_MINUTE, MarkingPlan, MarkingSource, MarkingState, MarkingStatus, PublishedTest,
    Swept, Wanted, sweep,
};
pub use preview::{MAX_PREVIEW_SIDE, MIN_PREVIEW_SIDE, Preview, SampleShape, render_preview};
pub use views::view_id;
pub(crate) use views::{Views, resolve};

use crate::compaction::is_webp;
use crate::coverage::RowMask;
use crate::gif_source::is_gif;
use crate::normalize::{is_jpeg, readable};
use crate::rendition::RenditionError;
use crate::rendition::decode::decode_samples_any;
use crate::thumbnails::MAX_ORIGINAL_BYTES;

/// Why there is no marked file. The original is never an answer in its place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MarkError {
    /// The logo of the watermark.
    Logo(LogoError),
    /// The watermark cannot be drawn.
    Watermark(WatermarkError),
    /// A value of the configuration the validation refuses.
    Settings,
    /// The product is not a still image (an animation is marked while it is made, task 395).
    NotAStillImage,
    /// The image cannot be decoded.
    Decode(RenditionError),
    /// The image cannot be read.
    Unreadable,
    /// The image was replaced while it was being marked; the new one has to be marked.
    Changed,
    /// The marked image cannot be encoded.
    Encode,
    /// The marked file cannot be written.
    Write,
    /// The animation cannot be marked: its frames cannot be decoded (task 395). It is not publishable
    /// under a public watermark scope.
    CannotBeMarked(&'static str),
    /// The job was cancelled while the marked copy was made.
    Cancelled,
    /// The marked copy is larger than the largest exported file.
    TooLarge,
}

impl MarkError {
    /// Fixed English text for the log and the operator.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Logo(error) => error.reason(),
            Self::Watermark(error) => error.reason(),
            Self::Settings => "the watermark settings are not valid",
            Self::NotAStillImage => "the product is not a still image",
            Self::Decode(error) => error.reason(),
            Self::Unreadable => "the image cannot be read",
            Self::Changed => "the image changed while it was being marked",
            Self::Encode => "the marked image cannot be encoded",
            Self::Write => "the marked file cannot be written",
            Self::CannotBeMarked(reason) => reason,
            Self::Cancelled => "the marked copy was cancelled",
            Self::TooLarge => "the marked copy is larger than the largest exported file",
        }
    }
}

impl From<WatermarkError> for MarkError {
    fn from(error: WatermarkError) -> Self {
        Self::Watermark(error)
    }
}

/// The watermark of the configuration, ready to be drawn on any number of images.
#[derive(Clone, Debug)]
pub struct Mark {
    profile: Profile,
    logo: Option<Logo>,
    station: String,
    hash: String,
}

impl Mark {
    /// The mark `settings` describe, whatever their scope (the caller asks the scope whether a mark
    /// is wanted). `station` is the name of the station, for the field of that name, and `logos` the
    /// directory of the stored logos ([`LOGO_DIRECTORY`]).
    ///
    /// # Errors
    ///
    /// [`MarkError::Logo`] or [`MarkError::Settings`].
    pub fn new(settings: &Watermark, station: &str, logos: &Path) -> Result<Self, MarkError> {
        let (logo, digest) = if settings.mode == WatermarkMode::Text {
            (None, String::new())
        } else {
            let (logo, digest) =
                logo::load_logo(logos, &settings.logo.file).map_err(MarkError::Logo)?;
            (Some(logo), digest)
        };
        let profile = profile_of(settings, digest).ok_or(MarkError::Settings)?;
        let hash = checksum_of(profile.canonical(station).as_bytes())[..cache::MARKED_HASH_LENGTH]
            .to_owned();
        Ok(Self {
            profile,
            logo,
            station: station.to_owned(),
            hash,
        })
    }

    /// The hash that names the files of this mark: another one for anything that changes how the
    /// mark looks.
    #[must_use]
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// The values of the text fields for the product `entry`: its satellite, its title (else the rule
    /// that made it, else its type), its channel, its region and its time in UTC.
    #[must_use]
    pub fn facts(&self, entry: &IndexEntry) -> Facts {
        let product = entry.title.as_ref().or(entry.rule.as_ref());
        self.facts_of(
            entry.satellite.as_deref(),
            product.unwrap_or(&entry.product_type),
            entry.channel.as_deref(),
            entry.region.as_deref(),
            entry.product_time,
        )
    }

    /// The values of the text fields from what an entry says: the animation jobs (task 395) know them
    /// before the product they make is in the index.
    #[must_use]
    pub fn facts_of(
        &self,
        satellite: Option<&str>,
        product: &str,
        channel: Option<&str>,
        region: Option<&str>,
        product_time: SystemTime,
    ) -> Facts {
        let time = swr_storage::layout::utc_timestamp(product_time)
            .get(..16)
            .map(|minute| format!("{} UTC", minute.replace('T', " ")))
            .unwrap_or_default();
        Facts::new([
            ("station".to_owned(), self.station.clone()),
            (
                "satellite".to_owned(),
                satellite.unwrap_or_default().to_uppercase(),
            ),
            ("product".to_owned(), product.to_owned()),
            ("channel".to_owned(), channel.unwrap_or_default().to_owned()),
            ("region".to_owned(), region.unwrap_or_default().to_owned()),
            ("time".to_owned(), time),
        ])
    }

    /// The mark drawn once for images of `width` by `height` pixels: for the frames of an animation
    /// or a preview.
    ///
    /// # Errors
    ///
    /// [`WatermarkError`].
    pub fn overlay(
        &self,
        facts: &Facts,
        width: u32,
        height: u32,
    ) -> Result<Overlay, WatermarkError> {
        Overlay::render(&self.profile, facts, self.logo.as_ref(), width, height)
    }
}

/// The profile of the engine for `settings`; `None` for a font or a colour that cannot be read.
fn profile_of(settings: &Watermark, logo: String) -> Option<Profile> {
    let colour = swr_config::watermark_colour;
    let text = &settings.text;
    let (column, row) = settings.placement.anchor.cell();
    Some(Profile {
        mode: match settings.mode {
            WatermarkMode::Text => Mode::Text,
            WatermarkMode::TextAndLogo => Mode::TextAndLogo,
            WatermarkMode::Logo => Mode::Logo,
        },
        text: Text {
            content: text.content.clone(),
            font: Font::of(&text.font, text.bold)?,
            size: text.size.0,
            colour: colour(&text.colour)?,
            opacity: text.opacity.0,
            align: match text.align {
                WatermarkAlign::Left => Align::Left,
                WatermarkAlign::Center => Align::Center,
                WatermarkAlign::Right => Align::Right,
            },
            wrap: text.wrap,
            outline: if text.outline.enabled {
                Some(Outline {
                    width: text.outline.width.0,
                    colour: colour(&text.outline.colour)?,
                })
            } else {
                None
            },
        },
        shadow: if settings.shadow.enabled {
            Some(Shadow {
                offset_x: settings.shadow.offset_x.0,
                offset_y: settings.shadow.offset_y.0,
                blur: settings.shadow.blur.0,
                colour: colour(&settings.shadow.colour)?,
                opacity: settings.shadow.opacity.0,
            })
        } else {
            None
        },
        logo: (settings.mode != WatermarkMode::Text).then_some(LogoStyle {
            digest: logo,
            scale: settings.logo.scale.0,
            opacity: settings.logo.opacity.0,
            position: match settings.logo.position {
                WatermarkLogoPosition::Left => LogoPosition::Left,
                WatermarkLogoPosition::Right => LogoPosition::Right,
                WatermarkLogoPosition::Above => LogoPosition::Above,
                WatermarkLogoPosition::Below => LogoPosition::Below,
            },
            spacing: settings.logo.spacing.0,
        }),
        placement: Placement {
            x: settings.placement.x.0,
            y: settings.placement.y.0,
            width: settings.placement.width.0,
            height: settings.placement.height.0,
            anchor: Anchor { column, row },
            margin: settings.placement.margin.0,
        },
        repeat: settings.repeat.enabled.then_some(settings.repeat.gap.0),
    })
}

/// The format of a marked file: the one of its source; PNG for a GIF still and any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Format {
    Png,
    Jpeg,
    WebP,
}

impl Format {
    fn of(source: &[u8]) -> Self {
        if is_webp(source) {
            Self::WebP
        } else if is_jpeg(source) {
            Self::Jpeg
        } else {
            Self::Png
        }
    }

    fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::WebP => "webp",
        }
    }

    fn encode(self, image: &Image, jpeg_quality: u8) -> Result<Vec<u8>, MarkError> {
        let (width, height, channels) = (image.width(), image.height(), image.channels());
        match self {
            // The PNG keeps the depth of the image; no text chunk.
            Self::Png => Ok(crate::enhance::png::encode(image, None)),
            Self::Jpeg => crate::rendition::encode::tile(
                &image.display_samples(),
                width,
                height,
                channels,
                jpeg_quality,
            )
            .map_err(|_| MarkError::Encode),
            Self::WebP => {
                let colour = match channels {
                    1 => ColorType::L8,
                    3 => ColorType::Rgb8,
                    _ => ColorType::Rgba8,
                };
                let mut out = Vec::new();
                WebPEncoder::new(&mut out)
                    .encode(&image.display_samples(), width, height, colour)
                    .map_err(|_| MarkError::Encode)?;
                Ok(out)
            }
        }
    }
}

/// Whether a GIF has a second frame.
fn is_animated(file: &[u8]) -> bool {
    is_gif(file)
        && gif::DecodeOptions::new()
            .read_info(Cursor::new(file))
            .is_ok_and(|mut decoder| {
                matches!(decoder.next_frame_info(), Ok(Some(_)))
                    && matches!(decoder.next_frame_info(), Ok(Some(_)))
            })
}

/// What tells that a file was replaced.
fn stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = std::fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}

/// The marked file of product `id` for `mark` under the cache directory, or `None` when it was not
/// made yet. A file of another watermark is never the answer.
#[must_use]
pub fn marked_file(cache: &Path, id: &str, mark: &Mark) -> Option<PathBuf> {
    cache::find_marked(cache, id, &mark.hash)
}

/// A still image to mark.
#[derive(Clone, Copy, Debug)]
pub struct Source<'a> {
    /// The file of the image, only ever read.
    pub path: &'a Path,
    /// The identifier of its product.
    pub id: &'a str,
    /// The values of the text fields ([`Mark::facts`]).
    pub facts: &'a Facts,
    /// The lines that were never received: transparent in the marked file, as in every rendition of
    /// an incomplete image. [`RowMask::none`] for a whole image.
    pub missing: &'a RowMask,
}

/// `image` as RGBA without the lines `missing` marks.
fn without_missing(image: &Image, missing: &RowMask) -> Result<Image, MarkError> {
    let (width, height) = (image.width(), image.height());
    let channels = usize::from(image.channels());
    let shown = image.display_samples();
    let mut samples = Vec::with_capacity(width as usize * height as usize * 4);
    for (y, row) in shown.chunks_exact(width as usize * channels).enumerate() {
        if missing.is_missing(y) {
            samples.resize(samples.len() + width as usize * 4, 0);
            continue;
        }
        for pixel in row.chunks_exact(channels) {
            samples.extend(
                match *pixel {
                    [r, g, b, a] => [r, g, b, a],
                    [r, g, b] => [r, g, b, 255],
                    _ => [pixel[0], pixel[0], pixel[0], 255],
                }
                .map(u16::from),
            );
        }
    }
    Ok(Image::new_color(width, height, 4, samples).map_err(WatermarkError::from)?)
}

/// Makes the marked file of `source`: decodes it, draws `mark` and writes the copy in the format of
/// the source (`jpeg_quality` for a JPEG) under the cache directory `cache`, whole or not at all. The
/// marked files of other watermarks are deleted afterwards. A file that exists is returned as it is.
///
/// # Errors
///
/// [`MarkError`]; no file is left then.
pub fn apply_watermark(
    source: Source<'_>,
    cache: &Path,
    mark: &Mark,
    jpeg_quality: u8,
) -> Result<PathBuf, MarkError> {
    if let Some(path) = marked_file(cache, source.id, mark) {
        return Ok(path);
    }
    let before = stamp(source.path).ok_or(MarkError::Unreadable)?;
    let mut bytes = Vec::new();
    File::open(source.path)
        .and_then(|file| file.take(MAX_ORIGINAL_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| MarkError::Unreadable)?;
    if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
        return Err(MarkError::Decode(RenditionError::TooLarge));
    }
    if is_animated(&bytes) {
        return Err(MarkError::NotAStillImage);
    }
    let mut format = Format::of(&bytes);
    let samples = readable(bytes)
        .map_err(RenditionError::from)
        .and_then(decode_samples_any)
        .map_err(MarkError::Decode)?;
    let image = if samples.channels == 1 {
        Image::new(samples.width, samples.height, samples.bits, samples.samples)
    } else {
        Image::new_color(
            samples.width,
            samples.height,
            samples.channels,
            samples.samples,
        )
    }
    .map_err(WatermarkError::from)?;
    let image = if source.missing.any() && source.missing.len() == image.height() as usize {
        // A JPEG has no transparency.
        if format == Format::Jpeg {
            format = Format::Png;
        }
        without_missing(&image, source.missing)?
    } else {
        image
    };
    let overlay = mark.overlay(source.facts, image.width(), image.height())?;
    let marked = overlay.mark(image)?;
    let file = format.encode(&marked, jpeg_quality)?;
    drop(marked);
    let path = cache::marked_path(cache, source.id, &mark.hash, format.extension())
        .ok_or(MarkError::Write)?;
    cache::write(&path, &file).map_err(|_| MarkError::Write)?;
    // The renditions of a product are deleted when its file is replaced; a copy of the previous file
    // written after that must not stay.
    if stamp(source.path) != Some(before) {
        let _ = std::fs::remove_file(&path);
        return Err(MarkError::Changed);
    }
    let _ = cache::remove_stale_marked(cache, source.id, Some(&mark.hash));
    Ok(path)
}

impl crate::ImageIndex {
    /// The marked file of `product` for `mark`, or `None` when it was not made yet: the only file a
    /// route under a watermark may serve, and the source of every rendition it serves.
    #[must_use]
    pub fn marked_file(&self, product: &IndexedProduct, mark: &Mark) -> Option<PathBuf> {
        let cache = (self.shared.directories)(Area::Cache);
        marked_file(&cache, &product.entry.id, mark)
    }

    /// Makes the marked file of `product` ([`apply_watermark`]). It decodes and encodes a whole image:
    /// for a low-priority thread, never for a request.
    ///
    /// # Errors
    ///
    /// [`MarkError`].
    pub fn mark_product(
        &self,
        product: &IndexedProduct,
        mark: &Mark,
        jpeg_quality: u8,
    ) -> Result<PathBuf, MarkError> {
        if product.entry.media != Media::Image {
            return Err(MarkError::NotAStillImage);
        }
        let path = apply_watermark(
            Source {
                path: &(self.shared.directories)(product.area).join(&product.path),
                id: &product.entry.id,
                facts: &mark.facts(&product.entry),
                missing: &crate::rendition::row_mask_of(&self.shared, product),
            },
            &(self.shared.directories)(Area::Cache),
            mark,
            jpeg_quality,
        )?;
        self.shared
            .marking
            .note_ready(mark.hash(), &product.entry.id);
        Ok(path)
    }
}

#[cfg(test)]
mod tests;
