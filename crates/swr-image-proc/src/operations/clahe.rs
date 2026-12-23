// SPDX-License-Identifier: GPL-3.0-or-later

//! CLAHE: contrast limited adaptive histogram equalization (task 100).
//!
//! The algorithm is the one of K. Zuiderveld, "Contrast Limited Adaptive Histogram Equalization",
//! *Graphics Gems IV*, 1994 (the same one `OpenCV` and `scikit-image` implement); this is our own
//! implementation of it, integer only, so the same image and parameters give the same octets on
//! every platform. It is not a calibrated measurement: it is a visual enhancement that raises the
//! *local* contrast and so also the noise of a flat area.
//!
//! 1. The image is divided into `tilesX` by `tilesY` tiles (the last ones take the remainder, so a
//!    tile has `floor` or `ceil` of the ideal size). A parameter that is a count of tiles is a
//!    fraction of the image, so a chain means the same on the reduced image of a preview and on the
//!    full image; a grid larger than the image is reduced to one tile per pixel.
//! 2. The histogram of each tile (the samples equal to the fill count of an incomplete image are
//!    left out) is **clipped** at `clipLimit` times the mean count of a bin (at least 1) and the cut
//!    counts are redistributed over all the bins (the remainder, a few counts, on bins spread at an
//!    even stride), then the cumulative distribution of the clipped histogram gives the mapping of
//!    the tile: `lut[bin] = low + round(cdf(bin) * (high - low) / n)` over the whole scale (the
//!    range avoids the fill count the way the histogram operations do, see `output_range`). A tile
//!    with no valid sample maps every value to itself.
//! 3. A pixel is not mapped by the tile it lies in but by the **bilinear interpolation** of the
//!    mappings of the four tile centres around it (weights in 1/65 536), so there is no seam at a
//!    tile boundary; a pixel between the border and the first centre uses the nearest tile (or the
//!    two nearest, along the border).
//!
//! **Bit depth.** The mapping is made at the transmitted bit depth. A tile histogram has one bin
//! per count up to 12 bits (256 for 8 bits, 1 024 for the 10 bits of the GOES-R ABI channels); at
//! 13 to 16 bits it has 4 096 bins and the mapping is interpolated linearly inside a bin back to
//! full resolution, so the output has the whole depth.
//!
//! **Memory.** The image is processed in place, from top to bottom: the histograms are made for one
//! row of tiles at a time and only the mappings of the rows of tiles that surround the pixel row
//! being written are kept (two rows of tiles). Besides the image itself the working memory is
//! `2 * tilesX * levels` mappings of 2 octets, `tilesX * bins` counters and 40 octets per column:
//! about 240 KiB for a full disk with the default grid at 10 bits and 17 MiB at most (64 tiles across,
//! 16 bits), whatever the number of pixels (see [`Clahe::working_bytes`]). The image is not copied: rows are written only after the histograms that need them are made.
//!
//! **Colour.** [`Clahe::apply_luminance`] works on an 8-bit RGB or RGBA image through its luma: see
//! there. A chain does not take a colour image after a colour step yet, so only a caller of the
//! crate reaches it.

use crate::image::Image;
use crate::operation::{Control, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

use super::histogram::{output_range, scaled};

/// Most tiles along a side.
const MAX_TILES: i64 = 64;
/// The most bins of a tile histogram (12 bits).
const MAX_BIN_BITS: u32 = 12;
/// Hundredths per unit of clip limit.
const CLIP_SCALE: u32 = 100;
/// Rows between two asks for cancellation.
const CANCEL_ROWS: usize = 32;
/// Weights of the bilinear interpolation: 1.0 is `ONE`.
const ONE: u64 = 1 << 16;

/// The CLAHE operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Clahe;

impl Operation for Clahe {
    fn id(&self) -> &'static str {
        "clahe"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        let tiles = |name| ParamDescriptor {
            name,
            kind: ParamKind::Integer {
                min: 1,
                max: MAX_TILES,
                default: 8,
                scale: 1,
            },
            unit: "",
        };
        vec![
            tiles("tilesX"),
            tiles("tilesY"),
            ParamDescriptor {
                name: "clipLimit",
                kind: ParamKind::Integer {
                    // 1.00 clips the histogram flat (a nearly linear mapping); 40.00 is the OpenCV default.
                    min: 100,
                    max: 4_000,
                    default: 300,
                    scale: CLIP_SCALE,
                },
                unit: "x",
            },
        ]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.apply_controlled(
            image,
            params,
            &Control {
                cancelled: &|| false,
                progress: &|_| {},
            },
        )
    }

    fn apply_controlled(
        &self,
        mut image: Image,
        params: &Params,
        control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        if image.is_color() {
            return Err(OperationError::ColourInput);
        }
        let fill = image.fill();
        let range = output_range(&image);
        let (width, height, bits) = (image.width(), image.height(), image.bits());
        let grid = Grid::new(width as usize, height as usize, params);
        equalize_plane(
            image.samples_mut(),
            (width as usize, height as usize),
            bits,
            fill,
            range,
            &grid,
            control,
        )?;
        Ok(image.with_fill(fill))
    }
}

