// SPDX-License-Identifier: GPL-3.0-or-later

//! Transfer frames and virtual channels (task 081) on synthetic streams built by a test-only
//! serializer: header fields, fill frames, demultiplexing with a fixed maximum, lost frames (one,
//! many, across the counter wrap-around, more than a cycle), duplicates, counter resets with and
//! without time, malformed frames; a property test (round trip and loss accounting) and
//! deterministic fuzzing (no panic, bounded channel table).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::unnecessary_wraps
)]

use std::time::Duration;

use proptest::prelude::*;
use swr_decoder::frame::{
    COUNTER_CYCLE, Demultiplexer, DemuxConfig, FrameEvent, FrameGap, FrameHeader, GapKind,
    Rejection, data_zone,
};

const OCTETS: usize = 64;
const RATE: f64 = 50.0;

fn config() -> DemuxConfig {
    DemuxConfig {
        frame_octets: OCTETS,
        version: 1,
        fill_channel: Some(63),
        max_channels: 4,
        max_frame_rate: RATE,
        reset_threshold: 1 << 23,
        accept_nonzero_spare: false,
    }
}

/// A frame of `channel` with `counter`, its data zone filled with `fill`.
fn frame(channel: u8, counter: u32, fill: u8) -> Vec<u8> {
    let mut f = FrameHeader {
        version: 1,
        spacecraft_id: 7,
        virtual_channel: channel,
        counter: counter & 0x00FF_FFFF,
        replay: false,
        spare: 0,
    }
    .to_bytes()
    .to_vec();
    f.resize(OCTETS, fill);
    f
}

fn at(seconds: f64) -> Option<Duration> {
    Some(Duration::from_secs_f64(seconds))
}

fn gap_of(event: FrameEvent) -> Option<FrameGap> {
    match event {
        FrameEvent::Frame(f) => f.gap,
        other => panic!("not a frame: {other:?}"),
    }
}

#[test]
fn header_fields_and_data_zone() {
    let f = frame(20, 0x12_3456, 0xAB);
    let h = FrameHeader::parse(&f).unwrap();
    assert_eq!(
        (h.version, h.spacecraft_id, h.virtual_channel, h.counter),
        (1, 7, 20, 0x12_3456)
    );
    assert_eq!(data_zone(&f).len(), OCTETS - 6);
    assert!(data_zone(&f).iter().all(|&b| b == 0xAB));
    let mut d = Demultiplexer::new(&config()).unwrap();
    match d.push(&f, None) {
        FrameEvent::Frame(cf) => {
            assert!(cf.first);
            assert_eq!(cf.slot, 0);
            assert_eq!(cf.gap, None);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(d.counters().spacecraft_id, Some(7));
}

#[test]
fn channels_are_demultiplexed_in_order_and_fill_is_discarded() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    let mut per = [Vec::new(), Vec::new()];
    for i in 0..30u32 {
        let (channel, slot) = if i % 3 == 0 { (22, 0) } else { (20, 1) };
        let counter = if channel == 20 { i - i / 3 - 1 } else { i / 3 };
        if let FrameEvent::Frame(f) = d.push(&frame(channel, counter, 0), None) {
            assert_eq!(f.slot, slot);
            per[usize::from(channel == 22)].push(f.header.counter);
        }
        assert!(matches!(
            d.push(&frame(63, i, 0), None),
            FrameEvent::Fill(_)
        ));
    }
    assert_eq!(per[0], (0..20).collect::<Vec<_>>());
    assert_eq!(per[1], (0..10).collect::<Vec<_>>());
    let c = d.counters();
    assert_eq!(
        (c.frames, c.data_frames, c.fill_frames, c.frames_lost),
        (60, 30, 30, 0)
    );
    assert_eq!(d.channels().len(), 2);
    assert_eq!(d.channel(20).unwrap().frames, 20);
}

#[test]
fn lost_frames_are_counted_per_channel_with_wrap_around() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(1, 10, 0), None);
    // One frame missing.
    assert_eq!(
        gap_of(d.push(&frame(1, 12, 0), None)),
        Some(FrameGap {
            kind: GapKind::Lost,
            missing: Some(1),
            estimate: false
        })
    );
    // Many.
    assert_eq!(
        gap_of(d.push(&frame(1, 112, 0), None)).unwrap().missing,
        Some(99)
    );
    // Across the wrap-around: 0xFFFFFE → 0x000001 misses 0xFFFFFF and 0.
    d.push(&frame(2, 0xFF_FFFE, 0), None);
    assert_eq!(
        gap_of(d.push(&frame(2, 1, 0), None)).unwrap().missing,
        Some(2)
    );
    // No gap exactly at the wrap.
    d.push(&frame(3, 0xFF_FFFF, 0), None);
    assert_eq!(gap_of(d.push(&frame(3, 0, 0), None)), None);
    let c1 = d.channel(1).unwrap();
    assert_eq!((c1.frames, c1.frames_lost, c1.gaps), (3, 100, 2));
    let c = d.counters();
    assert_eq!((c.frames_lost, c.gaps, c.lost_estimate), (102, 3, false));
}

