// SPDX-License-Identifier: GPL-3.0-or-later

//! The drawing of projected lines into an image (task 246; colour images since task 249): an
//! anti-aliased stroke of any width, blended at an opacity. A colour image (3 or 4 interleaved
//! channels) is drawn on channel by channel with a target per channel; the alpha channel of an RGBA
//! image is blended towards opaque, so a line over a transparent part is visible.
//!
//! The coverage of a pixel by a stroke of width `w` is `clamp(w / 2 + 1 / 2 - d, 0, 1)` where `d` is the
//! distance from the centre of the pixel to the line (a linear ramp one pixel wide at the edge of the
//! stroke, the usual box-filter approximation of the overlap). A line is drawn in stretches of at most
//! [`STRETCH`] points; the coverage of a stretch is kept in a small buffer (the largest coverage of its
//! segments, so a joint between two segments is not drawn twice) and blended once, so the memory is
//! that of one stretch and not of the image. The blend is `new = (old * (D - a) + target * a + D / 2) / D`
//! with `a = coverage * opacity` (integers, the same on every platform).

use super::project::{Polyline, distance_to_segment};

/// Most points of a line drawn with one coverage buffer.
const STRETCH: usize = 96;
/// The denominator of coverage (0 to 255) times opacity (0 to 10 000).
const DENOMINATOR: u64 = 255 * 10_000;

/// How the lines are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// The width of the stroke, in pixels of the image (not of the full-size original).
    pub width: f32,
    /// The sample the lines are drawn with (the maximum of the scale for white, 0 for black).
    pub target: u16,
    /// The opacity, `0..=10 000` (hundredths of a percent).
    pub opacity: u32,
}

/// Draws `lines` into `samples` (`width` by `height`, row by row). The positions of the lines are
/// those of the full-size original; `scale` is `image width / full width` and brings them to this image
/// (the centre of a pixel stays the centre of a pixel). Samples equal to `fill` (lines never received)
/// are not drawn on, and a blend never produces the fill count.
pub fn draw(
    samples: &mut [u16],
    size: (usize, usize),
    lines: &[Polyline],
    scale: f32,
    stroke: Stroke,
    fill: Option<u16>,
) {
    let targets = [stroke.target; 4];
    draw_channels(
        samples,
        size,
        Paint {
            channels: 1,
            targets,
            fill,
        },
        lines,
        scale,
        stroke,
    );
}

/// Draws `lines` into an 8-bit colour image of `channels` (3 or 4) interleaved channels: `target` is
/// the colour of the line (the alpha channel, when there is one, is blended towards 255). The
/// `target` of `stroke` is not used. See [`draw`].
pub fn draw_color(
    samples: &mut [u16],
    size: (usize, usize),
    channels: usize,
    target: [u16; 3],
    lines: &[Polyline],
    scale: f32,
    stroke: Stroke,
) {
    if !matches!(channels, 3 | 4) {
        return;
    }
    let targets = [target[0], target[1], target[2], 255];
    draw_channels(
        samples,
        size,
        Paint {
            channels,
            targets,
            fill: None,
        },
        lines,
        scale,
        stroke,
    );
}

/// The channels of the image, the value each channel is drawn towards and the fill count (grayscale).
#[derive(Clone, Copy)]
struct Paint {
    channels: usize,
    targets: [u16; 4],
    fill: Option<u16>,
}

fn draw_channels(
    samples: &mut [u16],
    (width, height): (usize, usize),
    paint: Paint,
    lines: &[Polyline],
    scale: f32,
    stroke: Stroke,
) {
    if width == 0
        || height == 0
        || stroke.opacity == 0
        || samples.len() < width * height * paint.channels
    {
        return;
    }
    let half = (stroke.width / 2.0).max(0.1);
    let to_image = |p: (f32, f32)| ((p.0 + 0.5) * scale - 0.5, (p.1 + 0.5) * scale - 0.5);
    let mut buffer: Vec<u8> = Vec::new();
    for line in lines {
        let mapped: Vec<(f32, f32)> = line.iter().map(|&p| to_image(p)).collect();
        let mut start = 0;
        while start + 1 < mapped.len() {
            let end = (start + STRETCH).min(mapped.len() - 1);
            stretch(
                samples,
                (width, height),
                &mapped[start..=end],
                half,
                stroke,
                paint,
                &mut buffer,
            );
            start = end;
        }
    }
}

