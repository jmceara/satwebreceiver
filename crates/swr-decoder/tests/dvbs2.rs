// SPDX-License-Identifier: GPL-3.0-or-later

//! The DVB-S2 channel layers (task 371): the code against the equations of the standard, noisy
//! frames, and the packets of a transport stream over the frames. Every frame here is synthetic.

#![allow(
    clippy::unwrap_used,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

use proptest::prelude::*;
use swr_decoder::dvbs2::testing::{
    DATA_OCTETS, baseband_frame, baseband_frames, encode, satisfies_parity, table_rows,
};
use swr_decoder::dvbs2::{
    BasebandHeader, CODED_BITS, DEFAULT_ITERATIONS, FRAME_OCTETS, FecDecoder, HeaderError,
    MODCOD_QPSK_3_5, PacketExtractor, PushOutcome, crc8,
};

/// A fixed-seed generator (xorshift64*).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn uniform(&mut self) -> f64 {
        ((self.next() >> 11) as f64 + 0.5) / (1_u64 << 53) as f64
    }

    fn gaussian(&mut self) -> f64 {
        (-2.0 * self.uniform().ln()).sqrt() * (std::f64::consts::TAU * self.uniform()).cos()
    }

    fn octets(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| (self.next() >> 56) as u8).collect()
    }

    /// The soft bits of a QPSK carrier at this Es/N0 (dB): each bit alone on its axis.
    fn channel(&mut self, bits: &[u8], es_n0: f64) -> Vec<i8> {
        let n0 = 10_f64.powf(-es_n0 / 10.0);
        let deviation = (n0 / 2.0).sqrt();
        let amplitude = std::f64::consts::FRAC_1_SQRT_2;
        // The likelihood ratio, 4 A y / N0, at eight steps per unit.
        let scale = 8.0 * 4.0 * amplitude / n0;
        bits.iter()
            .map(|&b| {
                let sent = if b == 0 { amplitude } else { -amplitude };
                let soft = (sent + deviation * self.gaussian()) * scale;
                soft.round().clamp(-127.0, 127.0) as i8
            })
            .collect()
    }
}

fn decoder() -> FecDecoder {
    FecDecoder::new(MODCOD_QPSK_3_5, false, DEFAULT_ITERATIONS).unwrap()
}

fn packets(random: &mut Random, count: usize) -> Vec<Vec<u8>> {
    (0..count)
        .map(|_| {
            let mut packet = random.octets(188);
            packet[0] = 0x47;
            packet
        })
        .collect()
}

#[test]
fn the_table_has_the_structure_the_standard_gives() {
    let rows = table_rows();
    assert_eq!(rows.len(), 38_880 / 360);
    assert!(rows[..36].iter().all(|r| r.len() == 12));
    assert!(rows[36..].iter().all(|r| r.len() == 3));
    assert!(rows.iter().flatten().all(|&a| a < 25_920));
    // Every check holds nine information bits: a wrong digit of an address breaks this.
    let mut degree = [0; 72];
    for &address in rows.iter().flatten() {
        degree[usize::from(address) % 72] += 1;
    }
    assert_eq!(degree, [9; 72]);
    // No bit enters a check twice.
    for row in &rows {
        let mut sorted = row.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), row.len());
    }
}

#[test]
fn a_clean_frame_is_a_codeword_and_comes_back_in_one_iteration() {
    let mut random = Random(1);
    let frame = random.octets(FRAME_OCTETS);
    let bits = encode(&frame);
    assert_eq!(bits.len(), CODED_BITS);
    assert!(satisfies_parity(&bits));
    let soft: Vec<i8> = bits
        .iter()
        .map(|&b| if b == 0 { 40 } else { -40 })
        .collect();
    let mut decoder = decoder();
    let outcome = decoder.decode(&soft).unwrap();
    assert!(outcome.valid && outcome.converged);
    assert_eq!(
        (
            outcome.iterations,
            outcome.corrected_bits,
            outcome.bch_corrected
        ),
        (1, 0, Some(0))
    );
    assert_eq!(decoder.frame(), frame);
}

#[test]
fn the_scrambling_is_the_known_sequence_of_the_standard() {
    // A frame of zeros is the sequence itself; DVB uses the same generator since EN 300 421,
    // whose sequence starts 03 F6 08 34 30 B8.
    let bits = encode(&[0; FRAME_OCTETS]);
    let octets: Vec<u8> = bits[..48]
        .chunks(8)
        .map(|c| c.iter().fold(0, |o, b| o << 1 | b))
        .collect();
    assert_eq!(octets, [0x03, 0xF6, 0x08, 0x34, 0x30, 0xB8]);
}

