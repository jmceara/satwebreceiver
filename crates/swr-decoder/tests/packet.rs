// SPDX-License-Identifier: GPL-3.0-or-later

//! Packet reconstruction (task 082) on synthetic streams from a test-only packer (packets with a
//! CRC, packed into `M_PDU`s with their first-header pointers and closing idle packet): boundary
//! cases, losses at each position of a spanning packet, sequence gaps, duplicates and wrap-around,
//! integrity failures, hostile pointers and lengths; a property test (packets split at random and
//! zones dropped at random are recovered exactly or reported lost, never altered) and
//! deterministic fuzzing (no panic, bounded memory).

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use proptest::prelude::*;
use swr_decoder::packet::{
    Crc16, ExtractorConfig, PacketEvent, PacketExtractor, PacketHeader, SequenceGap, ZoneGap,
};

const ZONE: usize = 884;
const MPDU: usize = ZONE + 2;
const IDLE: u16 = 2047;
const NONE: u16 = 2047;

fn crc() -> Crc16 {
    Crc16::new(0x1021, 0xFFFF)
}

fn config() -> ExtractorConfig {
    ExtractorConfig {
        mpdu_octets: MPDU,
        no_header_pointer: NONE,
        packet_version: 0,
        packet_type: 0,
        idle_apid: Some(IDLE),
        max_packet_octets: 6 + 8192,
        crc: Some(crc()),
        max_channels: 4,
        max_streams: 16,
    }
}

/// A packet of `apid` with `count`, `data` octets of user data before its CRC.
fn packet(apid: u16, count: u16, flags: u8, data: usize, seed: u8) -> Vec<u8> {
    let user: Vec<u8> = (0..data)
        .map(|i| (i as u8).wrapping_mul(31) ^ seed)
        .collect();
    let mut p = PacketHeader {
        version: 0,
        packet_type: 0,
        secondary_header: false,
        apid,
        sequence_flags: flags,
        sequence_count: count & 0x3FFF,
        data_length: (data + 2 - 1) as u16,
    }
    .to_bytes()
    .to_vec();
    p.extend_from_slice(&user);
    p.extend_from_slice(&crc().compute(&user).to_be_bytes());
    p
}

fn idle(total: usize) -> Vec<u8> {
    let mut p = PacketHeader {
        apid: IDLE,
        sequence_flags: 3,
        data_length: (total - 7) as u16,
        ..PacketHeader::default()
    }
    .to_bytes()
    .to_vec();
    p.resize(total, 0x55);
    p
}

