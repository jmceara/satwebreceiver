// SPDX-License-Identifier: GPL-3.0-or-later

//! The two-dimensional lookup of the false colour products (task 105): two grayscale sources of one
//! scan, channel 02 (rows) and channel 13 (columns), become an 8-bit RGB image through a 256 x 256
//! table, the way Goestools' `goesproc` does it (`Image::generateFalseColor`, read on 2026-11-18):
//!
//! 1. each source is taken as 8 bits (the display mapping of the crate);
//! 2. the smaller one is enlarged to the larger grid (the `align` rule of the composition; Goestools
//!    uses `OpenCV`'s resize, so the interpolation of the enlarged pixels may differ by a count);
//! 3. the white fill at both ends of every row (255 up to the first other value, and from the right
//!    end) is made black (`Image::fillSides`), then the curve of the rows is applied (`remap`);
//! 4. the output pixel is `table[row][column]`, `row` the value of the rows source, `column` the one
//!    of the columns source, each in octets of RGB.
//!
//! A pixel of the night side is not treated apart: channel 02 is dark there, so the row is near 0 and
//! the table gives the infrared grey scale. The tables and curves are data files made by
//! `tools/generate_false_colour.py`; each has its [`Credit`]. The result is a visual enhancement, never
//! a calibrated measurement.

use crate::catalog::Credit;
use crate::compose::{compatible, resample};
use crate::image::{Image, ImageError};

/// Entries of a curve, rows and columns of a table.
pub const SIDE: usize = 256;

/// Why a table or a curve was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FalseColourError {
    /// A table is 256 x 256 pixels of RGB (196 608 octets).
    TableSize,
    /// A curve has 256 entries.
    CurveSize,
    /// A source is a colour image.
    NotGray,
    /// The sources are not the same area (their proportions differ by more than one pixel).
    Shape,
    /// Asked to stop.
    Cancelled,
    /// The result is not a valid image.
    Image(ImageError),
}

/// A 256 x 256 table of RGB colours.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table2d {
    rgb: Vec<u8>,
}

impl Table2d {
    /// Reads 256 rows of 256 RGB triples (row = first source, column = second source).
    ///
    /// # Errors
    ///
    /// [`FalseColourError::TableSize`].
    pub fn from_rgb(rgb: &[u8]) -> Result<Self, FalseColourError> {
        if rgb.len() == SIDE * SIDE * 3 {
            Ok(Self { rgb: rgb.to_vec() })
        } else {
            Err(FalseColourError::TableSize)
        }
    }

    /// The colour at `row`, `column`.
    #[must_use]
    pub fn at(&self, row: u8, column: u8) -> [u8; 3] {
        let i = (usize::from(row) * SIDE + usize::from(column)) * 3;
        [self.rgb[i], self.rgb[i + 1], self.rgb[i + 2]]
    }

    /// The octets, row by row.
    #[must_use]
    pub fn rgb(&self) -> &[u8] {
        &self.rgb
    }
}

/// A 256-entry remap of one source (the `remap.ch02` of Goestools).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Curve {
    map: [u8; SIDE],
}

impl Curve {
    /// Reads 256 entries.
    ///
    /// # Errors
    ///
    /// [`FalseColourError::CurveSize`].
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, FalseColourError> {
        let map: [u8; SIDE] = bytes.try_into().map_err(|_| FalseColourError::CurveSize)?;
        Ok(Self { map })
    }

    /// The identity curve.
    #[must_use]
    pub fn identity() -> Self {
        let mut map = [0_u8; SIDE];
        for (i, v) in map.iter_mut().enumerate() {
            *v = u8::try_from(i).unwrap_or(u8::MAX);
        }
        Self { map }
    }

    /// The entry for `value`.
    #[must_use]
    pub fn get(&self, value: u8) -> u8 {
        self.map[usize::from(value)]
    }
}

/// A built-in false colour table with its curve and credit.
#[derive(Clone, Copy, Debug)]
pub struct Entry {
    /// The identifier.
    pub id: &'static str,
    /// The title.
    pub title: &'static str,
    /// The identifier of the curve the table is meant to be used with.
    pub curve: &'static str,
    /// The origin and terms.
    pub credit: Credit,
    table: Source,
}

