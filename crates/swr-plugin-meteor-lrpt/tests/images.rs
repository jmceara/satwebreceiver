// SPDX-License-Identifier: GPL-3.0-or-later

//! Corrected frames to channel images (task 290) on **synthetic** passes built from the libjpeg
//! vectors (`tests/common/pass.rs`): a complete pass, lost and uncorrectable frames, a line block
//! the satellite did not send, a pass joined in the middle, growth during the pass, the line-block
//! clock (midnight, range, duplicates) and fuzzing of the packet and segment paths. The reference
//! recording is in `tests/reference_recording.rs`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

#[rustfmt::skip]
#[path = "common/msumr_vectors.rs"]
mod msumr_vectors;
#[path = "common/pass.rs"]
mod pass;

use std::collections::BTreeSet;

use msumr_vectors::VECTORS;
use pass::{Pass, block_time, build, segment_data};
use proptest::prelude::*;
use swr_plugin_meteor_lrpt::image::{
    ChannelImage, ChannelImages, FULL_BLOCK, ImageConfig, Invalid, SegmentOutcome,
};
use swr_plugin_meteor_lrpt::packets::{PacketConfig, PacketDecoder, PacketMetrics};

/// Channels 1, 2 and 5: the APIDs of the reference recording.
const APIDS: [u16; 3] = [64, 65, 68];
/// As in `tests/msumr.rs`: libjpeg's integer transform against this floating-point one.
const TOLERANCE: u8 = 1;

/// Runs a pass through the packet decoder and the assembler; frames in `lost` never arrive,
/// frames in `invalid` arrive flagged uncorrectable.
fn run(pass: &Pass, lost: &[usize], invalid: &[usize]) -> (ChannelImages, PacketMetrics) {
    let mut packets = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut images = ChannelImages::new(&ImageConfig::default()).unwrap();
    for (f, frame) in pass.frames.iter().enumerate() {
        if lost.contains(&f) {
            continue;
        }
        packets.push_frame(frame, !invalid.contains(&f), &mut |p| {
            images.push(p.apid, p.data);
        });
    }
    (images, packets.metrics())
}

/// Checks every segment sent: received exactly when none of its frames was lost or invalid, its
/// pixels those of libjpeg (within the tolerance) when received, 0 otherwise. Returns the number
/// of segments expected missing.
fn check(pass: &Pass, images: &ChannelImages, damaged: &BTreeSet<usize>) -> usize {
    let expected: Vec<bool> = pass
        .segments
        .iter()
        .map(|s| !s.frames.clone().any(|f| damaged.contains(&f)))
        .collect();
    // Block 0 of the images is the block of the first segment that arrived.
    let first = pass
        .segments
        .iter()
        .zip(&expected)
        .find(|&(_, &e)| e)
        .map(|(s, _)| s.block)
        .unwrap();
    let last = pass.segments.iter().map(|s| s.block).max().unwrap();
    let height = (last - first + 1) * 8;
    for image in images.channels() {
        assert_eq!((image.width(), image.height()), (1568, height));
    }
    let mut missing = 0;
    for (s, &received) in pass.segments.iter().zip(&expected) {
        if s.block < first {
            continue;
        }
        let block = s.block - first;
        let image = images.channel((s.apid - 63) as u8).unwrap();
        assert_eq!(image.received(block, s.segment), received, "{s:?}");
        missing += usize::from(!received);
        let want = VECTORS[s.vector].pixels;
        for row in 0..8 {
            let start = (block * 8 + row) * 1568 + s.segment * 112;
            let got = &image.pixels()[start..start + 112];
            for (x, (&g, &w)) in got
                .iter()
                .zip(&want[row * 112..row * 112 + 112])
                .enumerate()
            {
                if received {
                    assert!(
                        g.abs_diff(w) <= TOLERANCE,
                        "{s:?} row {row} column {x}: {g} vs {w}"
                    );
                } else {
                    assert_eq!(g, 0, "{s:?}: a gap is 0");
                }
            }
        }
    }
    missing
}

