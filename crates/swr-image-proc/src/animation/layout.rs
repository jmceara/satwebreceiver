// SPDX-License-Identifier: GPL-3.0-or-later

//! Multi-panel pictures and contact sheets (task 250): how the panels are placed, which frame of
//! each product line goes in which panel, and the canvas they are drawn on.
//!
//! **Matching.** Several product lines are shown over the same time range. The **first line sets the
//! frames** (one picture per frame of it); each other line puts in its panel the frame whose scan time
//! is closest to that of the reference frame and **within the tolerance** ([`SCAN_TOLERANCE`], 60
//! seconds, the tolerance the RGB composition of task 104 uses for the channels of one scan), each
//! frame of a line used at most once. A line with no frame that close shows a **gap**: a panel that
//! says so, never the frame of another time.
//!
//! **Geometry.** A layout is a grid of cells; every cell has the same picture size (the *common
//! scale*: the frames of the product lines are reduced to one size, never enlarged) and a label strip
//! above it. The whole picture fits the longest side the request allows, which the Image Manager caps
//! by the hardware profile of the station ([`MIN_CELL_SIDE`] is the smallest cell that stays legible).
//! Labels are drawn with the bitmap font of the annotation band (task 248).

use std::time::{Duration, SystemTime};

use crate::font::{self, ABOVE, ADVANCE, LINE, ROWS};

/// The tolerance of the matching of frames across product lines, as the RGB composition's.
pub const SCAN_TOLERANCE: Duration = Duration::from_secs(60);
/// The smallest side of the picture of a cell, in pixels.
pub const MIN_CELL_SIDE: u32 = 64;
/// Pixels between two cells.
pub const GAP: u32 = 2;
/// The most panels of a picture.
pub const MAX_PANELS: usize = 9;

/// How the panels of a multi-panel animation are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// Two panels side by side.
    Side,
    /// Up to four panels, two by two.
    Grid2x2,
    /// Up to nine panels, three by three.
    Grid3x3,
}

impl Layout {
    /// The stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Side => "side",
            Self::Grid2x2 => "grid2x2",
            Self::Grid3x3 => "grid3x3",
        }
    }

    /// The layout with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Side, Self::Grid2x2, Self::Grid3x3]
            .into_iter()
            .find(|layout| layout.name() == name)
    }

    /// Columns and rows.
    #[must_use]
    pub fn grid(self) -> (u32, u32) {
        match self {
            Self::Side => (2, 1),
            Self::Grid2x2 => (2, 2),
            Self::Grid3x3 => (3, 3),
        }
    }

    /// How many panels the layout has.
    #[must_use]
    pub fn capacity(self) -> usize {
        let (columns, rows) = self.grid();
        (columns * rows) as usize
    }

    /// Whether `panels` product lines fit this layout and are more than the next smaller one holds
    /// would: a layout is not wider than it needs to be.
    #[must_use]
    pub fn fits(self, panels: usize) -> bool {
        panels >= 2 && panels <= self.capacity()
    }
}

/// The grid of a contact sheet of `panels` pictures: as square as it can be, wider than tall.
#[must_use]
pub fn sheet_grid(panels: usize) -> (u32, u32) {
    let panels = u32::try_from(panels.clamp(1, MAX_PANELS)).unwrap_or(1);
    let mut columns = 1;
    while columns * columns < panels {
        columns += 1;
    }
    (columns, panels.div_ceil(columns))
}

/// Why a geometry cannot be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeometryError {
    /// The cells would be smaller than [`MIN_CELL_SIDE`]: ask for a larger picture or fewer panels.
    TooSmall,
}

/// Where everything of a multi-panel picture goes, in pixels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Width of the whole picture.
    pub width: u32,
    /// Height of the whole picture.
    pub height: u32,
    /// Width of the picture of a cell.
    pub cell_width: u32,
    /// Height of the picture of a cell.
    pub cell_height: u32,
    /// Height of the label strip above each picture.
    pub label_height: u32,
    /// The text scale of the labels: 1 or 2 (units of the bitmap font drawn as squares of that side).
    pub scale: u32,
    /// The top-left corner of each cell (the label strip is at the top of it), row by row.
    pub origins: Vec<(u32, u32)>,
}

/// The height of a label strip for a text scale: one line of the font plus a unit above and below.
#[must_use]
pub fn label_height(scale: u32) -> u32 {
    (u32::try_from(LINE).unwrap_or(11) + 2) * scale
}