/// Where the octets of a built-in table are.
#[derive(Clone, Copy, Debug)]
enum Source {
    /// 256 x 256 RGB, as the PNG of the source.
    Raw(&'static [u8]),
    /// A strip of 256 colours spread over a difference of two channels, made 2-D by [`split_window`].
    SplitWindow(&'static [u8]),
}

/// The kelvin of the whole count range of the infrared channels (channel 13: 255 is 89.62 K and 0 is
/// 340.35 K), in thousandths: one count is 250 730 / 255 thousandths of a kelvin.
const IR_RANGE_MILLI: i64 = 250_730;

/// The Split Window Difference table (the `abi_split_difference.png` strip of `SatDump`, read over a
/// difference of -10 K to +10 K as its preset does): row = channel 13 count, column = channel 15
/// count, both taken on the nominal scale of channel 13. The infrared counts run backwards (255 is the
/// coldest), so `T13 - T15` is `(c15 - c13)` counts. An approximation by counts, not a calibrated
/// brightness temperature difference.
fn split_window(strip: &[u8]) -> Result<Table2d, FalseColourError> {
    if strip.len() != SIDE * 3 {
        return Err(FalseColourError::TableSize);
    }
    let mut rgb = Vec::with_capacity(SIDE * SIDE * 3);
    for row in 0..256_i64 {
        for column in 0..256_i64 {
            let diff = (column - row) * IR_RANGE_MILLI / 255;
            let index = ((diff + 10_000) * 255 + 10_000)
                .div_euclid(20_000)
                .clamp(0, 255);
            let at = usize::try_from(index).unwrap_or(0) * 3;
            rgb.extend_from_slice(&strip[at..at + 3]);
        }
    }
    Table2d::from_rgb(&rgb)
}

impl Entry {
    /// The table.
    ///
    /// # Errors
    ///
    /// Never for a built-in entry (a test checks every size).
    pub fn table(&self) -> Result<Table2d, FalseColourError> {
        match self.table {
            Source::Raw(bytes) => Table2d::from_rgb(bytes),
            Source::SplitWindow(strip) => split_window(strip),
        }
    }
}

const WXSTAR: Credit = Credit {
    source: "wx-star.com false colour (shipped with Goestools and SatDump)",
    author: "Harry Dove-Robinson",
    license: "No license file; used by Goestools and SatDump; used here under the owner exception of 2026-11-18",
    url: "https://github.com/hdoverobinson/wx-star_false-color",
    note: "256 x 256 table and channel 02 curve, alpha dropped, unchanged",
};

const USRADIOGUY: Credit = Credit {
    source: "usradioguy.com Custom Color Lookup Table, version 2.8",
    author: "Carl Reinemann",
    license: "No license statement; used here under the owner exception of 2026-11-18",
    url: "https://usradioguy.com/custom-color-lookup-table/",
    note: "256 x 256 table (as in SatDump resources/lut/goes/abi) and the improved channel 02 curve of 2022-06, unchanged",
};

const SATDUMP: Credit = Credit {
    source: "SatDump resources/lut/cal/abi_split_difference.png",
    author: "SatDump contributors",
    license: "GPL-3.0",
    url: "https://github.com/SatDump/SatDump",
    note: "the 256 colours of the strip, spread over -10 K to +10 K of channel 13 minus channel 15 as the SatDump preset does",
};

static ENTRIES: [Entry; 4] = [
    Entry {
        id: "wxstar",
        title: "wx-star false colour (Goestools default)",
        curve: "wxstar",
        credit: WXSTAR,
        table: Source::Raw(include_bytes!("../data/table_wxstar.rgb")),
    },
    Entry {
        id: "wxstar-sat20",
        title: "wx-star false colour, 20 % saturation",
        curve: "wxstar",
        credit: WXSTAR,
        table: Source::Raw(include_bytes!("../data/table_wxstar_sat20.rgb")),
    },
    Entry {
        id: "usradioguy",
        title: "usradioguy.com custom table v2.8",
        curve: "usradioguy",
        credit: USRADIOGUY,
        table: Source::Raw(include_bytes!("../data/table_usradioguy.rgb")),
    },
    Entry {
        id: "split-window",
        title: "Split window difference, channel 13 and channel 15",
        curve: "",
        credit: SATDUMP,
        table: Source::SplitWindow(include_bytes!("../data/strip_split_difference.rgb")),
    },
];

/// The built-in tables.
#[must_use]
pub fn entries() -> &'static [Entry] {
    &ENTRIES
}

/// The built-in table `id`.
#[must_use]
pub fn entry(id: &str) -> Option<&'static Entry> {
    ENTRIES.iter().find(|e| e.id == id)
}