#[test]
fn a_complete_pass_gives_every_segment_of_every_channel() {
    // The shared counter and the frame counter both wrap during the pass.
    let blocks: Vec<usize> = (0..6).collect();
    let pass = build(&blocks, &APIDS, 16_300, 0xFF_FFF0);
    let (images, metrics) = run(&pass, &[], &[]);
    assert_eq!(check(&pass, &images, &BTreeSet::new()), 0);
    assert_eq!(images.line_blocks(), 6);
    assert_eq!(
        images
            .channels()
            .map(ChannelImage::channel)
            .collect::<Vec<_>>(),
        [1, 2, 5]
    );
    for image in images.channels() {
        assert_eq!(
            image.apid(),
            APIDS[usize::from(image.channel() > 1) + usize::from(image.channel() > 2)]
        );
        assert!(image.coverage().iter().all(|&c| c == FULL_BLOCK));
        assert_eq!(
            (image.segments_received(), image.segments_missing()),
            (6 * 14, 0)
        );
    }
    let c = images.counters();
    assert_eq!(
        (
            c.placed,
            c.not_image,
            c.invalid,
            c.duplicates,
            c.out_of_range
        ),
        (252, 6, 0, 0, 0)
    );
    assert_eq!(metrics.frames, pass.frames.len() as u64);
    assert_eq!(
        (metrics.frames_lost, metrics.packets_lost, metrics.idle),
        (0, 0, 1)
    );
    assert_eq!(metrics.packets, 258);
    assert_eq!(images.first_time_ms(), Some(i64::from(block_time(0))));
    assert_eq!(images.latest_time_ms(), Some(i64::from(block_time(5))));
}

#[test]
fn lost_frames_and_a_missing_block_leave_marked_gaps_never_a_failure() {
    // Block 4 is never sent; frames 3, 9 and 10 are lost, frame 15 is uncorrectable.
    let blocks = [0, 1, 2, 3, 5, 6, 7];
    let pass = build(&blocks, &APIDS, 100, 5000);
    let lost = [3, 9, 10];
    let invalid = [15];
    let (images, metrics) = run(&pass, &lost, &invalid);
    let damaged: BTreeSet<usize> = lost.iter().chain(&invalid).copied().collect();
    let missing = check(&pass, &images, &damaged);
    assert!(missing >= 8, "{missing} segments missing");
    assert_eq!(images.line_blocks(), 8);
    for image in images.channels() {
        assert_eq!(
            image.coverage()[4],
            0,
            "block 4 is a gap in channel {}",
            image.channel()
        );
        assert!(
            image.pixels()[4 * 8 * 1568..5 * 8 * 1568]
                .iter()
                .all(|&p| p == 0)
        );
    }
    let total_missing: u64 = images.channels().map(ChannelImage::segments_missing).sum();
    assert_eq!(
        total_missing,
        missing as u64 + 3 * 14,
        "the unsent block counts as missing"
    );
    assert_eq!(metrics.frames_uncorrectable, 1);
    assert_eq!(metrics.frames_lost, 4, "three lost and one uncorrectable");
    assert!(metrics.packets_lost >= missing as u64);
    assert!(!metrics.lost_estimate);
    assert_eq!(images.counters().invalid, 0);
}

#[test]
fn a_pass_joined_in_the_middle_starts_at_the_first_segment_received() {
    let blocks: Vec<usize> = (0..5).collect();
    let pass = build(&blocks, &APIDS, 0, 0);
    // The first eight frames are lost: the images start inside block 0 or 1.
    let lost: Vec<usize> = (0..8).collect();
    let (images, _) = run(&pass, &lost, &[]);
    check(&pass, &images, &lost.iter().copied().collect());
    assert!(images.line_blocks() >= 4);
}

#[test]
fn the_images_grow_during_the_pass() {
    let blocks: Vec<usize> = (0..4).collect();
    let pass = build(&blocks, &APIDS, 0, 0);
    let mut packets = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut images = ChannelImages::new(&ImageConfig::default()).unwrap();
    let mut heights = Vec::new();
    let mut placed = Vec::new();
    for frame in &pass.frames {
        packets.push_frame(frame, true, &mut |p| {
            if let SegmentOutcome::Placed {
                channel,
                block,
                segment,
            } = images.push(p.apid, p.data)
            {
                placed.push((channel, block, segment));
            }
        });
        heights.push(images.line_blocks());
    }
    assert!(heights.windows(2).all(|w| w[0] <= w[1]));
    assert!(
        heights.iter().filter(|&&h| h == 1).count() > 1,
        "{heights:?}"
    );
    assert_eq!(placed.len(), 4 * 3 * 14);
    assert_eq!(placed[0], (1, 0, 0));
    assert_eq!(*placed.last().unwrap(), (5, 3, 13));
}

fn segment(time: u32, index: usize) -> Vec<u8> {
    segment_data(time, index, 0)
}

