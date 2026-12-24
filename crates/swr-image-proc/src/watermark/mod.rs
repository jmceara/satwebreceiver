// SPDX-License-Identifier: GPL-3.0-or-later

//! The watermark engine (task 394, ADR-043): a mark of text, a logo or both, drawn into the pixels.
//!
//! [`Overlay::render`] draws the mark of a [`Profile`] once for an image size; the overlay is then
//! laid over an [`Image`] ([`Overlay::mark`]) or over the raw samples of any number of frames of that
//! size ([`Overlay::blend`]). Pure functions: nothing here reads a file or the clock.
//!
//! The mark is drawn in a layer as large as the mark, of at most [`MAX_LAYER_PIXELS`]; a larger mark
//! is drawn at a whole fraction of its size and enlarged while it is blended, so the memory is
//! bounded for any profile. The layer has 16 bits per channel and the blending is integer
//! arithmetic at the depth of the image.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // Coordinates and samples of an image of at most `MAX_PIXELS` pixels.

mod font;
mod profile;
mod raster;

pub use font::{FAMILIES, Font};
pub use profile::{
    Align, Anchor, ENGINE_VERSION, FIELDS, LogoPosition, LogoStyle, Mode, Outline, Placement,
    Profile, Shadow, Text, TextError, expand, uses_field,
};

use crate::image::{Image, ImageError};
use crate::legend::Facts;

/// Most pixels of the layer a mark is drawn in.
pub const MAX_LAYER_PIXELS: usize = 4 * 1024 * 1024;
/// Longest side of a logo, in pixels.
pub const MAX_LOGO_SIDE: u32 = 2048;
/// Smallest text drawn, in pixels: a mark on a tiny image is unreadable, never absent.
const MIN_TEXT_PIXELS: f32 = 1.0;
/// Text sizes in the height of a logo that has no text: the unit of the shadow of a logo alone.
const LOGO_UNITS: f32 = 10.0;
/// Halvings of the search of the largest size that fits.
const FIT_STEPS: usize = 24;
/// How far a blur reaches, as a multiple of its radius.
const BLUR_REACH: f32 = 1.5;
/// Full scale of a channel of the layer.
const FULL: u64 = 65_535;

/// Why an image was not marked. No image is given back then: an unmarked copy must never pass for a
/// marked one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WatermarkError {
    /// The text cannot be read.
    Text(TextError),
    /// The profile needs a logo and none was given.
    LogoMissing,
    /// The mark is empty: a text whose fields have no value, or a mark that is wholly transparent.
    NothingToDraw,
    /// The samples are not those of an image of the size of the overlay.
    Size,
    /// The image has no pixel or more than [`MAX_PIXELS`](crate::MAX_PIXELS), or a font is damaged.
    Unsupported,
}

impl WatermarkError {
    /// Fixed English text for the log and the operator.
    #[must_use]
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Text(TextError::Unbalanced) => {
                "the text of the watermark has an unbalanced brace"
            }
            Self::Text(TextError::UnknownField(_)) => {
                "the text of the watermark has an unknown field"
            }
            Self::LogoMissing => "the logo of the watermark is missing",
            Self::NothingToDraw => "the watermark is empty for this image",
            Self::Size => "the image does not have the size the watermark was made for",
            Self::Unsupported => "the image cannot be marked",
        }
    }
}

impl From<TextError> for WatermarkError {
    fn from(error: TextError) -> Self {
        Self::Text(error)
    }
}

impl From<ImageError> for WatermarkError {
    fn from(_: ImageError) -> Self {
        Self::Unsupported
    }
}

/// The pixels of a logo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Logo {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Logo {
    /// A logo of 8-bit red, green, blue and alpha (not premultiplied); `None` when the size does not
    /// match the pixels, a side is zero or over [`MAX_LOGO_SIDE`].
    #[must_use]
    pub fn new(width: u32, height: u32, pixels: Vec<u8>) -> Option<Self> {
        let valid = (1..=MAX_LOGO_SIDE).contains(&width)
            && (1..=MAX_LOGO_SIDE).contains(&height)
            && pixels.len() == width as usize * height as usize * 4;
        valid.then_some(Self {
            width,
            height,
            pixels,
        })
    }

    /// Width and height in pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Red, green, blue and alpha of every pixel.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The pixels as premultiplied fractions.
    fn premultiplied(&self) -> Vec<[f32; 4]> {
        self.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| {
                let alpha = f32::from(p[3]) / 255.0;
                let colour = |c: u8| f32::from(c) / 255.0 * alpha;
                [colour(p[0]), colour(p[1]), colour(p[2]), alpha]
            })
            .collect()
    }
}

