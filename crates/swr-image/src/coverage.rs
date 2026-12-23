// SPDX-License-Identifier: GPL-3.0-or-later

//! The coverage of an image product (task 094): which parts of it were received and which were not.
//!
//! The producing plugin lists them in the product record (`image.segments`,
//! `image.segments_received`, `image.missing_segments`, `image.missing_lines`,
//! `image.filled_lines`, [`docs/modules/swr-plugin-goes-hrit.md`](../../../docs/modules/swr-plugin-goes-hrit.md);
//! since task 302 also `image.missing_areas`, the rectangles of a partial line block of the Meteor
//! LRPT channel images, [`docs/modules/swr-plugin-meteor-lrpt.md`](../../../docs/modules/swr-plugin-meteor-lrpt.md));
//! the record is stored with the index row ([`swr_storage::metadata`]), and this module only
//! **reads** it. No segment size or count is known here: the regions come from the line ranges the
//! plugin wrote, in the coordinates of the image. What the record does not say stays unknown: a
//! count that is not there is `None`, a coverage that cannot be read is [`Coverage::known`] false,
//! and nothing is ever estimated.

use swr_storage::index::{IndexEntry, ReceptionStatus};
use swr_storage::metadata::{FLAG_TRUNCATED, MetadataField};

/// Most regions kept, whatever the record holds (the plugin writes at most 64 ranges of each kind).
const MAX_REGIONS: usize = 256;

/// Why a region holds no image data.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegionKind {
    /// The data was not received.
    Missing,
    /// The lines of a recovered file: the file stage put fill where packets were lost.
    Recovered,
}

impl RegionKind {
    /// Stable name, for the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Recovered => "recovered-fill",
        }
    }
}

/// A rectangle of the image that holds no received data, in pixels from the top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    /// First column.
    pub x: u32,
    /// First line.
    pub y: u32,
    /// Columns.
    pub width: u32,
    /// Lines.
    pub height: u32,
    /// Why it is empty.
    pub kind: RegionKind,
}

/// What is known about the parts of an image that were received.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    /// Whether the record says which parts are missing. `false` is **unknown**, not complete.
    pub known: bool,
    /// Segments the image has, when the image is segmented and the record says so.
    pub segments_expected: Option<u32>,
    /// Segments received.
    pub segments_received: Option<u32>,
    /// The numbers of the missing segments, as the plugin numbered them.
    pub missing_segments: Vec<u32>,
    /// Where the image holds no received data.
    pub regions: Vec<Region>,
    /// Whether `regions` is every region: `false` when the record summarized the rest.
    pub regions_complete: bool,
    /// Lines never received, as counted by the plugin.
    pub missing_lines: Option<u64>,
    /// Lines of recovered files that are fill, as counted by the plugin.
    pub filled_lines: Option<u64>,
    /// Width of the image, when known.
    pub width: Option<u32>,
    /// Height of the image, when known.
    pub height: Option<u32>,
    /// How reception of the image ended (`complete`, `superseded`, `timeout`, ...), as written.
    pub closed_by: Option<String>,
    /// Why the image is not complete, as the plugin wrote it.
    pub reason: Option<String>,
}

fn field<'a>(fields: &'a [MetadataField], name: &str) -> Option<&'a MetadataField> {
    fields.iter().find(|f| f.name == name)
}

fn number(fields: &[MetadataField], name: &str) -> Option<u64> {
    field(fields, name)?.value.trim().parse().ok()
}

/// A short word of the record (a closing rule), or `None` for anything else.
fn word(fields: &[MetadataField], name: &str, limit: usize) -> Option<String> {
    let value = field(fields, name)?.value.trim();
    (!value.is_empty()
        && value.len() <= limit
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b' ' | b';' | b',')))
    .then(|| value.to_owned())
}

/// The ranges of `a-b,c,+N-more-ranges`: the lines and whether the list is every range; `None`
/// when the text is not that.
fn line_ranges(text: &str) -> Option<(Vec<(u32, u32)>, bool)> {
    let mut ranges = Vec::new();
    let mut complete = true;
    for part in text.split(',') {
        let part = part.trim();
        if part.starts_with('+') {
            if !part.ends_with("-more-ranges") {
                return None;
            }
            complete = false;
            continue;
        }
        let (from, to) = if let Some((from, to)) = part.split_once('-') {
            (from.parse::<u32>().ok()?, to.parse::<u32>().ok()?)
        } else {
            let line = part.parse::<u32>().ok()?;
            (line, line)
        };
        if to < from {
            return None;
        }
        ranges.push((from, to));
    }
    Some((ranges, complete))
}

/// An area of `image.missing_areas`: `x0, x1, y0, y1`, inclusive pixel bounds.
type Area = (u32, u32, u32, u32);