#[test]
fn the_line_block_clock_handles_midnight_range_and_duplicates() {
    let config = ImageConfig {
        max_line_blocks: 4,
        ..ImageConfig::default()
    };
    let mut images = ChannelImages::new(&config).unwrap();
    // Just before midnight, then just after: the day field stays 0.
    let before = 86_400_000 - 600;
    assert!(matches!(
        images.push(64, &segment(before, 0)),
        SegmentOutcome::Placed { block: 0, .. }
    ));
    assert!(matches!(
        images.push(64, &segment(631, 0)),
        SegmentOutcome::Placed { block: 1, .. }
    ));
    assert_eq!(images.push(64, &segment(631, 0)), SegmentOutcome::Duplicate);
    // Two blocks before the first: out of range; 2 blocks beyond the limit: out of range.
    assert_eq!(
        images.push(65, &segment(before - 2 * 1231, 3)),
        SegmentOutcome::OutOfRange
    );
    assert_eq!(
        images.push(65, &segment(631 + 3 * 1231, 3)),
        SegmentOutcome::OutOfRange
    );
    // A jitter of a few ms stays in its block; a block late in another channel goes back to it.
    assert!(matches!(
        images.push(65, &segment(635, 5)),
        SegmentOutcome::Placed { block: 1, .. }
    ));
    assert!(matches!(
        images.push(68, &segment(before, 2)),
        SegmentOutcome::Placed { block: 0, .. }
    ));
    // A channel that starts late has the size of the others.
    assert_eq!(images.channel(5).unwrap().height(), 16);
    // Not an image, or malformed: never placed.
    assert_eq!(images.push(70, &segment(631, 0)), SegmentOutcome::NotImage);
    assert_eq!(images.push(63, &segment(631, 0)), SegmentOutcome::NotImage);
    assert_eq!(
        images.push(64, &[0; 13]),
        SegmentOutcome::Invalid(Invalid::Header)
    );
    let mut tables = segment(631, 1);
    tables[9] = 24;
    assert_eq!(
        images.push(64, &tables),
        SegmentOutcome::Invalid(Invalid::Tables)
    );
    let mut position = segment(631, 1);
    position[8] = 2;
    assert_eq!(
        images.push(64, &position),
        SegmentOutcome::Invalid(Invalid::Position)
    );
    let short = &segment(631, 1)[..16];
    assert!(matches!(
        images.push(64, short),
        SegmentOutcome::Invalid(Invalid::Data(_))
    ));
    let c = images.counters();
    assert_eq!(
        (
            c.placed,
            c.duplicates,
            c.out_of_range,
            c.not_image,
            c.invalid,
            c.undecodable
        ),
        (4, 1, 2, 2, 4, 1)
    );
    images.reset();
    assert_eq!((images.line_blocks(), images.channels().count()), (0, 0));
}

#[test]
fn configurations_out_of_range_are_refused() {
    for (blocks, period) in [(0, 1231), (8193, 1231), (16, 99), (16, 10_001)] {
        let config = ImageConfig {
            max_line_blocks: blocks,
            line_block_period_ms: period,
        };
        assert!(ChannelImages::new(&config).is_err(), "{blocks} {period}");
    }
    for (channels, streams) in [(0, 8), (65, 8), (8, 0)] {
        let config = PacketConfig {
            max_channels: channels,
            max_streams: streams,
        };
        let e = PacketDecoder::new(&config).err().unwrap();
        assert_eq!(e.code(), "meteor_lrpt.invalid_configuration");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Arbitrary frames (with a valid-looking or arbitrary header) never panic, and what comes
    /// out never grows the images beyond their limit.
    #[test]
    fn arbitrary_frames_never_panic(frames in proptest::collection::vec((any::<bool>(), proptest::collection::vec(any::<u8>(), 880..900)), 1..24)) {
        let mut packets = PacketDecoder::new(&PacketConfig::default()).unwrap();
        let config = ImageConfig { max_line_blocks: 8, ..ImageConfig::default() };
        let mut images = ChannelImages::new(&config).unwrap();
        for (k, (aos, mut frame)) in frames.into_iter().enumerate() {
            if aos && frame.len() >= 6 {
                frame[0] = 0x40;
                frame[1] = 0x05;
                frame[4] = k as u8;
            }
            packets.push_frame(&frame, true, &mut |p| {
                images.push(p.apid, p.data);
            });
        }
        prop_assert!(images.line_blocks() <= 8);
        for image in images.channels() {
            prop_assert_eq!(image.pixels().len(), image.height() * 1568);
        }
    }

    /// Arbitrary packets of image APIDs never panic and keep the size bound.
    #[test]
    fn arbitrary_segments_never_panic(items in proptest::collection::vec((60u16..72, proptest::collection::vec(any::<u8>(), 0..400)), 1..40)) {
        let config = ImageConfig { max_line_blocks: 16, ..ImageConfig::default() };
        let mut images = ChannelImages::new(&config).unwrap();
        for (apid, data) in &items {
            images.push(*apid, data);
        }
        prop_assert!(images.line_blocks() <= 16);
    }
}