#[test]
fn frames_decode_close_to_the_threshold_of_the_standard() {
    // The standard gives 2.23 dB for quasi error free reception; here 0.3 dB above it.
    let mut random = Random(2);
    let mut decoder = decoder();
    for _ in 0..12 {
        let frame = random.octets(FRAME_OCTETS);
        let soft = random.channel(&encode(&frame), 2.53);
        let outcome = decoder.decode(&soft).unwrap();
        assert!(outcome.valid, "{outcome:?}");
        assert_eq!(decoder.frame(), frame);
        // 9 % of the bits arrive wrong at this level.
        assert!(
            (5000..6800).contains(&outcome.corrected_bits),
            "{outcome:?}"
        );
    }
}

#[test]
fn frames_far_below_the_threshold_and_noise_are_never_valid() {
    let mut random = Random(3);
    let mut decoder = FecDecoder::new(MODCOD_QPSK_3_5, false, 20).unwrap();
    for _ in 0..4 {
        let frame = random.octets(FRAME_OCTETS);
        let soft = random.channel(&encode(&frame), 0.8);
        let outcome = decoder.decode(&soft).unwrap();
        assert!(!outcome.valid && !outcome.converged && outcome.bch_corrected.is_none());
        assert_eq!(outcome.iterations, 20);
        let noise: Vec<i8> = random
            .octets(CODED_BITS)
            .iter()
            .map(|o| o.cast_signed())
            .collect();
        assert!(!decoder.decode(&noise).unwrap().valid);
    }
    // The all-zero input has no information: it must not pass as the all-zero codeword's frame
    // with corrections, whatever it decodes to.
    let outcome = decoder.decode(&vec![0; CODED_BITS]).unwrap();
    assert_eq!(outcome.corrected_bits, 0);
}

#[test]
fn a_decoder_keeps_nothing_from_the_frame_before() {
    let mut random = Random(4);
    let frame = random.octets(FRAME_OCTETS);
    let soft = random.channel(&encode(&frame), 2.6);
    let mut used = decoder();
    used.decode(&random.channel(&encode(&[0; FRAME_OCTETS]), 1.0))
        .unwrap();
    let mut fresh = decoder();
    assert_eq!(used.decode(&soft).unwrap(), fresh.decode(&soft).unwrap());
    assert_eq!(used.frame(), fresh.frame());
}

#[test]
fn codes_that_are_not_implemented_are_refused_by_name() {
    for (modcod, short, iterations, name) in [
        (4, false, 50, "modcod"),
        (0, false, 50, "modcod"),
        (5, true, 50, "short_frames"),
        (5, false, 0, "max_iterations"),
        (5, false, 201, "max_iterations"),
    ] {
        let error = FecDecoder::new(modcod, short, iterations).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
    }
    let error = decoder().decode(&[0; 100]).unwrap_err();
    assert!(error.to_string().contains("soft_bits"));
}

fn collect(extractor: &mut PacketExtractor, frames: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut found = Vec::new();
    for frame in frames {
        extractor.push(frame, |p| found.push(p.to_vec()));
    }
    found
}

#[test]
fn packets_run_over_the_frames() {
    let mut random = Random(5);
    let sent = packets(&mut random, 180);
    let frames = baseband_frames(&sent);
    // 180 packets of 188 octets in frames of 4 826.
    assert_eq!(frames.len(), 8);
    let mut extractor = PacketExtractor::new();
    let mut found = collect(&mut extractor, &frames);
    extractor.gap(|p| found.push(p.to_vec()));
    assert_eq!(found[..180], sent[..]);
    // Then the null packets of the last frame.
    assert!(found[180..].iter().all(|p| p[..3] == [0x47, 0x1F, 0xFF]));
    let counters = extractor.counters();
    assert_eq!((counters.damaged_packets, counters.refused_frames), (0, 0));
}

#[test]
fn a_lost_frame_costs_only_the_packets_it_touches() {
    let mut random = Random(6);
    let sent = packets(&mut random, 180);
    let frames = baseband_frames(&sent);
    for lost in 0..frames.len() {
        // With the gap announced, and without: the header alone shows it.
        for announced in [true, false] {
            let mut extractor = PacketExtractor::new();
            let mut found = collect(&mut extractor, &frames[..lost]);
            if announced {
                extractor.gap(|p| found.push(p.to_vec()));
            }
            found.extend(collect(&mut extractor, &frames[lost + 1..]));
            extractor.gap(|p| found.push(p.to_vec()));
            let untouched: Vec<_> = sent
                .iter()
                .enumerate()
                .filter(|(i, _)| {
                    let (first, last) = (i * 188 / DATA_OCTETS, (i * 188 + 187) / DATA_OCTETS);
                    first != lost && last != lost
                })
                .map(|(_, p)| p)
                .collect();
            let found: Vec<_> = found.iter().filter(|p| p[1..3] != [0x1F, 0xFF]).collect();
            assert_eq!(found, untouched, "frame {lost}, announced {announced}");
        }
    }
}

