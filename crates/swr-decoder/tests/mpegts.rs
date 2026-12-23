// SPDX-License-Identifier: GPL-3.0-or-later

//! Transport stream packets, sections and multiprotocol encapsulation (task 370). The multiplexer
//! of these tests follows ISO/IEC 13818-1 and EN 301 192 clause 7; the datagrams it carries in the
//! last part were received from a satellite broadcast (`tests/data/himawaricast`).

#![allow(clippy::unwrap_used)]

use std::net::Ipv4Addr;
use std::path::Path;

use proptest::prelude::*;
use swr_decoder::mpegts::testing::{self, datagram_section, packet, set_checksum};
use swr_decoder::mpegts::{
    DatagramRejection, MpeCounters, MpeExtractor, TsPacket, TsPacketError, crc32_mpeg2,
    udp_of_section,
};

const PID: u16 = 1001;
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 0, 0, 1);

/// The sections one after the other (`contiguous`), or each from a packet of its own.
fn multiplex(sections: &[Vec<u8>], contiguous: bool) -> Vec<Vec<u8>> {
    let mut packets = Vec::new();
    if contiguous {
        testing::multiplex(PID, sections, &mut packets);
    } else {
        for section in sections {
            testing::multiplex(PID, std::slice::from_ref(section), &mut packets);
        }
    }
    packets
}

fn ip_udp(payload: &[u8], options: usize) -> Vec<u8> {
    testing::ip_udp(GROUP, 8001, payload, options)
}

fn extract(packets: &[Vec<u8>]) -> (Vec<Vec<u8>>, MpeCounters) {
    let mut extractor = MpeExtractor::new(PID);
    let mut found = Vec::new();
    for p in packets {
        extractor.push(p, |d| {
            assert_eq!((d.destination, d.port), (GROUP, 8001));
            found.push(d.payload.to_vec());
        });
    }
    (found, extractor.counters())
}

fn payloads(sizes: &[usize]) -> Vec<Vec<u8>> {
    sizes
        .iter()
        .enumerate()
        .map(|(i, &n)| {
            (0..n)
                .map(|k| u8::try_from((k * 31 + i * 7) % 256).unwrap())
                .collect()
        })
        .collect()
}

fn sections_of(payloads: &[Vec<u8>]) -> Vec<Vec<u8>> {
    payloads
        .iter()
        .map(|p| datagram_section(&ip_udp(p, 0)))
        .collect()
}

#[test]
fn the_crc_gives_the_published_check_value() {
    assert_eq!(crc32_mpeg2(b"123456789"), 0x0376_E6E7);
}

#[test]
fn every_field_of_a_packet_header_is_read() {
    let mut p = packet(PID, true, 9, &[7; 184]);
    let parsed = TsPacket::parse(&p).unwrap();
    assert_eq!(
        (parsed.pid, parsed.unit_start, parsed.continuity),
        (PID, true, 9)
    );
    assert_eq!((parsed.scrambled, parsed.discontinuity), (false, false));
    assert_eq!(parsed.payload, [7; 184]);
    p[3] = 0x90;
    assert!(TsPacket::parse(&p).unwrap().scrambled);
    // An adaptation field of ten octets with the discontinuity indicator, then payload.
    p[3] = 0x30;
    p[4] = 10;
    p[5] = 0x80;
    let parsed = TsPacket::parse(&p).unwrap();
    assert!(parsed.discontinuity);
    assert_eq!(parsed.payload.len(), 184 - 11);
    // An empty one is a single stuffing octet.
    p[4] = 0;
    let parsed = TsPacket::parse(&p).unwrap();
    assert!(!parsed.discontinuity);
    assert_eq!(parsed.payload.len(), 183);
    // Only an adaptation field.
    p[3] = 0x20;
    p[4] = 183;
    assert!(TsPacket::parse(&p).unwrap().payload.is_empty());
}

#[test]
fn unusable_packets_are_refused() {
    let good = packet(PID, true, 0, &[7; 184]);
    let changed = |at: usize, value: u8| {
        let mut p = good.clone();
        p[at] = value;
        p
    };
    for (p, error) in [
        (good[..187].to_vec(), TsPacketError::Sync),
        (Vec::new(), TsPacketError::Sync),
        (changed(0, 0x46), TsPacketError::Sync),
        (changed(1, 0x80 | good[1]), TsPacketError::Damaged),
        (changed(3, 0x00), TsPacketError::AdaptationField),
    ] {
        assert_eq!(TsPacket::parse(&p), Err(error));
    }
    let mut p = changed(3, 0x30);
    p[4] = 183;
    assert_eq!(TsPacket::parse(&p), Err(TsPacketError::AdaptationField));
}

