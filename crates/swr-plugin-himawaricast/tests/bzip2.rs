// SPDX-License-Identifier: GPL-3.0-or-later

//! The decompressor (task 369) against files written by libbzip2 (through Python 3) and the files
//! received from the broadcast.

#![allow(clippy::unwrap_used)]

mod common;

use common::{expected_sha256, received_segments, sha256};
use proptest::prelude::*;
use swr_plugin_himawaricast::bzip2::{Bzip2Error, decompress};
use swr_plugin_himawaricast::protocol::MAX_DECOMPRESSED_OCTETS;

/// `bz2.compress(b"", 1)`.
const EMPTY: &str = "425a683117724538509000000000";
/// Runs of 3, 4, 5, 259, 260 and 1 000 equal octets, `a` to `f`.
const RUNS: &str = "425a6831314159265359ae80462d0000024101e0003f0000800008200031003023d53d4f24c9d92f\
                    3d50e32ecdc461d6843d288d1f177245385090ae80462d";
/// The pangram below, 40 times.
const TEXT: &str = "425a6831314159265359e1e6d2f30002f7918040013ffffff03000b80a343400000146868000000a55\
                    26a6982608cd4db51f82604ec2604e226826426826f13a09fa27113b89909dc26a26c13c89e826a266\
                    27f09909b04c09e44cc4e626827a13313b09fe26a2661302604e82af627b13e0bb9229c284870f3697\
                    98";
const LIMIT: usize = 1 << 20;

fn octets(hex: &str) -> Vec<u8> {
    hex.as_bytes()
        .chunks(2)
        .map(|c| u8::from_str_radix(std::str::from_utf8(c).unwrap(), 16).unwrap())
        .collect()
}

fn runs() -> Vec<u8> {
    [3, 4, 5, 259, 260, 1000]
        .iter()
        .zip(b'a'..)
        .flat_map(|(&n, c)| std::iter::repeat_n(c, n))
        .collect()
}

#[test]
fn files_written_by_libbzip2_are_restored() {
    assert_eq!(decompress(&octets(EMPTY), LIMIT), Ok(Vec::new()));
    assert_eq!(decompress(&octets(RUNS), LIMIT), Ok(runs()));
    let text = b"the quick brown fox jumps over the lazy dog. ".repeat(40);
    assert_eq!(decompress(&octets(TEXT), LIMIT), Ok(text));
}

#[test]
fn the_streams_of_a_file_are_joined() {
    let file = [octets(RUNS), octets(EMPTY), octets(RUNS)].concat();
    assert_eq!(decompress(&file, LIMIT), Ok(runs().repeat(2)));
}

#[test]
fn the_received_files_decompress_to_the_reference() {
    let files = received_segments();
    assert_eq!(files.len(), 3);
    for (name, data) in files {
        let output = decompress(&data, MAX_DECOMPRESSED_OCTETS).unwrap();
        let expected = expected_sha256(
            "himawaricast-hrit-segments-2020-09-20",
            name.strip_suffix(".bz2").unwrap(),
        );
        assert_eq!(sha256(&output), expected, "{name}");
    }
}

#[test]
fn a_cut_file_is_never_delivered() {
    for file in [octets(EMPTY), octets(RUNS), octets(TEXT)] {
        for end in 0..file.len() {
            assert_eq!(
                decompress(&file[..end], LIMIT),
                Err(Bzip2Error::Truncated),
                "{end} of {}",
                file.len()
            );
        }
    }
}

#[test]
fn a_changed_bit_is_never_delivered_as_the_file() {
    let file = octets(TEXT);
    let original = decompress(&file, LIMIT).unwrap();
    for bit in 0..file.len() * 8 {
        let mut changed = file.clone();
        changed[bit / 8] ^= 1 << (bit % 8);
        // The level (the block size) and the padding of the end carry no data.
        if let Ok(output) = decompress(&changed, LIMIT) {
            assert_eq!(output, original, "bit {bit}");
        }
    }
    // The checksum itself: the last octets of the file.
    let mut changed = file;
    let last = changed.len() - 3;
    changed[last] ^= 0x10;
    assert_eq!(decompress(&changed, LIMIT), Err(Bzip2Error::Checksum));
}

#[test]
fn the_bound_of_the_output_and_foreign_data_are_refused() {
    let file = octets(RUNS);
    let size = runs().len();
    assert!(decompress(&file, size).is_ok());
    assert_eq!(decompress(&file, size - 1), Err(Bzip2Error::TooLarge));
    assert_eq!(
        decompress(b"GIF89a.....", LIMIT),
        Err(Bzip2Error::Malformed)
    );
    // Something that is not a stream after the last one.
    let trailing = [octets(EMPTY), b"abc".to_vec()].concat();
    assert_eq!(decompress(&trailing, LIMIT), Err(Bzip2Error::Malformed));
    // The bit after the checksum of the first block: an obsolete randomized block.
    let mut randomized = file;
    randomized[14] |= 0x80;
    assert_eq!(decompress(&randomized, LIMIT), Err(Bzip2Error::Randomized));
}

proptest! {
    #[test]
    fn arbitrary_octets_never_panic(
        tail in prop::collection::vec(any::<u8>(), 0..300),
        kept in 0_usize..60,
        at in 0_usize..160,
        value in any::<u8>(),
    ) {
        // Behind a valid beginning, so that the tables and symbols are reached.
        let mut file = octets(TEXT);
        file.truncate(kept);
        file.extend_from_slice(&tail);
        let _ = decompress(&file, LIMIT);
        let mut changed = octets(TEXT);
        let slot = at % changed.len();
        changed[slot] = value;
        let _ = decompress(&changed, LIMIT);
    }
}
