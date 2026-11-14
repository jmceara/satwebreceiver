// SPDX-License-Identifier: GPL-3.0-or-later

//! Rice decoding of CCSDS 121.0 (`swr_decoder::rice`, task 202): round trips through the test-only
//! encoder for every option (zero-block runs with and without "remainder of segment", second
//! extension, split-sample with every `k`, no compression), with and without preprocessing, for
//! the block sizes and the sample widths of the decoder, lines padded to whole blocks or not; the
//! parameters of the GOES-R HRIT images (8 bits, 32 samples per block, 500 and 5 424 samples per
//! line, preprocessing); hostile streams never panic and never append more than asked. The
//! bit-exact comparison with Goestools is in `crates/app/tests/goes_hrit_transport.rs`.

#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

use proptest::prelude::*;
use swr_decoder::rice::testing::{Choice, encode};
use swr_decoder::rice::{RiceDecoder, RiceError, RiceParameters};

fn parameters(bits: u8, block: usize, samples: usize, preprocess: bool) -> RiceParameters {
    RiceParameters {
        bits_per_sample: bits,
        block_size: block,
        samples_per_line: samples,
        preprocess,
        msb_first: true,
    }
}

/// A smooth image with noise, flat runs (zero blocks) and edges (large errors).
fn image(p: &RiceParameters, lines: usize, seed: u64) -> Vec<Vec<u32>> {
    let max = (1u64 << p.bits_per_sample) - 1;
    let mut state = seed | 1;
    let mut next = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    (0..lines)
        .map(|y| {
            (0..p.samples_per_line)
                .map(|x| {
                    let v = if y % 5 == 1 || (x / 70) % 4 == 3 {
                        // Flat: zero blocks (and long runs) after preprocessing.
                        max / 3
                    } else if y % 7 == 3 {
                        // Edges: every value.
                        next() % (max + 1)
                    } else {
                        (((x + y) as u64 * max) / 400 + next() % 3).min(max)
                    };
                    v as u32
                })
                .collect()
        })
        .collect()
}

fn octets(p: &RiceParameters, lines: &[Vec<u32>]) -> Vec<u8> {
    let mut out = Vec::new();
    for line in lines {
        for &v in line {
            if p.bits_per_sample > 8 {
                let [_, _, hi, lo] = v.to_be_bytes();
                if p.msb_first {
                    out.extend_from_slice(&[hi, lo]);
                } else {
                    out.extend_from_slice(&[lo, hi]);
                }
            } else {
                out.push(v as u8);
            }
        }
    }
    out
}

fn round_trip(p: &RiceParameters, lines: &[Vec<u32>], choice: Choice) {
    let coded = encode(p, lines, choice);
    let mut decoder = RiceDecoder::new(*p).unwrap();
    let mut out = Vec::new();
    let n = decoder.decode(&coded, lines.len(), &mut out).unwrap();
    assert_eq!(n, lines.len(), "{p:?} {choice:?}");
    assert_eq!(out, octets(p, lines), "{p:?} {choice:?}");
}

#[test]
fn every_option_round_trips() {
    for bits in [1u8, 2, 4, 7, 8, 9, 12, 16] {
        for block in [8usize, 16, 32, 64] {
            for samples in [1usize, 7, block, 100, 500] {
                for preprocess in [true, false] {
                    let p = parameters(bits, block, samples, preprocess);
                    let lines = image(&p, 12, u64::from(bits) * 7 + block as u64);
                    let max_k = if bits > 8 { 13 } else { 5 };
                    let mut choices =
                        vec![Choice::Best, Choice::SecondExtension, Choice::Uncompressed];
                    choices.extend((0..=max_k).map(Choice::Split));
                    for choice in choices {
                        round_trip(&p, &lines, choice);
                    }
                }
            }
        }
    }
}

#[test]
fn least_significant_octet_first_is_honoured() {
    let mut p = parameters(12, 16, 100, true);
    p.msb_first = false;
    round_trip(&p, &image(&p, 6, 3), Choice::Best);
}

#[test]
fn the_goes_image_parameters_round_trip() {
    // Flags 177 (szip RAW | NN | MSB | K13): preprocessing, most significant first; 32 samples
    // per block; the mesoscale and full-disk line lengths, both padded to whole blocks.
    for samples in [500usize, 5424] {
        let p = parameters(8, 32, samples, true);
        let lines = image(&p, 6, samples as u64);
        round_trip(&p, &lines, Choice::Best);
        // One line per packet, as transmitted.
        let mut decoder = RiceDecoder::new(p).unwrap();
        let mut out = Vec::new();
        for line in &lines {
            let coded = encode(&p, std::slice::from_ref(line), Choice::Best);
            assert_eq!(decoder.decode(&coded, 1, &mut out), Ok(1));
        }
        assert_eq!(out, octets(&p, &lines));
    }
}