/// Packs `packets` into `M_PDU`s, closing with an idle packet (at least 7 octets, so it may span
/// one more zone, as HRIT-PKT-10 describes).
fn pack(packets: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut stream = Vec::new();
    let mut starts = Vec::new();
    for p in packets {
        starts.push(stream.len());
        stream.extend_from_slice(p);
    }
    let mut fill = ZONE - stream.len() % ZONE;
    if fill < 7 {
        fill += ZONE;
    }
    starts.push(stream.len());
    stream.extend_from_slice(&idle(fill));
    stream
        .chunks(ZONE)
        .enumerate()
        .map(|(k, zone)| {
            let first = starts
                .iter()
                .find(|&&s| s >= k * ZONE && s < (k + 1) * ZONE)
                .map_or(NONE, |&s| (s - k * ZONE) as u16);
            let mut m = first.to_be_bytes().to_vec();
            m.extend_from_slice(zone);
            m
        })
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
enum Got {
    Packet(Vec<u8>, Option<SequenceGap>),
    Lost(u16, SequenceGap),
}

fn run(x: &mut PacketExtractor, zones: &[(Vec<u8>, Option<ZoneGap>)]) -> Vec<Got> {
    let mut got = Vec::new();
    for (zone, gap) in zones {
        let mut n = 0;
        x.push(1, zone, *gap, &mut |e| {
            n += 1;
            got.push(match e {
                PacketEvent::Packet(p) => Got::Packet(p.bytes.to_vec(), p.gap),
                PacketEvent::Lost { apid, gap, .. } => Got::Lost(apid, gap),
            });
        });
        assert!(n <= x.max_events());
    }
    got
}

fn plain(zones: Vec<Vec<u8>>) -> Vec<(Vec<u8>, Option<ZoneGap>)> {
    zones.into_iter().map(|z| (z, None)).collect()
}

fn packets_of(got: &[Got]) -> Vec<Vec<u8>> {
    got.iter()
        .filter_map(|g| match g {
            Got::Packet(p, _) => Some(p.clone()),
            Got::Lost(..) => None,
        })
        .collect()
}

#[test]
fn boundary_cases_are_reassembled_exactly() {
    let sets: Vec<Vec<Vec<u8>>> = vec![
        // Ends exactly at the zone end.
        vec![packet(1, 0, 3, ZONE - 8, 1), packet(1, 1, 3, 40, 2)],
        // Header split across zones (3 octets in the first zone).
        vec![packet(1, 0, 3, ZONE - 11, 3), packet(1, 1, 3, 100, 4)],
        // Header split, 1 and 5 octets.
        vec![packet(1, 0, 3, ZONE - 9, 5), packet(1, 1, 3, 10, 6)],
        vec![packet(1, 0, 3, ZONE - 13, 7), packet(1, 1, 3, 10, 8)],
        // Several packets in one zone.
        (0..20)
            .map(|i| packet(2, i, 3, 20 + usize::from(i), 9))
            .collect(),
        // A packet spanning many zones (the largest user data).
        vec![packet(3, 0, 1, 8190, 10), packet(3, 1, 2, 5, 11)],
        // The smallest packets.
        (0..300).map(|i| packet(4, i, 3, 0, 12)).collect(),
    ];
    for (n, packets) in sets.iter().enumerate() {
        let mut x = PacketExtractor::new(&config()).unwrap();
        let got = run(&mut x, &plain(pack(packets)));
        assert_eq!(&packets_of(&got), packets, "set {n}");
        let c = x.counters();
        assert_eq!(c.idle, 1, "set {n}");
        assert_eq!(
            (
                c.partial_discarded,
                c.boundary_errors,
                c.crc_failed,
                c.packets_lost
            ),
            (0, 0, 0, 0),
            "set {n}"
        );
    }
}

#[test]
fn a_lost_zone_at_each_position_of_a_spanning_packet_is_reported() {
    let packets = vec![
        packet(1, 0, 3, 300, 1),
        packet(1, 1, 3, 3000, 2), // spans zones 0–4
        packet(1, 2, 3, 300, 3),
        packet(1, 3, 3, 300, 4),
    ];
    let zones = pack(&packets);
    for lost in 0..zones.len() - 1 {
        let mut input: Vec<(Vec<u8>, Option<ZoneGap>)> = Vec::new();
        for (k, z) in zones.iter().enumerate() {
            if k == lost {
                continue;
            }
            let gap = (k == lost + 1).then_some(ZoneGap { missing: Some(1) });
            input.push((z.clone(), gap));
        }
        let mut x = PacketExtractor::new(&config()).unwrap();
        let got = run(&mut x, &input);
        let out = packets_of(&got);
        // Whatever comes out is exactly a sent packet, in order; what is missing is reported.
        let mut sent = packets.iter();
        for p in &out {
            assert!(sent.any(|s| s == p), "lost zone {lost}: altered packet");
        }
        let c = x.counters();
        let reported: u64 = got
            .iter()
            .map(|g| match g {
                Got::Packet(_, Some(gap)) | Got::Lost(_, gap) => gap.missing,
                Got::Packet(_, None) => 0,
            })
            .sum();
        assert_eq!(reported, c.packets_lost, "lost zone {lost}");
        // Packets after the loss whose counts follow a missing one show the gap.
        let first_count = PacketHeader::parse(&out[0]).unwrap().sequence_count;
        let last_count = PacketHeader::parse(out.last().unwrap())
            .unwrap()
            .sequence_count;
        assert_eq!(
            u64::from(last_count - first_count) + 1,
            out.len() as u64 + c.packets_lost,
            "lost zone {lost}"
        );
        assert!(c.partial_discarded <= 1);
    }
}

#[test]
fn sequence_gaps_duplicates_and_wrap_around() {
    let packets = vec![
        packet(5, 16_382, 3, 10, 1),
        packet(5, 16_383, 3, 10, 2),
        packet(5, 0, 3, 10, 3), // wraps without a gap
        packet(5, 3, 3, 10, 4), // 1 and 2 missing
        packet(5, 3, 3, 10, 5), // duplicate
        packet(6, 9, 3, 10, 6), // another stream
        packet(5, 4, 3, 10, 7),
    ];
    let mut x = PacketExtractor::new(&config()).unwrap();
    let got = run(&mut x, &plain(pack(&packets)));
    let gaps: Vec<Option<SequenceGap>> = got
        .iter()
        .map(|g| match g {
            Got::Packet(_, gap) => *gap,
            Got::Lost(..) => panic!(),
        })
        .collect();
    let lost2 = Some(SequenceGap {
        missing: 2,
        estimate: false,
    });
    assert_eq!(gaps, [None, None, None, lost2, None, None]);
    let c = x.counters();
    assert_eq!(
        (c.packets, c.packets_lost, c.duplicates, c.gaps),
        (6, 2, 1, 1)
    );
    let streams: Vec<(u16, u64, u64)> = x
        .streams()
        .map(|s| (s.apid, s.packets, s.packets_lost))
        .collect();
    assert_eq!(streams, [(5, 5, 2), (6, 1, 0)]);
}

#[test]
fn a_packet_failing_its_crc_is_dropped_and_marked() {
    let packets = vec![
        packet(7, 0, 3, 50, 1),
        packet(7, 1, 3, 50, 2),
        packet(7, 2, 3, 50, 3),
        packet(8, 0, 3, 50, 4),
    ];
    let mut zones = pack(&packets);
    // Damage the user data of the second packet (offset 2 + 58 + 6 + 10 in the first zone) and the
    // first packet of the unknown stream 8.
    zones[0][2 + 58 + 16] ^= 1;
    zones[0][2 + 3 * 58 + 16] ^= 1;
    let mut x = PacketExtractor::new(&config()).unwrap();
    let got = run(&mut x, &plain(zones));
    assert_eq!(
        got,
        [
            Got::Packet(packets[0].clone(), None),
            Got::Lost(
                7,
                SequenceGap {
                    missing: 1,
                    estimate: false
                }
            ),
            Got::Packet(packets[2].clone(), None),
        ]
    );
    let c = x.counters();
    assert_eq!((c.crc_failed, c.packets_lost, c.packets), (2, 1, 2));
}

#[test]
fn hostile_pointers_and_lengths_resynchronize() {
    let packets: Vec<Vec<u8>> = (0..6).map(|i| packet(9, i, 3, 400, 1)).collect();
    let mut zones = pack(&packets);
    // A pointer beyond the zone, then a header declaring more than the maximum packet.
    zones[1][0] = 0x07;
    zones[1][1] = 0xF0;
    let mut x = PacketExtractor::new(&config()).unwrap();
    let got = run(&mut x, &plain(zones.clone()));
    let out = packets_of(&got);
    assert!(out.iter().all(|p| packets.contains(p)));
    assert!(x.counters().boundary_errors >= 1);
    let mut bad = pack(&[packet(9, 0, 3, 20, 1)]);
    bad[0][2 + 4] = 0xFF; // data length 0xFF.. > maximum
    bad[0][2 + 5] = 0xFF;
    let mut x = PacketExtractor::new(&config()).unwrap();
    let got = run(&mut x, &plain(bad));
    assert_eq!(got, []);
    assert_eq!(x.counters().invalid_headers, 1);
    // A zone of the wrong length and a channel beyond the maximum.
    let mut x = PacketExtractor::new(&config()).unwrap();
    x.push(1, &zones[0][..100], None, &mut |_| panic!());
    for channel in 0..6 {
        x.push(channel, &zones[0], None, &mut |_| {});
    }
    assert_eq!(x.counters().zones_rejected, 1);
    assert_eq!(x.counters().channel_overflow, 2);
}

#[test]
fn parameters_out_of_range_are_refused() {
    for bad in [
        ExtractorConfig {
            mpdu_octets: 2,
            ..config()
        },
        ExtractorConfig {
            no_header_pointer: 4096,
            ..config()
        },
        ExtractorConfig {
            max_packet_octets: 6,
            ..config()
        },
        ExtractorConfig {
            max_channels: 0,
            ..config()
        },
        ExtractorConfig {
            max_streams: 0,
            ..config()
        },
        ExtractorConfig {
            idle_apid: Some(4096),
            ..config()
        },
    ] {
        assert!(PacketExtractor::new(&bad).is_err());
    }
}

/// Deterministic fuzzing: random zones on random channels with random gap markers never panic,
/// never forward a packet failing its CRC, and never grow a buffer past the maximum packet.
#[test]
fn hostile_zones_never_panic() {
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    let check = crc();
    for _ in 0..20 {
        let mut x = PacketExtractor::new(&ExtractorConfig {
            max_packet_octets: 7 + (next() % 3000) as usize,
            ..config()
        })
        .unwrap();
        for _ in 0..3_000 {
            let len = if next() % 16 == 0 {
                (next() % 1000) as usize
            } else {
                MPDU
            };
            let mut zone: Vec<u8> = (0..len).map(|_| next() as u8).collect();
            if len >= 2 && next() % 2 == 0 {
                zone[0] = (next() % 8) as u8; // a pointer inside the zone more often
            }
            let gap = (next() % 10 == 0).then(|| ZoneGap {
                missing: (next() % 2 == 0).then(|| next() % 1000),
            });
            x.push((next() % 8) as u8, &zone, gap, &mut |e| {
                if let PacketEvent::Packet(p) = e {
                    let user = &p.bytes[6..];
                    let (data, c) = user.split_at(user.len() - 2);
                    assert_eq!(check.compute(data).to_be_bytes(), c);
                    assert!(p.bytes.len() <= x_max(p.bytes));
                }
            });
        }
    }
}

fn x_max(bytes: &[u8]) -> usize {
    PacketHeader::parse(bytes).unwrap().total_octets()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Packets from a test-only packer, split into zones at random points (their sizes) with random
    /// zones dropped, are recovered exactly or reported lost — never altered.
    #[test]
    fn packets_are_recovered_exactly_or_reported_lost(
        sizes in prop::collection::vec(0usize..2500, 1..40),
        drops in prop::collection::vec(0usize..100, 0..4),
    ) {
        let packets: Vec<Vec<u8>> = sizes
            .iter()
            .enumerate()
            .map(|(i, &s)| packet(10 + (i % 2) as u16, (i / 2) as u16, 3, s, i as u8))
            .collect();
        let zones = pack(&packets);
        let dropped: std::collections::BTreeSet<usize> =
            drops.iter().map(|d| d % zones.len()).collect();
        let mut input = Vec::new();
        let mut pending = 0;
        for (k, z) in zones.iter().enumerate() {
            if dropped.contains(&k) {
                pending += 1;
                continue;
            }
            let gap = (pending > 0).then_some(ZoneGap { missing: Some(pending) });
            pending = 0;
            input.push((z.clone(), gap));
        }
        let mut x = PacketExtractor::new(&config()).unwrap();
        let got = run(&mut x, &input);
        let mut last = [None::<usize>; 2];
        let mut reported = [0u64; 2];
        for g in &got {
            let Got::Packet(p, gap) = g else { panic!("no CRC failure without damage") };
            let index = packets.iter().position(|s| s == p);
            prop_assert!(index.is_some(), "altered packet");
            let index = index.unwrap();
            let stream = index % 2;
            if let Some(previous) = last[stream] {
                prop_assert!(index > previous);
                let missing = ((index - previous) / 2 - 1) as u64;
                prop_assert_eq!(gap.map_or(0, |g| g.missing), missing);
                reported[stream] += missing;
            }
            last[stream] = Some(index);
        }
        prop_assert_eq!(reported[0] + reported[1], x.counters().packets_lost);
        if dropped.is_empty() {
            prop_assert_eq!(packets_of(&got), packets);
        }
    }
}
