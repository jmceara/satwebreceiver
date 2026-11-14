// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of Rice decompression (`swr_decoder::rice` and
//! `swr_plugin_goes_hrit::decompression`, task 202): the coded data of image packets comes from
//! the air and is untrusted. The first octets choose the decoder parameters (sample width, block
//! size, line length, preprocessing, lines per packet); the rest is decoded twice: as one coded
//! stream, and as the data of an LRIT image file (Rice record and image structure from the same
//! octets) cut into packets with missing parts, through `compression` and `decompress` with
//! recovery on. Properties: no panic; the decoder never appends more than the lines asked; the
//! decompressed file never exceeds its headers plus the image structure's size; fill ranges lie
//! inside it.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/rice.rs`, `hostile_streams_never_panic`, and
//! `crates/swr-plugin-goes-hrit/tests/file_reconstruction.rs`,
//! `hostile_compressed_files_stay_bounded`).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run rice`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_decoder::lrit::LritHeaders;
use swr_decoder::rice::{RiceDecoder, RiceParameters};
use swr_decoder::transport::{AssembledFile, Closure, MissingPart, Segment};
use swr_plugin_goes_hrit::decompression::{Compression, Outcome, compression, decompress};

const BLOCKS: [usize; 4] = [8, 16, 32, 64];

/// An LRIT image file: primary header, image structure, Rice record, then `coded`.
fn lrit(
    bits: u8,
    columns: u16,
    lines: u16,
    flags: u16,
    block: u8,
    per_packet: u8,
    coded: &[u8],
) -> Vec<u8> {
    let header = 16 + 9 + 7;
    let mut f = vec![0, 0, 16, 0];
    f.extend_from_slice(&(header as u32).to_be_bytes());
    f.extend_from_slice(&((coded.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(&[1, 0, 9, bits]);
    f.extend_from_slice(&columns.to_be_bytes());
    f.extend_from_slice(&lines.to_be_bytes());
    f.push(1);
    f.extend_from_slice(&[131, 0, 7]);
    f.extend_from_slice(&flags.to_be_bytes());
    f.extend_from_slice(&[block, per_packet]);
    f.extend_from_slice(coded);
    f
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 6 {
        return;
    }
    let (p, rest) = data.split_at(6);
    let parameters = RiceParameters {
        bits_per_sample: p[0] % 17,
        block_size: BLOCKS[usize::from(p[1] & 3)],
        samples_per_line: usize::from(u16::from_be_bytes([p[2], p[3]]) % 2048),
        preprocess: p[1] & 4 != 0,
        msb_first: p[1] & 8 != 0,
    };
    let max_lines = usize::from(p[4] % 8);
    if let Ok(mut decoder) = RiceDecoder::new(parameters) {
        let mut out = Vec::new();
        let result = decoder.decode(rest, max_lines, &mut out);
        assert!(out.len() <= max_lines * parameters.octets_per_line());
        if let Ok(n) = result {
            assert_eq!(out.len(), n * parameters.octets_per_line());
        }
    }

    // The same octets as an image file cut into packets of `size` octets, one in four missing.
    let lines = u16::from(p[4]) + 1;
    let per_packet = p[5] % 4;
    let flags = if p[1] & 4 != 0 { 177 } else { 16 };
    let file = lrit(
        p[0] % 17,
        u16::from_be_bytes([p[2], p[3]]) % 2048,
        lines,
        flags,
        BLOCKS[usize::from(p[1] & 3)] as u8,
        per_packet,
        rest,
    );
    let Ok(headers) = LritHeaders::parse(&file) else {
        return;
    };
    let max_octets = 1 << 20;
    let Compression::Rice(setup) = compression(&headers, max_octets) else {
        return;
    };
    let size = usize::from(p[5] >> 2) + 1;
    let mut segments = Vec::new();
    let mut missing = Vec::new();
    let mut offset = 0;
    let mut index = 0u16;
    // The headers in the first packet, as transmitted.
    let mut cuts = vec![headers.len()];
    let mut at = headers.len();
    while at < file.len() {
        at = (at + size).min(file.len());
        cuts.push(at);
    }
    let mut received = Vec::new();
    for end in cuts {
        if index % 4 == 3 {
            missing.push(MissingPart {
                at: received.len(),
                packets: (index % 8 == 3).then_some(1),
            });
        } else {
            segments.push(Segment {
                offset: received.len(),
                len: end - offset,
                sequence_count: index,
            });
            received.extend_from_slice(&file[offset..end]);
        }
        offset = end;
        index += 1;
    }
    if received.len() < headers.len() {
        return;
    }
    let assembled = AssembledFile {
        channel: 1,
        apid: 1,
        file_counter: 0,
        declared_bits: (file.len() * 8) as u64,
        data: &received,
        segments: &segments,
        missing: &missing,
        closure: Closure::Last,
        first_time: None,
        last_time: None,
    };
    if let Outcome::Done(done) = decompress(&assembled, &headers, &setup, true) {
        assert!(done.file.len() <= headers.len() + setup.data_octets());
        for range in &done.filled {
            assert!(range.end <= done.file.len());
        }
    }
});
