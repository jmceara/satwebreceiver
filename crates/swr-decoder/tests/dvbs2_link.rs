// SPDX-License-Identifier: GPL-3.0-or-later

//! The DVB-S2 receiver of `swr-dsp` and the decoder of this crate together (task 372): transport
//! stream packets to samples of a carrier with the defects of a reception, and back. Everything is
//! synthetic; the transmitter side is the project's own reading of the standard.

#![allow(clippy::unwrap_used, clippy::cast_possible_truncation)]

use swr_core::Cf32;
use swr_decoder::dvbs2::testing::{baseband_frames, encode};
use swr_decoder::dvbs2::{DEFAULT_ITERATIONS, FecDecoder, PacketExtractor, PushOutcome};
use swr_dsp::demod::testing::Rng;
use swr_dsp::dvbs2::testing::{Channel, frame_symbols};
use swr_dsp::dvbs2::{Header, Receiver, ReceiverConfig, ReceiverStatus};

const HEADER: Header = Header {
    modcod: 5,
    short_frames: false,
    pilots: true,
};
const SYMBOL_RATE: f64 = 2_586_148.0;
const SAMPLE_RATE: f64 = 6_000_000.0;

fn packets(count: usize) -> Vec<Vec<u8>> {
    let mut random = Rng::new(17);
    (0..count)
        .map(|n| {
            let mut packet: Vec<u8> = (0..188).map(|_| (random.next_u64() >> 56) as u8).collect();
            packet[0] = 0x47;
            packet[1..5].copy_from_slice(&u32::try_from(n).unwrap().to_be_bytes());
            packet
        })
        .collect()
}

fn samples(channel: &Channel, sent: &[Vec<u8>]) -> Vec<Cf32> {
    let mut symbols = Vec::new();
    for frame in baseband_frames(sent) {
        symbols.extend(frame_symbols(HEADER, &encode(&frame)));
    }
    symbols.extend(&frame_symbols(HEADER, &[])[..500]);
    channel.samples(&symbols)
}

struct Result {
    packets: Vec<Vec<u8>>,
    invalid_frames: u32,
    status: ReceiverStatus,
}

fn receive(channel: &Channel, samples: &[Cf32]) -> Result {
    let mut receiver = Receiver::new(ReceiverConfig {
        sample_rate: SAMPLE_RATE,
        symbol_rate: SYMBOL_RATE,
        roll_off: channel.roll_off,
        max_offset_hz: 1_000_000.0,
    })
    .unwrap();
    let mut decoder = FecDecoder::new(HEADER.modcod, false, DEFAULT_ITERATIONS).unwrap();
    let mut extractor = PacketExtractor::new();
    let (mut found, mut invalid_frames) = (Vec::new(), 0);
    receiver.process(samples, |frame| {
        if frame.after_gap {
            extractor.gap(|p| found.push(p.to_vec()));
        }
        if decoder.decode(frame.soft).unwrap().valid {
            let outcome = extractor.push(decoder.frame(), |p| found.push(p.to_vec()));
            assert!(matches!(outcome, PushOutcome::Accepted(h) if h.roll_off == 2));
        } else {
            invalid_frames += 1;
            extractor.gap(|p| found.push(p.to_vec()));
        }
    });
    extractor.gap(|p| found.push(p.to_vec()));
    Result {
        packets: found,
        invalid_frames,
        status: receiver.status(),
    }
}

#[test]
fn packets_survive_a_noisy_inverted_carrier_bit_exact() {
    // 0.6 dB above the threshold of the standard, with the errors of a converter and of clocks.
    let channel = Channel {
        samples_per_symbol: SAMPLE_RATE / SYMBOL_RATE,
        es_n0_db: Some(2.83),
        offset: 0.09,
        phase: 2.0,
        phase_noise: 0.003,
        delay: 0.3,
        clock_error: 3e-5,
        inverted: true,
        ..Channel::default()
    };
    let sent = packets(24 * 4826 / 188);
    let result = receive(&channel, &samples(&channel, &sent));
    assert_eq!(result.invalid_frames, 0, "{:?}", result.status);
    assert!(result.status.inverted);
    // Everything from the first frame decoded to the last packet, nothing missing or changed.
    let data: Vec<_> = result
        .packets
        .iter()
        .filter(|p| p[1..3] != [0x1F, 0xFF])
        .collect();
    assert!(data.len() > 150, "{} packets", data.len());
    let first = sent.iter().position(|p| p == data[0]).unwrap();
    assert!(sent[first..].iter().eq(data));
}

#[test]
fn well_below_the_threshold_nothing_wrong_is_delivered() {
    let channel = Channel {
        samples_per_symbol: SAMPLE_RATE / SYMBOL_RATE,
        es_n0_db: Some(1.2),
        ..Channel::default()
    };
    let sent = packets(20 * 4826 / 188);
    let result = receive(&channel, &samples(&channel, &sent));
    assert!(result.packets.is_empty());
}
