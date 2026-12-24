// SPDX-License-Identifier: GPL-3.0-or-later

//! `USRG GeoColor` (task 381): the land of a false colour image takes the colour the Earth has there at
//! that time of the year, while its brightness still comes from the visible channel.
//!
//! The idea and the constants are those of the `USRadioguy` edition of Goestools (Carl Reinemann,
//! <https://github.com/creinemann/goestools>, `src/goesproc/geocolor.cc`, over Goestools by Pieter
//! Noordhuis, BSD-2-Clause). The design was read and the code here is the project's own. The land mask
//! is made from Natural Earth and the monthly tints from the Blue Marble Next Generation of NASA
//! (Reto Stockli, NASA Earth Observatory), both public domain, by `scripts/build-geocolor-assets.py`.
//! Formulas and constants: `docs/protocols/goes-imagery-enhancements.md`.
//!
//! * The false colour table of the recipe keeps painting the ocean, the clouds and the night.
//! * Mask and tints are on a grid of latitudes and longitudes and are read through the
//!   [`Georeference`] of the image, so any satellite is served and no view is assumed. An image without
//!   one is refused by the caller, never painted without its land.
//! * The planes are changed in place, block by block: beyond them the work holds the mask as bits
//!   (13 MB) and three tints of one month (11 MB each, one of them only while the two are blended).

// Pixel arithmetic: sizes are far under 2^24 and every value that becomes an octet is clamped first.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::many_single_char_names
)]

use std::time::{SystemTime, UNIX_EPOCH};

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::false_colour::{self, Table2d};
use crate::georef::Georeference;

/// The credit of the products made here; it is stored with each of them.
pub const CREDIT: &str = "Method: USRG GeoColor and USRG GeoFusion of the USRadioguy edition of Goestools, Carl Reinemann (https://github.com/creinemann/goestools), and Goestools, Pieter Noordhuis, BSD-2-Clause; own implementation. Land colours: Blue Marble Next Generation, Reto Stockli, NASA Earth Observatory (public domain). Land mask: Natural Earth (public domain).";

/// Weights of red, green and blue in the luminance.
const LUMA: [f32; 3] = [0.299, 0.587, 0.114];
/// The least luminance a tint is divided by: a darker tint has no reliable colour.
const MIN_TINT_LUMA: f32 = 6.0;
/// Visible level at which bright land starts to turn white (snow, salt), and over how many levels.
const WHITE: (f32, f32) = (165.0, 55.0);
/// Visible level at which land may be cloud, and over how many levels.
const BRIGHT_CLOUD: (f32, f32) = (125.0, 45.0);
/// Infrared level from which something bright is not hot ground but cloud, and over how many levels.
const NOT_HOT: (f32, f32) = (36.0, 10.0);
/// Infrared level from which anything is cold enough to be cloud, and over how many levels.
const COLD_CLOUD: (f32, f32) = (58.0, 14.0);
/// The columns (infrared levels) of the day table that hold clear land; the brighter one gives the
/// luminance of a visible level.
const LAND_COLUMNS: [u8; 2] = [38, 48];
/// The table the luminance is read from, whatever table the recipe paints with.
const LUMINANCE_TABLE: &str = "usradioguy";

/// Side of the blocks whose positions are interpolated between their corners, in pixels.
const BLOCK: usize = 16;
/// The most an interpolated position may be off, in degrees: a fifth of a cell of the mask.
const POSITION_TOLERANCE: f64 = 0.005;

const MASK: &[u8] = include_bytes!("../data/geocolor/land_mask.swrmask");
const TINTS: [&[u8]; 12] = [
    include_bytes!("../data/geocolor/tint_01.jpg"),
    include_bytes!("../data/geocolor/tint_02.jpg"),
    include_bytes!("../data/geocolor/tint_03.jpg"),
    include_bytes!("../data/geocolor/tint_04.jpg"),
    include_bytes!("../data/geocolor/tint_05.jpg"),
    include_bytes!("../data/geocolor/tint_06.jpg"),
    include_bytes!("../data/geocolor/tint_07.jpg"),
    include_bytes!("../data/geocolor/tint_08.jpg"),
    include_bytes!("../data/geocolor/tint_09.jpg"),
    include_bytes!("../data/geocolor/tint_10.jpg"),
    include_bytes!("../data/geocolor/tint_11.jpg"),
    include_bytes!("../data/geocolor/tint_12.jpg"),
];