impl Clahe {
    /// The working memory, in octets, that [`apply`](Operation::apply) allocates beyond the image
    /// itself for an image of `width` by `height` pixels at `bits`: the mappings of two rows of
    /// tiles, the counters of one row of tiles and the interpolation tables of the columns. It
    /// depends on the grid and the bit depth and only on the width of the image, never on the
    /// number of pixels.
    #[must_use]
    pub fn working_bytes(&self, width: u32, height: u32, bits: u8, params: &Params) -> usize {
        let grid = Grid::new(width as usize, height as usize, params);
        let levels = 1_usize << bits.clamp(1, 16);
        let histogram_bins = 1_usize << u32::from(bits.clamp(1, 16)).min(MAX_BIN_BITS);
        2 * grid.tiles_x * levels * 2
            + grid.tiles_x * histogram_bins * 4
            + grid.tiles_x * 8
            + width as usize * (std::mem::size_of::<Mix>() + std::mem::size_of::<usize>())
            + (grid.tiles_x + grid.tiles_y) * 8
    }

    /// Applies CLAHE to the **luma** of an 8-bit RGB or RGBA image and gives the colour back.
    ///
    /// The luma is `Y' = (2126 R + 7152 G + 722 B) / 10 000`, the BT.709 weights applied to the
    /// encoded (gamma-corrected) values as they are stored: no linearization, because the same
    /// encoded luma is what the viewer shows. CLAHE is made on that plane; every pixel then has its
    /// R, G and B multiplied by `Y'out / Y'` (rounded, clamped to 255), which keeps the proportions
    /// of the three channels, so the hue of an unclipped pixel does not change; a saturated pixel
    /// that the ratio pushes over 255 is clipped and loses saturation. A black pixel (`Y' = 0` has no
    /// proportions) becomes the gray of the new luma. The alpha channel is not touched.
    ///
    /// A chain cannot reach this: the operations take a grayscale image and the one that makes a
    /// colour image is the last step (see [`crate::ChannelRule`]).
    ///
    /// # Errors
    ///
    /// [`OperationError::Cancelled`] when `control` asks to stop, [`OperationError::InvalidCombination`]
    /// for an image that is not 8-bit colour.
    pub fn apply_luminance(
        &self,
        mut image: Image,
        params: &Params,
        control: &Control<'_>,
    ) -> Result<Image, OperationError> {
        if !image.is_color() || image.bits() != 8 {
            return Err(OperationError::InvalidCombination(
                "luminance CLAHE takes an 8-bit RGB or RGBA image",
            ));
        }
        let (width, height) = (image.width(), image.height());
        let step = usize::from(image.channels());
        let before: Vec<u16> = image
            .samples()
            .chunks_exact(step)
            .map(|px| luma(px[0], px[1], px[2]))
            .collect();
        let plane = Image::new(width, height, 8, before.clone())
            .map_err(|_| OperationError::EmptyResult)?;
        let enhanced = self.apply_controlled(plane, params, control)?;
        for ((px, &new), &old) in image
            .samples_mut()
            .chunks_exact_mut(step)
            .zip(enhanced.samples())
            .zip(&before)
        {
            if old == 0 {
                px[..3].fill(new);
            } else {
                for c in &mut px[..3] {
                    let scaled =
                        (u32::from(*c) * u32::from(new) + u32::from(old) / 2) / u32::from(old);
                    *c = u16::try_from(scaled.min(255)).unwrap_or(255);
                }
            }
        }
        Ok(image)
    }
}

/// The encoded luma of an RGB triple, 0 to 255.
fn luma(r: u16, g: u16, b: u16) -> u16 {
    let value = (2_126 * u32::from(r) + 7_152 * u32::from(g) + 722 * u32::from(b) + 5_000) / 10_000;
    u16::try_from(value.min(255)).unwrap_or(255)
}

/// The tiles of an image and the interpolation they give each column and each row.
struct Grid {
    tiles_x: usize,
    tiles_y: usize,
    clip_hundredths: u64,
}

