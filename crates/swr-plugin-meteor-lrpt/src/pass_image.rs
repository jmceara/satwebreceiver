// SPDX-License-Identifier: GPL-3.0-or-later

//! The product record of a channel image of a pass (task 302,
//! `docs/modules/swr-plugin-meteor-lrpt.md#pass-products`): the coverage of the image, one bit per
//! segment of each line block ([`crate::image::ChannelImage::coverage`]), written as the keys of
//! the image records of the Image Manager (`docs/modules/swr-image.md#incomplete-images`).
//!
//! - A line block with **no** segment received is a range of whole missing lines
//!   (`image.missing_lines`).
//! - A line block with **some** segments missing is a **partial line block**: each run of missing
//!   segments is a rectangle (`image.missing_areas`, `x0-x1:y0-y1` in pixels, inclusive), merged
//!   with the same run of the block above. Its received segments stay received.
//! - **Status.** A pass is joined and left in the middle of the stream: the segments missing before
//!   the first one received and after the last one received (in transmission order, line block
//!   then segment) are the **edges** of the pass, which are normal; any other missing segment is
//!   **inside** the pass. The image is `complete` when nothing is missing inside, `incomplete`
//!   otherwise; both counts are in the record.

use std::fmt::Write as _;

use crate::image::FULL_BLOCK;
use crate::protocol::{BLOCK_SIDE, IMAGE_WIDTH, SEGMENT_WIDTH, SEGMENTS_PER_LINE};

/// Product type of a channel image.
pub const IMAGE_PRODUCT: &str = "lrpt-image";
/// Most ranges of whole missing lines written; more are summarized as `+N-more-ranges`.
pub const MAX_LINE_RANGES: usize = 64;
/// Most missing areas written; more are summarized as `+N-more-areas`. Forty areas of the largest
/// image fit the 1 024 characters a stored record value keeps.
pub const MAX_AREAS: usize = 40;
/// Reason of an image with segments missing inside the pass.
pub const REASON_INSIDE: &str = "segments missing inside the pass; left 0";

/// What the record says of the coverage of one channel image.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PassCoverage {
    /// Segments of the image: line blocks × 14.
    pub segments: u64,
    /// Segments received.
    pub received: u64,
    /// Missing segments before the first and after the last received one.
    pub edge_missing: u64,
    /// Missing segments between the first and the last received one.
    pub inside_missing: u64,
    /// Whole missing lines as inclusive ranges.
    pub line_ranges: Vec<(usize, usize)>,
    /// Lines in [`PassCoverage::line_ranges`].
    pub missing_lines: usize,
    /// Partial line blocks: `(x0, x1, y0, y1)` inclusive.
    pub areas: Vec<(usize, usize, usize, usize)>,
}

impl PassCoverage {
    /// The coverage of an image from its line-block bits (bit `s` for segment `s`).
    #[must_use]
    pub fn of(coverage: &[u16]) -> Self {
        let mut c = Self {
            segments: (coverage.len() * SEGMENTS_PER_LINE) as u64,
            ..Self::default()
        };
        let index = |block: usize, segment: usize| block * SEGMENTS_PER_LINE + segment;
        let mut first = None;
        let mut last = None;
        for (block, &bits) in coverage.iter().enumerate() {
            for segment in 0..SEGMENTS_PER_LINE {
                if bits & (1 << segment) != 0 {
                    c.received += 1;
                    first.get_or_insert(index(block, segment));
                    last = Some(index(block, segment));
                }
            }
        }
        let missing = c.segments - c.received;
        c.edge_missing = match (first, last) {
            (Some(first), Some(last)) => {
                (first + (coverage.len() * SEGMENTS_PER_LINE - 1 - last)) as u64
            }
            _ => missing,
        };
        c.inside_missing = missing - c.edge_missing;
        // The areas of the runs of the block above, which a run of the same columns extends.
        let mut above: Vec<usize> = Vec::with_capacity(SEGMENTS_PER_LINE);
        let mut here: Vec<usize> = Vec::with_capacity(SEGMENTS_PER_LINE);
        for (block, &bits) in coverage.iter().enumerate() {
            let (y0, y1) = (block * BLOCK_SIDE, block * BLOCK_SIDE + BLOCK_SIDE - 1);
            here.clear();
            if bits & FULL_BLOCK == 0 {
                c.missing_lines += BLOCK_SIDE;
                match c.line_ranges.last_mut() {
                    Some(range) if range.1 + 1 == y0 => range.1 = y1,
                    _ => c.line_ranges.push((y0, y1)),
                }
            } else {
                let mut segment = 0;
                while segment < SEGMENTS_PER_LINE {
                    if bits & (1 << segment) != 0 {
                        segment += 1;
                        continue;
                    }
                    let from = segment;
                    while segment < SEGMENTS_PER_LINE && bits & (1 << segment) == 0 {
                        segment += 1;
                    }
                    let (x0, x1) = (from * SEGMENT_WIDTH, segment * SEGMENT_WIDTH - 1);
                    if let Some(&i) = above
                        .iter()
                        .find(|&&i| c.areas[i].0 == x0 && c.areas[i].1 == x1)
                    {
                        c.areas[i].3 = y1;
                        here.push(i);
                    } else {
                        here.push(c.areas.len());
                        c.areas.push((x0, x1, y0, y1));
                    }
                }
            }
            std::mem::swap(&mut above, &mut here);
        }
        c
    }

