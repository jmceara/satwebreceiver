// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame synchronizer and the concatenated error-correction decoder allocate nothing after
//! construction: a counting global allocator observes the synchronizer searching, confirming,
//! tracking, slipping, losing and regaining the lock (task 079), and the decoder correcting clean,
//! corrected and uncorrectable frames (task 080), on **synthetic** streams (same allocator as
//! `crates/swr-dsp/tests/allocation.rs`).

#![allow(clippy::unwrap_used)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use swr_decoder::code::ConvolutionalCode;
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionConfig};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{GaloisField, InterleavedRs, ReedSolomon, RsParameters};
use swr_decoder::sync::{FrameSync, FrameSyncConfig, SyncOutput, SyncPattern};

struct CountingAllocator;

thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

fn note_allocation() {
    if COUNTING.with(Cell::get) {
        ALLOCATIONS.with(|count| count.set(count.get() + 1));
    }
}

// A test-only global allocator needs `unsafe` (the `GlobalAlloc` contract). It only forwards to
// `System` and counts; it is not part of any production binary.
#[allow(unsafe_code)]
// SAFETY: every method forwards its arguments unchanged to the system allocator, which upholds the
// `GlobalAlloc` contract; counting touches only `const`-initialized thread locals, which do not
// allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was returned by `System` for this layout.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note_allocation();
        // SAFETY: same layout contract as the caller's.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note_allocation();
        // SAFETY: `ptr` and `layout` come from this allocator; same contract as the caller's.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn count<F: FnOnce()>(f: F) -> usize {
    ALLOCATIONS.with(|c| c.set(0));
    COUNTING.with(|c| c.set(true));
    f();
    COUNTING.with(|c| c.set(false));
    ALLOCATIONS.with(Cell::get)
}

#[test]
fn synchronizing_allocates_nothing() {
    const FRAME: usize = 4096;
    let marker: Vec<u8> = (0..52u32).map(|k| u8::from((k * 7 + 3) % 5 < 2)).collect();
    let config = FrameSyncConfig {
        pattern: SyncPattern::new(&marker, 12).unwrap(),
        frame_symbols: FRAME,
        resolve_inversion: true,
        search_threshold: 8,
        track_threshold: 16,
        confirm: 3,
        tolerate: 2,
        slip_window: 2,
    };
    // Frames with markers in alternating polarity, a slip, a stretch without markers, then
    // frames again; random-looking data from a fixed recurrence.
    let mut x = 0x2545_F491u64;
    let mut stream = Vec::new();
    for f in 0..40 {
        let mut frame: Vec<i8> = (0..FRAME)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 56) as i8
            })
            .collect();
        if !(20..26).contains(&f) {
            for (k, &b) in marker.iter().enumerate() {
                frame[12 + k] = if b == 1 { -50 } else { 50 };
            }
        }
        if f % 2 == 1 {
            for s in &mut frame {
                *s = s.saturating_neg();
            }
        }
        if f == 10 {
            frame.insert(100, 7);
        }
        stream.extend(frame);
    }
    let mut sync = FrameSync::new(&config).unwrap();
    let mut frames = 0usize;
    let mut events = 0usize;
    // Warm-up outside the count is not needed: the buffer is allocated at construction.
    let allocations = count(|| {
        for piece in stream.chunks(3000) {
            sync.push(piece, &mut |o| match o {
                SyncOutput::Frame(..) => frames += 1,
                SyncOutput::Transition(_) => events += 1,
            });
        }
        sync.discontinuity(&mut |_| {});
        sync.push(&stream, &mut |_| {});
        sync.reset();
    });
    assert_eq!(allocations, 0);
    assert!(frames > 30, "{frames}");
    assert!(events >= 3, "{events}");
}

