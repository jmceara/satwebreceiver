// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of file assembly and the LRIT header parser (`swr_decoder::transport`,
//! `swr_decoder::lrit`, task 083): packets and files from the air are untrusted. The input is cut
//! into packets (lengths, gap markers and times from the input) fed to an assembler with small
//! limits, and every closed file's data is parsed as LRIT headers; the whole input is also parsed
//! as a file. Properties: no panic; open files never exceed the maximum; a closed file never
//! exceeds the maximum size; parsed records lie inside the declared header length. Rice
//! decompression is not implemented yet (task 202) and has no target.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/transport.rs`, `hostile_packets_and_headers_never_panic`).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run lrit_file`

#![no_main]

use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use swr_decoder::lrit::LritHeaders;
use swr_decoder::transport::{AssemblerConfig, FileAssembler};

fn check_headers(file: &[u8]) {
    if let Ok(h) = LritHeaders::parse(file) {
        for r in h.records() {
            let r = r.unwrap();
            assert!(r.offset + r.bytes.len() <= h.len());
        }
        let _ = (
            h.image_structure(),
            h.image_navigation(),
            h.annotation(),
            h.time_stamp(),
        );
    }
}

fuzz_target!(|data: &[u8]| {
    check_headers(data);
    let Ok(mut assembler) = FileAssembler::new(&AssemblerConfig {
        packet_header_octets: 6,
        trailer_octets: 2,
        transport_header_octets: 10,
        max_open: 3,
        max_file_octets: 4096,
        max_segments: 64,
        timeout: Some(Duration::from_millis(500)),
    }) else {
        return;
    };
    let mut at = 0usize;
    let mut time = 0u64;
    while at + 2 <= data.len() {
        let len = usize::from(data[at]) * 2 + 6;
        let control = data[at + 1];
        let missing = match control & 3 {
            0 => None,
            1 => Some(None),
            _ => Some(Some(u64::from(control >> 2))),
        };
        time += u64::from(control);
        at += 2;
        let end = (at + len).min(data.len());
        assembler.push(
            control & 4,
            &data[at..end],
            missing,
            Some(Duration::from_millis(time)),
            &mut |f| {
                assert!(f.data.len() <= 4096);
                check_headers(f.data);
            },
        );
        assembler.tick(Duration::from_millis(time), &mut |f| check_headers(f.data));
        assert!(assembler.open_files() <= 3);
        at = end;
    }
    assembler.flush(&mut |f| check_headers(f.data));
});