/// The rectangles of `x0-x1:y0-y1,…,+N-more-areas`: the areas and whether the list is every area;
/// `None` when the text is not that.
fn areas(text: &str) -> Option<(Vec<Area>, bool)> {
    let mut areas = Vec::new();
    let mut complete = true;
    for part in text.split(',') {
        let part = part.trim();
        if part.starts_with('+') {
            if !part.ends_with("-more-areas") {
                return None;
            }
            complete = false;
            continue;
        }
        let (columns, lines) = part.split_once(':')?;
        let bounds = |range: &str| -> Option<(u32, u32)> {
            let (from, to) = range.split_once('-')?;
            let (from, to) = (from.parse::<u32>().ok()?, to.parse::<u32>().ok()?);
            (from <= to).then_some((from, to))
        };
        let ((x0, x1), (y0, y1)) = (bounds(columns)?, bounds(lines)?);
        areas.push((x0, x1, y0, y1));
    }
    Some((areas, complete))
}

impl Coverage {
    /// The coverage of a product from its index row and its stored record fields. A product the
    /// record says nothing about has `known` false, unless its status is complete.
    #[must_use]
    #[allow(clippy::too_many_lines)] // One reading per record key, in the order of the contract.
    pub fn of(entry: &IndexEntry, fields: &[MetadataField]) -> Self {
        let width = number(fields, "image.columns")
            .and_then(|n| u32::try_from(n).ok())
            .or(entry.width);
        let height = number(fields, "image.lines")
            .and_then(|n| u32::try_from(n).ok())
            .or(entry.height);
        let mut coverage = Self {
            known: entry.status == ReceptionStatus::Complete,
            segments_expected: number(fields, "image.segments").and_then(|n| u32::try_from(n).ok()),
            segments_received: number(fields, "image.segments_received")
                .and_then(|n| u32::try_from(n).ok()),
            missing_segments: Vec::new(),
            regions: Vec::new(),
            regions_complete: true,
            missing_lines: number(fields, "image.missing_line_count"),
            filled_lines: number(fields, "image.filled_line_count"),
            width,
            height,
            closed_by: word(fields, "image.closed", 24),
            reason: word(fields, "reason", 80),
        };
        if let Some(list) = field(fields, "image.missing_segments") {
            let numbers: Option<Vec<u32>> = list
                .value
                .split(',')
                .map(|n| n.trim().parse::<u32>().ok())
                .collect();
            if let Some(numbers) = numbers {
                coverage.missing_segments = numbers;
                coverage.known = true;
            }
        }
        let record_speaks = fields.iter().any(|f| {
            matches!(
                f.name.as_str(),
                "image.segments"
                    | "image.missing_lines"
                    | "image.filled_lines"
                    | "image.missing_areas"
            )
        });
        if record_speaks && entry.status != ReceptionStatus::Unknown {
            coverage.known = true;
        }
        for (name, kind) in [
            ("image.missing_lines", RegionKind::Missing),
            ("image.filled_lines", RegionKind::Recovered),
        ] {
            let Some(list) = field(fields, name) else {
                continue;
            };
            let parsed = line_ranges(&list.value);
            let (Some((ranges, complete)), Some(width), Some(height)) = (parsed, width, height)
            else {
                // The lines cannot be placed in the image: what is missing is not known.
                coverage.known = false;
                coverage.regions.clear();
                coverage.regions_complete = false;
                return coverage;
            };
            if !complete || list.flags & FLAG_TRUNCATED != 0 {
                coverage.regions_complete = false;
            }
            for (from, to) in ranges {
                if to >= height || coverage.regions.len() >= MAX_REGIONS {
                    coverage.known = false;
                    coverage.regions.clear();
                    coverage.regions_complete = false;
                    return coverage;
                }
                coverage.regions.push(Region {
                    x: 0,
                    y: from,
                    width,
                    height: to - from + 1,
                    kind,
                });
            }
        }
        if let Some(list) = field(fields, "image.missing_areas") {
            let parsed = areas(&list.value);
            let (Some((areas, complete)), Some(width), Some(height)) = (parsed, width, height)
            else {
                coverage.known = false;
                coverage.regions.clear();
                coverage.regions_complete = false;
                return coverage;
            };
            if !complete || list.flags & FLAG_TRUNCATED != 0 {
                coverage.regions_complete = false;
            }
            for (x0, x1, y0, y1) in areas {
                if x1 >= width || y1 >= height || coverage.regions.len() >= MAX_REGIONS {
                    coverage.known = false;
                    coverage.regions.clear();
                    coverage.regions_complete = false;
                    return coverage;
                }
                coverage.regions.push(Region {
                    x: x0,
                    y: y0,
                    width: x1 - x0 + 1,
                    height: y1 - y0 + 1,
                    kind: RegionKind::Missing,
                });
            }
        }
        coverage.regions.sort_by_key(|r| (r.y, r.x));
        coverage
    }