#[test]
fn error_correction_allocates_nothing() {
    let field = GaloisField::new(0x187).unwrap();
    let rs = ReedSolomon::new(&RsParameters {
        field_polynomial: 0x187,
        n: 255,
        k: 223,
        first_root: 112,
        root_spacing: 11,
        dual_basis: Some((0..8).map(|i| field.power(117 * i)).collect()),
    })
    .unwrap();
    let code = ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).unwrap();
    let config = CorrectionConfig {
        code: code.clone(),
        marker: (0..32)
            .map(|i| u8::from((0x1ACF_FC1Du32 >> (31 - i)) & 1 == 1))
            .collect(),
        differential: false,
        block_octets: 1020,
        randomizer: Some(PnSequence::new(0x1A9, 0xFF, 1020).unwrap()),
        reed_solomon: Some(InterleavedRs::new(rs, 4).unwrap()),
    };
    // A clean frame of zeros (zero data, zero parity, no randomizer effect needed: the decoder
    // is exercised the same), the same with a few octet errors, and noise.
    let mut block = vec![0u8; 1020];
    PnSequence::new(0x1A9, 0xFF, 1020)
        .unwrap()
        .apply(&mut block);
    let mut bits: Vec<u8> = config.marker.clone();
    bits.extend((0..8160).map(|i| (block[i / 8] >> (7 - i % 8)) & 1));
    let clean: Vec<i8> = code
        .encode(&bits, 0)
        .iter()
        .map(|&b| if b == 1 { -40 } else { 40 })
        .collect();
    let mut damaged = clean.clone();
    for p in [400, 3000, 9000, 15_000] {
        for s in &mut damaged[p..p + 24] {
            *s = s.saturating_neg();
        }
    }
    let mut x = 0x1234_5678u64;
    let noise: Vec<i8> = (0..16_384)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 56) as i8
        })
        .collect();
    let short = clean[1..].to_owned();
    let frames = [&clean, &damaged, &noise, &short];
    let mut decoder = ConcatenatedDecoder::new(&config).unwrap();
    let mut valid = 0;
    let allocations = count(|| {
        for frame in frames {
            if let Ok(r) = decoder.decode(frame) {
                valid += usize::from(r.valid);
            }
        }
    });
    assert_eq!(allocations, 0);
    assert_eq!(valid, 2);
    let c = decoder.counters();
    assert_eq!(
        (c.frames, c.frames_uncorrectable, c.frames_refused),
        (3, 1, 1)
    );
    assert!(c.rs_corrected > 0);
}