/// `value` as a finite number within bounds: the configuration checks them, the engine does not
/// depend on it.
fn within(value: f64, min: f64, max: f64) -> f32 {
    if value.is_finite() {
        value.clamp(min, max) as f32
    } else {
        min as f32
    }
}

/// The parts of a mark at a given text size, in text sizes: the letters and the logo inside the room
/// the outline and the shadow need.
struct Layout {
    block: font::Block,
    text_at: (f32, f32),
    logo_at: (f32, f32),
    logo_size: (f32, f32),
    width: f32,
    height: f32,
}

/// What the layout of a profile depends on, but the size.
struct Plan<'a> {
    face: font::Face,
    lines: Vec<String>,
    wrap: bool,
    slack: f32,
    /// The logo with its aspect (width over height).
    logo: Option<(&'a LogoStyle, f32)>,
    /// The room on the left, the top, the right and the bottom for the outline and the shadow.
    room: [f32; 4],
}

impl Plan<'_> {
    /// The layout when the rectangle is `limit` text sizes wide.
    fn layout(&self, limit: f32) -> Layout {
        let [left, top, right, bottom] = self.room;
        let limit = limit - left - right;
        // The logo beside a text takes part of the line; its size follows the height of the text.
        let beside = |height: f32| {
            self.logo
                .map_or(0.0, |(style, aspect)| match style.position {
                    LogoPosition::Left | LogoPosition::Right => {
                        within(style.scale, 0.1, 20.0) * height * aspect
                            + within(style.spacing, 0.0, 10.0)
                    }
                    LogoPosition::Above | LogoPosition::Below => 0.0,
                })
        };
        let mut block = self.face.layout(&self.lines, None);
        if self.wrap && block.width + beside(block.height) > limit {
            let free = (limit - beside(block.height)).max(0.0);
            block = self.face.layout(&self.lines, Some(free));
        }
        let (tw, th) = (block.width, block.height);
        let mut text_at = (0.0, 0.0);
        let mut logo_at = (0.0, 0.0);
        let mut logo_size = (0.0, 0.0);
        let mut size = (tw, th);
        if let Some((style, aspect)) = self.logo {
            if block.lines.is_empty() {
                logo_size = (LOGO_UNITS * aspect, LOGO_UNITS);
                size = logo_size;
            } else {
                let lh = within(style.scale, 0.1, 20.0) * th;
                let lw = lh * aspect;
                let gap = within(style.spacing, 0.0, 10.0);
                logo_size = (lw, lh);
                match style.position {
                    LogoPosition::Left | LogoPosition::Right => {
                        size = (lw + gap + tw, th.max(lh));
                        text_at.1 = (size.1 - th) / 2.0;
                        logo_at.1 = (size.1 - lh) / 2.0;
                        if style.position == LogoPosition::Left {
                            text_at.0 = lw + gap;
                        } else {
                            logo_at.0 = tw + gap;
                        }
                    }
                    LogoPosition::Above | LogoPosition::Below => {
                        size = (lw.max(tw), lh + gap + th);
                        text_at.0 = (size.0 - tw) * self.slack;
                        logo_at.0 = (size.0 - lw) * self.slack;
                        if style.position == LogoPosition::Above {
                            text_at.1 = lh + gap;
                        } else {
                            logo_at.1 = th + gap;
                        }
                    }
                }
            }
        }
        Layout {
            block,
            text_at: (text_at.0 + left, text_at.1 + top),
            logo_at: (logo_at.0 + left, logo_at.1 + top),
            logo_size,
            width: size.0 + left + right,
            height: size.1 + top + bottom,
        }
    }
}

/// A sample an overlay can be blended into.
pub trait Sample: Copy {
    /// The value.
    fn get(self) -> u64;
    /// The sample of a value that fits.
    fn of(value: u64) -> Self;
}

impl Sample for u8 {
    fn get(self) -> u64 {
        u64::from(self)
    }
    fn of(value: u64) -> Self {
        value.min(u64::from(Self::MAX)) as Self
    }
}

impl Sample for u16 {
    fn get(self) -> u64 {
        u64::from(self)
    }
    fn of(value: u64) -> Self {
        value.min(u64::from(Self::MAX)) as Self
    }
}