    /// Whether the image holds data that was not received (a region, or a missing segment).
    #[must_use]
    pub fn has_gaps(&self) -> bool {
        !self.regions.is_empty() || !self.missing_segments.is_empty()
    }

    /// The lines that hold no received data, as `[from, to]` inclusive ranges, when the regions
    /// span the whole width. The areas of a partial line block (`image.missing_areas`) are not
    /// masked: the viewer covers them with its missing-area layer.
    #[must_use]
    pub fn missing_rows(&self) -> Vec<(u32, u32)> {
        let Some(width) = self.width else {
            return Vec::new();
        };
        self.regions
            .iter()
            .filter(|r| r.x == 0 && r.width == width)
            .map(|r| (r.y, r.y + r.height - 1))
            .collect()
    }

    /// Whether a rendition of the product carries transparent rows: the coverage is known and
    /// some lines are missing.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        self.known && !self.missing_rows().is_empty()
    }

    /// A short token of the regions and counts: a rendition made from this coverage is named with
    /// it, so a changed coverage never serves a rendition made from the previous one.
    #[must_use]
    pub fn token(&self) -> String {
        format!("{:08x}", self.token_value())
    }

    /// The number [`Coverage::token`] writes.
    #[must_use]
    pub fn token_value(&self) -> u32 {
        let mut hash: u32 = 0x811C_9DC5;
        let mut feed = |value: u32| {
            for byte in value.to_le_bytes() {
                hash ^= u32::from(byte);
                hash = hash.wrapping_mul(0x0100_0193);
            }
        };
        for region in &self.regions {
            for value in [
                region.x,
                region.y,
                region.width,
                region.height,
                region.kind as u32,
            ] {
                feed(value);
            }
        }
        feed(self.segments_received.unwrap_or(u32::MAX));
        hash
    }
}

/// The rows of an image marked as holding no data: `rows[y]` is `true` for a missing line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowMask {
    missing: Vec<bool>,
}

impl RowMask {
    /// The mask of an image `height` lines high without the `ranges` (inclusive).
    #[must_use]
    pub fn new(height: u32, ranges: &[(u32, u32)]) -> Self {
        let mut missing = vec![false; height as usize];
        for (from, to) in ranges {
            for y in *from..=(*to).min(height.saturating_sub(1)) {
                if let Some(slot) = missing.get_mut(y as usize) {
                    *slot = true;
                }
            }
        }
        Self { missing }
    }

    /// No row is missing.
    #[must_use]
    pub fn none() -> Self {
        Self::default()
    }

    /// Whether any row is missing.
    #[must_use]
    pub fn any(&self) -> bool {
        self.missing.iter().any(|m| *m)
    }

    /// Whether line `y` holds no data.
    #[must_use]
    pub fn is_missing(&self, y: usize) -> bool {
        self.missing.get(y).copied().unwrap_or(false)
    }

    /// The number of rows the mask covers.
    #[must_use]
    pub fn len(&self) -> usize {
        self.missing.len()
    }

    /// Whether the mask covers no row.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.missing.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use swr_storage::index::Media;

    use super::*;

    fn entry(status: ReceptionStatus) -> IndexEntry {
        IndexEntry {
            id: "a".repeat(32),
            satellite: None,
            channel: None,
            region: None,
            product_type: "image".to_owned(),
            format: Some("png".to_owned()),
            status,
            media: Media::Image,
            product_time: SystemTime::UNIX_EPOCH,
            time_from_reception: false,
            width: Some(100),
            height: Some(160),
            bit_depth: Some(8),
            reception: None,
            indexed_at: SystemTime::UNIX_EPOCH,
            rule: None,
            title: None,
        }
    }

    fn fields(pairs: &[(&str, &str)]) -> Vec<MetadataField> {
        pairs
            .iter()
            .map(|(n, v)| MetadataField {
                name: (*n).to_owned(),
                value: (*v).to_owned(),
                flags: 0,
            })
            .collect()
    }