#[test]
fn long_zero_runs_use_the_remainder_of_segment() {
    // 150 blocks of 8 in a line: segments of 64 blocks; a flat line is three runs.
    let p = parameters(8, 8, 1200, true);
    let flat = vec![vec![77u32; 1200]; 3];
    let coded = encode(&p, &flat, Choice::Best);
    // Each line: 17 bits for the reference block and its run to the segment end (FS 4, ROS),
    // then 9 bits for each of the two other runs: 35 bits, 14 octets for the three lines.
    assert_eq!(coded.len(), 14);
    round_trip(&p, &flat, Choice::Best);
    // A run that ends before the segment end, longer than four blocks (FS = count).
    let mut line = vec![10u32; 1200];
    line[8 * 20] = 200;
    round_trip(&p, &[line], Choice::Best);
}

#[test]
fn decoding_stops_at_max_lines_and_at_the_final_padding() {
    let p = parameters(8, 16, 40, true);
    let lines = image(&p, 4, 9);
    let mut coded = encode(&p, &lines, Choice::Best);
    let mut decoder = RiceDecoder::new(p).unwrap();
    let mut out = Vec::new();
    assert_eq!(decoder.decode(&coded, 2, &mut out), Ok(2));
    assert_eq!(out.len(), 80);
    // Trailing octets after the last line are ignored once max_lines is reached.
    coded.extend_from_slice(&[0xFF; 9]);
    out.clear();
    assert_eq!(decoder.decode(&coded, 4, &mut out), Ok(4));
    assert_eq!(out, octets(&p, &lines));
    // An empty input decodes no line.
    assert_eq!(decoder.decode(&[], 4, &mut out), Ok(0));
}

#[test]
fn a_cut_stream_is_truncated_and_keeps_its_complete_lines() {
    let p = parameters(8, 16, 64, false);
    let lines = image(&p, 3, 5);
    let coded = encode(&p, &lines, Choice::Uncompressed);
    // Uncompressed: 4 blocks × (4 + 16 × 8) bits per line = 66 octets per line.
    let mut decoder = RiceDecoder::new(p).unwrap();
    let mut out = Vec::new();
    assert_eq!(
        decoder.decode(&coded[..100], 3, &mut out),
        Err(RiceError::Truncated)
    );
    assert_eq!(out.len(), 64);
}

#[test]
fn invalid_streams_are_errors() {
    let p = parameters(8, 16, 32, true);
    let mut decoder = RiceDecoder::new(p).unwrap();
    let mut out = Vec::new();
    // Zero-block run of 64 blocks in a line of two.
    let mut w = vec![0u8; 0];
    // id 000, bit 0, reference 8 bits, FS 64 zeros then 1 (f = 65 → 64 blocks).
    let mut bits: Vec<u8> = vec![0, 0, 0, 0];
    bits.extend([0, 1, 0, 1, 0, 1, 0, 1]);
    bits.extend(std::iter::repeat_n(0, 64));
    bits.push(1);
    while !bits.len().is_multiple_of(8) {
        bits.push(0);
    }
    for c in bits.chunks(8) {
        w.push(c.iter().fold(0u8, |a, &b| (a << 1) | b));
    }
    assert!(matches!(
        decoder.decode(&w, 1, &mut out),
        Err(RiceError::Invalid(_))
    ));
    // A fundamental sequence longer than any 8-bit value (split k = 0).
    let mut long = vec![0b0010_0000u8, 0, 0, 0, 0, 0, 0, 0];
    long.extend([0u8; 40]);
    assert!(matches!(
        decoder.decode(&long, 1, &mut out),
        Err(RiceError::Invalid(_) | RiceError::Truncated)
    ));
    assert_eq!(out, Vec::<u8>::new());
}

#[test]
fn parameters_out_of_range_are_refused() {
    for p in [
        parameters(0, 16, 10, true),
        parameters(17, 16, 10, true),
        parameters(8, 12, 10, true),
        parameters(8, 16, 0, true),
        parameters(8, 16, 70_000, true),
    ] {
        assert!(RiceDecoder::new(p).is_err(), "{p:?}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn random_samples_round_trip(
        bits in 1u8..=16,
        block in prop::sample::select(vec![8usize, 16, 32, 64]),
        samples in 1usize..300,
        preprocess in any::<bool>(),
        seed in any::<u64>(),
        lines in 1usize..4,
    ) {
        let p = parameters(bits, block, samples, preprocess);
        round_trip(&p, &image(&p, lines, seed), Choice::Best);
    }

    #[test]
    fn hostile_streams_never_panic(
        bits in 1u8..=16,
        block in prop::sample::select(vec![8usize, 16, 32, 64]),
        samples in 1usize..600,
        preprocess in any::<bool>(),
        data in prop::collection::vec(any::<u8>(), 0..2000),
        max_lines in 0usize..5,
    ) {
        let p = parameters(bits, block, samples, preprocess);
        let mut decoder = RiceDecoder::new(p).unwrap();
        let mut out = Vec::new();
        let result = decoder.decode(&data, max_lines, &mut out);
        prop_assert!(out.len() <= max_lines * p.octets_per_line());
        if let Ok(n) = result {
            prop_assert_eq!(out.len(), n * p.octets_per_line());
        }
    }
}
