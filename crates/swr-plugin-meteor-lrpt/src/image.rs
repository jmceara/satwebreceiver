// SPDX-License-Identifier: GPL-3.0-or-later

//! Channel images of a pass (task 290): MSU-MR segments placed into one 8-bit grayscale image per
//! channel, 1568 pixels wide, growing by line blocks of 8 lines while the pass goes on.
//!
//! **Line blocks.** Every segment of a line block, of every channel, carries the same time
//! (LRPT-IMG-06): the block of a segment is the block of the latest new time plus the time
//! elapsed since, in periods of 1 231 ms, rounded. All channels share these blocks, so the images
//! of one pass always have the same size and their lines match (what the RGB composition of the
//! Image Manager needs). A block whose time never arrives is a gap of the whole block.
//!
//! **Gaps.** A segment never received, or received and not decodable, is **missing**: its pixels
//! stay 0 and its bit in the block's coverage stays clear. Nothing is interpolated; the coverage
//! is the mark the product stage turns into the record of the image.

use crate::link::LinkError;
use crate::msumr::{SEGMENT_PIXELS, SegmentDecoder, SegmentError, SegmentHeader};
use crate::protocol::{
    BLOCK_SIDE, DAY_MS, FIRST_IMAGE_APID, IMAGE_CHANNELS, IMAGE_WIDTH, LINE_BLOCK_PERIOD_MS,
    SEGMENT_HEADER_OCTETS, SEGMENT_WIDTH, SEGMENTS_PER_LINE,
};

/// The coverage of a complete line block: one bit per segment.
pub const FULL_BLOCK: u16 = (1 << SEGMENTS_PER_LINE) - 1;

/// Parameters of the assembler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImageConfig {
    /// Most line blocks a pass may have (1…8 192); segments beyond are counted and dropped. The
    /// default, 1 024, is 21 minutes: longer than any pass.
    pub max_line_blocks: usize,
    /// Time between two line blocks, ms (LRPT-IMG-06).
    pub line_block_period_ms: i64,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            max_line_blocks: 1024,
            line_block_period_ms: LINE_BLOCK_PERIOD_MS,
        }
    }
}

/// The image of one MSU-MR channel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChannelImage {
    channel: u8,
    pixels: Vec<u8>,
    coverage: Vec<u16>,
    segments: u64,
}

impl ChannelImage {
    /// MSU-MR channel number, 1…6.
    #[must_use]
    pub fn channel(&self) -> u8 {
        self.channel
    }

    /// Its APID (LRPT-PKT-01).
    #[must_use]
    pub fn apid(&self) -> u16 {
        FIRST_IMAGE_APID + u16::from(self.channel) - 1
    }

    /// Width in pixels: 1568.
    #[must_use]
    pub fn width(&self) -> usize {
        IMAGE_WIDTH
    }

    /// Height in pixels: 8 per line block of the pass.
    #[must_use]
    pub fn height(&self) -> usize {
        self.coverage.len() * BLOCK_SIDE
    }

    /// The pixels, row after row (missing segments are 0).
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The segments received in each line block, one bit per segment (bit `s` for segment `s`,
    /// [`FULL_BLOCK`] when complete).
    #[must_use]
    pub fn coverage(&self) -> &[u16] {
        &self.coverage
    }

    /// Whether segment `segment` of line block `block` was received.
    #[must_use]
    pub fn received(&self, block: usize, segment: usize) -> bool {
        segment < SEGMENTS_PER_LINE
            && self
                .coverage
                .get(block)
                .is_some_and(|c| c & (1 << segment) != 0)
    }

    /// Segments placed.
    #[must_use]
    pub fn segments_received(&self) -> u64 {
        self.segments
    }

    /// Segments of the image not received (its line blocks × 14 − received).
    #[must_use]
    pub fn segments_missing(&self) -> u64 {
        (self.coverage.len() * SEGMENTS_PER_LINE) as u64 - self.segments
    }

    fn grow(&mut self, blocks: usize) {
        self.coverage.resize(blocks, 0);
        self.pixels.resize(blocks * BLOCK_SIDE * IMAGE_WIDTH, 0);
    }
}

/// What became of a packet given to the assembler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegmentOutcome {
    /// Decoded and placed.
    Placed {
        /// MSU-MR channel, 1…6.
        channel: u8,
        /// Line block.
        block: usize,
        /// Segment in the block, 0…13.
        segment: usize,
    },
    /// Not an image APID (telemetry and others): ignored.
    NotImage,
    /// An image APID whose segment is malformed: missing.
    Invalid(Invalid),
    /// Its time falls before the first block or beyond the most blocks allowed: dropped.
    OutOfRange,
    /// A segment already placed: the first one is kept.
    Duplicate,
}