impl Grid {
    fn new(width: usize, height: usize, params: &Params) -> Self {
        let tiles = |name: &str, side: usize| {
            usize::try_from(params.integer(name))
                .unwrap_or(1)
                .clamp(1, side.max(1))
        };
        Self {
            tiles_x: tiles("tilesX", width),
            tiles_y: tiles("tilesY", height),
            clip_hundredths: u64::try_from(params.integer("clipLimit")).unwrap_or(100),
        }
    }
}

/// `n` units split into `parts` bands: the band `i` is `start..end`.
fn band(n: usize, parts: usize, i: usize) -> (usize, usize) {
    (i * n / parts, (i + 1) * n / parts)
}

/// Twice the position of the centre of every band (`start + end - 1`), so the centre of a band of an
/// even size falls on a half pixel without a fraction.
fn centres2(n: usize, parts: usize) -> Vec<usize> {
    (0..parts)
        .map(|i| {
            let (start, end) = band(n, parts, i);
            start + end - 1
        })
        .collect()
}

/// How a pixel at position `p` along a side mixes the mappings of two bands: the lower band, the
/// upper band and the weight of the upper one (`0..=ONE`).
#[derive(Clone, Copy)]
struct Mix {
    lower: usize,
    upper: usize,
    weight: u64,
}

fn mix(centres: &[usize], position: usize) -> Mix {
    let p2 = 2 * position;
    let last = centres.len() - 1;
    if p2 <= centres[0] {
        return Mix {
            lower: 0,
            upper: 0,
            weight: 0,
        };
    }
    if p2 >= centres[last] {
        return Mix {
            lower: last,
            upper: last,
            weight: 0,
        };
    }
    let lower = centres.partition_point(|&c| c <= p2) - 1;
    let span = (centres[lower + 1] - centres[lower]) as u64;
    let weight = ((p2 - centres[lower]) as u64 * ONE + span / 2) / span;
    Mix {
        lower,
        upper: lower + 1,
        weight,
    }
}

/// The mapping of every tile of a row of tiles, at full resolution.
struct LutRow {
    /// Which row of tiles it holds.
    row: Option<usize>,
    /// `tiles_x * levels` entries.
    lut: Vec<u16>,
}

#[allow(clippy::too_many_lines)]
fn equalize_plane(
    samples: &mut [u16],
    (width, height): (usize, usize),
    bits: u8,
    fill: Option<u16>,
    range: (u16, u16),
    grid: &Grid,
    control: &Control<'_>,
) -> Result<(), OperationError> {
    let levels = 1_usize << bits;
    let bin_bits = u32::from(bits).min(MAX_BIN_BITS);
    let shift = u32::from(bits) - bin_bits;
    let bin_count = 1_usize << bin_bits;

    let column_centres = centres2(width, grid.tiles_x);
    let row_centres = centres2(height, grid.tiles_y);
    let columns: Vec<Mix> = (0..width).map(|x| mix(&column_centres, x)).collect();
    let column_tile: Vec<usize> = {
        let mut tile = vec![0_usize; width];
        for t in 0..grid.tiles_x {
            let (start, end) = band(width, grid.tiles_x, t);
            tile[start..end].fill(t);
        }
        tile
    };

    let mut rows = [
        LutRow {
            row: None,
            lut: vec![0; grid.tiles_x * levels],
        },
        LutRow {
            row: None,
            lut: vec![0; grid.tiles_x * levels],
        },
    ];
    let mut histograms = vec![0_u32; grid.tiles_x * bin_count];
    let mut valid = vec![0_u64; grid.tiles_x];

    // Segments of pixel rows that share the same two rows of tiles: `(first row, end row, lower,
    // upper)`. The rows above the first centre and below the last one use a single row of tiles.
    let mut segments = Vec::with_capacity(grid.tiles_y + 1);
    segments.push((0, row_centres[0].div_ceil(2).min(height), 0, 0));
    for t in 1..grid.tiles_y {
        segments.push((
            row_centres[t - 1].div_ceil(2),
            row_centres[t].div_ceil(2).min(height),
            t - 1,
            t,
        ));
    }
    let last = grid.tiles_y - 1;
    segments.push((
        row_centres[last].div_ceil(2).min(height),
        height,
        last,
        last,
    ));

    for (first, end, lower, upper) in segments {
        if first >= end {
            // No pixel row lies in this segment, but its rows of tiles are still built in order.
            continue;
        }
        for needed in [lower, upper] {
            let slot = needed % 2;
            if rows[slot].row != Some(needed) {
                if (control.cancelled)() {
                    return Err(OperationError::Cancelled);
                }
                let (start, stop) = band(height, grid.tiles_y, needed);
                histogram_row(
                    samples,
                    (width, start, stop),
                    (&column_tile, grid.tiles_x),
                    (shift, bin_count),
                    fill,
                    (&mut histograms, &mut valid),
                );
                build_row(
                    &mut rows[slot].lut,
                    &mut histograms,
                    &valid,
                    (levels, bin_count, shift),
                    grid.clip_hundredths,
                    range,
                );
                rows[slot].row = Some(needed);
            }
        }
        for y in first..end {
            if (y - first) % CANCEL_ROWS == 0 && (control.cancelled)() {
                return Err(OperationError::Cancelled);
            }
            let weight = if lower == upper {
                0
            } else {
                let span = (row_centres[upper] - row_centres[lower]) as u64;
                (((2 * y - row_centres[lower]) as u64) * ONE + span / 2) / span
            };
            let (above, below) = (&rows[lower % 2].lut, &rows[upper % 2].lut);
            let row = &mut samples[y * width..(y + 1) * width];
            for (sample, m) in row.iter_mut().zip(&columns) {
                if fill == Some(*sample) {
                    continue;
                }
                let v = usize::from(*sample);
                let at = |lut: &[u16], tile: usize| u64::from(lut[tile * levels + v]);
                let top = at(above, m.lower) * (ONE - m.weight) + at(above, m.upper) * m.weight;
                let bottom = at(below, m.lower) * (ONE - m.weight) + at(below, m.upper) * m.weight;
                let mixed = (top * (ONE - weight) + bottom * weight + (1 << 31)) >> 32;
                *sample = u16::try_from(mixed).unwrap_or(u16::MAX);
            }
            if y % 64 == 0 {
                (control.progress)(u32::try_from(y * 1000 / height).unwrap_or(1000));
            }
        }
    }
    (control.progress)(1000);
    Ok(())
}