/// The built-in curve `id` (`wxstar`, `usradioguy`) and its credit.
#[must_use]
pub fn curve(id: &str) -> Option<(Curve, Credit)> {
    let (bytes, credit): (&[u8], Credit) = match id {
        "wxstar" => (include_bytes!("../data/curve_wxstar.bin"), WXSTAR),
        "usradioguy" => (include_bytes!("../data/curve_usradioguy.bin"), USRADIOGUY),
        _ => return None,
    };
    Some((Curve::from_bytes(bytes).ok()?, credit))
}

/// The white fill at the ends of each row becomes black (Goestools `fillSides`).
fn fill_sides(pixels: &mut [u8], width: usize) {
    for row in pixels.chunks_mut(width) {
        for v in row.iter_mut() {
            if *v == 0xff {
                *v = 0;
            } else {
                break;
            }
        }
        for v in row.iter_mut().rev() {
            if *v == 0xff {
                *v = 0;
            } else {
                break;
            }
        }
    }
}

/// The planes of the colour image of two aligned 8-bit planes of `width` columns: the white fill of
/// each row is made black, the curve is applied to the rows and the table is read.
#[must_use]
pub fn lookup_planes(
    mut rows: Vec<u8>,
    mut columns: Vec<u8>,
    width: usize,
    row_curve: Option<&Curve>,
    table: &Table2d,
) -> [Vec<u8>; 3] {
    fill_sides(&mut rows, width);
    fill_sides(&mut columns, width);
    let mut out = [
        Vec::with_capacity(rows.len()),
        Vec::with_capacity(rows.len()),
        Vec::with_capacity(rows.len()),
    ];
    for (&r, &c) in rows.iter().zip(&columns) {
        let r = row_curve.map_or(r, |k| k.get(r));
        let [cr, cg, cb] = table.at(r, c);
        out[0].push(cr);
        out[1].push(cg);
        out[2].push(cb);
    }
    out
}