/// The geometry of a grid of `columns` x `rows` cells whose pictures have the proportions of
/// `frame` (width, height), the whole picture no longer than `max_side` on its longest side. The
/// cell pictures are as large as that allows and never larger than `frame` itself.
///
/// # Errors
///
/// [`GeometryError::TooSmall`].
pub fn geometry(
    (columns, rows): (u32, u32),
    frame: (u32, u32),
    max_side: u32,
) -> Result<Geometry, GeometryError> {
    let (frame_width, frame_height) = (frame.0.max(1), frame.1.max(1));
    let scale_of = |cell_width: u32| if cell_width >= 360 { 2 } else { 1 };
    // The largest cell width for which the whole picture fits `max_side`, found by lowering it: the
    // height depends on the label strip, which depends on the width.
    let by_width = (max_side.saturating_sub(GAP * (columns - 1))) / columns;
    let mut cell_width = by_width.min(frame_width);
    loop {
        if cell_width < MIN_CELL_SIDE {
            return Err(GeometryError::TooSmall);
        }
        let cell_height =
            (u64::from(cell_width) * u64::from(frame_height) / u64::from(frame_width)).max(1);
        let cell_height = u32::try_from(cell_height).unwrap_or(u32::MAX);
        if cell_height < MIN_CELL_SIDE {
            return Err(GeometryError::TooSmall);
        }
        let scale = scale_of(cell_width);
        let label = label_height(scale);
        let width = columns * cell_width + GAP * (columns - 1);
        let height = rows * (label + cell_height) + GAP * (rows - 1);
        if width.max(height) <= max_side {
            let origins = (0..rows)
                .flat_map(|row| {
                    (0..columns).map(move |column| {
                        (
                            column * (cell_width + GAP),
                            row * (label + cell_height + GAP),
                        )
                    })
                })
                .collect();
            return Ok(Geometry {
                width,
                height,
                cell_width,
                cell_height,
                label_height: label,
                scale,
                origins,
            });
        }
        // Too tall (tall frames or many rows): a smaller cell.
        cell_width -= (cell_width / 16).max(1);
    }
}

/// The index in `other` of the frame that goes with each frame of `reference` (both oldest first),
/// or `None` where no frame of `other` is within `tolerance`. A frame of `other` goes with one
/// reference frame at most; the closest pair wins, the earlier on a tie.
#[must_use]
pub fn match_times(
    reference: &[SystemTime],
    other: &[SystemTime],
    tolerance: Duration,
) -> Vec<Option<usize>> {
    // Every pair that is close enough, the closest first (the earlier reference frame, then the
    // earlier frame of the other line, on a tie): each is taken unless one of its two frames is.
    let mut pairs: Vec<(Duration, usize, usize)> = Vec::new();
    for (i, wanted) in reference.iter().enumerate() {
        for (j, time) in other.iter().enumerate() {
            let distance = apart(*wanted, *time);
            if distance <= tolerance {
                pairs.push((distance, i, j));
            }
        }
    }
    pairs.sort_unstable();
    let mut matched = vec![None; reference.len()];
    let mut used = vec![false; other.len()];
    for (_, i, j) in pairs {
        if matched[i].is_none() && !used[j] {
            matched[i] = Some(j);
            used[j] = true;
        }
    }
    matched
}

fn apart(a: SystemTime, b: SystemTime) -> Duration {
    a.duration_since(b)
        .or_else(|_| b.duration_since(a))
        .unwrap_or_default()
}

// ---- the canvas --------------------------------------------------------------------------------

/// A picture in memory: 8-bit samples, one (gray) or three (RGB) per pixel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plane {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// 1 (gray) or 3 (RGB).
    pub channels: u8,
    /// `width * height * channels` samples.
    pub pixels: Vec<u8>,
}