#[test]
fn datagrams_of_any_size_come_out_as_they_went_in() {
    let sent = payloads(&[1, 0, 100, 183, 184, 1427, 242, 4000, 1427, 1427, 3]);
    let sections = sections_of(&sent);
    for contiguous in [false, true] {
        let (found, counters) = extract(&multiplex(&sections, contiguous));
        assert_eq!(found, sent, "contiguous {contiguous}");
        assert_eq!(counters.sections, 11);
        assert_eq!(counters.incomplete_sections + counters.damaged_sections, 0);
    }
}

#[test]
fn a_section_header_split_between_packets_is_joined() {
    // The second section starts 0, 1 and 2 octets before the end of the first packet.
    for before_end in 1..=3 {
        let first = 183 - before_end;
        let sent = payloads(&[first - 44, 300]);
        let sections = sections_of(&sent);
        assert_eq!(sections[0].len(), first);
        assert_eq!(extract(&multiplex(&sections, true)).0, sent);
    }
}

#[test]
fn a_lost_packet_costs_only_the_datagrams_it_touches() {
    let sent = payloads(&[1427; 12]);
    let packets = multiplex(&sections_of(&sent), true);
    for lost in 0..packets.len() {
        let mut left = packets.clone();
        left.remove(lost);
        let (found, counters) = extract(&left);
        assert!(found.iter().all(|d| sent.contains(d)));
        assert!(found.len() >= sent.len() - 2, "packet {lost}");
        if lost > 0 && lost + 1 < packets.len() {
            assert_eq!(counters.missing_packets, 1);
        }
    }
}

#[test]
fn a_damaged_section_is_never_delivered() {
    let sent = payloads(&[1427, 1427, 1427]);
    let packets = multiplex(&sections_of(&sent), true);
    let mut damaged = packets.clone();
    damaged[2][100] ^= 1;
    let (found, counters) = extract(&damaged);
    assert_eq!(found, sent[1..]);
    assert_eq!(counters.damaged_sections, 1);
    // A packet marked by the demodulator is not used, and its section is lost by the counter.
    let mut marked = packets;
    marked[2][1] |= 0x80;
    let (found, counters) = extract(&marked);
    assert_eq!(found, sent[1..]);
    assert_eq!((counters.invalid_packets, counters.missing_packets), (1, 1));
}

#[test]
fn repeated_foreign_null_and_scrambled_packets_are_counted() {
    let sent = payloads(&[600]);
    let mut packets = multiplex(&sections_of(&sent), false);
    packets.insert(1, packets[0].clone());
    packets.insert(1, packet(0x1FFF, false, 3, &[]));
    packets.insert(3, packet(17, true, 5, &[0; 20]));
    // Without payload the counter stays.
    let mut empty = packet(PID, false, 0, &[]);
    empty[3] = 0x20;
    empty[4] = 183;
    empty[5] = 0;
    packets.insert(1, empty);
    let (found, counters) = extract(&packets);
    assert_eq!(found, sent);
    assert_eq!((counters.other_packets, counters.repeated_packets), (2, 1));
    let last = packets.len() - 1;
    packets[last][3] |= 0x80;
    let (found, counters) = extract(&packets);
    assert!(found.is_empty());
    assert_eq!(
        (counters.scrambled_packets, counters.incomplete_sections),
        (1, 1)
    );
}

#[test]
fn an_announced_discontinuity_is_no_loss() {
    let sent = payloads(&[600, 600]);
    let sections = sections_of(&sent);
    let mut packets = multiplex(&sections[..1], false);
    let mut mark = packet(PID, false, 0, &[]);
    mark[3] = 0x2B;
    mark[4] = 183;
    mark[5] = 0x80;
    packets.push(mark);
    packets.extend(multiplex(&sections[1..], false));
    let (found, counters) = extract(&packets);
    assert_eq!(found, sent);
    assert_eq!(counters.missing_packets, 0);
}

#[test]
fn an_impossible_length_or_pointer_waits_for_the_next_section() {
    let sent = payloads(&[600]);
    let good = multiplex(&sections_of(&sent), false);
    for bad in [
        // 4 094 octets, then 3 octets: not possible for a section with a CRC.
        [&[0, 0x3E, 0xBF, 0xFE][..], &[0; 180]].concat(),
        [&[0, 0x3E, 0xB0, 0x03][..], &[0; 180]].concat(),
        // The pointer goes beyond the packet.
        [&[184][..], &[0; 183]].concat(),
    ] {
        let mut packets = vec![packet(PID, true, 15, &bad)];
        packets.extend(good.clone());
        let (found, counters) = extract(&packets);
        assert_eq!(found, sent);
        assert_eq!(counters.damaged_sections, 1);
    }
}