    /// Whether nothing is missing inside the pass.
    #[must_use]
    pub fn complete(&self) -> bool {
        self.received > 0 && self.inside_missing == 0
    }

    /// `image.missing_lines`: `a-b,c,+N-more-ranges`.
    #[must_use]
    pub fn lines_text(&self) -> String {
        let mut text = String::new();
        for &(from, to) in self.line_ranges.iter().take(MAX_LINE_RANGES) {
            if !text.is_empty() {
                text.push(',');
            }
            let _ = write!(text, "{from}-{to}");
        }
        if self.line_ranges.len() > MAX_LINE_RANGES {
            let _ = write!(
                text,
                ",+{}-more-ranges",
                self.line_ranges.len() - MAX_LINE_RANGES
            );
        }
        text
    }

    /// `image.missing_areas`: `x0-x1:y0-y1,…,+N-more-areas`.
    #[must_use]
    pub fn areas_text(&self) -> String {
        let mut text = String::new();
        for &(x0, x1, y0, y1) in self.areas.iter().take(MAX_AREAS) {
            if !text.is_empty() {
                text.push(',');
            }
            let _ = write!(text, "{x0}-{x1}:{y0}-{y1}");
        }
        if self.areas.len() > MAX_AREAS {
            let _ = write!(text, ",+{}-more-areas", self.areas.len() - MAX_AREAS);
        }
        text
    }
}

/// What the record of a channel image names besides its coverage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageFacts<'a> {
    /// Product (file) name.
    pub name: &'a str,
    /// Size of the PNG, octets.
    pub size: usize,
    /// MSU-MR channel, 1…6.
    pub channel: u8,
    /// Its APID.
    pub apid: u16,
    /// Line blocks of the pass.
    pub line_blocks: usize,
    /// Segment time of the first and of the latest line block (day field × 86 400 000 + ms of the
    /// day, onboard time; its time scale is not verified).
    pub first_time_ms: Option<i64>,
    /// See `first_time_ms`.
    pub last_time_ms: Option<i64>,
}