    #[test]
    fn missing_segments_become_full_width_regions_with_the_real_counts() {
        let coverage = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[
                ("image.columns", "100"),
                ("image.lines", "160"),
                ("image.segments", "16"),
                ("image.segments_received", "14"),
                ("image.missing_segments", "6,7"),
                ("image.missing_lines", "50-69"),
                ("image.missing_line_count", "20"),
                ("image.closed", "superseded"),
                ("reason", "segments missing; filled"),
            ]),
        );
        assert!(coverage.known && coverage.regions_complete);
        assert_eq!(
            (coverage.segments_expected, coverage.segments_received),
            (Some(16), Some(14))
        );
        assert_eq!(coverage.missing_segments, [6, 7]);
        assert_eq!(
            coverage.regions,
            [Region {
                x: 0,
                y: 50,
                width: 100,
                height: 20,
                kind: RegionKind::Missing
            }]
        );
        assert_eq!(coverage.missing_lines, Some(20));
        assert_eq!(coverage.closed_by.as_deref(), Some("superseded"));
        assert_eq!(coverage.missing_rows(), [(50, 69)]);
        assert!(coverage.is_partial());
    }

    #[test]
    fn an_incomplete_product_the_record_says_nothing_about_has_unknown_coverage() {
        let coverage = Coverage::of(&entry(ReceptionStatus::Incomplete), &fields(&[]));
        assert!(!coverage.known && !coverage.has_gaps() && !coverage.is_partial());
        assert_eq!(
            (coverage.segments_expected, coverage.segments_received),
            (None, None)
        );
        let complete = Coverage::of(&entry(ReceptionStatus::Complete), &fields(&[]));
        assert!(complete.known && !complete.has_gaps());
    }

    #[test]
    fn ranges_that_cannot_be_placed_make_the_coverage_unknown() {
        let beyond = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.missing_lines", "150-170")]),
        );
        assert!(!beyond.known && beyond.regions.is_empty());
        let garbled = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.missing_lines", "ten-twenty")]),
        );
        assert!(!garbled.known && garbled.regions.is_empty());
    }

    #[test]
    fn a_summarized_list_is_marked_as_not_every_region() {
        let coverage = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.missing_lines", "0,2,+3-more-ranges")]),
        );
        assert!(coverage.known && !coverage.regions_complete);
        assert_eq!(coverage.regions.len(), 2);
    }

    #[test]
    fn recovered_fill_is_a_region_of_its_own_kind_and_the_token_follows_the_regions() {
        let one = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.filled_lines", "10-12")]),
        );
        assert_eq!(one.regions[0].kind, RegionKind::Recovered);
        let other = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.filled_lines", "10-13")]),
        );
        assert_ne!(one.token(), other.token());
        assert_eq!(one.token(), one.clone().token());
    }

    #[test]
    fn missing_areas_are_rectangles_beside_the_whole_missing_lines() {
        // Task 302: a partial line block of a Meteor LRPT image.
        let coverage = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[
                ("image.segments", "56"),
                ("image.segments_received", "40"),
                ("image.missing_lines", "0-7"),
                ("image.missing_areas", "20-39:16-23, 60-99:8-31"),
            ]),
        );
        assert!(coverage.known && coverage.regions_complete);
        assert_eq!(
            coverage.regions,
            [
                Region {
                    x: 0,
                    y: 0,
                    width: 100,
                    height: 8,
                    kind: RegionKind::Missing
                },
                Region {
                    x: 60,
                    y: 8,
                    width: 40,
                    height: 24,
                    kind: RegionKind::Missing
                },
                Region {
                    x: 20,
                    y: 16,
                    width: 20,
                    height: 8,
                    kind: RegionKind::Missing
                },
            ]
        );
        // Only whole lines are masked in a rendition; the areas are drawn by the viewer.
        assert_eq!(coverage.missing_rows(), [(0, 7)]);
        assert!(coverage.has_gaps());
        let only_areas = Coverage::of(
            &entry(ReceptionStatus::Complete),
            &fields(&[("image.missing_areas", "0-9:0-7")]),
        );
        assert!(only_areas.known && only_areas.has_gaps() && !only_areas.is_partial());
        let other = Coverage::of(
            &entry(ReceptionStatus::Complete),
            &fields(&[("image.missing_areas", "0-9:0-15")]),
        );
        assert_ne!(only_areas.token(), other.token());
    }

    #[test]
    fn areas_that_cannot_be_placed_make_the_coverage_unknown() {
        for text in [
            "0-100:0-7",
            "0-9:150-170",
            "9-0:0-7",
            "0-9",
            "a-b:0-7",
            "+2-more-ranges",
        ] {
            let coverage = Coverage::of(
                &entry(ReceptionStatus::Incomplete),
                &fields(&[("image.missing_areas", text)]),
            );
            assert!(!coverage.known && coverage.regions.is_empty(), "{text}");
        }
        let summarized = Coverage::of(
            &entry(ReceptionStatus::Incomplete),
            &fields(&[("image.missing_areas", "0-9:0-7,+3-more-areas")]),
        );
        assert!(summarized.known && !summarized.regions_complete);
        assert_eq!(summarized.regions.len(), 1);
    }

    #[test]
    fn the_row_mask_marks_only_the_listed_lines() {
        let mask = RowMask::new(5, &[(1, 2), (4, 9)]);
        let rows: Vec<bool> = (0..5).map(|y| mask.is_missing(y)).collect();
        assert_eq!(rows, [false, true, true, false, true]);
        assert!(mask.any() && !RowMask::none().any());
    }
}