/// A mark drawn for the images of one size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Overlay {
    /// The size of the images.
    image: (u32, u32),
    /// Premultiplied red, green, blue and alpha of the layer.
    layer: Vec<[u16; 4]>,
    /// The size of the layer.
    size: (usize, usize),
    /// Image pixels in the side of a pixel of the layer.
    zoom: usize,
    /// Where the mark is in the image.
    at: (usize, usize),
    /// The distance between two repetitions, when the mark is repeated.
    step: Option<(usize, usize)>,
    /// Whether every pixel is a gray.
    neutral: bool,
}

impl Overlay {
    /// Draws the mark of `profile` for images of `width` by `height` pixels. `facts` are the values
    /// of the fields of the text and `logo` the pixels of the logo, which the modes with a logo need.
    ///
    /// # Errors
    ///
    /// [`WatermarkError`]; there is no overlay that draws nothing.
    pub fn render(
        profile: &Profile,
        facts: &Facts,
        logo: Option<&Logo>,
        width: u32,
        height: u32,
    ) -> Result<Self, WatermarkError> {
        if width == 0 || height == 0 || width as usize * height as usize > crate::MAX_PIXELS {
            return Err(WatermarkError::Unsupported);
        }
        let lines = if profile.mode == Mode::Logo {
            Vec::new()
        } else {
            expand(&profile.text.content, facts)?
        };
        let logo = match (profile.mode, &profile.logo, logo) {
            (Mode::Text, _, _) => None,
            (_, Some(style), Some(logo)) => Some((style, logo)),
            _ => return Err(WatermarkError::LogoMissing),
        };
        if lines.is_empty() && logo.is_none() {
            return Err(WatermarkError::NothingToDraw);
        }
        let outline = profile
            .text
            .outline
            .filter(|_| !lines.is_empty())
            .map_or(0.0, |outline| within(outline.width, 0.0, 1.0));
        let shadow = profile.shadow.map(|shadow| {
            (
                within(shadow.offset_x, -5.0, 5.0),
                within(shadow.offset_y, -5.0, 5.0),
                within(shadow.blur, 0.0, 5.0),
            )
        });
        let (dx, dy, reach) = shadow.map_or((0.0, 0.0, 0.0), |(x, y, b)| (x, y, b * BLUR_REACH));
        let plan = Plan {
            face: profile
                .text
                .font
                .open()
                .ok_or(WatermarkError::Unsupported)?,
            lines,
            wrap: profile.text.wrap,
            slack: match profile.text.align {
                Align::Left => 0.0,
                Align::Center => 0.5,
                Align::Right => 1.0,
            },
            logo: logo.map(|(style, logo)| (style, logo.width as f32 / logo.height as f32)),
            room: [
                outline + (reach - dx).max(0.0),
                outline + (reach - dy).max(0.0),
                outline + (reach + dx).max(0.0),
                outline + (reach + dy).max(0.0),
            ],
        };
        let area = rectangle(&profile.placement, width as f32, height as f32);
        let size = fit(&plan, profile, area, height as f32);
        let layout = plan.layout(area.2 / size);

        let pixels = f64::from(layout.width * size) * f64::from(layout.height * size);
        let zoom = (pixels / MAX_LAYER_PIXELS as f64).sqrt().ceil().max(1.0) as usize;
        let layer_size = |length: f32, side: u32| {
            let whole = (length * size / zoom as f32).ceil().max(1.0) as usize;
            // A text of the least size can be wider than a tiny image: the rest is not drawn.
            whole.min((side as usize).div_ceil(zoom))
        };
        let layer_size = (
            layer_size(layout.width, width),
            layer_size(layout.height, height),
        );
        let layer = draw(
            profile,
            &plan,
            &layout,
            size / zoom as f32,
            layer_size,
            outline,
            shadow,
            logo.map(|(_, logo)| logo),
        );
        if layer.iter().all(|pixel| pixel[3] == 0) {
            return Err(WatermarkError::NothingToDraw);
        }
        let neutral = layer
            .iter()
            .all(|pixel| pixel[0] == pixel[1] && pixel[1] == pixel[2]);

        let drawn = (layer_size.0 * zoom, layer_size.1 * zoom);
        let anchor = profile.placement.anchor;
        let gap = profile
            .repeat
            .map(|gap| (within(gap, 0.0, 1.0) * width.min(height) as f32).round() as usize);
        Ok(Self {
            image: (width, height),
            size: layer_size,
            zoom,
            at: (
                place(area.0, area.2, drawn.0, anchor.column, width),
                place(area.1, area.3, drawn.1, anchor.row, height),
            ),
            step: gap.map(|gap| (drawn.0 + gap, drawn.1 + gap)),
            neutral,
            layer,
        })
    }