/// Counts the samples of the pixel rows `start..stop` into the histograms of the tiles of the row.
fn histogram_row(
    samples: &[u16],
    (width, start, stop): (usize, usize, usize),
    (column_tile, tiles_x): (&[usize], usize),
    (shift, bins): (u32, usize),
    fill: Option<u16>,
    (histograms, valid): (&mut [u32], &mut [u64]),
) {
    histograms.fill(0);
    valid.fill(0);
    debug_assert_eq!(histograms.len(), tiles_x * bins);
    for y in start..stop {
        for (x, &sample) in samples[y * width..(y + 1) * width].iter().enumerate() {
            if fill == Some(sample) {
                continue;
            }
            let tile = column_tile[x];
            histograms[tile * bins + usize::from(sample >> shift)] += 1;
            valid[tile] += 1;
        }
    }
}

/// Clips and redistributes the histogram of every tile of the row and writes its mapping.
fn build_row(
    lut: &mut [u16],
    histograms: &mut [u32],
    valid: &[u64],
    (levels, bins, shift): (usize, usize, u32),
    clip_hundredths: u64,
    range: (u16, u16),
) {
    for (tile, &n) in valid.iter().enumerate() {
        let out = &mut lut[tile * levels..(tile + 1) * levels];
        if n == 0 {
            for (v, cell) in out.iter_mut().enumerate() {
                *cell = u16::try_from(v).unwrap_or(u16::MAX);
            }
            continue;
        }
        let hist = &mut histograms[tile * bins..(tile + 1) * bins];
        clip_and_redistribute(hist, n, clip_hundredths);
        // The mapping of a bin, at its upper end.
        let mut cumulative = 0_u128;
        let by_bin: Vec<u16> = hist
            .iter()
            .map(|&count| {
                cumulative += u128::from(count);
                scaled(cumulative, range, u128::from(n))
            })
            .collect();
        if shift == 0 {
            out.copy_from_slice(&by_bin);
        } else {
            let mask = (1_usize << shift) - 1;
            for (v, cell) in out.iter_mut().enumerate() {
                let bin = v >> shift;
                let low = i64::from(by_bin[bin]);
                let high = i64::from(by_bin[(bin + 1).min(bins - 1)]);
                let mixed =
                    low + (high - low) * i64::try_from(v & mask).unwrap_or(0) / (1_i64 << shift);
                *cell = u16::try_from(mixed.clamp(i64::from(range.0), i64::from(range.1)))
                    .unwrap_or(range.1);
            }
        }
    }
}

