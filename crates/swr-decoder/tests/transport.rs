// SPDX-License-Identifier: GPL-3.0-or-later

//! File assembly and LRIT headers (task 083) on synthetic packets: whole and multi-packet files,
//! segments and missing parts at their offsets, a file superseded before its last packet, orphan
//! packets, the timeout, eviction from a full table, sizes refused before anything grows, flush;
//! LRIT header records (global types, unknown types kept, malformed lengths refused); deterministic
//! fuzzing of both (no panic, bounded memory).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::option_option,
    clippy::assert_is_empty
)]

use std::time::Duration;

use swr_decoder::lrit::{LritError, LritHeaders};
use swr_decoder::packet::PacketHeader;
use swr_decoder::transport::{AssembledFile, AssemblerConfig, Closure, FileAssembler, MissingPart};

fn config() -> AssemblerConfig {
    AssemblerConfig {
        packet_header_octets: 6,
        trailer_octets: 2,
        transport_header_octets: 10,
        max_open: 2,
        max_file_octets: 10_000,
        max_segments: 100,
        timeout: Some(Duration::from_secs(10)),
    }
}

/// A packet of `apid` (flags, count) carrying `user` then 2 trailer octets.
fn packet(apid: u16, flags: u8, count: u16, user: &[u8]) -> Vec<u8> {
    let mut p = PacketHeader {
        apid,
        sequence_flags: flags,
        sequence_count: count,
        data_length: (user.len() + 1) as u16,
        ..PacketHeader::default()
    }
    .to_bytes()
    .to_vec();
    p.extend_from_slice(user);
    p.extend_from_slice(&[0xEE, 0xEE]);
    p
}

fn first_user(counter: u16, bits: u64, data: &[u8]) -> Vec<u8> {
    let mut u = counter.to_be_bytes().to_vec();
    u.extend_from_slice(&bits.to_be_bytes());
    u.extend_from_slice(data);
    u
}

#[derive(Debug, PartialEq, Eq)]
struct Got {
    apid: u16,
    counter: u16,
    data: Vec<u8>,
    missing: Vec<MissingPart>,
    closure: Closure,
    complete: bool,
    segments: usize,
}

fn got(f: &AssembledFile<'_>) -> Got {
    Got {
        apid: f.apid,
        counter: f.file_counter,
        data: f.data.to_vec(),
        missing: f.missing.to_vec(),
        closure: f.closure,
        complete: f.complete(),
        segments: f.segments.len(),
    }
}

fn push(a: &mut FileAssembler, bytes: &[u8], missing: Option<Option<u64>>, t: u64) -> Vec<Got> {
    let mut out = Vec::new();
    a.push(1, bytes, missing, Some(Duration::from_secs(t)), &mut |f| {
        out.push(got(&f));
    });
    out
}

#[test]
fn whole_and_multi_packet_files() {
    let mut a = FileAssembler::new(&config()).unwrap();
    let out = push(
        &mut a,
        &packet(5, 3, 0, &first_user(7, 24, b"abc")),
        None,
        0,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].data, b"abc");
    assert!(out[0].complete);
    assert_eq!((out[0].counter, out[0].closure), (7, Closure::Last));
    assert!(
        push(
            &mut a,
            &packet(5, 1, 1, &first_user(8, 72, b"one")),
            None,
            1
        )
        .is_empty()
    );
    assert!(push(&mut a, &packet(5, 0, 2, b"two"), None, 2).is_empty());
    let out = push(&mut a, &packet(5, 2, 3, b"333"), None, 3);
    assert_eq!(out[0].data, b"onetwo333");
    assert_eq!(out[0].segments, 3);
    assert!(out[0].complete);
    assert_eq!(a.counters().files_complete, 2);
    assert_eq!(a.open_files(), 0);
}

#[test]
fn missing_parts_are_recorded_where_they_belong() {
    let mut a = FileAssembler::new(&config()).unwrap();
    push(
        &mut a,
        &packet(5, 1, 0, &first_user(1, 0, b"aaaa")),
        None,
        0,
    );
    push(&mut a, &packet(5, 0, 3, b"bbbb"), Some(Some(2)), 1);
    a.lost(1, 5, Some(1));
    let out = push(&mut a, &packet(5, 2, 5, b"cc"), None, 2);
    assert_eq!(
        out[0].missing,
        [
            MissingPart {
                at: 4,
                packets: Some(2)
            },
            MissingPart {
                at: 8,
                packets: Some(1)
            }
        ]
    );
    assert!(!out[0].complete);
    assert_eq!(a.counters().files_incomplete, 1);
}