    /// The rectangle of the mark in the image, with its outline and shadow: left, top, width and
    /// height in pixels (of the one the profile places, when it is repeated).
    #[must_use]
    pub fn bounds(&self) -> (u32, u32, u32, u32) {
        let side = |start: usize, layer: usize, image: u32| {
            (layer * self.zoom).min(image as usize - start.min(image as usize)) as u32
        };
        (
            self.at.0 as u32,
            self.at.1 as u32,
            side(self.at.0, self.size.0, self.image.0),
            side(self.at.1, self.size.1, self.image.1),
        )
    }

    /// Whether the mark has no colour, so it can be drawn into a grayscale image as it is.
    #[must_use]
    pub fn is_neutral(&self) -> bool {
        self.neutral
    }

    /// The mark of the pixel `x`, `y` counted from the corner of the mark.
    fn pixel(&self, x: usize, y: usize) -> [u64; 4] {
        if self.zoom == 1 {
            return self.layer[y * self.size.0 + x].map(u64::from);
        }
        // Bilinear between the centres of the layer pixels, in units of half an image pixel.
        let unit = 2 * self.zoom as i64;
        let split = |v: usize| {
            let position = 2 * v as i64 + 1 - self.zoom as i64;
            (position.div_euclid(unit), position.rem_euclid(unit) as u64)
        };
        let ((x0, fx), (y0, fy)) = (split(x), split(y));
        let unit = unit as u64;
        let mut sum = [0_u64; 4];
        for (row, wy) in [(y0, unit - fy), (y0 + 1, fy)] {
            for (column, wx) in [(x0, unit - fx), (x0 + 1, fx)] {
                let (Ok(row), Ok(column)) = (usize::try_from(row), usize::try_from(column)) else {
                    continue;
                };
                if row < self.size.1 && column < self.size.0 {
                    let pixel = self.layer[row * self.size.0 + column];
                    for (total, value) in sum.iter_mut().zip(pixel) {
                        *total += u64::from(value) * wx * wy;
                    }
                }
            }
        }
        sum.map(|total| (total + unit * unit / 2) / (unit * unit))
    }

