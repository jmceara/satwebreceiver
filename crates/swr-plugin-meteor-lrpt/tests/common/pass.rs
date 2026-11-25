// SPDX-License-Identifier: GPL-3.0-or-later

//! A test-only LRPT packet layer: MSU-MR segments made of the libjpeg vectors, packed as on the
//! reference recording (one sequence counter shared by every APID, a telemetry packet after each
//! line block, idle packets to fill the last zone) into 882-octet packet zones and 892-octet
//! transfer frames (version 1, virtual channel 5, a 2-octet insert zone). Every pass it builds is
//! **synthetic**.

#![allow(dead_code, clippy::unwrap_used, clippy::cast_possible_truncation)]

use std::ops::Range;

use super::msumr_vectors::VECTORS;

/// Octets of a packet zone.
pub const ZONE: usize = 882;
/// Telemetry APID seen after each line block on the reference recording.
pub const TELEMETRY_APID: u16 = 70;
/// Time of the first block: the first of the reference recording.
pub const FIRST_TIME_MS: u32 = 43_352_840;

/// One image segment of the pass.
#[derive(Clone, Debug)]
pub struct SentSegment {
    pub apid: u16,
    /// Line block it belongs to.
    pub block: usize,
    pub segment: usize,
    /// Index in `VECTORS` of its content.
    pub vector: usize,
    /// Frames its packet spans.
    pub frames: Range<usize>,
}

/// A synthetic pass.
pub struct Pass {
    pub frames: Vec<Vec<u8>>,
    pub segments: Vec<SentSegment>,
}

/// The time of line block `block`: steps of 1 232 and 1 228 ms in turn (as measured).
pub fn block_time(block: usize) -> u32 {
    let mut t = FIRST_TIME_MS;
    for k in 0..block {
        t += if k % 2 == 0 { 1232 } else { 1228 };
    }
    t
}

fn packet(apid: u16, flags: u8, count: u16, data: &[u8]) -> Vec<u8> {
    let length = data.len() - 1;
    let mut p = vec![
        0x08 | (apid >> 8) as u8,
        apid as u8,
        (flags << 6) | (count >> 8) as u8,
        count as u8,
        (length >> 8) as u8,
        length as u8,
    ];
    p.extend_from_slice(data);
    p
}

/// Segment user data: header (time, first block number, image table fields, quality) and the
/// compressed data of a vector.
pub fn segment_data(time: u32, segment: usize, vector: usize) -> Vec<u8> {
    let v = &VECTORS[vector];
    let mut d = vec![0, 0];
    d.extend_from_slice(&time.to_be_bytes());
    d.extend_from_slice(&[0, 0, (segment * 14) as u8, 0, 0, 0xFF, 0xF0, v.quality]);
    d.extend_from_slice(v.data);
    d
}

/// The pass of `blocks` (each the line block index whose time is sent; a block left out is a
/// block the satellite did not send) for the APIDs `apids`, the shared counter starting at
/// `first_count`, the frame counter at `first_frame`.
pub fn build(blocks: &[usize], apids: &[u16], first_count: u16, first_frame: u32) -> Pass {
    let mut stream = Vec::new();
    let mut segments = Vec::new();
    let mut starts = Vec::new();
    let mut count = first_count;
    let push = |stream: &mut Vec<u8>, starts: &mut Vec<usize>, p: Vec<u8>| -> Range<usize> {
        let start = stream.len();
        starts.push(start);
        stream.extend_from_slice(&p);
        start / ZONE..(stream.len() - 1) / ZONE + 1
    };
    for &block in blocks {
        let time = block_time(block);
        for &apid in apids {
            for segment in 0..14 {
                let vector = (block * 14 + segment + usize::from(apid)) % VECTORS.len();
                let flags = u8::from(segment == 0);
                let p = packet(apid, flags, count, &segment_data(time, segment, vector));
                count = (count + 1) % 16_384;
                let frames = push(&mut stream, &mut starts, p);
                segments.push(SentSegment {
                    apid,
                    block,
                    segment,
                    vector,
                    frames,
                });
            }
        }
        let p = packet(TELEMETRY_APID, 3, count, &[0x5A; 58]);
        count = (count + 1) % 16_384;
        push(&mut stream, &mut starts, p);
    }
    // Idle packets up to the end of the last zone.
    let mut rest = (ZONE - stream.len() % ZONE) % ZONE;
    if rest > 0 && rest < 7 {
        rest += ZONE;
    }
    if rest > 0 {
        push(
            &mut stream,
            &mut starts,
            packet(0x7FF, 3, 0, &vec![0; rest - 6]),
        );
    }
    assert_eq!(stream.len() % ZONE, 0);
    let frames = stream
        .chunks(ZONE)
        .enumerate()
        .map(|(f, zone)| {
            let begin = f * ZONE;
            let pointer = starts
                .iter()
                .find(|&&s| s >= begin && s < begin + ZONE)
                .map_or(0x7FF, |&s| s - begin);
            let counter = first_frame.wrapping_add(f as u32) & 0xFF_FFFF;
            let mut frame = vec![
                0x40,
                0x05,
                (counter >> 16) as u8,
                (counter >> 8) as u8,
                counter as u8,
                0,
                0,
                0,
                (pointer >> 8) as u8,
                pointer as u8,
            ];
            frame.extend_from_slice(zone);
            assert_eq!(frame.len(), 892);
            frame
        })
        .collect();
    Pass { frames, segments }
}