#[test]
fn superseded_orphan_timeout_eviction_and_flush() {
    let mut a = FileAssembler::new(&config()).unwrap();
    // A file whose last packet is lost: the next first packet supersedes it.
    push(&mut a, &packet(5, 1, 0, &first_user(1, 0, b"x")), None, 0);
    let out = push(
        &mut a,
        &packet(5, 1, 2, &first_user(2, 0, b"y")),
        Some(Some(1)),
        1,
    );
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].closure, Closure::Superseded);
    assert_eq!(
        out[0].missing,
        [MissingPart {
            at: 1,
            packets: Some(1)
        }]
    );
    // A continuation of a stream with no open file is an orphan.
    push(&mut a, &packet(6, 0, 9, b"z"), Some(None), 2);
    assert_eq!(a.counters().orphan_packets, 1);
    // Timeout.
    let mut out = Vec::new();
    a.tick(Duration::from_secs(12), &mut |f| out.push(got(&f)));
    assert_eq!(out.len(), 1);
    assert_eq!((out[0].counter, out[0].closure), (2, Closure::Timeout));
    assert_eq!(a.counters().timeouts, 1);
    // Eviction: three streams in a table of two.
    push(&mut a, &packet(7, 1, 0, &first_user(1, 0, b"7")), None, 20);
    push(&mut a, &packet(8, 1, 0, &first_user(1, 0, b"8")), None, 21);
    let out = push(&mut a, &packet(9, 1, 0, &first_user(1, 0, b"9")), None, 22);
    assert_eq!((out[0].apid, out[0].closure), (7, Closure::Evicted));
    assert_eq!(a.counters().evictions, 1);
    let mut out = Vec::new();
    a.flush(&mut |f| out.push(got(&f)));
    assert_eq!(out.len(), 2);
    assert!(
        out.iter()
            .all(|g| g.closure == Closure::Flushed && !g.complete)
    );
    let mut again = 0;
    a.flush(&mut |_| again += 1);
    assert_eq!(again, 0);
}

#[test]
fn sizes_beyond_the_limits_are_refused() {
    let mut a = FileAssembler::new(&config()).unwrap();
    // Declared beyond the maximum.
    push(
        &mut a,
        &packet(5, 1, 0, &first_user(1, 80_008, b"x")),
        None,
        0,
    );
    // Too short for the transport header.
    push(&mut a, &packet(5, 3, 1, b"short"), None, 0);
    // Grown beyond the maximum.
    push(
        &mut a,
        &packet(6, 1, 0, &first_user(1, 0, &[0; 6000])),
        None,
        0,
    );
    push(&mut a, &packet(6, 0, 1, &[0; 6000]), None, 0);
    assert_eq!(a.counters().files_refused, 3);
    assert_eq!(a.open_files(), 0);
    for bad in [
        AssemblerConfig {
            max_open: 0,
            ..config()
        },
        AssemblerConfig {
            max_file_octets: 0,
            ..config()
        },
        AssemblerConfig {
            transport_header_octets: 8,
            ..config()
        },
        AssemblerConfig {
            max_segments: 0,
            ..config()
        },
    ] {
        assert!(FileAssembler::new(&bad).is_err());
    }
}

#[test]
fn lrit_records_unknown_types_and_malformed_lengths() {
    let mut f = vec![0, 0, 16, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 24];
    f.extend_from_slice(&[1, 0, 9, 8, 0, 100, 0, 50, 0]); // image structure
    f.extend_from_slice(&[5, 0, 10, 0x40, 0x5F, 0x00, 0, 0, 0x03, 0xE8]); // time stamp
    f.extend_from_slice(&[250, 0, 4, 0xAB]); // unknown
    let total = f.len() as u32;
    f[4..8].copy_from_slice(&total.to_be_bytes());
    f.extend_from_slice(&[1, 2, 3]);
    let h = LritHeaders::parse(&f).unwrap();
    assert_eq!(h.len(), total as usize);
    let s = h.image_structure().unwrap();
    assert_eq!(
        (s.bits_per_pixel, s.columns, s.lines, s.compression),
        (8, 100, 50, 0)
    );
    let t = h.time_stamp().unwrap();
    assert_eq!((t.preamble, t.days, t.milliseconds), (0x40, 0x5F00, 1000));
    assert_eq!(h.find(250).unwrap().payload(), [0xAB]);
    assert_eq!(h.records().count(), 4);
    // A record crossing the end of the headers; a header length beyond the file.
    let mut bad = f.clone();
    bad[16 + 9 + 10 + 2] = 9;
    assert_eq!(
        LritHeaders::parse(&bad),
        Err(LritError::RecordLength { offset: 35 })
    );
    let mut bad = f.clone();
    bad[7] = 200;
    assert_eq!(LritHeaders::parse(&bad), Err(LritError::HeaderLength));
    let mut bad = f;
    bad[2] = 15;
    assert_eq!(LritHeaders::parse(&bad), Err(LritError::NoPrimaryHeader));
}

/// Deterministic fuzzing: random packets, markers and times never panic, never exceed the open
/// files or the file size; random files never panic the header parser.
#[test]
fn hostile_packets_and_headers_never_panic() {
    let mut state = 0xD1B5_4A32_D192_ED03u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let mut a = FileAssembler::new(&config()).unwrap();
    for i in 0..20_000u64 {
        let len = (next() % 300) as usize;
        let mut bytes: Vec<u8> = (0..len).map(|_| next() as u8).collect();
        if len >= 6 && next() % 2 == 0 {
            bytes[0] &= 0x07; // version 0 more often
            bytes[2] = (bytes[2] & 0x3F) | ((next() % 4) as u8) << 6;
        }
        let missing = match next() % 6 {
            0 => Some(None),
            1 => Some(Some(next() % 5)),
            _ => None,
        };
        a.push(
            (next() % 3) as u8,
            &bytes,
            missing,
            Some(Duration::from_millis(i * 7)),
            &mut |f| assert!(f.data.len() <= 10_000),
        );
        if i % 50 == 0 {
            a.tick(Duration::from_millis(i * 7), &mut |_| {});
        }
        assert!(a.open_files() <= 2);
        let file: Vec<u8> = (0..(next() % 64) as usize).map(|_| next() as u8).collect();
        if let Ok(h) = LritHeaders::parse(&file) {
            for r in h.records() {
                let r = r.unwrap();
                assert!(r.offset + r.bytes.len() <= h.len());
            }
        }
    }
}