#[test]
fn duplicates_are_discarded_and_counted() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(5, 3, 0), None);
    assert!(matches!(
        d.push(&frame(5, 3, 1), None),
        FrameEvent::Duplicate(_)
    ));
    assert_eq!(gap_of(d.push(&frame(5, 4, 0), None)), None);
    assert_eq!(d.channel(5).unwrap().duplicates, 1);
    assert_eq!(d.counters().duplicates, 1);
    assert_eq!(d.counters().frames_lost, 0);
}

#[test]
fn counter_resets_are_told_from_gaps_by_the_time_rule() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(1, 5000, 0), at(0.0));
    // 1 s at 50 frames/s: 49 missing frames is possible.
    assert_eq!(
        gap_of(d.push(&frame(1, 5050, 0), at(1.0))).unwrap().missing,
        Some(49)
    );
    // The counter goes back to 0 a second later: a jump of almost a cycle, impossible in 1 s.
    let g = gap_of(d.push(&frame(1, 0, 0), at(2.0))).unwrap();
    assert_eq!((g.kind, g.missing), (GapKind::Reset, None));
    // A forward jump of 1000 frames in 1 s is also a reset.
    let g = gap_of(d.push(&frame(1, 1001, 0), at(3.0))).unwrap();
    assert_eq!(g.kind, GapKind::Reset);
    let c = d.channel(1).unwrap();
    assert_eq!((c.frames_lost, c.gaps, c.resets), (49, 1, 2));
    assert_eq!(c.last_time, at(3.0));
}

#[test]
fn counter_resets_without_time_use_the_threshold() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(1, 5000, 0), None);
    let g = gap_of(d.push(&frame(1, 0, 0), None)).unwrap();
    assert_eq!(g.kind, GapKind::Reset);
    let g = gap_of(d.push(&frame(1, (1 << 23) - 1, 0), None)).unwrap();
    assert_eq!((g.kind, g.missing), (GapKind::Lost, Some((1 << 23) - 2)));
}

#[test]
fn a_gap_longer_than_a_cycle_is_labeled_an_estimate() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(1, 100, 0), at(0.0));
    // 4 days at 50 frames/s exceed the 2²⁴ cycle: the count is only known modulo the cycle.
    let g = gap_of(d.push(&frame(1, 110, 0), at(4.0 * 86_400.0))).unwrap();
    assert_eq!(
        (g.kind, g.missing, g.estimate),
        (GapKind::Lost, Some(9), true)
    );
    assert!(d.channel(1).unwrap().lost_estimate);
    assert!(d.counters().lost_estimate);
    assert!(COUNTER_CYCLE as f64 <= 4.0 * 86_400.0 * RATE);
}

#[test]
fn malformed_frames_are_rejected_and_counted() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    assert_eq!(
        d.push(&frame(1, 0, 0)[..OCTETS - 1], None),
        FrameEvent::Rejected(Rejection::Length)
    );
    assert_eq!(d.push(&[], None), FrameEvent::Rejected(Rejection::Length));
    let mut long = frame(1, 0, 0);
    long.push(0);
    assert_eq!(d.push(&long, None), FrameEvent::Rejected(Rejection::Length));
    let mut wrong = frame(1, 0, 0);
    wrong[0] &= 0x3F; // version 0
    assert_eq!(
        d.push(&wrong, None),
        FrameEvent::Rejected(Rejection::Version)
    );
    let mut spare = frame(1, 0, 0);
    spare[5] = 0x40;
    assert_eq!(
        d.push(&spare, None),
        FrameEvent::Rejected(Rejection::Reserved)
    );
    let c = d.counters();
    assert_eq!(
        (
            c.rejected,
            c.rejected_length,
            c.rejected_version,
            c.rejected_reserved
        ),
        (5, 3, 1, 1)
    );
    assert_eq!(d.channels().len(), 0);
    // The spare is accepted when the link uses it.
    let mut d = Demultiplexer::new(&DemuxConfig {
        accept_nonzero_spare: true,
        ..config()
    })
    .unwrap();
    assert!(matches!(d.push(&spare, None), FrameEvent::Frame(_)));
}