/// The ink of one stretch: the pixels of its bounding box, with the largest coverage of any segment.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
fn stretch(
    samples: &mut [u16],
    (width, height): (usize, usize),
    points: &[(f32, f32)],
    half: f32,
    stroke: Stroke,
    paint: Paint,
    buffer: &mut Vec<u8>,
) {
    let reach = half + 1.5;
    let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
    let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
    for p in points {
        min_x = min_x.min(p.0);
        max_x = max_x.max(p.0);
        min_y = min_y.min(p.1);
        max_y = max_y.max(p.1);
    }
    let x0 = (min_x - reach).floor().max(0.0);
    let y0 = (min_y - reach).floor().max(0.0);
    let x1 = (max_x + reach).ceil().min(width as f32 - 1.0);
    let y1 = (max_y + reach).ceil().min(height as f32 - 1.0);
    if x1 < x0 || y1 < y0 {
        return;
    }
    let (x0, y0, x1, y1) = (x0 as usize, y0 as usize, x1 as usize, y1 as usize);
    let (w, h) = (x1 - x0 + 1, y1 - y0 + 1);
    buffer.clear();
    buffer.resize(w * h, 0);
    for pair in points.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let sx0 = ((a.0.min(b.0) - reach).floor().max(x0 as f32)) as usize;
        let sx1 = ((a.0.max(b.0) + reach).ceil().min(x1 as f32)) as usize;
        let sy0 = ((a.1.min(b.1) - reach).floor().max(y0 as f32)) as usize;
        let sy1 = ((a.1.max(b.1) + reach).ceil().min(y1 as f32)) as usize;
        if sx1 < sx0 || sy1 < sy0 {
            continue;
        }
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        // Walk along the major axis and look only at the pixels near the line on the other one.
        if dx.abs() >= dy.abs() {
            for x in sx0..=sx1 {
                let centre = on_line(a, b, x as f32, true);
                let spread = reach * 1.5 + 1.0;
                let lo = ((centre - spread).floor().max(sy0 as f32)) as usize;
                let hi = ((centre + spread).ceil().min(sy1 as f32)) as usize;
                for y in lo..=hi.max(lo) {
                    ink(
                        buffer,
                        w,
                        (x - x0, y - y0),
                        (x as f32, y as f32),
                        a,
                        b,
                        half,
                    );
                }
            }
        } else {
            for y in sy0..=sy1 {
                let centre = on_line(a, b, y as f32, false);
                let spread = reach * 1.5 + 1.0;
                let lo = ((centre - spread).floor().max(sx0 as f32)) as usize;
                let hi = ((centre + spread).ceil().min(sx1 as f32)) as usize;
                for x in lo..=hi.max(lo) {
                    ink(
                        buffer,
                        w,
                        (x - x0, y - y0),
                        (x as f32, y as f32),
                        a,
                        b,
                        half,
                    );
                }
            }
        }
    }
    let fill = paint.fill;
    for y in 0..h {
        let row = (y0 + y) * width + x0;
        for x in 0..w {
            let coverage = u64::from(buffer[y * w + x]);
            if coverage == 0 {
                continue;
            }
            let alpha = coverage * u64::from(stroke.opacity);
            let first = (row + x) * paint.channels;
            for (channel, target) in paint.targets.iter().enumerate().take(paint.channels) {
                let sample = &mut samples[first + channel];
                if fill == Some(*sample) {
                    continue;
                }
                let blended = (u64::from(*sample) * (DENOMINATOR - alpha)
                    + u64::from(*target) * alpha
                    + DENOMINATOR / 2)
                    / DENOMINATOR;
                let blended = u16::try_from(blended).unwrap_or(u16::MAX);
                if fill != Some(blended) {
                    *sample = blended;
                }
            }
        }
    }
}

/// The coordinate on the other axis of the line `a`-`b` where the major axis is `at` (clamped to the
/// segment, so beyond an end the pixels near the end are looked at).
#[allow(clippy::many_single_char_names)]
fn on_line(a: (f32, f32), b: (f32, f32), at: f32, along_x: bool) -> f32 {
    let (p, q) = if along_x { (a.0, b.0) } else { (a.1, b.1) };
    let (u, v) = if along_x { (a.1, b.1) } else { (a.0, b.0) };
    if (q - p).abs() < f32::EPSILON {
        return u;
    }
    let t = ((at - p) / (q - p)).clamp(0.0, 1.0);
    u + (v - u) * t
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn ink(
    buffer: &mut [u8],
    stride: usize,
    (bx, by): (usize, usize),
    pixel: (f32, f32),
    a: (f32, f32),
    b: (f32, f32),
    half: f32,
) {
    let distance = distance_to_segment(pixel, a, b);
    let coverage = (half + 0.5 - distance).clamp(0.0, 1.0);
    if coverage <= 0.0 {
        return;
    }
    let value = (coverage * 255.0 + 0.5) as u8;
    let cell = &mut buffer[by * stride + bx];
    *cell = (*cell).max(value);
}