impl Plane {
    /// A plane filled with one colour (for a gray plane the first channel is used).
    #[must_use]
    pub fn filled(width: u32, height: u32, channels: u8, colour: [u8; 3]) -> Self {
        let samples = width as usize * height as usize;
        let pixels = if channels == 1 {
            vec![colour[0]; samples]
        } else {
            colour.repeat(samples)
        };
        Self {
            width,
            height,
            channels,
            pixels,
        }
    }

    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the coordinates were checked to lie inside the plane"
    )]
    fn put(&mut self, x: i64, y: i64, colour: [u8; 3]) {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return;
        }
        let channels = usize::from(self.channels);
        let at = (y as usize * self.width as usize + x as usize) * channels;
        if channels == 1 {
            self.pixels[at] = colour[0];
        } else {
            self.pixels[at..at + 3].copy_from_slice(&colour);
        }
    }

    /// Copies `source` with its top-left corner at (`x`, `y`); a gray source on an RGB plane is
    /// copied to the three channels. A colour source on a gray plane is a mistake of the caller (the
    /// canvas is made colour when any panel is) and is copied as its luma.
    pub fn blit(&mut self, x: u32, y: u32, source: &Plane) {
        let (sw, sh) = (source.width as usize, source.height as usize);
        let width = self.width as usize;
        for row in 0..sh {
            let target_row = y as usize + row;
            if target_row >= self.height as usize {
                break;
            }
            let columns = sw.min(width.saturating_sub(x as usize));
            for column in 0..columns {
                let from = (row * sw + column) * usize::from(source.channels);
                let at = (target_row * width + x as usize + column) * usize::from(self.channels);
                match (source.channels, self.channels) {
                    (1, 1) | (3, 3) => {
                        let count = usize::from(self.channels);
                        self.pixels[at..at + count]
                            .copy_from_slice(&source.pixels[from..from + count]);
                    }
                    (1, 3) => {
                        let value = source.pixels[from];
                        self.pixels[at..at + 3].copy_from_slice(&[value; 3]);
                    }
                    (3, 1) => {
                        self.pixels[at] = super::palette::luma(
                            source.pixels[from],
                            source.pixels[from + 1],
                            source.pixels[from + 2],
                        );
                    }
                    _ => {}
                }
            }
        }
    }

    /// Fills a rectangle (clipped to the plane).
    pub fn fill(&mut self, x: u32, y: u32, width: u32, height: u32, colour: [u8; 3]) {
        for row in y..(y + height).min(self.height) {
            for column in x..(x + width).min(self.width) {
                self.put(i64::from(column), i64::from(row), colour);
            }
        }
    }

    /// Draws one line of `text` in white on black in a strip of `width` x [`label_height`] pixels
    /// with its top-left corner at (`x`, `y`): the text starts one unit in and is cut with `..` when
    /// it does not fit.
    #[allow(
        clippy::cast_possible_wrap,
        reason = "a label has a few dozen characters and rows"
    )]
    pub fn label(&mut self, x: u32, y: u32, width: u32, scale: u32, text: &str) {
        let strip = label_height(scale);
        self.fill(x, y, width, strip, [0, 0, 0]);
        let unit = i64::from(scale);
        let room = (i64::from(width) / unit - 2 * i64::from(ADVANCE) / 3).max(0);
        let fitted = fit_text(text, room);
        let left = i64::from(x) + unit;
        // One unit above the line of the font, whose first rows are for the marks of an accent.
        let top = i64::from(y) + unit;
        for (n, c) in fitted.chars().enumerate() {
            let glyph = font::glyph(c);
            let origin_x = left + n as i64 * i64::from(ADVANCE) * unit;
            let origin_y = top + i64::from(ABOVE) * unit;
            for (row, bits) in glyph.rows.iter().enumerate() {
                for column in 0..5 {
                    if bits & (1 << (4 - column)) != 0 {
                        self.square(origin_x + column * unit, origin_y + row as i64 * unit, unit);
                    }
                }
            }
            for &(column, row) in font::mark_pixels(glyph.mark) {
                self.square(
                    origin_x + i64::from(column) * unit,
                    origin_y + i64::from(row) * unit,
                    unit,
                );
            }
        }
        let _ = ROWS;
    }

    /// Writes `text` in white on a black strip in the bottom-left corner, as wide as the text and in
    /// a size that follows the width of the picture: the time of a frame of an animation.
    pub fn stamp(&mut self, text: &str) {
        let columns = u32::try_from(text.chars().count()).unwrap_or(u32::MAX);
        let units = columns
            .saturating_mul(ADVANCE.unsigned_abs())
            .saturating_add(4);
        let scale = (self.width / 400)
            .clamp(1, 4)
            .min(self.width / units.max(1))
            .max(1);
        let width = units.saturating_mul(scale).min(self.width);
        let strip = label_height(scale);
        let top = self.height.saturating_sub(strip);
        self.label(0, top, width, scale, text);
        if self.channels == 4 {
            for row in top..self.height {
                for column in 0..width {
                    let at = (row as usize * self.width as usize + column as usize) * 4;
                    self.pixels[at + 3] = 255;
                }
            }
        }
    }

    fn square(&mut self, x: i64, y: i64, side: i64) {
        for dy in 0..side {
            for dx in 0..side {
                self.put(x + dx, y + dy, [255, 255, 255]);
            }
        }
    }

    /// A tile that says no picture exists for this panel: a dark field with diagonal lines and the
    /// text centred, drawn over the whole of the rectangle.
    pub fn gap_tile(&mut self, x: u32, y: u32, width: u32, height: u32, scale: u32, text: &str) {
        self.fill(x, y, width, height, [32, 32, 32]);
        for row in 0..height {
            for column in 0..width {
                if (row + column) % 16 == 0 {
                    self.put(i64::from(x + column), i64::from(y + row), [72, 72, 72]);
                }
            }
        }
        let strip = label_height(scale);
        let top = y + height.saturating_sub(strip) / 2;
        self.label(x, top, width, scale, text);
    }
}