/// Why a segment of an image APID was not placed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    /// Shorter than its header.
    Header,
    /// Table fields that are not those of an image segment (LRPT-IMG-03).
    Tables,
    /// A first block number that is not a segment position.
    Position,
    /// The compressed data could not be decoded.
    Data(SegmentError),
}

/// Counters of the assembler (measured).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ImageCounters {
    /// Segments placed.
    pub placed: u64,
    /// Packets of other APIDs.
    pub not_image: u64,
    /// Image segments refused (header, tables, position, data).
    pub invalid: u64,
    /// Of `invalid`: compressed data that could not be decoded.
    pub undecodable: u64,
    /// Segments dropped for their time.
    pub out_of_range: u64,
    /// Segments received twice.
    pub duplicates: u64,
}

/// The channel images of one pass.
pub struct ChannelImages {
    config: ImageConfig,
    decoder: SegmentDecoder,
    /// Time and block of the latest new line block.
    clock: Option<(i64, usize)>,
    first_time: Option<i64>,
    blocks: usize,
    channels: [Option<ChannelImage>; IMAGE_CHANNELS],
    counters: ImageCounters,
    scratch: Box<[u8; SEGMENT_PIXELS]>,
}

impl ChannelImages {
    /// An empty set of images.
    ///
    /// # Errors
    ///
    /// [`LinkError`] when a value of `config` is out of range.
    pub fn new(config: &ImageConfig) -> Result<Self, LinkError> {
        if !(1..=8192).contains(&config.max_line_blocks) {
            return Err(LinkError::Configuration("max_line_blocks"));
        }
        if !(100..=10_000).contains(&config.line_block_period_ms) {
            return Err(LinkError::Configuration("line_block_period_ms"));
        }
        Ok(Self {
            config: *config,
            decoder: SegmentDecoder::new(),
            clock: None,
            first_time: None,
            blocks: 0,
            channels: Default::default(),
            counters: ImageCounters::default(),
            scratch: Box::new([0; SEGMENT_PIXELS]),
        })
    }

    /// One packet: its APID and its user data (after the primary header).
    pub fn push(&mut self, apid: u16, data: &[u8]) -> SegmentOutcome {
        let outcome = self.place(apid, data);
        let c = &mut self.counters;
        match outcome {
            SegmentOutcome::Placed { .. } => c.placed += 1,
            SegmentOutcome::NotImage => c.not_image += 1,
            SegmentOutcome::Invalid(reason) => {
                c.invalid += 1;
                if matches!(reason, Invalid::Data(_)) {
                    c.undecodable += 1;
                }
            }
            SegmentOutcome::OutOfRange => c.out_of_range += 1,
            SegmentOutcome::Duplicate => c.duplicates += 1,
        }
        outcome
    }