#[test]
fn a_damaged_packet_is_not_delivered() {
    let mut random = Random(7);
    let sent = packets(&mut random, 40);
    let mut frames = baseband_frames(&sent);
    frames[0][10 + 188 * 3 + 50] ^= 4;
    let mut extractor = PacketExtractor::new();
    let found = collect(&mut extractor, &frames);
    let kept: Vec<_> = sent[..3].iter().chain(&sent[4..]).cloned().collect();
    assert_eq!(found[..39], kept[..]);
    assert_eq!(extractor.counters().damaged_packets, 1);
}

#[test]
fn a_header_is_read_or_refused_for_a_stated_reason() {
    assert_eq!(crc8(&[]), 0);
    let good = baseband_frame(&[1; 1000], Some(24));
    assert_eq!(
        BasebandHeader::parse(&good),
        Ok(BasebandHeader {
            roll_off: 2,
            constant_coding: true,
            data_octets: 1000,
            first_packet: Some(24),
        })
    );
    let none = baseband_frame(&[1; 100], None);
    assert_eq!(BasebandHeader::parse(&none).unwrap().first_packet, None);
    let with = |at: usize, value: u8| {
        let mut frame = good.clone();
        frame[at] = value;
        frame[9] = crc8(&frame[..9]);
        frame
    };
    let mut damaged = good.clone();
    damaged[4] ^= 1;
    for (frame, error) in [
        (damaged, HeaderError::Damaged),
        (good[..9].to_vec(), HeaderError::Damaged),
        // Generic stream, several streams, synchronizer, null packets removed.
        (with(0, 0b0111_0010), HeaderError::Unsupported),
        (with(0, 0b1101_0010), HeaderError::Unsupported),
        (with(0, 0b1111_1010), HeaderError::Unsupported),
        (with(0, 0b1111_0110), HeaderError::Unsupported),
        (with(3, 0), HeaderError::Unsupported),
        (with(6, 0xB8), HeaderError::Unsupported),
        // Data longer than the frame, lengths that are not octets, a start beyond a packet.
        (with(4, 0xFF), HeaderError::Malformed),
        (with(5, 0x41), HeaderError::Malformed),
        (with(8, 0xC1), HeaderError::Malformed),
        (with(7, 0x10), HeaderError::Malformed),
    ] {
        assert_eq!(BasebandHeader::parse(&frame), Err(error));
        let mut extractor = PacketExtractor::new();
        let outcome = extractor.push(&frame, |_| unreachable!());
        assert_eq!(outcome, PushOutcome::Refused(error));
        assert_eq!(extractor.counters().refused_frames, 1);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn arbitrary_frames_never_panic(
        frames in prop::collection::vec(
            (prop::collection::vec(any::<u8>(), 0..600), any::<[u8; 4]>(), any::<bool>()), 0..12)
    ) {
        let mut extractor = PacketExtractor::new();
        for (mut frame, lengths, valid) in frames {
            if valid && frame.len() >= 10 {
                frame[..4].copy_from_slice(&[0xF2, 0, 0x05, 0xE0]);
                // Small lengths, most of them whole octets.
                frame[4..6].copy_from_slice(&[lengths[0] % 20, lengths[1] & 0xF8]);
                frame[6] = 0x47;
                frame[7..9].copy_from_slice(&[lengths[2] % 6, lengths[3] & 0xF8]);
                frame[9] = crc8(&frame[..9]);
            }
            extractor.push(&frame, |p| assert_eq!(p[0], 0x47));
        }
        extractor.gap(|p| assert_eq!(p[0], 0x47));
    }

    #[test]
    fn packets_survive_any_division_into_frames(
        sizes in prop::collection::vec(1_usize..=DATA_OCTETS, 1..20), seed in 1_u64..,
    ) {
        let total: usize = sizes.iter().sum();
        let sent = packets(&mut Random(seed), total / 188 + 1);
        let mut stream = Vec::new();
        let mut previous = 0;
        for p in &sent {
            stream.push(previous);
            stream.extend_from_slice(&p[1..]);
            previous = crc8(&p[1..]);
        }
        let mut at = 0_usize;
        let mut extractor = PacketExtractor::new();
        let mut found = Vec::new();
        for size in sizes {
            let start = at.next_multiple_of(188) - at;
            let frame = baseband_frame(&stream[at..at + size], (start < size).then_some(start));
            let outcome = extractor.push(&frame, |p| found.push(p.to_vec()));
            prop_assert!(matches!(outcome, PushOutcome::Accepted(_)));
            at += size;
        }
        extractor.gap(|p| found.push(p.to_vec()));
        prop_assert_eq!(&found[..], &sent[..total / 188]);
    }
}