fn ramp(value: f32, (start, span): (f32, f32)) -> f32 {
    ((value - start) / span).clamp(0.0, 1.0)
}

// ---- the time of the year ----------------------------------------------------------------------

/// The two months a date lies between, each month being centred on its 15th at 00:00 UTC.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MonthBlend {
    /// The month before, 1 to 12.
    pub first: u8,
    /// The month after, 1 to 12.
    pub second: u8,
    /// The weight of the second, 0 to 1.
    pub weight: f32,
}

fn is_leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn days_in(year: i64, month: u8) -> i64 {
    match month {
        2 if is_leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The blend of the months at `time`. A time before 1970 counts as 1970.
#[must_use]
pub fn month_blend(time: SystemTime) -> MonthBlend {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut days = i64::try_from(seconds / 86_400).unwrap_or(0);
    let mut year = 1970;
    while days >= 365 + i64::from(is_leap(year)) {
        days -= 365 + i64::from(is_leap(year));
        year += 1;
    }
    let mut month = 1;
    while days >= days_in(year, month) {
        days -= days_in(year, month);
        month += 1;
    }
    // Days since the start of the month; the 15th at 00:00 is 14.
    let day = days as f32 + (seconds % 86_400) as f32 / 86_400.0;
    let middle = 14.0;
    if day >= middle {
        MonthBlend {
            first: month,
            second: month % 12 + 1,
            weight: (day - middle) / days_in(year, month) as f32,
        }
    } else {
        let before = (month + 10) % 12 + 1;
        // The month before January is a December: its length does not depend on the year.
        let span = days_in(year, before) as f32;
        MonthBlend {
            first: before,
            second: month,
            weight: (day + span - middle) / span,
        }
    }
}

// ---- one pixel ---------------------------------------------------------------------------------

/// What each visible and infrared level is worth, computed once per image.
#[derive(Clone, Debug)]
pub struct Weights {
    luminance: [f32; 256],
    white: [f32; 256],
    bright: [f32; 256],
    not_hot: [f32; 256],
    cold: [f32; 256],
}

impl Weights {
    /// The weights with the luminance of the clear land columns of the day table `day`.
    #[must_use]
    pub fn new(day: &Table2d) -> Self {
        let table = |f: &dyn Fn(u8) -> f32| std::array::from_fn(|n| f(n as u8));
        Self {
            luminance: table(&|v| {
                LAND_COLUMNS
                    .iter()
                    .map(|&c| luma(day.at(v, c).map(f32::from)))
                    .fold(0.0, f32::max)
                    .round()
            }),
            white: table(&|v| ramp(f32::from(v), WHITE)),
            bright: table(&|v| ramp(f32::from(v), BRIGHT_CLOUD)),
            not_hot: table(&|v| ramp(f32::from(v), NOT_HOT)),
            cold: table(&|v| ramp(f32::from(v), COLD_CLOUD)),
        }
    }

    /// The luminance the land has at the visible level `visible`, 0 to 255.
    #[must_use]
    pub fn luminance(&self, visible: u8) -> f32 {
        self.luminance[usize::from(visible)]
    }

    /// How much a pixel of land is snow or salt, 0 to 1.
    #[must_use]
    pub fn white(&self, visible: u8) -> f32 {
        self.white[usize::from(visible)]
    }

    /// How much a pixel of land is hidden by cloud, 0 to 1: bright and not hot, or cold.
    #[must_use]
    pub fn cloud(&self, visible: u8, infrared: u8) -> f32 {
        let c = usize::from(infrared);
        (self.bright[usize::from(visible)] * self.not_hot[c]).max(self.cold[c])
    }
}

fn luma(rgb: [f32; 3]) -> f32 {
    LUMA[0].mul_add(rgb[0], LUMA[1].mul_add(rgb[1], LUMA[2] * rgb[2]))
}

fn mix(a: f32, b: f32, weight_of_b: f32) -> f32 {
    a * (1.0 - weight_of_b) + b * weight_of_b
}

/// The colour of a pixel of land. `painted` is its colour from the false colour table, `levels` the
/// visible and the infrared level that table was read at, `tint` the land colour of the season (0 to
/// 255), `land` how much of the pixel is land (0 to 1) and `strength` how much of the tint is used.
#[must_use]
pub fn land_pixel(
    painted: [u8; 3],
    levels: (u8, u8),
    tint: [f32; 3],
    land: f32,
    strength: f32,
    weights: &Weights,
) -> [u8; 3] {
    let (visible, infrared) = levels;
    let brightness = weights.luminance(visible);
    let white = weights.white(visible);
    let cloud = weights.cloud(visible, infrared);
    let tint_luma = luma(tint).max(MIN_TINT_LUMA);
    std::array::from_fn(|n| {
        let own = f32::from(painted[n]);
        let chroma = (tint[n] / tint_luma - 1.0).mul_add(strength, 1.0);
        let coloured = (chroma * brightness).clamp(0.0, 255.0);
        let snow = mix(coloured, brightness, white);
        let under_cloud = mix(snow, own, cloud);
        mix(own, under_cloud, land).round().clamp(0.0, 255.0) as u8
    })
}

// ---- the data on the Earth ---------------------------------------------------------------------

/// Where a coordinate falls between two cells of a grid: the lower cell and the weight of the next.
fn between(at: f64) -> (i64, f32) {
    let low = at.floor();
    (low as i64, (at - low) as f32)
}

/// The land mask: one bit per cell of a grid of latitudes and longitudes.
struct LandMask {
    width: usize,
    height: usize,
    stride: usize,
    bits: Vec<u64>,
}

fn varint(bytes: &[u8], at: &mut usize) -> Option<usize> {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let byte = *bytes.get(*at)?;
        *at += 1;
        value |= usize::from(byte & 0x7F) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

impl LandMask {
    /// Reads the format `scripts/build-geocolor-assets.py` writes; `None` when it is not that.
    fn decode(bytes: &[u8]) -> Option<Self> {
        let size = |n: usize| -> Option<usize> {
            let raw = bytes.get(n..n + 4)?.try_into().ok()?;
            usize::try_from(u32::from_le_bytes(raw)).ok()
        };
        if bytes.get(..8)? != b"SWRMSK1\0" {
            return None;
        }
        let (width, height) = (size(8)?, size(12)?);
        if !(1..=65_536).contains(&width) || !(1..=65_536).contains(&height) {
            return None;
        }
        let stride = width.div_ceil(64);
        let mut bits = vec![0_u64; stride * height];
        let mut at = 16;
        for row in bits.chunks_exact_mut(stride) {
            let (mut x, mut land) = (0, false);
            while x < width {
                let end = x + varint(bytes, &mut at)?;
                if end > width {
                    return None;
                }
                if land {
                    let mut n = x;
                    while n < end {
                        let count = (64 - n % 64).min(end - n);
                        row[n / 64] |= (u64::MAX >> (64 - count)) << (n % 64);
                        n += count;
                    }
                }
                x = end;
                land = !land;
            }
        }
        (at == bytes.len()).then_some(Self {
            width,
            height,
            stride,
            bits,
        })
    }

    fn cell(&self, x: i64, y: i64) -> f32 {
        let x = x.rem_euclid(self.width as i64) as usize;
        let y = y.clamp(0, self.height as i64 - 1) as usize;
        f32::from(self.bits[y * self.stride + x / 64] >> (x % 64) & 1 == 1)
    }

    /// How much land there is at a position, 0 to 1: soft over one cell at a coast.
    fn at(&self, latitude: f64, longitude: f64) -> f32 {
        let (x, fx) = between((longitude + 180.0) / 360.0 * self.width as f64 - 0.5);
        let (y, fy) = between((90.0 - latitude) / 180.0 * self.height as f64 - 0.5);
        let top = mix(self.cell(x, y), self.cell(x + 1, y), fx);
        let bottom = mix(self.cell(x, y + 1), self.cell(x + 1, y + 1), fx);
        mix(top, bottom, fy)
    }
}

/// The land colour of one time of the year on a grid of latitudes and longitudes.
struct Tint {
    width: usize,
    height: usize,
    rgb: Vec<u8>,
}

impl Tint {
    fn month(month: u8) -> Option<Self> {
        let file = TINTS.get(usize::from(month).checked_sub(1)?)?;
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(*file), options);
        let rgb = decoder.decode().ok()?;
        let info = decoder.info()?;
        let (width, height) = (usize::from(info.width), usize::from(info.height));
        (width > 0 && height > 0 && rgb.len() == width * height * 3).then_some(Self {
            width,
            height,
            rgb,
        })
    }

    fn of(blend: MonthBlend) -> Option<Self> {
        let mut tint = Self::month(blend.first)?;
        let next = Self::month(blend.second)?;
        if (tint.width, tint.height) != (next.width, next.height) {
            return None;
        }
        for (a, b) in tint.rgb.iter_mut().zip(&next.rgb) {
            *a = mix(f32::from(*a), f32::from(*b), blend.weight).round() as u8;
        }
        Some(tint)
    }

    fn at(&self, latitude: f64, longitude: f64) -> [f32; 3] {
        let (x, fx) = between((longitude + 180.0) / 360.0 * self.width as f64 - 0.5);
        let (y, fy) = between((90.0 - latitude) / 180.0 * self.height as f64 - 0.5);
        let cell = |dx: i64, dy: i64| {
            let x = (x + dx).rem_euclid(self.width as i64) as usize;
            let y = (y + dy).clamp(0, self.height as i64 - 1) as usize;
            (y * self.width + x) * 3
        };
        let (a, b, c, d) = (cell(0, 0), cell(1, 0), cell(0, 1), cell(1, 1));
        let v = |n: usize| f32::from(self.rgb[n]);
        std::array::from_fn(|n| mix(mix(v(a + n), v(b + n), fx), mix(v(c + n), v(d + n), fx), fy))
    }
}

// ---- where the pixels are ----------------------------------------------------------------------

/// The positions of the pixels of an image that is the one of a georeference at another size.
struct Positions<'a> {
    georeference: &'a dyn Georeference,
    /// Pixels of the full image per pixel of this one.
    ratio: (f64, f64),
}

type Position = Option<(f64, f64)>;

/// `longitude` moved by whole turns to the side of the antimeridian `near` is on.
fn unwrap(longitude: f64, near: f64) -> f64 {
    longitude - ((longitude - near) / 360.0).round() * 360.0
}

impl Positions<'_> {
    fn at(&self, x: usize, y: usize) -> Position {
        // The centre of pixel i of a resized image is at (i + 1/2) r - 1/2 of the full one.
        self.georeference.to_geographic(
            (x as f64 + 0.5).mul_add(self.ratio.0, -0.5),
            (y as f64 + 0.5).mul_add(self.ratio.1, -0.5),
        )
    }

    /// The corners of the block at `(x, y)` when the positions inside it can be interpolated between
    /// them: the four are on the Earth and the interpolated centre is where the centre really is.
    fn corners(&self, x: usize, y: usize, corners: [Position; 4]) -> Option<[(f64, f64); 4]> {
        let first = corners[0]?;
        let mut flat = [first; 4];
        for (to, from) in flat.iter_mut().zip(corners) {
            let (latitude, longitude) = from?;
            *to = (latitude, unwrap(longitude, first.1));
        }
        let centre = self.at(x + BLOCK / 2, y + BLOCK / 2)?;
        let mean = |f: &dyn Fn(&(f64, f64)) -> f64| flat.iter().map(f).sum::<f64>() / 4.0;
        let off_lat = mean(&|c| c.0) - centre.0;
        let off_lon = (mean(&|c| c.1) - unwrap(centre.1, first.1)) * centre.0.to_radians().cos();
        (off_lat.abs() <= POSITION_TOLERANCE && off_lon.abs() <= POSITION_TOLERANCE).then_some(flat)
    }
}