#[test]
fn channels_beyond_the_maximum_are_dropped_and_counted() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    for channel in 0..10u8 {
        let event = d.push(&frame(channel, 0, 0), None);
        assert_eq!(
            matches!(event, FrameEvent::Frame(_)),
            channel < 4,
            "{channel}"
        );
    }
    assert_eq!(d.channels().len(), 4);
    assert_eq!(d.counters().overflow, 6);
    assert!(d.channel(9).is_none());
    d.reset();
    assert_eq!(d.channels().len(), 0);
    assert_eq!(d.counters().frames, 0);
    assert!(matches!(
        d.push(&frame(9, 0, 0), None),
        FrameEvent::Frame(_)
    ));
}

#[test]
fn uncorrectable_frames_and_link_discontinuities_are_counted() {
    let mut d = Demultiplexer::new(&config()).unwrap();
    d.push(&frame(1, 0, 0), None);
    d.uncorrectable();
    d.link_discontinuity();
    assert_eq!(
        gap_of(d.push(&frame(1, 2, 0), None)).unwrap().missing,
        Some(1)
    );
    let c = d.counters();
    assert_eq!(
        (
            c.frames,
            c.uncorrectable,
            c.link_discontinuities,
            c.frames_lost
        ),
        (3, 1, 1, 1)
    );
}

#[test]
fn parameters_out_of_range_are_refused() {
    for bad in [
        DemuxConfig {
            frame_octets: 6,
            ..config()
        },
        DemuxConfig {
            version: 4,
            ..config()
        },
        DemuxConfig {
            fill_channel: Some(64),
            ..config()
        },
        DemuxConfig {
            max_channels: 0,
            ..config()
        },
        DemuxConfig {
            max_channels: 65,
            ..config()
        },
        DemuxConfig {
            max_frame_rate: f64::NAN,
            ..config()
        },
        DemuxConfig {
            reset_threshold: 0,
            ..config()
        },
    ] {
        assert!(Demultiplexer::new(&bad).is_err(), "{bad:?}");
    }
}

/// Deterministic fuzzing: random bytes, lengths, versions and channels never panic and never grow
/// the channel table past its maximum.
#[test]
fn hostile_frames_never_panic() {
    let mut state = 0x2545_F491_4F6C_DD1Du64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for round in 0..50 {
        let max_channels = 1 + (next() % 64) as usize;
        let mut d = Demultiplexer::new(&DemuxConfig {
            max_channels,
            accept_nonzero_spare: round % 2 == 0,
            max_frame_rate: if round % 3 == 0 { 0.0 } else { RATE },
            ..config()
        })
        .unwrap();
        for i in 0..2_000u64 {
            let len = if next() % 8 == 0 {
                (next() % 200) as usize
            } else {
                OCTETS
            };
            let bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            let time = (next() % 4 != 0).then(|| Duration::from_millis(i * 20 + next() % 50));
            let _ = d.push(&bytes, time);
            assert!(d.channels().len() <= max_channels);
        }
        let c = d.counters();
        assert_eq!(
            c.frames,
            c.data_frames + c.fill_frames + c.rejected + c.duplicates + c.overflow
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Frames built by the serializer round-trip through the parser.
    #[test]
    fn headers_round_trip(
        version in 0u8..4, spacecraft_id in any::<u8>(), channel in 0u8..64,
        counter in 0u32..(1 << 24), replay in any::<bool>(), spare in 0u8..128,
    ) {
        let h = FrameHeader { version, spacecraft_id, virtual_channel: channel, counter, replay, spare };
        prop_assert_eq!(FrameHeader::parse(&h.to_bytes()), Some(h));
    }

    /// A stream of interleaved channels with random frames removed: every gap is reported where it
    /// is and the lost counts equal the removed frames per channel.
    #[test]
    fn removed_frames_are_counted_exactly(
        start in prop::array::uniform3(0u32..(1 << 24)),
        drops in prop::collection::vec(any::<bool>(), 300),
    ) {
        let mut d = Demultiplexer::new(&config()).unwrap();
        let mut removed = [0u64; 3];
        let mut last_kept: [Option<u32>; 3] = [None; 3];
        let mut pending = [0u64; 3];
        for (i, &drop) in drops.iter().enumerate() {
            let channel = i % 3;
            let counter = (start[channel] + (i / 3) as u32) & 0x00FF_FFFF;
            // The first frame of each channel is always kept.
            if drop && last_kept[channel].is_some() && i + 3 < drops.len() {
                removed[channel] += 1;
                pending[channel] += 1;
                continue;
            }
            let event = d.push(&frame(channel as u8, counter, 0), None);
            let gap = gap_of(event);
            if pending[channel] == 0 {
                prop_assert_eq!(gap, None);
            } else {
                prop_assert_eq!(gap.unwrap().missing, Some(pending[channel]));
            }
            pending[channel] = 0;
            last_kept[channel] = Some(counter);
        }
        for channel in 0..3u8 {
            prop_assert_eq!(d.channel(channel).unwrap().frames_lost, removed[usize::from(channel)]);
        }
    }
}