    /// Blends the mark into `samples`: an image of the size of the overlay, row by row, of `channels`
    /// interleaved channels (1 gray, 3 colour, 4 colour and alpha) whose full scale is `max`. A mark
    /// with colour becomes its luminance in a gray image ([`Overlay::mark`] makes a colour image
    /// instead).
    ///
    /// # Errors
    ///
    /// [`WatermarkError::Size`] when the samples are not such an image; nothing is changed then.
    pub fn blend<T: Sample>(
        &self,
        samples: &mut [T],
        channels: usize,
        max: u16,
    ) -> Result<(), WatermarkError> {
        let (width, height) = (self.image.0 as usize, self.image.1 as usize);
        if !matches!(channels, 1 | 3 | 4) || samples.len() != width * height * channels {
            return Err(WatermarkError::Size);
        }
        let mark = (self.size.0 * self.zoom, self.size.1 * self.zoom);
        let starts = |at: usize, step: Option<usize>, mark: usize, side: usize| -> Vec<i64> {
            let Some(step) = step else {
                return vec![at as i64];
            };
            let mut first = at as i64;
            while first > 0 {
                first -= step as i64;
            }
            (first..side as i64)
                .step_by(step.max(1))
                .filter(|start| *start + mark as i64 > 0)
                .collect()
        };
        let columns = starts(self.at.0, self.step.map(|s| s.0), mark.0, width);
        let rows = starts(self.at.1, self.step.map(|s| s.1), mark.1, height);
        let inside = |start: i64, mark: usize, side: usize| {
            start.max(0) as usize..((start + mark as i64).max(0) as usize).min(side)
        };
        for top in &rows {
            for y in inside(*top, mark.1, height) {
                for left in &columns {
                    for x in inside(*left, mark.0, width) {
                        let pixel =
                            self.pixel((x as i64 - left) as usize, (y as i64 - top) as usize);
                        if pixel[3] > 0 {
                            let at = (y * width + x) * channels;
                            over(&mut samples[at..at + channels], pixel, u64::from(max));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The image with the mark: the same size, the same depth and channels, but a grayscale image
    /// that gets a mark with colour, or has less than 8 significant bits, becomes an 8-bit image (of
    /// red, green and blue for a mark with colour). The scale, the georeference and the legend are
    /// not kept: a marked image is for the eye.
    ///
    /// # Errors
    ///
    /// [`WatermarkError::Size`] when the image does not have the size of the overlay.
    pub fn mark(&self, image: Image) -> Result<Image, WatermarkError> {
        let (width, height) = (image.width(), image.height());
        if (width, height) != self.image {
            return Err(WatermarkError::Size);
        }
        if image.is_color() || (self.neutral && image.bits() >= 8) {
            let (bits, max, channels) = (image.bits(), image.max_value(), image.channels());
            let mut samples = image.into_samples();
            self.blend(&mut samples, usize::from(channels), max)?;
            return Ok(if channels == 1 {
                Image::new(width, height, bits, samples)?
            } else {
                Image::new_color(width, height, channels, samples)?
            });
        }
        let shown = image.display_samples();
        drop(image);
        let copies = if self.neutral { 1 } else { 3 };
        let mut samples: Vec<u16> = shown
            .iter()
            .flat_map(|&v| std::iter::repeat_n(u16::from(v), copies))
            .collect();
        drop(shown);
        self.blend(&mut samples, copies, 255)?;
        Ok(if copies == 1 {
            Image::new(width, height, 8, samples)?
        } else {
            Image::new_color(width, height, 3, samples)?
        })
    }
}

/// Puts the premultiplied `mark` over one pixel whose full scale is `max`.
fn over<T: Sample>(pixel: &mut [T], mark: [u64; 4], max: u64) {
    let rest = FULL - mark[3];
    if let [value] = pixel {
        let luminance = (299 * mark[0] + 587 * mark[1] + 114 * mark[2] + 500) / 1000;
        *value = T::of((luminance * max + value.get() * rest + FULL / 2) / FULL);
        return;
    }
    if let [r, g, b, alpha] = pixel {
        // Source over destination with a destination that can be transparent itself.
        let below = alpha.get();
        let total = mark[3] * max + below * rest;
        for (value, ink) in [r, g, b].into_iter().zip(mark) {
            let sum = ink * max * max + value.get() * below * rest;
            *value = T::of((sum + total / 2) / total);
        }
        *alpha = T::of((total + FULL / 2) / FULL);
        return;
    }
    for (value, ink) in pixel.iter_mut().zip(mark) {
        *value = T::of((ink * max + value.get() * rest + FULL / 2) / FULL);
    }
}

/// The rectangle of `placement` in pixels (left, top, width, height), kept inside the margin.
fn rectangle(placement: &Placement, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let margin = within(placement.margin, 0.0, 0.25) * width.min(height);
    let span = |start: f64, length: f64, side: f32| {
        let room = side - 2.0 * margin;
        let length = (within(length, 0.0, 1.0) * side).clamp(1.0_f32.min(room), room);
        let start = (within(start, 0.0, 1.0) * side).clamp(margin, margin + room - length);
        (start, length)
    };
    let (x, w) = span(placement.x, placement.width, width);
    let (y, h) = span(placement.y, placement.height, height);
    (x, y, w, h)
}

/// Where a mark of `mark` pixels starts in the `room` that begins at `start`, on one axis of an image
/// of `side` pixels: `part` halves of the free space before it, always inside the image.
fn place(start: f32, room: f32, mark: usize, part: u8, side: u32) -> usize {
    let free = room - mark as f32;
    let at = start + free * f32::from(part.min(2)) / 2.0;
    (at.round().max(0.0) as usize).min((side as usize).saturating_sub(mark))
}

/// The size of the text in pixels: the one the profile asks for when the mark fits in the rectangle,
/// else the largest that does.
fn fit(plan: &Plan<'_>, profile: &Profile, area: (f32, f32, f32, f32), height: f32) -> f32 {
    let fits = |size: f32| {
        let layout = plan.layout(area.2 / size);
        layout.width * size <= area.2 && layout.height * size <= area.3
    };
    let asked = within(profile.text.size, 0.0, 1.0) * height;
    let mut high = if plan.lines.is_empty() {
        area.3 / LOGO_UNITS
    } else if asked > 0.0 {
        asked
    } else {
        area.3
    };
    if fits(high) {
        return high;
    }
    let mut low = 0.0;
    for _ in 0..FIT_STEPS {
        let middle = f32::midpoint(low, high);
        if middle > 0.0 && fits(middle) {
            low = middle;
        } else {
            high = middle;
        }
    }
    low.max(if plan.lines.is_empty() {
        MIN_TEXT_PIXELS / LOGO_UNITS
    } else {
        MIN_TEXT_PIXELS
    })
}

/// Draws the layer: the shadow, over it the outline, the letters and the logo.
#[allow(clippy::too_many_arguments)] // The parts `render` worked out, used once.
fn draw(
    profile: &Profile,
    plan: &Plan<'_>,
    layout: &Layout,
    size: f32,
    (width, height): (usize, usize),
    outline: f32,
    shadow: Option<(f32, f32, f32)>,
    logo: Option<&Logo>,
) -> Vec<[u16; 4]> {
    let mut group = vec![[0_u16; 4]; width * height];
    if !layout.block.lines.is_empty() {
        let mut mask = vec![0.0_f32; width * height];
        plan.face.draw(
            &layout.block,
            size,
            (layout.text_at.0 * size, layout.text_at.1 * size),
            plan.slack,
            |x, y, coverage| {
                if coverage >= raster::LEAST_COVERAGE
                    && let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y))
                    && x < width
                    && y < height
                {
                    let value = &mut mask[y * width + x];
                    *value = value.max(coverage.clamp(0.0, 1.0));
                }
            },
        );
        let opacity = within(profile.text.opacity, 0.0, 1.0);
        if let Some(style) = profile.text.outline.filter(|_| outline > 0.0) {
            let rim = raster::grow(&mask, width, height, outline * size);
            for (pixel, (&rim, &fill)) in group.iter_mut().zip(rim.iter().zip(&mask)) {
                *pixel = quantize(mix(
                    ink(profile.text.colour, fill),
                    ink(style.colour, rim),
                    opacity,
                ));
            }
        } else {
            for (pixel, &fill) in group.iter_mut().zip(&mask) {
                *pixel = quantize(mix(ink(profile.text.colour, fill), [0.0; 4], opacity));
            }
        }
    }
    if let (Some(logo), Some((style, _))) = (logo, plan.logo) {
        let pixels = |length: f32| (length * size).round().max(1.0) as usize;
        let to = (pixels(layout.logo_size.0), pixels(layout.logo_size.1));
        let scaled = raster::resize(
            &logo.premultiplied(),
            (logo.width as usize, logo.height as usize),
            to,
        );
        let opacity = within(style.opacity, 0.0, 1.0);
        let left = (layout.logo_at.0 * size).round().max(0.0) as usize;
        let top = (layout.logo_at.1 * size).round().max(0.0) as usize;
        for (y, row) in scaled.chunks_exact(to.0).enumerate() {
            for (x, pixel) in row.iter().enumerate() {
                if top + y < height && left + x < width {
                    group[(top + y) * width + left + x] = quantize(mix(*pixel, [0.0; 4], opacity));
                }
            }
        }
    }
    if let (Some((dx, dy, blur)), Some(style)) = (shadow, profile.shadow) {
        let (dx, dy) = ((dx * size).round() as i64, (dy * size).round() as i64);
        let mut mask = vec![0_u16; width * height];
        for y in 0..height {
            for x in 0..width {
                let (Ok(fx), Ok(fy)) = (
                    usize::try_from(x as i64 - dx),
                    usize::try_from(y as i64 - dy),
                ) else {
                    continue;
                };
                if fx < width && fy < height {
                    mask[y * width + x] = group[fy * width + fx][3];
                }
            }
        }
        raster::blur(&mut mask, width, height, blur * size);
        let opacity = within(style.opacity, 0.0, 1.0);
        for (pixel, &alpha) in group.iter_mut().zip(&mask) {
            let above = pixel.map(|v| f32::from(v) / FULL as f32);
            let below = ink(style.colour, f32::from(alpha) / FULL as f32 * opacity);
            *pixel = quantize(mix(above, below, 1.0));
        }
    }
    group
}

/// A colour at an opacity, premultiplied.
fn ink(colour: [u8; 3], alpha: f32) -> [f32; 4] {
    let part = |c: u8| f32::from(c) / 255.0 * alpha;
    [part(colour[0]), part(colour[1]), part(colour[2]), alpha]
}

/// `above` over `below`, both premultiplied, the result at `opacity`.
fn mix(above: [f32; 4], below: [f32; 4], opacity: f32) -> [f32; 4] {
    let rest = 1.0 - above[3];
    std::array::from_fn(|i| (above[i] + below[i] * rest) * opacity)
}

fn quantize(pixel: [f32; 4]) -> [u16; 4] {
    pixel.map(|v| (v.clamp(0.0, 1.0) * FULL as f32).round() as u16)
}

#[cfg(test)]
mod tests;