/// Calls `pixel` with the index and the position of every pixel of a `width` x `height` image that is
/// on the Earth, block by block; stops with `false` when `cancelled` says so.
fn for_each_position(
    positions: &Positions<'_>,
    width: usize,
    height: usize,
    cancelled: &dyn Fn() -> bool,
    pixel: &mut dyn FnMut(usize, f64, f64),
) -> bool {
    let nodes = width.div_ceil(BLOCK) + 1;
    let row =
        |y: usize| -> Vec<Position> { (0..nodes).map(|n| positions.at(n * BLOCK, y)).collect() };
    let mut above = row(0);
    for y0 in (0..height).step_by(BLOCK) {
        if cancelled() {
            return false;
        }
        let below = row(y0 + BLOCK);
        let y1 = (y0 + BLOCK).min(height);
        for n in 0..nodes - 1 {
            let (x0, x1) = (n * BLOCK, ((n + 1) * BLOCK).min(width));
            let corners = [above[n], above[n + 1], below[n], below[n + 1]];
            if let Some([a, b, c, d]) = positions.corners(x0, y0, corners) {
                for y in y0..y1 {
                    let fy = (y - y0) as f64 / BLOCK as f64;
                    let left = (a.0 + (c.0 - a.0) * fy, a.1 + (c.1 - a.1) * fy);
                    let right = (b.0 + (d.0 - b.0) * fy, b.1 + (d.1 - b.1) * fy);
                    let step = (
                        (right.0 - left.0) / BLOCK as f64,
                        (right.1 - left.1) / BLOCK as f64,
                    );
                    for x in x0..x1 {
                        let fx = (x - x0) as f64;
                        pixel(
                            y * width + x,
                            step.0.mul_add(fx, left.0),
                            step.1.mul_add(fx, left.1),
                        );
                    }
                }
            } else {
                // The limb: every pixel by itself.
                for y in y0..y1 {
                    for x in x0..x1 {
                        if let Some((latitude, longitude)) = positions.at(x, y) {
                            pixel(y * width + x, latitude, longitude);
                        }
                    }
                }
            }
        }
        above = below;
    }
    true
}

