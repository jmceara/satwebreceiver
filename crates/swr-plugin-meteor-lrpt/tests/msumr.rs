// SPDX-License-Identifier: GPL-3.0-or-later

//! MSU-MR segment decompression (task 290) against an independent decoder: synthetic 112 × 8
//! strips encoded and decoded by libjpeg with the T.81 Annex K tables
//! (`tests/data/meteor-lrpt/tools/make-msumr-vectors.py`), the quantization tables, the segment
//! header and fuzzing of the compressed-data parser.

#![allow(clippy::unwrap_used, clippy::panic)]

#[rustfmt::skip]
#[path = "common/msumr_vectors.rs"]
mod msumr_vectors;

use msumr_vectors::VECTORS;
use proptest::prelude::*;
use swr_plugin_meteor_lrpt::msumr::{SEGMENT_PIXELS, SegmentDecoder, SegmentError, SegmentHeader};
use swr_plugin_meteor_lrpt::protocol::{BASE_QUANTIZATION, quantization_table};

/// Largest difference allowed from libjpeg's pixels: its decoder uses an integer inverse DCT
/// (`JDCT_ISLOW`), this one a floating-point one; both round, so they may differ by one level.
const TOLERANCE: u8 = 1;

fn decode(quality: u8, data: &[u8]) -> Result<[u8; SEGMENT_PIXELS], SegmentError> {
    let mut out = [0u8; SEGMENT_PIXELS];
    SegmentDecoder::new().decode(quality, data, &mut out)?;
    Ok(out)
}

#[test]
fn every_vector_decodes_to_the_pixels_of_libjpeg() {
    assert!(VECTORS.len() >= 10);
    let mut worst = 0u8;
    let mut differing = 0usize;
    for v in VECTORS {
        let pixels = decode(v.quality, v.data).unwrap_or_else(|e| panic!("{}: {e}", v.name));
        assert_eq!(v.pixels.len(), SEGMENT_PIXELS, "{}", v.name);
        for (i, (&got, &want)) in pixels.iter().zip(v.pixels).enumerate() {
            let d = got.abs_diff(want);
            assert!(
                d <= TOLERANCE,
                "{}: pixel {} (row {}, column {}) is {got}, libjpeg {want}",
                v.name,
                i,
                i / 112,
                i % 112
            );
            worst = worst.max(d);
            differing += usize::from(d > 0);
        }
    }
    println!(
        "largest difference {worst}, {differing} pixels of {} differ",
        VECTORS.len() * SEGMENT_PIXELS
    );
}

#[test]
fn quantization_follows_the_libjpeg_quality_scaling() {
    // Quality 50 is table K.1 itself; 100 is all ones; out of range is refused.
    assert_eq!(quantization_table(50).unwrap(), BASE_QUANTIZATION);
    assert_eq!(quantization_table(100).unwrap(), [1u16; 64]);
    assert_eq!(quantization_table(0), None);
    assert_eq!(quantization_table(101), None);
    // 79 (a value of the reference recording): scale 42, (16 × 42 + 50) / 100 = 7.
    assert_eq!(quantization_table(79).unwrap()[0], 7);
    // 25: scale 200, capped at 255 for baseline (121 × 2 = 242 stays).
    assert_eq!(quantization_table(25).unwrap()[0], 32);
    assert_eq!(quantization_table(1).unwrap(), [255u16; 64]);
}

#[test]
fn the_segment_header_is_read_at_its_offsets() {
    let mut data = [0u8; 20];
    data[..14].copy_from_slice(&[
        0, 3, 0x02, 0x95, 0x83, 0x08, 0x00, 0x10, 42, 0, 0, 0xFF, 0xF0, 79,
    ]);
    let h = SegmentHeader::parse(&data).unwrap();
    assert_eq!(h.day, 3);
    assert_eq!(h.ms_of_day, 43_352_840);
    assert_eq!(h.microseconds, 16);
    assert_eq!(h.mcu, 42);
    assert_eq!(h.quality, 79);
    assert!(h.is_image());
    assert_eq!(h.segment_index(), Some(3));
    assert_eq!(h.time_ms(), 3 * 86_400_000 + 43_352_840);
    assert_eq!(SegmentHeader::parse(&data[..13]), None);
    // Telemetry-like table fields and positions that are not segments.
    for (at, value) in [(9, 24u8), (10, 0xA7), (12, 0x92)] {
        let mut d = data;
        d[at] = value;
        assert!(!SegmentHeader::parse(&d).unwrap().is_image(), "octet {at}");
    }
    for (mcu, index) in [
        (0u8, Some(0)),
        (182, Some(13)),
        (2, None),
        (196, None),
        (255, None),
    ] {
        let mut d = data;
        d[8] = mcu;
        assert_eq!(
            SegmentHeader::parse(&d).unwrap().segment_index(),
            index,
            "mcu {mcu}"
        );
    }
}

#[test]
fn malformed_segments_are_errors() {
    let v = &VECTORS[0];
    assert_eq!(decode(0, v.data).unwrap_err(), SegmentError::Quality);
    assert_eq!(decode(101, v.data).unwrap_err(), SegmentError::Quality);
    assert_eq!(decode(79, &[]).unwrap_err(), SegmentError::Truncated);
    for v in VECTORS {
        let half = &v.data[..v.data.len() / 2];
        assert_eq!(
            decode(v.quality, half).unwrap_err(),
            SegmentError::Truncated,
            "{}",
            v.name
        );
    }
    // All ones is no code of table K.3 (its longest code is 9 bits long).
    assert_eq!(
        decode(79, &[0xFF; 64]).unwrap_err(),
        SegmentError::InvalidCode
    );
    // DC size 0, then sixteen ZRL codes (11111111001) run past the 64th coefficient.
    let mut bits = String::from("00");
    for _ in 0..5 {
        bits.push_str("11111111001");
    }
    while bits.len() % 8 != 0 {
        bits.push('1');
    }
    let octets: Vec<u8> = bits
        .as_bytes()
        .chunks(8)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 2).unwrap())
        .collect();
    assert_eq!(decode(79, &octets).unwrap_err(), SegmentError::Overflow);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Arbitrary data and quality never panic and never write outside the segment.
    #[test]
    fn arbitrary_data_never_panics(quality in any::<u8>(), data in proptest::collection::vec(any::<u8>(), 0..1200)) {
        let mut out = [0u8; SEGMENT_PIXELS];
        let _ = SegmentDecoder::new().decode(quality, &data, &mut out);
    }

    /// A real segment with flipped bits is decoded or refused, never a panic.
    #[test]
    fn damaged_segments_never_panic(which in 0..VECTORS.len(), flips in proptest::collection::vec((any::<usize>(), 0u8..8), 1..12)) {
        let v = &VECTORS[which];
        let mut data = v.data.to_vec();
        for (at, bit) in flips {
            let at = at % data.len();
            data[at] ^= 1 << bit;
        }
        let mut out = [0u8; SEGMENT_PIXELS];
        let _ = SegmentDecoder::new().decode(v.quality, &data, &mut out);
    }
}