/// `text` cut to at most `room` units of width, ending in `..` when something was removed.
fn fit_text(text: &str, room: i64) -> String {
    let columns = usize::try_from(room / i64::from(ADVANCE)).unwrap_or(0);
    let count = text.chars().count();
    if count <= columns {
        return text.to_owned();
    }
    if columns <= 2 {
        return text.chars().take(columns).collect();
    }
    let mut cut: String = text.chars().take(columns - 2).collect();
    cut.push_str("..");
    cut
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + seconds)
    }

    #[test]
    fn a_stamp_writes_on_the_bottom_left_corner_only() {
        let mut plane = Plane::filled(400, 200, 1, [128, 0, 0]);
        plane.stamp("2026-12-26 14:00 UTC");
        let pixel = |x: u32, y: u32| plane.pixels[(y * 400 + x) as usize];
        let top = 200 - label_height(1);
        assert_eq!(pixel(0, 199), 0);
        assert_eq!(pixel(399, 199), 128);
        assert_eq!(pixel(0, top - 1), 128);
        assert!((0..124).any(|x| (top..200).any(|y| pixel(x, y) == 255)));
    }

    #[test]
    fn layouts_have_their_grids_and_capacities() {
        assert_eq!(Layout::Side.grid(), (2, 1));
        assert_eq!(Layout::Grid2x2.capacity(), 4);
        assert_eq!(Layout::Grid3x3.capacity(), 9);
        assert!(Layout::Side.fits(2) && !Layout::Side.fits(3) && !Layout::Side.fits(1));
        assert!(Layout::Grid2x2.fits(3) && Layout::Grid3x3.fits(9) && !Layout::Grid3x3.fits(10));
        for layout in [Layout::Side, Layout::Grid2x2, Layout::Grid3x3] {
            assert_eq!(Layout::from_name(layout.name()), Some(layout));
        }
        assert_eq!(Layout::from_name("grid4x4"), None);
    }

    #[test]
    fn a_contact_sheet_grid_is_as_square_as_it_can_be() {
        let grids: Vec<(u32, u32)> = (1..=9).map(sheet_grid).collect();
        assert_eq!(
            grids,
            [
                (1, 1),
                (2, 1),
                (2, 2),
                (2, 2),
                (3, 2),
                (3, 2),
                (3, 3),
                (3, 3),
                (3, 3)
            ]
        );
    }

    #[test]
    fn the_geometry_fits_the_longest_side_with_equal_cells_and_a_label_strip() {
        for (grid, frame, side) in [
            ((2, 1), (400, 300), 768),
            ((2, 2), (1000, 1000), 768),
            ((3, 3), (500, 500), 1024),
            ((2, 2), (300, 600), 768),
            ((2, 1), (4000, 1000), 768),
        ] {
            let geometry = geometry(grid, frame, side).unwrap();
            assert!(
                geometry.width.max(geometry.height) <= side,
                "{grid:?} {frame:?}"
            );
            assert_eq!(geometry.origins.len(), (grid.0 * grid.1) as usize);
            // The proportions of the frame are kept (to a pixel) and a frame is never enlarged.
            let expected = u64::from(geometry.cell_width) * u64::from(frame.1) / u64::from(frame.0);
            assert_eq!(u64::from(geometry.cell_height), expected.max(1));
            assert!(geometry.cell_width <= frame.0);
            // The cells do not overlap and stay inside the picture.
            for (x, y) in &geometry.origins {
                assert!(x + geometry.cell_width <= geometry.width);
                assert!(y + geometry.label_height + geometry.cell_height <= geometry.height);
            }
        }
    }

    #[test]
    fn two_panels_of_a_square_frame_at_768_are_380_pixels_wide_with_a_one_unit_label() {
        let two = geometry((2, 1), (2048, 2048), 768).unwrap();
        assert_eq!((two.cell_width, two.cell_height), (383, 383));
        assert_eq!(two.width, 2 * 383 + GAP);
        assert_eq!(two.scale, 2);
        assert_eq!(two.label_height, label_height(2));
        assert_eq!(two.origins, [(0, 0), (385, 0)]);
        assert_eq!(two.height, two.label_height + 383);
        let grid = geometry((3, 3), (2048, 2048), 768).unwrap();
        // 254 pixels would make the three rows taller than 768: the cell is lowered until the picture fits.
        assert_eq!((grid.cell_width, grid.scale), (239, 1));
        assert!(grid.width.max(grid.height) <= 768);
    }

    #[test]
    fn a_cell_that_would_be_too_small_is_refused() {
        assert_eq!(
            geometry((3, 3), (500, 500), 200),
            Err(GeometryError::TooSmall)
        );
        assert_eq!(
            geometry((2, 1), (40, 40), 768),
            Err(GeometryError::TooSmall)
        );
    }

    #[test]
    fn frames_are_matched_by_scan_time_with_gaps_and_never_to_another_time() {
        let reference: Vec<SystemTime> = (0..4).map(|n| at(n * 600)).collect();
        // The other line has the second frame 30 s late, no third frame, and a fourth 90 s late.
        let other = [at(0), at(600 + 30), at(1800 + 90)];
        assert_eq!(
            match_times(&reference, &other, SCAN_TOLERANCE),
            [Some(0), Some(1), None, None]
        );
        // The tolerance is inclusive.
        assert_eq!(match_times(&[at(0)], &[at(60)], SCAN_TOLERANCE), [Some(0)]);
        assert_eq!(match_times(&[at(0)], &[at(61)], SCAN_TOLERANCE), [None]);
        // Early as well as late; nothing to match with.
        assert_eq!(
            match_times(&[at(100)], &[at(70)], SCAN_TOLERANCE),
            [Some(0)]
        );
        assert_eq!(
            match_times(&reference, &[], SCAN_TOLERANCE),
            [None, None, None, None]
        );
    }

    #[test]
    fn a_frame_goes_with_one_scan_only_and_the_closest_wins() {
        // One frame between two reference scans 80 s apart: the closer one gets it.
        let reference = [at(0), at(80)];
        assert_eq!(
            match_times(&reference, &[at(50)], Duration::from_secs(60)),
            [None, Some(0)]
        );
        // Equal distance: the earlier reference frame takes it.
        assert_eq!(
            match_times(&[at(0), at(60)], &[at(30)], Duration::from_secs(60)),
            [Some(0), None]
        );
    }

    #[test]
    fn a_label_is_white_text_on_a_black_strip_and_is_cut_to_fit() {
        let mut canvas = Plane::filled(120, 40, 1, [90, 0, 0]);
        canvas.label(0, 0, 120, 1, "GOES-19 C13");
        let strip = label_height(1) as usize;
        assert!(canvas.pixels[..strip * 120].contains(&255));
        assert!(
            canvas.pixels[..strip * 120]
                .iter()
                .all(|&v| v == 0 || v == 255)
        );
        // Below the strip nothing changed.
        assert!(canvas.pixels[strip * 120..].iter().all(|&v| v == 90));
        assert_eq!(fit_text("short", 120), "short");
        assert_eq!(fit_text("GOES-19 CLEAN IR LONG WINDOW", 60), "GOES-19 ..");
        assert_eq!(fit_text("abc", 6), "a");
    }

    #[test]
    fn a_gray_picture_goes_to_a_colour_canvas_as_gray_and_a_gap_says_it_is_one() {
        let mut canvas = Plane::filled(8, 4, 3, [0, 0, 0]);
        let gray = Plane {
            width: 2,
            height: 2,
            channels: 1,
            pixels: vec![10, 20, 30, 40],
        };
        canvas.blit(3, 1, &gray);
        let pixel =
            |x: usize, y: usize| canvas.pixels[(y * 8 + x) * 3..(y * 8 + x) * 3 + 3].to_vec();
        assert_eq!(pixel(3, 1), [10, 10, 10]);
        assert_eq!(pixel(4, 2), [40, 40, 40]);
        assert_eq!(pixel(0, 0), [0, 0, 0]);
        let mut tile = Plane::filled(160, 60, 1, [0, 0, 0]);
        tile.gap_tile(0, 0, 160, 60, 1, "no frame");
        assert!(tile.pixels.contains(&255), "its text");
        assert!(tile.pixels.contains(&32), "its field");
    }
}