// ---- the image ---------------------------------------------------------------------------------

/// Why the land was not painted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeoColorError {
    /// The work was asked to stop.
    Cancelled,
    /// The built-in land data could not be read (never in a program whose tests passed).
    Data,
}

/// The two 8-bit sources a false colour image was read with, after their curves.
#[derive(Clone, Copy, Debug)]
pub struct Levels<'a> {
    /// The visible source: the rows of the table.
    pub visible: &'a [u8],
    /// The infrared source: the columns of the table.
    pub infrared: &'a [u8],
    /// The pixels in a row.
    pub width: usize,
}

/// Paints the land of the false colour image `planes` (red, green, blue), made from `levels`, with the
/// colour of the season at `time`, on the Earth as `georeference` sees it. `strength` is 0 to 1.
///
/// # Errors
///
/// [`GeoColorError`]; the planes are then not to be used.
pub fn paint_land(
    planes: &mut [Vec<u8>; 3],
    levels: Levels<'_>,
    georeference: &dyn Georeference,
    time: SystemTime,
    strength: f32,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), GeoColorError> {
    let day = false_colour::entry(LUMINANCE_TABLE)
        .and_then(|e| e.table().ok())
        .ok_or(GeoColorError::Data)?;
    let weights = Weights::new(&day);
    let mask = LandMask::decode(MASK).ok_or(GeoColorError::Data)?;
    let tint = Tint::of(month_blend(time)).ok_or(GeoColorError::Data)?;
    let Levels {
        visible,
        infrared,
        width,
    } = levels;
    let height = visible.len() / width.max(1);
    let full = georeference.size();
    let positions = Positions {
        georeference,
        ratio: (
            f64::from(full.0) / width as f64,
            f64::from(full.1) / height as f64,
        ),
    };
    let done = for_each_position(
        &positions,
        width,
        height,
        cancelled,
        &mut |n, latitude, longitude| {
            let of = (visible[n], infrared[n]);
            // Under a full cloud the table is kept as it is: nothing to look up.
            if weights.cloud(of.0, of.1) >= 1.0 {
                return;
            }
            let land = mask.at(latitude, longitude);
            if land <= 0.0 {
                return;
            }
            let painted = [planes[0][n], planes[1][n], planes[2][n]];
            let tint = tint.at(latitude, longitude);
            let colour = land_pixel(painted, of, tint, land, strength, &weights);
            for (plane, value) in planes.iter_mut().zip(colour) {
                plane[n] = value;
            }
        },
    );
    if done {
        Ok(())
    } else {
        Err(GeoColorError::Cancelled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The whole Earth as a plain map: longitude -180 to 180 and latitude 90 to -90.
    #[derive(Debug)]
    struct PlainMap(u32, u32);

    impl Georeference for PlainMap {
        fn to_pixel(&self, latitude: f64, longitude: f64) -> Option<(f64, f64)> {
            Some((
                (longitude + 180.0) / 360.0 * f64::from(self.0) - 0.5,
                (90.0 - latitude) / 180.0 * f64::from(self.1) - 0.5,
            ))
        }

        fn to_geographic(&self, column: f64, line: f64) -> Option<(f64, f64)> {
            let latitude = 90.0 - (line + 0.5) / f64::from(self.1) * 180.0;
            let longitude = (column + 0.5) / f64::from(self.0) * 360.0 - 180.0;
            (latitude.abs() <= 90.0)
                .then_some((latitude, (longitude + 180.0).rem_euclid(360.0) - 180.0))
        }

        fn size(&self) -> (u32, u32) {
            (self.0, self.1)
        }

        fn key(&self) -> String {
            format!("{self:?}")
        }
    }

    /// `days` whole days after 1970-01-01.
    fn day(days: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(days * 86_400)
    }

    /// 2027-01-01.
    const NEW_YEAR: u64 = 20_819;

    fn blend(time: SystemTime, first: u8, second: u8, weight: f32) {
        let b = month_blend(time);
        assert_eq!((b.first, b.second), (first, second), "{b:?}");
        assert!((b.weight - weight).abs() < 1e-4, "{b:?}, expected {weight}");
    }

    #[test]
    fn a_month_is_pure_on_its_15th_and_blended_on_the_other_days() {
        blend(day(NEW_YEAR + 14), 1, 2, 0.0);
        // 1 April 2027: 17 of the 31 days from the 15th of March to the 15th of April.
        blend(day(NEW_YEAR + 90), 3, 4, 17.0 / 31.0);
        // 30 April at 12:00: 15.5 of the 30 days to the 15th of May.
        blend(
            day(NEW_YEAR + 119) + Duration::from_hours(12),
            4,
            5,
            15.5 / 30.0,
        );
    }

    #[test]
    fn the_blend_goes_across_the_end_of_a_year_and_a_leap_february() {
        blend(day(NEW_YEAR - 1), 12, 1, 16.0 / 31.0);
        blend(day(NEW_YEAR), 12, 1, 17.0 / 31.0);
        // 1 March 2028 follows a February of 29 days: 15 of 29.
        blend(day(NEW_YEAR + 365 + 60), 2, 3, 15.0 / 29.0);
        // 1 March 2027 follows one of 28: 14 of 28.
        blend(day(NEW_YEAR + 59), 2, 3, 14.0 / 28.0);
    }

    fn weights() -> Weights {
        Weights::new(&false_colour::entry("usradioguy").unwrap().table().unwrap())
    }

    const GREEN: [f32; 3] = [60.0, 120.0, 30.0];
    const LUT: [u8; 3] = [10, 20, 200];

    /// The tint at the brightness of the visible level, computed apart from the code under test.
    fn tinted(visible: u8) -> [u8; 3] {
        let luminance = weights().luminance(visible);
        let own = 0.299 * GREEN[0] + 0.587 * GREEN[1] + 0.114 * GREEN[2];
        GREEN.map(|c| (c / own * luminance).clamp(0.0, 255.0).round() as u8)
    }

    #[test]
    fn clear_land_takes_the_colour_of_the_tint_at_the_brightness_of_the_visible_channel() {
        let w = weights();
        assert!(w.luminance(90) > w.luminance(40));
        assert_eq!(land_pixel(LUT, (90, 30), GREEN, 1.0, 1.0, &w), tinted(90));
        // Strength 0 is a grey of that brightness.
        let grey = w.luminance(90).round() as u8;
        assert_eq!(land_pixel(LUT, (90, 30), GREEN, 1.0, 0.0, &w), [grey; 3]);
        // A tint too dark to have a colour is not amplified: 3 / 6 of the brightness, not 1.
        let dark = land_pixel(LUT, (90, 30), [3.0; 3], 1.0, 1.0, &w);
        assert_eq!(dark, [(w.luminance(90) / 2.0).round() as u8; 3]);
    }

    #[test]
    fn bright_land_turns_white_between_165_and_220() {
        let w = weights();
        assert!(w.white(165) <= 0.0 && w.white(220) >= 1.0);
        assert!((w.white(187) - 22.0 / 55.0).abs() < 1e-6);
        // Hot enough not to be cloud: the level alone makes it white.
        let snow = land_pixel(LUT, (220, 30), GREEN, 1.0, 1.0, &w);
        assert_eq!(snow, [w.luminance(220).round() as u8; 3]);
        assert_eq!(land_pixel(LUT, (165, 30), GREEN, 1.0, 1.0, &w), tinted(165));
    }

    #[test]
    fn cloud_is_bright_and_not_hot_or_cold_and_keeps_the_colour_of_the_table() {
        let w = weights();
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-6, "{a} {b}");
        near(w.cloud(125, 46), 0.0);
        near(w.cloud(170, 36), 0.0);
        near(w.cloud(170, 46), 1.0);
        near(w.cloud(147, 41), 22.0 / 45.0 * 0.5);
        near(w.cloud(0, 58), 0.0);
        near(w.cloud(0, 65), 0.5);
        near(w.cloud(0, 72), 1.0);
        assert_eq!(land_pixel(LUT, (0, 72), GREEN, 1.0, 1.0, &w), LUT);
        assert_eq!(land_pixel(LUT, (170, 46), GREEN, 1.0, 1.0, &w), LUT);
    }

    #[test]
    fn a_coast_is_a_blend_of_the_table_and_of_the_land() {
        let w = weights();
        assert_eq!(land_pixel(LUT, (90, 30), GREEN, 0.0, 1.0, &w), LUT);
        let half = land_pixel(LUT, (90, 30), GREEN, 0.5, 1.0, &w);
        for n in 0..3 {
            let middle = f32::midpoint(f32::from(LUT[n]), f32::from(tinted(90)[n]));
            assert!((f32::from(half[n]) - middle).abs() <= 1.0, "{half:?}");
        }
    }

    #[test]
    fn the_land_mask_knows_the_continents_and_their_lakes() {
        let mask = LandMask::decode(MASK).unwrap();
        assert_eq!((mask.width, mask.height), (14_400, 7_200));
        for (name, latitude, longitude) in [
            ("Kansas", 38.5, -98.0),
            ("Mato Grosso", -13.0, -56.0),
            ("the outback", -25.0, 133.0),
            ("Siberia", 62.0, 100.0),
            ("Antarctica", -85.0, 0.0),
        ] {
            assert!(mask.at(latitude, longitude) >= 1.0, "{name}");
        }
        for (name, latitude, longitude) in [
            ("the Pacific", 0.0, -140.0),
            ("the Atlantic", 30.0, -45.0),
            ("Lake Superior", 47.7, -87.5),
            ("the antimeridian", 0.0, 180.0),
        ] {
            assert!(mask.at(latitude, longitude) <= 0.0, "{name}");
        }
    }

    #[test]
    fn a_damaged_mask_is_refused() {
        assert!(LandMask::decode(&MASK[..MASK.len() - 1]).is_none());
        assert!(LandMask::decode(b"SWRMSK1\0").is_none());
        // One row of four cells: two of sea, two of land; then a run that goes past the edge.
        let mut small = b"SWRMSK1\0\x04\0\0\0\x01\0\0\0".to_vec();
        small.extend([2, 2]);
        assert_eq!(LandMask::decode(&small).unwrap().bits, [0b1100]);
        *small.last_mut().unwrap() = 3;
        assert!(LandMask::decode(&small).is_none());
    }

    #[test]
    fn the_tints_follow_the_seasons() {
        for month in 1..=12 {
            let tint = Tint::month(month).unwrap();
            assert_eq!((tint.width, tint.height), (2_700, 1_350), "{month}");
        }
        // Iowa: snow or bare soil in January, crops in July (green above red).
        let at = |month| Tint::month(month).unwrap().at(42.0, -93.5);
        let (january, july) = (at(1), at(7));
        assert!(july[1] > july[0] + 10.0, "{july:?}");
        assert!(january[1] <= january[0] + 5.0, "{january:?}");
        // The Sahara is brighter than the Amazon, and red.
        let sahara = Tint::month(6).unwrap().at(23.0, 10.0);
        assert!(sahara[0] > sahara[2] + 40.0, "{sahara:?}");
        // The blend of two months lies between them.
        let half = Tint::of(MonthBlend {
            first: 1,
            second: 7,
            weight: 0.5,
        })
        .unwrap();
        let half = half.at(42.0, -93.5);
        for n in 0..3 {
            assert!((half[n] - f32::midpoint(january[n], july[n])).abs() <= 1.0);
        }
    }

    #[test]
    fn interpolated_positions_are_within_the_tolerance_of_the_exact_ones() {
        let map = PlainMap(720, 360);
        let positions = Positions {
            georeference: &map,
            ratio: (720.0 / 100.0, 360.0 / 50.0),
        };
        let mut seen = 0;
        assert!(for_each_position(
            &positions,
            100,
            50,
            &|| false,
            &mut |n, lat, lon| {
                let exact = positions.at(n % 100, n / 100).unwrap();
                assert!((lat - exact.0).abs() < 0.01);
                assert!((unwrap(lon, exact.1) - exact.1).abs() < 0.01);
                seen += 1;
            }
        ));
        assert_eq!(seen, 5_000);
        assert!(!for_each_position(
            &positions,
            100,
            50,
            &|| true,
            &mut |_, _, _| {}
        ));
    }

    #[test]
    fn the_ocean_and_the_clouds_keep_their_colour_and_the_land_changes() {
        // One degree per pixel; the infrared is warm ground but for a cold cloud over South America.
        let (width, height) = (360, 180);
        let index = |latitude: i32, longitude: i32| {
            (90 - latitude) as usize * width + (longitude + 180) as usize
        };
        let visible = vec![90_u8; width * height];
        let mut infrared = vec![30_u8; width * height];
        infrared[index(-13, -56)] = 200;
        let mut planes = [
            vec![1_u8; width * height],
            vec![2; width * height],
            vec![3; width * height],
        ];
        let levels = Levels {
            visible: &visible,
            infrared: &infrared,
            width,
        };
        let map = PlainMap(360, 180);
        paint_land(&mut planes, levels, &map, day(NEW_YEAR + 195), 1.0, &|| {
            false
        })
        .unwrap();
        let at = |lat, lon| [0, 1, 2].map(|n: usize| planes[n][index(lat, lon)]);
        assert_eq!(at(0, -140), [1, 2, 3], "the ocean");
        assert_eq!(at(-13, -56), [1, 2, 3], "the cloud");
        let iowa = at(42, -94);
        assert!(iowa[1] > iowa[0] && iowa[1] > iowa[2], "{iowa:?}");
        let stopped = paint_land(&mut planes, levels, &map, day(0), 1.0, &|| true);
        assert_eq!(stopped, Err(GeoColorError::Cancelled));
    }
}