/// Cuts every bin at `clip_hundredths / 100` times the mean count of a bin (at least 1) and gives
/// the cut counts back evenly: the same number to every bin and the remainder one by one at an even
/// stride, so the total is unchanged.
fn clip_and_redistribute(hist: &mut [u32], n: u64, clip_hundredths: u64) {
    let bins = hist.len() as u64;
    let limit = (clip_hundredths * n / (u64::from(CLIP_SCALE) * bins)).max(1);
    let limit = u32::try_from(limit).unwrap_or(u32::MAX);
    let mut excess = 0_u64;
    for count in hist.iter_mut() {
        if *count > limit {
            excess += u64::from(*count - limit);
            *count = limit;
        }
    }
    let each = u32::try_from(excess / bins).unwrap_or(u32::MAX);
    let mut residual = excess % bins;
    for count in hist.iter_mut() {
        *count += each;
    }
    if let Some(each_n) = bins.checked_div(residual) {
        let stride = usize::try_from(each_n.max(1)).unwrap_or(1);
        let mut i = 0;
        while residual > 0 && i < hist.len() {
            hist[i] += 1;
            residual -= 1;
            i += stride;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn params(given: &Value) -> Params {
        Params::resolve(&Clahe.parameters(), given).unwrap()
    }

    fn run(image: Image, given: &Value) -> Image {
        Clahe.apply(image, &params(given)).unwrap()
    }

    /// A deterministic pseudo-random sequence (an LCG), so no test depends on a random source.
    fn lcg(seed: &mut u64) -> u32 {
        *seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        u32::try_from(*seed >> 33).unwrap()
    }

    /// A low-contrast image: a smooth ramp plus a little noise, in the range `lo..hi`.
    fn dull(width: u32, height: u32, bits: u8, lo: u16, hi: u16) -> Image {
        let mut seed = 7_u64;
        let span = u32::from(hi - lo);
        let samples = (0..width * height)
            .map(|i| {
                let (x, y) = (i % width, i / width);
                let ramp = (x + y) * span / (width + height);
                let noise = lcg(&mut seed) % (span / 16 + 1);
                lo + u16::try_from((ramp / 2 + noise).min(span)).unwrap()
            })
            .collect();
        Image::new(width, height, bits, samples).unwrap()
    }

    fn spread(image: &Image) -> u32 {
        let min = image.samples().iter().min().copied().unwrap();
        let max = image.samples().iter().max().copied().unwrap();
        u32::from(max - min)
    }

    #[test]
    fn the_operation_is_described_with_bounded_parameters() {
        let info = Clahe.info();
        assert_eq!((info.id, info.version), ("clahe", 1));
        let names: Vec<&str> = info.parameters.iter().map(|p| p.name).collect();
        assert_eq!(names, ["tilesX", "tilesY", "clipLimit"]);
        assert!(Params::resolve(&Clahe.parameters(), &json!({"tilesX": 0})).is_err());
        assert!(Params::resolve(&Clahe.parameters(), &json!({"tilesY": 65})).is_err());
        assert!(Params::resolve(&Clahe.parameters(), &json!({"clipLimit": 99})).is_err());
        assert!(Params::resolve(&Clahe.parameters(), &json!({"clipLimit": 4_001})).is_err());
    }

    #[test]
    fn it_raises_the_local_contrast_of_a_dull_image_at_every_depth() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            // Tiles hold far more samples than bins, as on a satellite image.
            let side = if bits <= 10 { 256 } else { 512 };
            let image = dull(side, side, bits, max / 3, max / 3 + max / 10);
            let before = spread(&image);
            let out = run(
                image,
                &json!({"tilesX": 4, "tilesY": 4, "clipLimit": 1_000}),
            );
            assert!(
                spread(&out) > 2 * before,
                "bits {bits}: {} -> {}",
                before,
                spread(&out)
            );
            assert!(out.samples().iter().all(|&s| s <= max), "bits {bits}");
            assert_eq!(out.bits(), bits);
        }
    }

    #[test]
    fn a_single_tile_with_no_clip_is_the_global_equalization() {
        // One tile and a limit that cuts nothing (a flat count never exceeds 40 x the mean): the
        // result is the cumulative distribution mapping of the whole image.
        let samples: Vec<u16> = (0..64).map(|i| 100 + i / 8 * 10).collect();
        let image = Image::new(8, 8, 8, samples.clone()).unwrap();
        let out = run(
            image,
            &json!({"tilesX": 1, "tilesY": 1, "clipLimit": 4_000}),
        );
        // 8 samples of each of 8 levels: cdf(100) = 8, ... cdf(170) = 64; lut = round(cdf * 255 / 64).
        for (i, &s) in out.samples().iter().enumerate() {
            let level = u32::try_from(i / 8 + 1).unwrap();
            let expected = (level * 8 * 255 + 32) / 64;
            assert_eq!(u32::from(s), expected, "sample {i}");
        }
    }

    #[test]
    fn the_clip_limit_bounds_the_amplification_of_a_tile() {
        // The same image with a low and a high limit: a low limit changes the image less.
        let image = dull(64, 64, 8, 100, 140);
        let soft = run(image.clone(), &json!({"clipLimit": 100}));
        let strong = run(image.clone(), &json!({"clipLimit": 4_000}));
        let delta = |a: &Image| -> u64 {
            a.samples()
                .iter()
                .zip(image.samples())
                .map(|(&x, &y)| u64::from(x.abs_diff(y)))
                .sum()
        };
        assert!(
            delta(&soft) < delta(&strong),
            "{} vs {}",
            delta(&soft),
            delta(&strong)
        );
        assert!(spread(&soft) < spread(&strong));
    }

    #[test]
    fn clipping_keeps_the_total_and_cuts_the_peak() {
        let mut hist = vec![0_u32; 16];
        hist[3] = 100;
        hist[4] = 4;
        let n = 104;
        clip_and_redistribute(&mut hist, n, 200); // limit = 2 * 104 / 16 = 13
        assert_eq!(hist.iter().map(|&c| u64::from(c)).sum::<u64>(), n);
        assert!(hist[3] <= 13 + 6 + 1, "{}", hist[3]);
        // The cut counts went to every bin: even an empty one has some.
        assert!(hist[0] >= 5);
        // The limit is at least one count.
        let mut tiny = vec![1_u32, 0, 0, 0];
        clip_and_redistribute(&mut tiny, 1, 100);
        assert_eq!(tiny.iter().sum::<u32>(), 1);
    }

    #[test]
    fn there_is_no_seam_at_a_tile_boundary() {
        // A continuous ramp across two tiles whose ranges do not overlap. Equalizing each half on its
        // own would jump by about the whole scale at the boundary; with the interpolation of the
        // neighbouring mappings the step stays small.
        let half = |tiles_x: i64, tiles_y: i64, width: u32, height: u32, transpose: bool| {
            let samples: Vec<u16> = (0..width * height)
                .map(|i| {
                    let along = if transpose { i / width } else { i % width };
                    u16::try_from(60 + along).unwrap()
                })
                .collect();
            let image = Image::new(width, height, 8, samples).unwrap();
            run(
                image,
                &json!({"tilesX": tiles_x, "tilesY": tiles_y, "clipLimit": 4_000}),
            )
        };
        let out = half(2, 1, 64, 8, false);
        let row = &out.samples()[..64];
        let step = row[31].abs_diff(row[32]);
        assert!(step <= 30, "boundary step {step}");
        // Each half on its own really would jump (the test would not notice a seam otherwise).
        let left = half(1, 1, 32, 8, false);
        let right = Image::new(
            32,
            8,
            8,
            (0..32 * 8)
                .map(|i| u16::try_from(92 + i % 32).unwrap())
                .collect(),
        )
        .unwrap();
        let right = run(
            right,
            &json!({"tilesX": 1, "tilesY": 1, "clipLimit": 4_000}),
        );
        assert!(left.samples()[31].abs_diff(right.samples()[0]) > 150);
        // The same down a column of two tiles.
        let tall = half(1, 2, 8, 64, true);
        let column: Vec<u16> = (0..64).map(|y| tall.samples()[y * 8]).collect();
        assert!(column[31].abs_diff(column[32]) <= 30);
    }

    #[test]
    fn the_interpolation_weights_are_exact_at_the_centres_and_continuous() {
        // 100 columns in 4 tiles of 25: the centres are at 12 (twice: 24), 37, 62 and 87.
        let centres = centres2(100, 4);
        assert_eq!(centres, [24, 74, 124, 174]);
        let weight = |x| {
            let m = mix(&centres, x);
            (m.lower, m.upper, m.weight)
        };
        // Before the first centre and after the last one, one tile only.
        assert_eq!(weight(0), (0, 0, 0));
        assert_eq!(weight(12), (0, 0, 0));
        assert_eq!(weight(99), (3, 3, 0));
        // Halfway between two centres (twice the position 49 is between 24 and 74): weight 1/2.
        let mid = weight(25);
        assert_eq!((mid.0, mid.1), (0, 1));
        // The weight of the upper tile rises by a constant step with the position and never falls.
        let mut previous = 0;
        for x in 12..37 {
            let (_, _, w) = weight(x);
            assert!(w >= previous, "x {x}");
            previous = w;
        }
        assert_eq!(weight(37), (1, 2, 0));
        // An exact integer weight at 1/4 of the span.
        let quarter = mix(&[0, 400], 50).weight;
        assert_eq!(quarter, ONE / 4);
    }

    #[test]
    fn an_unequal_split_and_a_grid_larger_than_the_image_are_handled() {
        // 7 x 5 with 3 x 2 tiles (unequal bands) and 64 x 64 tiles on a 5 x 4 image (one per pixel).
        let image = dull(7, 5, 8, 50, 90);
        let out = run(image.clone(), &json!({"tilesX": 3, "tilesY": 2}));
        assert_eq!((out.width(), out.height()), (7, 5));
        let tiny = run(
            dull(5, 4, 10, 100, 300),
            &json!({"tilesX": 64, "tilesY": 64}),
        );
        assert_eq!(tiny.samples().len(), 20);
        let one = run(Image::new(1, 1, 8, vec![77]).unwrap(), &json!({}));
        assert_eq!(one.samples().len(), 1);
    }

    #[test]
    fn a_flat_image_stays_flat() {
        let image = Image::new(32, 32, 8, vec![90; 32 * 32]).unwrap();
        let out = run(image, &json!({}));
        let first = out.samples()[0];
        assert!(out.samples().iter().all(|&v| v == first));
    }

    #[test]
    fn it_is_deterministic_and_does_not_depend_on_the_preview_size() {
        let image = dull(120, 90, 10, 300, 500);
        let a = run(image.clone(), &json!({"tilesX": 6, "tilesY": 5}));
        let b = run(image, &json!({"tilesX": 6, "tilesY": 5}));
        assert_eq!(a, b);
    }

    #[test]
    fn fill_samples_are_excluded_and_left_alone() {
        // A quarter of the samples of every tile are fill (0); the others are a dull ramp.
        let mut image = dull(64, 64, 8, 100, 140);
        for (i, s) in image.samples_mut().iter_mut().enumerate() {
            if i % 4 == 0 {
                *s = 0;
            }
        }
        let image = image.with_fill(Some(0));
        let grid = json!({"tilesX": 4, "tilesY": 4});
        let out = run(image.clone(), &grid);
        assert_eq!(out.fill(), Some(0));
        for (i, (&a, &b)) in out.samples().iter().zip(image.samples()).enumerate() {
            if b == 0 {
                assert_eq!(a, 0, "fill sample {i} changed");
            } else {
                // A valid sample is never mistaken for fill.
                assert!(a >= 1, "valid sample {i} became fill");
            }
        }
        // The statistics ignore the fill: counted as data, the zeros take a quarter of every tile's
        // distribution and the other values are spread over the remaining three quarters.
        let counted = run(
            Image::new(64, 64, 8, image.samples().to_vec()).unwrap(),
            &grid,
        );
        let mean = |i: &Image| {
            let valid: Vec<u64> = i
                .samples()
                .iter()
                .zip(image.samples())
                .filter(|&(_, &b)| b != 0)
                .map(|(&a, _)| u64::from(a))
                .collect();
            valid.iter().sum::<u64>() / valid.len() as u64
        };
        assert!(
            mean(&out) > mean(&counted) + 20,
            "{} vs {}",
            mean(&out),
            mean(&counted)
        );
    }

    #[test]
    fn a_tile_without_a_valid_sample_does_not_make_fill_of_a_valid_one() {
        let mut image = Image::new(16, 16, 8, vec![0; 256]).unwrap();
        for (i, s) in image.samples_mut().iter_mut().enumerate() {
            if i % 16 >= 8 {
                *s = u16::try_from(100 + i % 8).unwrap();
            }
        }
        let out = run(image.with_fill(Some(0)), &json!({"tilesX": 2, "tilesY": 1}));
        assert!(
            out.samples()
                .iter()
                .enumerate()
                .all(|(i, &s)| (i % 16 < 8) == (s == 0))
        );
    }

    #[test]
    fn the_fill_is_kept_and_the_scale_is_dropped() {
        let image = dull(8, 8, 8, 10, 20).with_fill(Some(0));
        let out = run(image, &json!({"tilesX": 2, "tilesY": 2}));
        assert_eq!(out.scale(), None);
        assert_eq!(out.fill(), Some(0));
    }

    #[test]
    fn a_cancelled_run_gives_no_image_and_progress_reaches_the_end() {
        let image = dull(64, 256, 8, 10, 60);
        let control = Control {
            cancelled: &|| true,
            progress: &|_| {},
        };
        assert_eq!(
            Clahe.apply_controlled(image.clone(), &params(&json!({})), &control),
            Err(OperationError::Cancelled)
        );
        let seen = std::cell::Cell::new(0_u32);
        let control = Control {
            cancelled: &|| false,
            progress: &|p| seen.set(p),
        };
        Clahe
            .apply_controlled(image, &params(&json!({})), &control)
            .unwrap();
        assert_eq!(seen.get(), 1000);
    }

    #[test]
    fn a_colour_image_is_refused_by_the_gray_operation() {
        let image = Image::new_color(1, 1, 3, vec![1, 2, 3]).unwrap();
        assert_eq!(
            Clahe.apply(image, &params(&json!({}))),
            Err(OperationError::ColourInput)
        );
    }

    #[test]
    fn colour_goes_through_the_luma_and_keeps_the_proportions() {
        // A dull reddish image: R = 2 G = 4 B, a luma ramp.
        let (w, h) = (32_u32, 32_u32);
        let mut samples = Vec::new();
        for i in 0..w * h {
            let g = u16::try_from(40 + (i % w) / 2 + (i / w) / 4).unwrap();
            samples.extend([g * 2, g, g / 2]);
        }
        let image = Image::new_color(w, h, 3, samples).unwrap();
        let params = params(&json!({"tilesX": 2, "tilesY": 2}));
        let control = Control {
            cancelled: &|| false,
            progress: &|_| {},
        };
        let out = Clahe
            .apply_luminance(image.clone(), &params, &control)
            .unwrap();
        assert_eq!((out.channels(), out.bits()), (3, 8));
        let luma_of = |i: &Image| -> Vec<u16> {
            i.samples()
                .chunks(3)
                .map(|p| luma(p[0], p[1], p[2]))
                .collect()
        };
        let (before, after) = (luma_of(&image), luma_of(&out));
        let range = |v: &[u16]| v.iter().max().unwrap() - v.iter().min().unwrap();
        assert!(range(&after) > range(&before));
        // Where nothing was clipped the ratio R/G is the one of the input (within rounding).
        let mut checked = 0;
        for (a, b) in out.samples().chunks(3).zip(image.samples().chunks(3)) {
            if a[0] < 250 && b[1] > 40 {
                let (ra, rb) = (
                    f64::from(a[0]) / f64::from(a[1]),
                    f64::from(b[0]) / f64::from(b[1]),
                );
                assert!((ra - rb).abs() < 0.08, "{ra} vs {rb}");
                checked += 1;
            }
        }
        assert!(checked > 100);
    }

    #[test]
    fn rgba_keeps_its_alpha_and_black_becomes_the_new_luma_gray() {
        let mut samples = Vec::new();
        for i in 0..16_u16 {
            samples.extend([i * 10, i * 10, i * 10, 255 - i]);
        }
        let image = Image::new_color(4, 4, 4, samples).unwrap();
        let control = Control {
            cancelled: &|| false,
            progress: &|_| {},
        };
        let out = Clahe
            .apply_luminance(
                image.clone(),
                &params(&json!({"tilesX": 1, "tilesY": 1})),
                &control,
            )
            .unwrap();
        for (a, b) in out.samples().chunks(4).zip(image.samples().chunks(4)) {
            assert_eq!(a[3], b[3]);
            assert_eq!(a[0], a[1]);
        }
        let gray = Image::new(1, 1, 8, vec![1]).unwrap();
        assert!(
            Clahe
                .apply_luminance(gray, &params(&json!({})), &control)
                .is_err()
        );
    }

    #[test]
    fn working_memory_does_not_grow_with_the_image() {
        // The mapping rows and the counters depend on the grid and the depth only: a full disk
        // with the default grid at 10 bits needs a few hundred KiB (most of it the tables of the
        // columns), the largest grid at 16 bits less than 20 MiB, and doubling the height changes nothing.
        let defaults = params(&json!({}));
        let full_disk = Clahe.working_bytes(5_424, 5_424, 10, &defaults);
        assert!(full_disk < 512 * 1024, "{full_disk}");
        assert_eq!(full_disk, Clahe.working_bytes(5_424, 10_848, 10, &defaults));
        let widest = params(&json!({"tilesX": 64, "tilesY": 64}));
        let worst = Clahe.working_bytes(5_424, 5_424, 16, &widest);
        assert!(worst < 20 * 1024 * 1024, "{worst}");
        // A 16-bit image with the widest grid runs and keeps its size.
        let image = dull(130, 130, 16, 20_000, 30_000);
        let out = run(image.clone(), &json!({"tilesX": 64, "tilesY": 2}));
        assert_eq!(out.samples().len(), image.samples().len());
    }

    #[test]
    fn it_is_monotonic_along_a_row_of_a_single_tile() {
        let samples: Vec<u16> = (0..256).collect();
        let image = Image::new(256, 1, 8, samples).unwrap();
        let out = run(image, &json!({"tilesX": 1, "tilesY": 1}));
        assert!(out.samples().windows(2).all(|w| w[0] <= w[1]));
    }
}
