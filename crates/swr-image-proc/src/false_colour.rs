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
    /// The identifier of the curve of the rows (the visible channel) the table is meant to be used with.
    pub curve: &'static str,
    /// The identifier of the curve of the columns (the infrared channel), empty when there is none
    /// (only the Himawari-9 tables of task 380 have one).
    pub column_curve: &'static str,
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
    /// The day table, and the first row of the night table fading out over it ([`day_and_night`]).
    DayAndNight(&'static [u8], &'static [u8]),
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

/// The row from which [`day_and_night`] is the day table alone (after the curve, a channel 02 level of about 19).
const TWILIGHT_ROWS: usize = 110;

/// The day table with the clouds of the night (task 438). The night table of the `USRadioguy` edition changes
/// from the night colours to the day ones within three levels of channel 02, which draws a ragged edge
/// along the twilight. Here its first row, the full night, fades out over [`TWILIGHT_ROWS`] rows (smooth step),
/// and each pixel takes the brighter of both, so no colour of the day table gets darker.
fn day_and_night(day: &[u8], night: &[u8]) -> Result<Table2d, FalseColourError> {
    if day.len() != SIDE * SIDE * 3 || night.len() < SIDE * 3 {
        return Err(FalseColourError::TableSize);
    }
    let whole = TWILIGHT_ROWS.pow(3);
    let mut rgb = day.to_vec();
    for (row, line) in rgb
        .as_chunks_mut::<{ SIDE * 3 }>()
        .0
        .iter_mut()
        .take(TWILIGHT_ROWS)
        .enumerate()
    {
        let left = TWILIGHT_ROWS - row;
        let weight = left * left * (3 * TWILIGHT_ROWS - 2 * left);
        for (value, &dark) in line.iter_mut().zip(night) {
            let faded = (usize::from(dark) * weight + whole / 2) / whole;
            *value = (*value).max(u8::try_from(faded).unwrap_or(u8::MAX));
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
            Source::DayAndNight(day, night) => day_and_night(day, night),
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
    note: "256 x 256 table (as in SatDump resources/lut/goes/abi) and the improved channel 02 curve of 2022-06, unchanged; byte for byte the usradioguy_lut.png and usradioguy_ch02_curve.png of the USRadioguy edition of Goestools (BSD-2-Clause, github.com/creinemann/goestools)",
};

/// The `USRadioguy` edition of Goestools (task 380): the night and natural tables and the Himawari-9 tables and
/// curves of `share/usradioguy/`, taken unchanged (commit `fa5f2b73017d`, 2026-12-23).
const USRADIOGUY_EDITION: Credit = Credit {
    source: "USRadioguy edition of Goestools, share/usradioguy (usradioguy.com/goestools)",
    author: "Carl Reinemann (USRadioguy edition); Pieter Noordhuis (Goestools)",
    license: "BSD-2-Clause, Copyright 2017 Pieter Noordhuis (the licence of the repository; the table files carry none of their own); used with the project owner's authorization, with credit",
    url: "https://github.com/creinemann/goestools",
    note: "256 x 256 table or 256-entry curve, decoded from the PNG of the repository without any change",
};

const SATDUMP: Credit = Credit {
    source: "SatDump resources/lut/cal/abi_split_difference.png",
    author: "SatDump contributors",
    license: "GPL-3.0",
    url: "https://github.com/SatDump/SatDump",
    note: "the 256 colours of the strip, spread over -10 K to +10 K of channel 13 minus channel 15 as the SatDump preset does",
};

static ENTRIES: [Entry; 9] = [
    Entry {
        id: "wxstar",
        title: "wx-star false colour (Goestools default)",
        curve: "wxstar",
        column_curve: "",
        credit: WXSTAR,
        table: Source::Raw(include_bytes!("../data/table_wxstar.rgb")),
    },
    Entry {
        id: "wxstar-sat20",
        title: "wx-star false colour, 20 % saturation",
        curve: "wxstar",
        column_curve: "",
        credit: WXSTAR,
        table: Source::Raw(include_bytes!("../data/table_wxstar_sat20.rgb")),
    },
    Entry {
        id: "usradioguy",
        title: "usradioguy.com custom table v2.8",
        curve: "usradioguy",
        column_curve: "",
        credit: USRADIOGUY,
        table: Source::Raw(include_bytes!("../data/table_usradioguy.rgb")),
    },
    Entry {
        id: "usradioguy-night",
        title: "USRadioguy night table (cloud tops stay visible on the night side)",
        curve: "usradioguy",
        column_curve: "",
        credit: USRADIOGUY_EDITION,
        table: Source::Raw(include_bytes!("../data/table_usradioguy_night.rgb")),
    },
    Entry {
        id: "usradioguy-natural",
        title: "USRadioguy natural table (experimental)",
        curve: "usradioguy",
        column_curve: "",
        credit: USRADIOGUY_EDITION,
        table: Source::Raw(include_bytes!("../data/table_usradioguy_natural.rgb")),
    },
    Entry {
        id: "usradioguy-day-night",
        title: "USRadioguy day table with the cloud tops of the night",
        curve: "usradioguy",
        column_curve: "",
        credit: Credit {
            note: "the day table (version 2.8) with the first row of the night table fading out over the twilight; combined by this project",
            ..USRADIOGUY_EDITION
        },
        table: Source::DayAndNight(
            include_bytes!("../data/table_usradioguy.rgb"),
            include_bytes!("../data/table_usradioguy_night.rgb"),
        ),
    },
    Entry {
        id: "himawari9",
        title: "Himawari-9 table, day (visible and infrared, relayed counts)",
        curve: "himawari9-vs",
        column_curve: "himawari9-ir",
        credit: USRADIOGUY_EDITION,
        table: Source::Raw(include_bytes!("../data/table_himawari9.rgb")),
    },
    Entry {
        id: "himawari9-night",
        title: "Himawari-9 night table with natural land colours",
        curve: "himawari9-vs",
        column_curve: "himawari9-ir",
        credit: USRADIOGUY_EDITION,
        table: Source::Raw(include_bytes!("../data/table_himawari9_night.rgb")),
    },
    Entry {
        id: "split-window",
        title: "Split window difference, channel 13 and channel 15",
        curve: "",
        column_curve: "",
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

/// The built-in curve `id` (`wxstar`, `usradioguy`, `himawari9-vs`, `himawari9-ir`) and its credit.
#[must_use]
pub fn curve(id: &str) -> Option<(Curve, Credit)> {
    let (bytes, credit): (&[u8], Credit) = match id {
        "wxstar" => (include_bytes!("../data/curve_wxstar.bin"), WXSTAR),
        "usradioguy" => (include_bytes!("../data/curve_usradioguy.bin"), USRADIOGUY),
        "himawari9-vs" => (
            include_bytes!("../data/curve_himawari9_vs.bin"),
            USRADIOGUY_EDITION,
        ),
        "himawari9-ir" => (
            include_bytes!("../data/curve_himawari9_ir.bin"),
            USRADIOGUY_EDITION,
        ),
        _ => return None,
    };
    Some((Curve::from_bytes(bytes).ok()?, credit))
}

/// The enhanced infrared colours `id` (`himawari9-geofusion`): one colour per level of the infrared
/// source after its curve, for a source whose files carry no temperature scale.
#[must_use]
pub fn infrared_colours(id: &str) -> Option<(Vec<[u8; 3]>, Credit)> {
    let bytes: &[u8; 3 * SIDE] = match id {
        "himawari9-geofusion" => include_bytes!("../data/colours_himawari9_geofusion.rgb"),
        _ => return None,
    };
    let colours = bytes.as_chunks::<3>().0.to_vec();
    Some((colours, USRADIOGUY_EDITION))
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

/// The levels a table is read at, made in place from a source plane of `width` columns: the white fill
/// of each row is made black, then the curve is applied when there is one.
pub fn to_levels(plane: &mut [u8], width: usize, curve: Option<&Curve>) {
    fill_sides(plane, width);
    if let Some(curve) = curve {
        for v in plane {
            *v = curve.get(*v);
        }
    }
}

/// The planes of the colour image of two aligned planes of levels ([`to_levels`]).
#[must_use]
pub fn read_table(rows: &[u8], columns: &[u8], table: &Table2d) -> [Vec<u8>; 3] {
    let mut out = [
        Vec::with_capacity(rows.len()),
        Vec::with_capacity(rows.len()),
        Vec::with_capacity(rows.len()),
    ];
    for (&r, &c) in rows.iter().zip(columns) {
        let [cr, cg, cb] = table.at(r, c);
        out[0].push(cr);
        out[1].push(cg);
        out[2].push(cb);
    }
    out
}

/// The planes of the colour image of two aligned 8-bit planes of `width` columns: the white fill of
/// each row is made black, the curves are applied to the rows (and, when there is one, to the columns)
/// and the table is read.
#[must_use]
pub fn lookup_planes(
    mut rows: Vec<u8>,
    mut columns: Vec<u8>,
    width: usize,
    row_curve: Option<&Curve>,
    column_curve: Option<&Curve>,
    table: &Table2d,
) -> [Vec<u8>; 3] {
    to_levels(&mut rows, width, row_curve);
    to_levels(&mut columns, width, column_curve);
    read_table(&rows, &columns, table)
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
    let [r, g, bl] = lookup_planes(a.2, b.2, gw as usize, row_curve, None, table);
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

    fn hex(bytes: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        use std::fmt::Write as _;
        Sha256::digest(bytes)
            .iter()
            .fold(String::new(), |mut out, b| {
                let _ = write!(out, "{b:02x}");
                out
            })
    }

    /// Task 380: the decoded octets of the PNG files of the `USRadioguy` edition of Goestools
    /// (`creinemann/goestools`, commit `fa5f2b73017d`, 2026-12-23); the SHA-256 of the PNG files are in
    /// `docs/protocols/goes-imagery-enhancements.md`.
    #[test]
    fn the_usradioguy_tables_and_curves_are_the_files_of_the_repository() {
        for (id, sha) in [
            (
                "usradioguy",
                "25f64f429528c314d14e359176958fc2480b8a82bfb10d49729ae65f3b92a064",
            ),
            (
                "usradioguy-night",
                "c44d4bf4f4f69b9dcbcad6890577ef85e5f16edd4842edca1385041640f4782f",
            ),
            (
                "usradioguy-natural",
                "07c328d43547fa6bcc438e3f8c0a39702aa4eab232f62f871721e3f8f5ce8867",
            ),
            (
                "himawari9",
                "d9b47326549c00217c390c25d3040e3129c5a40eec7c45e2f10ad61b622dd975",
            ),
            (
                "himawari9-night",
                "55914605c063179121ebee7d09b1477b7e6579d148f5b6c03e8b3f196be46c63",
            ),
        ] {
            let table = entry(id).unwrap().table().unwrap();
            assert_eq!(table.rgb().len(), 196_608, "{id}");
            assert_eq!(hex(table.rgb()), sha, "{id}");
        }
        for (id, sha) in [
            (
                "usradioguy",
                "44b3ca21cf1d97d4ce19788b402e456a2ea9ddca7040bca45f7a235d2a14ffb9",
            ),
            (
                "himawari9-vs",
                "c21a4cd856f73cd81860b94ba5a44f02881bcccecf11d88244b2a371f1e8e1c3",
            ),
            (
                "himawari9-ir",
                "bee6f5e2bef4c03cfbf4ccd4450902631630b7c54160df72da6b54bfd61fae4f",
            ),
        ] {
            let (curve, credit) = curve(id).unwrap();
            let octets: Vec<u8> = (0..=255).map(|v| curve.get(v)).collect();
            assert_eq!(hex(&octets), sha, "{id}");
            assert!(credit.author.contains("Reinemann"), "{id}");
        }
    }

    #[test]
    fn the_day_and_night_table_has_both_and_no_step_between_them() {
        let table = |id: &str| entry(id).unwrap().table().unwrap();
        let (day, night, both) = (
            table("usradioguy"),
            table("usradioguy-night"),
            table("usradioguy-day-night"),
        );
        let (curve, _) = curve("usradioguy").unwrap();
        let step = |t: &Table2d| {
            let of = |v: u8, ir: u8| t.at(curve.get(v), ir).map(i32::from);
            (0..=254_u8)
                .flat_map(|v| (0..=255_u8).map(move |ir| (v, ir)))
                .flat_map(|(v, ir)| {
                    let (a, b) = (of(v, ir), of(v + 1, ir));
                    [0, 1, 2].map(|k| (a[k] - b[k]).abs())
                })
                .max()
                .unwrap()
        };
        assert!(step(&both) <= step(&day), "{} {}", step(&both), step(&day));
        assert!(step(&night) > 2 * step(&both));
        for ir in 0..=255_u8 {
            let most = |a: [u8; 3], b: [u8; 3]| [0, 1, 2].map(|k| a[k].max(b[k]));
            assert_eq!(both.at(0, ir), most(day.at(0, ir), night.at(0, ir)));
            assert_eq!(both.at(110, ir), day.at(110, ir));
            assert_eq!(both.at(255, ir), day.at(255, ir));
        }
    }

    #[test]
    fn the_new_tables_have_the_colours_of_their_corners_and_centre() {
        // (row 0, column 0), (0, 255), (255, 0), (255, 255) and (128, 128) read from the PNG files.
        for (id, colours) in [
            (
                "usradioguy",
                [
                    [6, 6, 6],
                    [6, 6, 8],
                    [254, 254, 253],
                    [254, 254, 254],
                    [47, 85, 191],
                ],
            ),
            (
                "usradioguy-night",
                [
                    [6, 6, 6],
                    [150, 168, 196],
                    [254, 254, 253],
                    [254, 254, 254],
                    [47, 85, 191],
                ],
            ),
            (
                "usradioguy-natural",
                [
                    [4, 8, 22],
                    [150, 168, 196],
                    [200, 196, 188],
                    [214, 236, 255],
                    [40, 74, 111],
                ],
            ),
            (
                "himawari9",
                [
                    [7, 4, 3],
                    [6, 6, 8],
                    [255, 182, 116],
                    [254, 254, 254],
                    [47, 85, 191],
                ],
            ),
            (
                "himawari9-night",
                [
                    [10, 6, 4],
                    [150, 168, 196],
                    [255, 182, 116],
                    [254, 254, 254],
                    [47, 85, 191],
                ],
            ),
        ] {
            let t = entry(id).unwrap().table().unwrap();
            let got = [
                t.at(0, 0),
                t.at(0, 255),
                t.at(255, 0),
                t.at(255, 255),
                t.at(128, 128),
            ];
            assert_eq!(got, colours, "{id}");
        }
    }

    #[test]
    fn a_gradient_through_a_new_table_gives_the_pixels_of_the_table() {
        let night = entry("usradioguy-night").unwrap().table().unwrap();
        // Counts 1, 128 and 254 avoid the white fill at the ends of a row; the curve is the identity.
        let out = lookup(
            &gray(3, 1, &[1, 128, 254]),
            &gray(3, 1, &[254, 128, 1]),
            None,
            &night,
            &never,
        )
        .unwrap();
        let mut expected = Vec::new();
        for (r, c) in [(1, 254), (128, 128), (254, 1)] {
            expected.extend(night.at(r, c).map(u16::from));
        }
        assert_eq!(out.samples(), expected);
    }

    #[test]
    fn the_himawari_tables_read_the_visible_through_one_curve_and_the_infrared_through_another() {
        let t = entry("himawari9").unwrap().table().unwrap();
        let (vs, _) = curve("himawari9-vs").unwrap();
        let (ir, _) = curve("himawari9-ir").unwrap();
        assert_eq!(entry("himawari9").unwrap().curve, "himawari9-vs");
        assert_eq!(entry("himawari9").unwrap().column_curve, "himawari9-ir");
        assert_eq!((vs.get(1), vs.get(2), vs.get(3)), (19, 32, 51));
        assert_eq!((ir.get(1), ir.get(2), ir.get(255)), (34, 36, 250));
        let [r, g, b] = lookup_planes(vec![1, 2, 3], vec![1, 2, 3], 3, Some(&vs), Some(&ir), &t);
        for (n, (row, column)) in [(1_u8, 1_u8), (2, 2), (3, 3)].into_iter().enumerate() {
            assert_eq!(
                [r[n], g[n], b[n]],
                t.at(vs.get(row), ir.get(column)),
                "pixel {n}"
            );
        }
    }

    #[test]
    fn every_new_entry_names_curves_that_exist_and_credits_its_authors() {
        for e in entries() {
            for id in [e.curve, e.column_curve] {
                assert!(id.is_empty() || curve(id).is_some(), "{} {id}", e.id);
            }
            if e.credit.url.contains("creinemann/goestools") {
                assert!(e.credit.author.contains("Reinemann"), "{}", e.id);
                assert!(e.credit.license.contains("BSD-2-Clause"), "{}", e.id);
            }
        }
        for id in [
            "usradioguy-night",
            "usradioguy-natural",
            "himawari9",
            "himawari9-night",
        ] {
            let c = entry(id).unwrap().credit;
            assert!(
                c.author.contains("Reinemann") && c.author.contains("Noordhuis"),
                "{id}"
            );
            assert!(
                c.license.contains("BSD-2-Clause") && c.license.contains("Pieter Noordhuis"),
                "{id}"
            );
            assert_eq!(c.url, "https://github.com/creinemann/goestools", "{id}");
        }
    }

    /// Task 380: the notice files carry the credit of every table taken from the `USRadioguy` edition.
    #[test]
    fn the_notice_files_credit_the_authors_and_the_data_files_of_the_usradioguy_edition() {
        let notices = include_str!("../../../THIRD-PARTY-NOTICES.md");
        let inventory = include_str!("../../../docs/compliance/third-party.md");
        for text in [notices, inventory] {
            for needle in [
                "https://github.com/creinemann/goestools",
                "Carl Reinemann",
                "Pieter Noordhuis",
                "BSD-2-Clause",
            ] {
                assert!(text.contains(needle), "{needle}");
            }
        }
        for file in ["table_usradioguy_night.rgb", "curve_himawari9_ir.bin"] {
            assert!(inventory.contains(file), "{file}");
        }
        assert!(notices.contains("Copyright (c) 2017, Pieter Noordhuis"));
        assert!(
            notices.contains("THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS")
        );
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