#[test]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::maybe_infinite_iter
)]
fn demultiplexing_and_packet_extraction_allocate_nothing() {
    use swr_decoder::frame::{Demultiplexer, DemuxConfig, FrameEvent, FrameHeader, data_zone};
    use swr_decoder::packet::{Crc16, ExtractorConfig, PacketExtractor, PacketHeader, ZoneGap};
    const OCTETS: usize = 892;
    // Frames of two channels carrying packets of 300 octets of user data (a CRC included), split
    // across zones; a frame of each channel and a stream of each APID are seen before counting
    // (their tables and buffers are reserved at first sight).
    let crc = Crc16::new(0x1021, 0xFFFF);
    let mut streams: [Vec<u8>; 2] = [Vec::new(), Vec::new()];
    for (c, stream) in streams.iter_mut().enumerate() {
        for i in 0..200u16 {
            let user: Vec<u8> = (0..298).map(|k| (k as u8) ^ (i as u8)).collect();
            let header = PacketHeader {
                apid: 100 + c as u16,
                sequence_flags: 3,
                sequence_count: i,
                data_length: 299,
                ..PacketHeader::default()
            };
            stream.extend_from_slice(&header.to_bytes());
            stream.extend_from_slice(&user);
            stream.extend_from_slice(&crc.compute(&user).to_be_bytes());
        }
    }
    let zone = OCTETS - 8;
    let frames: Vec<Vec<u8>> = (0..60)
        .map(|k| {
            let c = k % 2;
            let n = k / 2;
            let start = n * zone;
            let first = (0..)
                .map(|p| p * 306)
                .find(|&s| s >= start)
                .filter(|&s| s < start + zone)
                .map_or(2047u16, |s| (s - start) as u16);
            let mut f = FrameHeader {
                version: 1,
                virtual_channel: 20 + c as u8,
                counter: n as u32,
                ..FrameHeader::default()
            }
            .to_bytes()
            .to_vec();
            f.extend_from_slice(&first.to_be_bytes());
            f.extend_from_slice(&streams[c][start..start + zone]);
            f
        })
        .collect();
    let mut demux = Demultiplexer::new(&DemuxConfig {
        frame_octets: OCTETS,
        version: 1,
        fill_channel: Some(63),
        max_channels: 8,
        max_frame_rate: 0.0,
        reset_threshold: 1 << 23,
        accept_nonzero_spare: true,
    })
    .unwrap();
    let mut extractor = PacketExtractor::new(&ExtractorConfig {
        mpdu_octets: OCTETS - 6,
        no_header_pointer: 2047,
        packet_version: 0,
        packet_type: 0,
        idle_apid: Some(2047),
        max_packet_octets: 8198,
        crc: Some(crc),
        max_channels: 8,
        max_streams: 16,
    })
    .unwrap();
    let mut packets = 0u64;
    let mut run = |frames: &[Vec<u8>], packets: &mut u64| {
        for f in frames {
            if let FrameEvent::Frame(cf) = demux.push(f, None) {
                let gap = cf.gap.map(|g| ZoneGap { missing: g.missing });
                extractor.push(cf.header.virtual_channel, data_zone(f), gap, &mut |_| {
                    *packets += 1;
                });
            }
        }
    };
    run(&frames[..4], &mut packets);
    // A lost frame of channel 20 in the counted part.
    let rest: Vec<Vec<u8>> = frames[4..]
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != 10)
        .map(|(_, f)| f.clone())
        .collect();
    assert_eq!(count(|| run(&rest, &mut packets)), 0);
    assert!(packets > 100);
    assert_eq!(demux.counters().frames_lost, 1);
    assert!(extractor.counters().partial_discarded + extractor.counters().packets_lost > 0);
}

/// The DVB-S2 receiver of `swr-dsp`, the frame decoder and the packet extractor (tasks 371, 372):
/// coarse frequency, search, following, frames, and a new search after a break.
#[test]
fn the_dvbs2_chain_allocates_nothing_after_construction() {
    use swr_decoder::dvbs2::testing::{baseband_frames, encode};
    use swr_decoder::dvbs2::{FecDecoder, PacketExtractor};
    use swr_dsp::dvbs2::testing::{Channel, frame_symbols};
    use swr_dsp::dvbs2::{Header, Receiver, ReceiverConfig};

    let header = Header {
        modcod: 5,
        short_frames: false,
        pilots: true,
    };
    let packets = vec![vec![0x47; 188]; 18 * 4826 / 188];
    let symbols: Vec<_> = baseband_frames(&packets)
        .iter()
        .flat_map(|f| frame_symbols(header, &encode(f)))
        .collect();
    let channel = Channel::default();
    let samples = channel.samples(&symbols);
    let mut receiver = Receiver::new(ReceiverConfig {
        sample_rate: channel.samples_per_symbol * 1e6,
        symbol_rate: 1e6,
        roll_off: 0.2,
        max_offset_hz: 1e5,
    })
    .unwrap();
    let mut decoder = FecDecoder::new(header.modcod, false, 50).unwrap();
    let mut extractor = PacketExtractor::new();
    let (mut frames, mut found) = (0, 0);
    let count = count(|| {
        for _ in 0..2 {
            receiver.process(&samples, |frame| {
                assert!(decoder.decode(frame.soft).unwrap().valid);
                extractor.push(decoder.frame(), |_| found += 1);
                frames += 1;
            });
            receiver.discontinuity();
        }
    });
    assert_eq!(count, 0);
    assert!(frames >= 2 && found > 25, "{frames} {found}");
}