    fn place(&mut self, apid: u16, data: &[u8]) -> SegmentOutcome {
        let Some(index) = apid
            .checked_sub(FIRST_IMAGE_APID)
            .map(usize::from)
            .filter(|&i| i < IMAGE_CHANNELS)
        else {
            return SegmentOutcome::NotImage;
        };
        let Some(header) = SegmentHeader::parse(data) else {
            return SegmentOutcome::Invalid(Invalid::Header);
        };
        if !header.is_image() {
            return SegmentOutcome::Invalid(Invalid::Tables);
        }
        let Some(segment) = header.segment_index() else {
            return SegmentOutcome::Invalid(Invalid::Position);
        };
        let Some(block) = self.block_of(header.time_ms()) else {
            return SegmentOutcome::OutOfRange;
        };
        if self.channels[index]
            .as_ref()
            .is_some_and(|image| image.received(block, segment))
        {
            return SegmentOutcome::Duplicate;
        }
        let compressed = &data[SEGMENT_HEADER_OCTETS..];
        if let Err(e) = self
            .decoder
            .decode(header.quality, compressed, &mut self.scratch)
        {
            return SegmentOutcome::Invalid(Invalid::Data(e));
        }
        self.advance(header.time_ms(), block);
        let blocks = self.blocks;
        let channel = u8::try_from(index + 1).unwrap_or(u8::MAX);
        let image = self.channels[index].get_or_insert_with(|| ChannelImage {
            channel,
            pixels: Vec::new(),
            coverage: Vec::new(),
            segments: 0,
        });
        image.grow(blocks);
        for (row, source) in self
            .scratch
            .as_chunks::<SEGMENT_WIDTH>()
            .0
            .iter()
            .enumerate()
        {
            let start = (block * BLOCK_SIDE + row) * IMAGE_WIDTH + segment * SEGMENT_WIDTH;
            image.pixels[start..start + SEGMENT_WIDTH].copy_from_slice(source);
        }
        image.coverage[block] |= 1 << segment;
        image.segments += 1;
        SegmentOutcome::Placed {
            channel,
            block,
            segment,
        }
    }

    /// The line block of a segment time, without changing anything; `None` when out of range.
    fn block_of(&self, time: i64) -> Option<usize> {
        let Some((latest_time, latest_block)) = self.clock else {
            return Some(0);
        };
        let period = self.config.line_block_period_ms;
        // The difference within ±12 h, so that a day field that stays 0 crosses midnight.
        let elapsed = (time - latest_time + DAY_MS / 2).rem_euclid(DAY_MS) - DAY_MS / 2;
        let steps = (elapsed + period / 2).div_euclid(period);
        let block = i64::try_from(latest_block).ok()? + steps;
        usize::try_from(block)
            .ok()
            .filter(|&b| b < self.config.max_line_blocks)
    }

    /// Records a placed segment's time: a new latest block moves the clock; the images grow.
    fn advance(&mut self, time: i64, block: usize) {
        if self.clock.is_none_or(|(_, latest)| block > latest) {
            self.clock = Some((time, block));
        }
        self.first_time.get_or_insert(time);
        if block >= self.blocks {
            self.blocks = block + 1;
            for image in self.channels.iter_mut().flatten() {
                image.grow(self.blocks);
            }
        }
    }

    /// The images received so far, by channel number; all have the same size.
    pub fn channels(&self) -> impl Iterator<Item = &ChannelImage> + '_ {
        self.channels.iter().flatten()
    }

    /// The image of MSU-MR channel `channel` (1…6), when any of its segments arrived.
    #[must_use]
    pub fn channel(&self, channel: u8) -> Option<&ChannelImage> {
        let index = usize::from(channel).checked_sub(1)?;
        self.channels.get(index)?.as_ref()
    }

    /// Line blocks of the pass so far.
    #[must_use]
    pub fn line_blocks(&self) -> usize {
        self.blocks
    }

    /// Time of the first segment placed (day field in days plus milliseconds of the day).
    #[must_use]
    pub fn first_time_ms(&self) -> Option<i64> {
        self.first_time
    }

    /// Time of the latest line block.
    #[must_use]
    pub fn latest_time_ms(&self) -> Option<i64> {
        self.clock.map(|(time, _)| time)
    }

    /// The counters.
    #[must_use]
    pub fn counters(&self) -> ImageCounters {
        self.counters
    }

    /// Back to no image (a new pass); the memory of the images is released.
    pub fn reset(&mut self) {
        self.clock = None;
        self.first_time = None;
        self.blocks = 0;
        self.channels = Default::default();
        self.counters = ImageCounters::default();
    }
}
