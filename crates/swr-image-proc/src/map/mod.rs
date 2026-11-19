// SPDX-License-Identifier: GPL-3.0-or-later

//! Map lines over an image in its native projection (task 246): the packaged map data, the
//! projection of its lines into the pixels of an image through a [`Georeference`], and the drawing
//! of the lines.
//!
//! **Data.** `data/map_lines.swrmap` (format in `tools/generate_map_data.py`, 309 KB) holds the lines
//! made from the Natural Earth 1:50 000 000 shapefiles *Admin 0 - Countries* and *Admin 1 - States,
//! Provinces*, both the variants with the lakes cut out (public domain, version 5.1.1; credit in
//! `docs/compliance/third-party.md`): layer one is the borders between countries, the coastlines and the
//! shores of lakes, layer two the internal lines of the states and provinces. They are packaged with
//! the program, never fetched at run time. A third layer, the **graticule**, is generated: a
//! parallel and a meridian every `n` degrees (1 to 30).
//!
//! **Projection.** A line is a list of points in thousandths of a degree. [`project`] samples it every
//! half degree (a straight edge of the data is a curve on the image), asks the georeference for the pixel of
//! each sample, **ends the run where the line leaves the disk** (the limb is found by bisection, so the
//! lines reach the edge of the disk and no further) and starts a new one where it comes back. [`projected`]
//! keeps the result of the last few navigations: the same satellite, region and navigation give the
//! same lines, and the work is done once.
//!
//! **Drawing.** [`draw`] blends lines into a grayscale image with an anti-aliased stroke of any width
//! (the coverage of a pixel is its overlap with the stroke, from its distance to the segment), at an
//! opacity and a colour of the scale. It works on the samples in place and never allocates more than the
//! coverage of one stretch of a line.

mod draw;
mod project;

use std::sync::OnceLock;

pub use draw::{Stroke, draw, draw_color};
pub use project::{Polyline, clip_to_view, project, projected, simplify};

/// The packaged lines.
const DATA: &[u8] = include_bytes!("../../data/map_lines.swrmap");
const MAGIC: &[u8; 8] = b"SWRMAP1\0";

/// A line, in thousandths of a degree: longitude, latitude.
pub(crate) type Line = Vec<(i32, i32)>;

/// A layer of lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layer {
    /// Borders between countries, coastlines and shores of lakes.
    Borders,
    /// The lines of the states and provinces that are not borders.
    States,
    /// A parallel and a meridian every `n` degrees.
    Grid,
}

impl Layer {
    /// The identifier an interface and the API use.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Borders => "borders",
            Self::States => "states",
            Self::Grid => "grid",
        }
    }

    /// The layer named `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        [Self::Borders, Self::States, Self::Grid]
            .into_iter()
            .find(|layer| layer.id() == id)
    }
}

/// The lines of the data layers.
#[derive(Debug, Default)]
pub struct MapData {
    borders: Vec<Line>,
    states: Vec<Line>,
}

impl MapData {
    /// The lines of a data layer (`None` for the graticule, which is generated).
    #[must_use]
    pub(crate) fn lines(&self, layer: Layer) -> Option<&[Line]> {
        match layer {
            Layer::Borders => Some(&self.borders),
            Layer::States => Some(&self.states),
            Layer::Grid => None,
        }
    }

    /// The number of lines and of points of a data layer.
    #[must_use]
    pub fn size(&self, layer: Layer) -> (usize, usize) {
        self.lines(layer).map_or((0, 0), |lines| {
            (lines.len(), lines.iter().map(Vec::len).sum())
        })
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let b = *self.bytes.get(self.at)?;
        self.at += 1;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        let slice = self.bytes.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_le_bytes(slice.try_into().ok()?))
    }

    fn varint(&mut self) -> Option<u64> {
        let (mut value, mut shift) = (0_u64, 0_u32);
        loop {
            let b = self.byte()?;
            value |= u64::from(b & 0x7f) << shift;
            if b & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
            if shift > 63 {
                return None;
            }
        }
    }

    fn signed(&mut self) -> Option<i64> {
        let z = self.varint()?;
        Some(i64::try_from(z >> 1).ok()? ^ -i64::try_from(z & 1).ok()?)
    }
}

/// Decodes the packaged format; `None` when the bytes are not that format (the checks of the
/// reader never read beyond the data).
fn decode(bytes: &[u8]) -> Option<MapData> {
    if bytes.get(..8)? != MAGIC {
        return None;
    }
    let mut reader = Reader { bytes, at: 8 };
    let layers = reader.byte()?;
    let mut data = MapData::default();
    for _ in 0..layers {
        let id = reader.byte()?;
        let count = usize::try_from(reader.u32()?).ok()?;
        let mut lines = Vec::with_capacity(count.min(1 << 16));
        for _ in 0..count {
            let n = usize::try_from(reader.varint()?).ok()?;
            if !(2..=1 << 20).contains(&n) {
                return None;
            }
            let mut line = Vec::with_capacity(n);
            let (mut lon, mut lat) = (0_i64, 0_i64);
            for _ in 0..n {
                lon += reader.signed()?;
                lat += reader.signed()?;
                line.push((i32::try_from(lon).ok()?, i32::try_from(lat).ok()?));
            }
            lines.push(line);
        }
        match id {
            1 => data.borders = lines,
            2 => data.states = lines,
            _ => return None,
        }
    }
    (reader.at == bytes.len()).then_some(data)
}

/// The packaged map lines, decoded on first use.
#[must_use]
pub fn data() -> &'static MapData {
    static DATA_CELL: OnceLock<MapData> = OnceLock::new();
    DATA_CELL.get_or_init(|| decode(DATA).unwrap_or_default())
}

/// The graticule: the parallels that are multiples of `step` degrees from -80 to 80 (the equator
/// included) and the meridians from -180, each a point every degree so a curve on the image is followed.
#[must_use]
pub(crate) fn grid_lines(step: u32) -> Vec<Line> {
    let step = i32::try_from(step.clamp(1, 30)).unwrap_or(10);
    // The multiples of the step in `from..=to`.
    let multiples = |from: i32, to: i32| {
        let start = from + (-from).rem_euclid(step);
        (start..=to).step_by(usize::try_from(step).unwrap_or(10))
    };
    let mut lines: Vec<Line> = Vec::new();
    for lat in multiples(-80, 80) {
        lines.push((-180..=180).map(|lon| (lon * 1000, lat * 1000)).collect());
    }
    for lon in multiples(-180, 179) {
        lines.push((-80..=80).map(|lat| (lon * 1000, lat * 1000)).collect());
    }
    lines
}

#[cfg(test)]
mod tests;