#[test]
fn forms_that_are_not_implemented_are_named() {
    use DatagramRejection::{Malformed, OtherTable, Unsupported};
    let ip = ip_udp(&[1, 2, 3], 0);
    let with = |at: usize, value: u8| {
        let mut section = datagram_section(&ip);
        section[at] = value;
        section
    };
    let with_ip = |at: usize, value: u8| {
        let mut changed = ip.clone();
        changed[at] = value;
        set_checksum(&mut changed);
        datagram_section(&changed)
    };
    for (section, rejection) in [
        (with(0, 0x00), OtherTable),
        (Vec::new(), OtherTable),
        (with(5, 0xD1), Unsupported),
        (with(5, 0xC5), Unsupported),
        (with(5, 0xC3), Unsupported),
        (with(7, 1), Unsupported),
        (with_ip(0, 0x65), Unsupported),
        // A fragment: more follow, or an offset. "Do not fragment" is no fragment.
        (with_ip(6, 0x20), Unsupported),
        (with_ip(7, 0x01), Unsupported),
        (with_ip(9, 6), Unsupported),
        // The header checksum, the header size, the total and the UDP length.
        (with(12 + 15, 99), Malformed),
        (with_ip(0, 0x44), Malformed),
        (with_ip(3, 200), Malformed),
        (with_ip(3, 10), Malformed),
        (with(12 + 25, 200), Malformed),
        (with(12 + 25, 7), Malformed),
        (datagram_section(&[]), Malformed),
    ] {
        assert_eq!(udp_of_section(&section), Err(rejection), "{section:02X?}");
    }
    assert_eq!(
        udp_of_section(&with_ip(6, 0x40)).unwrap().payload,
        [1, 2, 3]
    );
    // Header options and stuffing after the datagram are skipped.
    let mut stuffed = ip_udp(&[1, 2, 3], 8);
    stuffed.extend_from_slice(&[0xEE; 5]);
    let section = datagram_section(&stuffed);
    assert_eq!(udp_of_section(&section).unwrap().payload, [1, 2, 3]);
}

#[test]
fn received_datagrams_survive_the_encapsulation_with_and_without_loss() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/himawaricast/himawaricast-fazzt-2020-07-06/input");
    let mut sent = Vec::new();
    for name in ["file_info_packets.bin", "file_content_packets.bin"] {
        let data = std::fs::read(path.join(name)).unwrap();
        let mut rest = &data[..];
        while !rest.is_empty() {
            let size = usize::from(u16::from_le_bytes([rest[2], rest[3]]));
            sent.push(rest[..size].to_vec());
            rest = &rest[size..];
        }
    }
    assert_eq!(sent.len(), 176 + 474);
    let mut packets = multiplex(&sections_of(&sent), true);
    let (found, counters) = extract(&packets);
    assert_eq!(found, sent);
    assert_eq!(counters.datagrams, 650);
    // One packet in fifty lost.
    let mut index = 0;
    packets.retain(|_| {
        index += 1;
        index % 50 != 0
    });
    let (found, counters) = extract(&packets);
    let mut from = 0;
    for d in &found {
        from += sent[from..].iter().position(|s| s == d).unwrap() + 1;
    }
    assert!(found.len() >= sent.len() - 2 * usize::try_from(counters.missing_packets).unwrap());
    assert!(found.len() < sent.len());
}

proptest! {
    #[test]
    fn arbitrary_packets_never_panic_and_never_pass_a_bad_crc(
        packets in prop::collection::vec(
            (any::<bool>(), prop::collection::vec(any::<u8>(), 184), any::<[u8; 2]>()), 0..30)
    ) {
        let mut extractor = MpeExtractor::new(PID);
        for (i, (start, mut payload, head)) in packets.into_iter().enumerate() {
            // Small pointers and lengths, so that sections end.
            payload[0] %= 8;
            payload[1] = 0x3E;
            payload[2] = 0xB0;
            let mut p = packet(PID, start, i, &payload);
            if head[0] < 8 {
                p[3] = head[1];
            }
            // 32 bits of CRC: a random section does not match in this many cases.
            extractor.push(&p, |_| panic!("a datagram from noise"));
        }
        prop_assert_eq!(extractor.counters().datagrams, 0);
    }

    #[test]
    fn a_changed_octet_never_gives_a_changed_datagram(
        at in 0_usize..188 * 9, value in any::<u8>(),
    ) {
        let sent = payloads(&[700, 700]);
        let mut packets = multiplex(&sections_of(&sent), true);
        prop_assume!(at / 188 < packets.len());
        packets[at / 188][at % 188] = value;
        for d in extract(&packets).0 {
            prop_assert!(sent.contains(&d));
        }
    }
}