/// The record text (`swr-product-record/1`) of a channel image, and whether it is complete.
#[must_use]
pub fn record(format: &str, facts: &ImageFacts<'_>, coverage: &PassCoverage) -> (String, bool) {
    let complete = coverage.complete();
    let mut text = String::with_capacity(2048);
    let _ = write!(
        text,
        "format={format}\nproduct={}\ntype={IMAGE_PRODUCT}\nstatus={}\n",
        facts.name,
        if complete { "complete" } else { "incomplete" }
    );
    if !complete {
        let _ = writeln!(text, "reason={REASON_INSIDE}");
    }
    let _ = write!(
        text,
        "size={}\nimage.channel={}\nimage.format=png\nimage.columns={IMAGE_WIDTH}\nimage.lines={}\n\
         image.bits_per_pixel=8\nimage.png_bit_depth=8\nimage.fill_value=0\nimage.segments={}\n\
         image.segments_received={}\n",
        facts.size,
        facts.channel,
        facts.line_blocks * BLOCK_SIDE,
        coverage.segments,
        coverage.received
    );
    if !coverage.line_ranges.is_empty() {
        let _ = write!(
            text,
            "image.missing_lines={}\nimage.missing_line_count={}\n",
            coverage.lines_text(),
            coverage.missing_lines
        );
    }
    if !coverage.areas.is_empty() {
        let _ = writeln!(text, "image.missing_areas={}", coverage.areas_text());
    }
    let _ = write!(
        text,
        "source.apid={}\nlrpt.instrument=MSU-MR\nlrpt.line_blocks={}\nlrpt.segments_missing_edges={}\n\
         lrpt.segments_missing_inside={}\n",
        facts.apid, facts.line_blocks, coverage.edge_missing, coverage.inside_missing
    );
    if let (Some(first), Some(last)) = (facts.first_time_ms, facts.last_time_ms) {
        let _ = write!(
            text,
            "lrpt.onboard_time_first_ms={first}\nlrpt.onboard_time_last_ms={last}\n"
        );
    }
    (text, complete)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: u16 = FULL_BLOCK;

    #[test]
    fn a_full_pass_is_complete_with_no_gap_keys() {
        let c = PassCoverage::of(&[FULL; 5]);
        assert_eq!(
            (c.segments, c.received, c.edge_missing, c.inside_missing),
            (70, 70, 0, 0)
        );
        assert!(c.complete() && c.line_ranges.is_empty() && c.areas.is_empty());
    }

    #[test]
    fn gaps_at_the_start_and_end_are_edges_and_the_image_stays_complete() {
        // Block 0 empty, block 1 from segment 12, block 3 up to segment 1, block 4 empty.
        let c = PassCoverage::of(&[0, 0b11 << 12, FULL, 0b11, 0]);
        assert_eq!(c.edge_missing, 14 + 12 + 12 + 14);
        assert_eq!(c.inside_missing, 0);
        assert!(c.complete());
        assert_eq!(c.line_ranges, [(0, 7), (32, 39)]);
        assert_eq!(c.lines_text(), "0-7,32-39");
        assert_eq!(c.missing_lines, 16);
        assert_eq!(c.areas, [(0, 1343, 8, 15), (224, 1567, 24, 31)]);
    }

    #[test]
    fn a_partial_block_inside_is_an_area_and_makes_the_image_incomplete() {
        // Segments 3 and 4 lost in blocks 1 and 2, segment 13 in block 2: merged downwards.
        let hole = FULL & !(0b11 << 3);
        let c = PassCoverage::of(&[FULL, hole, hole & !(1 << 13), FULL, 0, FULL]);
        assert_eq!(c.inside_missing, 2 + 3 + 14);
        assert_eq!(c.edge_missing, 0);
        assert!(!c.complete());
        assert_eq!(c.areas, [(336, 559, 8, 23), (1456, 1567, 16, 23)]);
        assert_eq!(c.areas_text(), "336-559:8-23,1456-1567:16-23");
        assert_eq!(c.line_ranges, [(32, 39)]);
    }

    #[test]
    fn an_image_with_nothing_received_is_incomplete() {
        let c = PassCoverage::of(&[0, 0]);
        assert_eq!((c.received, c.edge_missing, c.inside_missing), (0, 28, 0));
        assert!(!c.complete());
        assert_eq!(c.line_ranges, [(0, 15)]);
    }

    #[test]
    fn long_lists_are_summarized_within_a_stored_value() {
        // Alternate full and empty blocks, and a different hole in every other block.
        let blocks: Vec<u16> = (0..1024)
            .map(|b| {
                if b % 2 == 0 {
                    FULL & !(1 << (b / 2 % 14))
                } else {
                    0
                }
            })
            .collect();
        let c = PassCoverage::of(&blocks);
        let lines = c.lines_text();
        assert!(lines.ends_with(&format!(",+{}-more-ranges", 512 - MAX_LINE_RANGES)));
        let areas = c.areas_text();
        assert!(areas.ends_with(&format!(",+{}-more-areas", 512 - MAX_AREAS)));
        assert!(
            lines.len() <= 1024 && areas.len() <= 1024,
            "{} {}",
            lines.len(),
            areas.len()
        );
    }

    #[test]
    fn the_record_carries_the_coverage_and_the_status() {
        let c = PassCoverage::of(&[0, FULL & !(1 << 5), FULL]);
        let facts = ImageFacts {
            name: "lrpt-channel-2.png",
            size: 1234,
            channel: 2,
            apid: 65,
            line_blocks: 3,
            first_time_ms: Some(1000),
            last_time_ms: Some(3462),
        };
        let (text, complete) = record("swr-product-record/1", &facts, &c);
        assert!(!complete);
        assert_eq!(
            text,
            "format=swr-product-record/1\nproduct=lrpt-channel-2.png\ntype=lrpt-image\n\
             status=incomplete\nreason=segments missing inside the pass; left 0\nsize=1234\n\
             image.channel=2\nimage.format=png\nimage.columns=1568\nimage.lines=24\n\
             image.bits_per_pixel=8\nimage.png_bit_depth=8\nimage.fill_value=0\nimage.segments=42\n\
             image.segments_received=27\nimage.missing_lines=0-7\nimage.missing_line_count=8\n\
             image.missing_areas=560-671:8-15\nsource.apid=65\nlrpt.instrument=MSU-MR\n\
             lrpt.line_blocks=3\nlrpt.segments_missing_edges=14\nlrpt.segments_missing_inside=1\n\
             lrpt.onboard_time_first_ms=1000\nlrpt.onboard_time_last_ms=3462\n"
        );
    }
}
