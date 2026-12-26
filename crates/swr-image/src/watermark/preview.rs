// SPDX-License-Identifier: GPL-3.0-or-later

//! The preview of a watermark (task 396, ADR-043): a synthetic sample picture marked by the very
//! engine that marks the real files ([`Mark::overlay`] and [`swr_image_proc::watermark::Overlay::mark`]),
//! so the editor shows what will be burned in, not an approximation. The picture is made here, from
//! formulas: no file of the station is read and nothing is stored.

use std::time::{Duration, SystemTime};

use swr_image_proc::Image;

use super::{Mark, MarkError};
use swr_image_proc::watermark::WatermarkError;

/// Longest side of a preview, in pixels.
pub const MAX_PREVIEW_SIDE: u32 = 1280;
/// Shortest long side of a preview, in pixels.
pub const MIN_PREVIEW_SIDE: u32 = 160;
/// The time the fields of the sample show: 2026-12-23 12:00 UTC.
const SAMPLE_TIME_SECONDS: u64 = 1_798_027_200;

/// The shape of the sample: the aspect ratios the editor offers, to show that a position given as
/// fractions is right on every one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SampleShape {
    /// 1:1, a full disc as the geostationary satellites send it.
    Disc,
    /// 16:9, a regional scene.
    Wide,
    /// 4:3, a regional scene.
    Standard,
}

impl SampleShape {
    /// The shape the editor names (`1:1`, `16:9` or `4:3`).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "1:1" => Some(Self::Disc),
            "16:9" => Some(Self::Wide),
            "4:3" => Some(Self::Standard),
            _ => None,
        }
    }

    /// The size of a sample whose longer side is `long_side` pixels.
    #[must_use]
    pub fn size(self, long_side: u32) -> (u32, u32) {
        let long = long_side.clamp(MIN_PREVIEW_SIDE, MAX_PREVIEW_SIDE);
        match self {
            Self::Disc => (long, long),
            Self::Wide => (long, long * 9 / 16),
            Self::Standard => (long, long * 3 / 4),
        }
    }
}

/// A marked sample.
#[derive(Clone, Debug)]
pub struct Preview {
    /// The picture, a PNG.
    pub png: Vec<u8>,
    /// Its width in pixels.
    pub width: u32,
    /// Its height in pixels.
    pub height: u32,
    /// Where the mark is drawn: left, top, width and height in pixels.
    pub bounds: (u32, u32, u32, u32),
}

fn wave(x: f32, y: f32) -> f32 {
    0.5 + 0.5 * ((x * 6.3 + (y * 4.1).sin() * 1.7).sin() * (y * 5.2 + (x * 3.7).cos()).cos())
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// The ground and the clouds at `u`, `v` (0 to 1 across the scene).
fn scene(u: f32, v: f32) -> [f32; 3] {
    let land = wave(u * 2.3 + 1.0, v * 2.9 + 0.4);
    let ground = if land > 0.55 {
        mix([0.20, 0.34, 0.16], [0.55, 0.47, 0.30], (land - 0.55) * 3.0)
    } else {
        mix([0.02, 0.10, 0.28], [0.05, 0.22, 0.42], land * 1.6)
    };
    let cloud = ((wave(u * 5.0 + 3.0, v * 4.0 + 1.0) * 0.6 + wave(u * 11.0, v * 9.0 + 2.0) * 0.4)
        - 0.5)
        .max(0.0)
        * 3.2;
    mix(ground, [0.96, 0.97, 1.0], cloud)
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)] // pixel indices are below 2^11; a channel is clamped to 0..=255 first
fn pixel(shape: SampleShape, x: u32, y: u32, width: u32, height: u32) -> [u16; 3] {
    let (u, v) = (x as f32 / width as f32, y as f32 / height as f32);
    let rgb = if shape == SampleShape::Disc {
        let (dx, dy) = (u - 0.5, v - 0.5);
        let distance = (dx * dx + dy * dy).sqrt() / 0.46;
        let space = mix([0.03, 0.04, 0.08], [0.06, 0.09, 0.16], v);
        if distance >= 1.0 {
            space
        } else {
            // The edge of the globe is darker, as the limb of a real disc.
            let lit = mix([0.0, 0.0, 0.0], scene(u, v), 1.0 - distance.powi(3) * 0.75);
            mix(lit, space, ((distance - 0.995) * 200.0).clamp(0.0, 1.0))
        }
    } else {
        scene(u, v)
    };
    rgb.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u16)
}

/// The sample of `shape`, marked by `mark`, as a PNG whose longer side is `long_side` pixels. The
/// fields of the text show a made-up satellite and the time [`SAMPLE_TIME_SECONDS`]; the station
/// name is the real one, since that is what a visitor would read.
///
/// # Errors
///
/// [`MarkError::Watermark`] when the mark draws nothing, for instance a text mark without text.
pub fn render_preview(
    mark: &Mark,
    shape: SampleShape,
    long_side: u32,
) -> Result<Preview, MarkError> {
    let (width, height) = shape.size(long_side);
    let mut samples = Vec::with_capacity(width as usize * height as usize * 3);
    for y in 0..height {
        for x in 0..width {
            samples.extend(pixel(shape, x, y, width, height));
        }
    }
    let image = Image::new_color(width, height, 3, samples).map_err(WatermarkError::from)?;
    let facts = mark.facts_of(
        Some("sample"),
        "Sample product",
        Some("ch 4"),
        Some("Sample region"),
        SystemTime::UNIX_EPOCH + Duration::from_secs(SAMPLE_TIME_SECONDS),
    );
    let overlay = mark.overlay(&facts, width, height)?;
    let bounds = overlay.bounds();
    let marked = overlay.mark(image)?;
    Ok(Preview {
        png: crate::enhance::png::encode(&marked, None),
        width,
        height,
        bounds,
    })
}