/// Makes the false colour image from `rows` (channel 02) and `columns` (channel 13).
///
/// # Errors
///
/// [`FalseColourError`].
pub fn lookup(
    rows: &Image,
    columns: &Image,
    row_curve: Option<&Curve>,
    table: &Table2d,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, FalseColourError> {
    if rows.is_color() || columns.is_color() {
        return Err(FalseColourError::NotGray);
    }
    let mut a = (rows.width(), rows.height(), rows.display_samples());
    let mut b = (columns.width(), columns.height(), columns.display_samples());
    let (gw, gh) = if u64::from(a.0) * u64::from(a.1) >= u64::from(b.0) * u64::from(b.1) {
        (a.0, a.1)
    } else {
        (b.0, b.1)
    };
    if !compatible(a.0, a.1, gw, gh) || !compatible(b.0, b.1, gw, gh) {
        return Err(FalseColourError::Shape);
    }
    for p in [&mut a, &mut b] {
        if (p.0, p.1) != (gw, gh) {
            p.2 = resample(&p.2, p.0, p.1, gw, gh);
        }
    }
    if cancelled() {
        return Err(FalseColourError::Cancelled);
    }
    let [r, g, bl] = lookup_planes(a.2, b.2, gw as usize, row_curve, table);
    let mut out = Vec::with_capacity(r.len() * 3);
    for ((&r, &g), &b) in r.iter().zip(&g).zip(&bl) {
        out.extend([u16::from(r), u16::from(g), u16::from(b)]);
    }
    Image::new_color(gw, gh, 3, out).map_err(FalseColourError::Image)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn never() -> bool {
        false
    }

    fn gray(w: u32, h: u32, v: &[u16]) -> Image {
        Image::new(w, h, 8, v.to_vec()).unwrap()
    }

    /// A table whose colour says its own row and column.
    fn probe() -> Table2d {
        let mut rgb = Vec::new();
        for r in 0..SIDE {
            for c in 0..SIDE {
                rgb.extend([u8::try_from(r).unwrap(), u8::try_from(c).unwrap(), 7]);
            }
        }
        Table2d::from_rgb(&rgb).unwrap()
    }

    #[test]
    fn the_row_is_the_first_source_and_the_column_the_second() {
        let out = lookup(
            &gray(2, 1, &[10, 20]),
            &gray(2, 1, &[30, 40]),
            None,
            &probe(),
            &never,
        )
        .unwrap();
        assert_eq!(out.samples(), [10, 30, 7, 20, 40, 7]);
    }

    #[test]
    fn the_curve_remaps_the_rows_only() {
        let mut bytes = [0_u8; SIDE];
        bytes[10] = 99;
        let curve = Curve::from_bytes(&bytes).unwrap();
        let out = lookup(
            &gray(1, 1, &[10]),
            &gray(1, 1, &[30]),
            Some(&curve),
            &probe(),
            &never,
        )
        .unwrap();
        assert_eq!(out.samples(), [99, 30, 7]);
    }

    #[test]
    fn the_white_fill_at_the_sides_becomes_black_before_the_curve() {
        let out = lookup(
            &gray(4, 1, &[255, 255, 5, 255]),
            &gray(4, 1, &[255, 9, 255, 255]),
            None,
            &probe(),
            &never,
        )
        .unwrap();
        // rows: 255 255 5 255 -> 0 0 5 0; columns: 255 9 255 255 -> 0 9 0 0.
        assert_eq!(out.samples(), [0, 0, 7, 0, 9, 7, 5, 0, 7, 0, 0, 7]);
    }

    #[test]
    fn the_smaller_source_is_enlarged_to_the_larger_grid() {
        let out = lookup(
            &gray(1, 1, &[50]),
            &gray(2, 2, &[1, 2, 3, 4]),
            None,
            &probe(),
            &never,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (2, 2));
        assert_eq!(out.samples(), [50, 1, 7, 50, 2, 7, 50, 3, 7, 50, 4, 7]);
    }

    #[test]
    fn sources_of_another_shape_are_refused() {
        let e = lookup(
            &gray(4, 1, &[1, 2, 3, 4]),
            &gray(1, 4, &[1, 2, 3, 4]),
            None,
            &probe(),
            &never,
        );
        assert_eq!(e, Err(FalseColourError::Shape));
    }

    #[test]
    fn a_cancelled_lookup_stops() {
        let e = lookup(
            &gray(1, 1, &[1]),
            &gray(1, 1, &[1]),
            None,
            &probe(),
            &|| true,
        );
        assert_eq!(e, Err(FalseColourError::Cancelled));
    }

    #[test]
    fn tables_and_curves_of_the_wrong_size_are_refused() {
        assert_eq!(
            Table2d::from_rgb(&[0; 10]),
            Err(FalseColourError::TableSize)
        );
        assert_eq!(
            Curve::from_bytes(&[0; 255]),
            Err(FalseColourError::CurveSize)
        );
    }

    #[test]
    fn every_built_in_table_and_curve_is_valid_and_credited() {
        for e in entries() {
            let t = e.table().unwrap();
            assert_eq!(t.rgb().len(), 196_608, "{}", e.id);
            if e.curve.is_empty() {
                continue;
            }
            assert!(e.credit.author.len() > 3 && e.credit.url.starts_with("https://"));
            assert!(curve(e.curve).is_some(), "{}", e.id);
        }
        // Dark channel 02 and warm (low count) infrared is dark; bright and cold is white.
        let wx = entry("wxstar").unwrap().table().unwrap();
        assert_eq!(wx.at(0, 0), [0, 0, 0]);
        assert_eq!(wx.at(255, 255), [255, 255, 255]);
        assert_eq!(wx.at(0, 255), [0, 0, 2]);
        assert_eq!(wx.at(255, 0), [255, 255, 253]);
        let (curve, _) = curve("wxstar").unwrap();
        assert_eq!((curve.get(0), curve.get(16)), (0, 97));
        let sat = entry("wxstar-sat20").unwrap().table().unwrap();
        assert_ne!(sat.rgb(), wx.rgb());
    }

    #[test]
    fn the_split_window_table_is_neutral_on_the_diagonal_and_runs_with_the_difference() {
        let t = entry("split-window").unwrap().table().unwrap();
        // Equal counts: a difference of 0 K, the middle of the strip, whatever the temperature.
        assert_eq!(t.at(10, 10), t.at(200, 200));
        // 10 K or more (colder channel 15: a higher count, 11 counts or more) and the opposite end.
        assert_ne!(t.at(100, 100), t.at(100, 140));
        assert_ne!(t.at(100, 140), t.at(140, 100));
        assert_eq!(t.at(0, 255), t.at(0, 250));
    }

    #[test]
    fn the_same_inputs_give_the_same_image() {
        let t = entry("usradioguy").unwrap().table().unwrap();
        let (c, _) = curve("usradioguy").unwrap();
        let go = || {
            lookup(
                &gray(2, 2, &[0, 80, 160, 255]),
                &gray(2, 2, &[255, 100, 3, 0]),
                Some(&c),
                &t,
                &never,
            )
            .unwrap()
        };
        assert_eq!(go(), go());
    }
}
