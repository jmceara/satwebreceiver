// SPDX-License-Identifier: GPL-3.0-or-later

//! The receiver on synthetic carriers: every signal here comes from [`super::testing`].

#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use super::testing::{Channel, frame_symbols};
use super::*;
use crate::demod::testing::{Rng, erfc};

const SYMBOL_RATE: f64 = 1_000_000.0;

fn header(code: (u8, bool, bool)) -> Header {
    Header {
        modcod: code.0,
        short_frames: code.1,
        pilots: code.2,
    }
}

const SERVICE: (u8, bool, bool) = (5, false, true);

fn receiver(channel: &Channel) -> Receiver {
    Receiver::new(ReceiverConfig {
        sample_rate: SYMBOL_RATE * channel.samples_per_symbol,
        symbol_rate: SYMBOL_RATE,
        roll_off: channel.roll_off,
        max_offset_hz: 0.35 * SYMBOL_RATE,
    })
    .unwrap()
}

/// The bits of `count` frames, and the symbols of them all, in the middle of one more to each side.
fn signal(mode: (u8, bool, bool), count: usize, seed: u64) -> (Vec<Vec<u8>>, Vec<Complex32>) {
    let mut random = Rng::new(seed);
    let bits: Vec<Vec<u8>> = (0..count)
        .map(|_| {
            (0..SOFT_BITS)
                .map(|_| (random.next_u64() >> 63) as u8)
                .collect()
        })
        .collect();
    let mut symbols: Vec<Complex32> = bits
        .iter()
        .flat_map(|b| frame_symbols(header(mode), b))
        .collect();
    symbols.extend(&frame_symbols(header(mode), &[])[..2000]);
    (bits, symbols)
}

/// A frame received: the index of the frame sent, its wrong bits, and what came with it.
#[derive(Debug, PartialEq)]
struct Received {
    index: usize,
    wrong: usize,
    after_gap: bool,
    es_n0_db: f32,
}

fn identify(frame: &SoftFrame<'_>, sent: &[Vec<u8>]) -> Received {
    let (index, wrong) = sent
        .iter()
        .map(|bits| {
            bits.iter()
                .zip(frame.soft)
                .filter(|(b, s)| (**b == 1) != (**s < 0))
                .count()
        })
        .enumerate()
        .min_by_key(|(_, wrong)| *wrong)
        .unwrap();
    Received {
        index,
        wrong,
        after_gap: frame.after_gap,
        es_n0_db: frame.es_n0_db,
    }
}

fn receive(receiver: &mut Receiver, samples: &[Cf32], sent: &[Vec<u8>]) -> Vec<Received> {
    let mut found = Vec::new();
    receiver.process(samples, |f| found.push(identify(&f, sent)));
    found
}

/// Bits wrong in a frame of an ideal receiver.
fn expected_errors(es_n0_db: f64) -> f64 {
    0.5 * erfc((10_f64.powf(es_n0_db / 10.0) / 2.0).sqrt()) * SOFT_BITS as f64
}

/// All frames after the settling arrive in order, with at most the errors of an ideal receiver
/// at a level `loss` dB lower.
fn check(channel: &Channel, loss: f64) -> ReceiverStatus {
    let (sent, symbols) = signal(SERVICE, 24, channel.seed);
    let samples = channel.samples(&symbols);
    let mut receiver = receiver(channel);
    let found = receive(&mut receiver, &samples, &sent);
    // The coarse estimate takes under two frames, the settling fourteen.
    assert!(found.len() >= 5, "{channel:?}: {} frames", found.len());
    let level = channel.es_n0_db.unwrap_or(60.0);
    let most = expected_errors(level - loss) * 1.05;
    for (i, frame) in found.iter().enumerate() {
        assert_eq!(frame.index, found[0].index + i, "{channel:?}");
        assert_eq!(frame.after_gap, i == 0);
        assert!(
            (frame.wrong as f64) <= most,
            "{channel:?}: {frame:?}, at most {most}"
        );
        if channel.es_n0_db.is_some() {
            assert!((f64::from(frame.es_n0_db) - level).abs() < 0.7, "{frame:?}");
        }
    }
    assert_eq!(found.last().unwrap().index, 23);
    let status = receiver.status();
    assert_eq!(status.state, ReceiverState::Locked);
    assert_eq!(status.header, Some(header(SERVICE)));
    assert_eq!(status.inverted, channel.inverted);
    assert_eq!((status.missed_headers, status.losses), (0, 0));
    let offset = channel.offset + channel.drift * symbols.len() as f64;
    let offset = offset * SYMBOL_RATE * if channel.inverted { -1.0 } else { 1.0 };
    assert!(
        (status.carrier_offset_hz.unwrap() - offset).abs() < 60.0,
        "{status:?}"
    );
    assert!(
        (status.rate_deviation - channel.clock_error).abs() < 5e-5,
        "{status:?}"
    );
    status
}

#[test]
fn a_clean_carrier_gives_every_bit() {
    check(&Channel::default(), 0.0);
}

#[test]
fn near_the_threshold_the_loss_is_small() {
    check(
        &Channel {
            es_n0_db: Some(2.5),
            offset: 0.0123,
            phase: 1.0,
            delay: 0.4,
            clock_error: 2e-5,
            phase_noise: 0.002,
            ..Channel::default()
        },
        0.25,
    );
}

#[test]
fn carrier_offsets_inversion_and_rates_are_followed() {
    for (offset, inverted, samples_per_symbol, clock_error) in [
        (0.3, false, 2.32, -1e-4),
        (-0.3, true, 2.32, 1e-4),
        (0.05, true, 3.867, 0.0),
    ] {
        check(
            &Channel {
                es_n0_db: Some(4.0),
                offset,
                inverted,
                samples_per_symbol,
                clock_error,
                delay: 0.7,
                seed: 5,
                ..Channel::default()
            },
            0.3,
        );
    }
}

#[test]
fn a_drifting_carrier_with_phase_noise_is_followed() {
    check(
        &Channel {
            es_n0_db: Some(3.0),
            // 1 kHz per second at 2.6 million symbols per second, thirty times what a converter
            // does as it warms up.
            drift: 1.5e-10,
            phase_noise: 0.004,
            seed: 6,
            ..Channel::default()
        },
        0.4,
    );
}

#[test]
fn the_result_does_not_depend_on_the_division_of_the_samples() {
    let channel = Channel {
        es_n0_db: Some(5.0),
        offset: -0.02,
        ..Channel::default()
    };
    let (sent, symbols) = signal(SERVICE, 18, 8);
    let samples = channel.samples(&symbols);
    let whole = receive(&mut receiver(&channel), &samples, &sent);
    assert!(!whole.is_empty());
    let mut divided = receiver(&channel);
    let mut random = Rng::new(9);
    let (mut found, mut at) = (Vec::new(), 0);
    while at < samples.len() {
        let size = (random.next_u64() % 5000) as usize;
        let end = (at + size).min(samples.len());
        found.extend(receive(&mut divided, &samples[at..end], &sent));
        at = end;
    }
    assert_eq!(found, whole);
}

#[test]
fn frames_come_back_after_an_interruption_and_are_marked() {
    let channel = Channel {
        es_n0_db: Some(6.0),
        ..Channel::default()
    };
    let (sent, symbols) = signal(SERVICE, 50, 10);
    let mut samples = channel.samples(&symbols);
    // The 20th to the 29th frame are replaced by noise.
    let frame = (33_282.0 * channel.samples_per_symbol) as usize;
    let mut random = Rng::new(11);
    for sample in &mut samples[19 * frame..29 * frame] {
        *sample = Cf32::new(
            0.05 * random.gaussian() as f32,
            0.05 * random.gaussian() as f32,
        );
    }
    let mut receiver = receiver(&channel);
    let found = receive(&mut receiver, &samples, &sent);
    let marks: Vec<_> = found
        .iter()
        .filter(|f| f.after_gap)
        .map(|f| f.index)
        .collect();
    assert_eq!(marks.len(), 2, "{found:?}");
    assert!(
        marks[1] > 28 && found.last().unwrap().index == 49,
        "{found:?}"
    );
    assert!(
        found
            .iter()
            .all(|f| f.wrong < 3000 || (18..30).contains(&f.index))
    );
    assert_eq!(receiver.status().losses, 1);
    // An announced break forgets the signal without waiting for missing headers.
    receiver.discontinuity();
    assert_eq!(receiver.status().state, ReceiverState::Searching);
    assert_eq!(receiver.status().losses, 2);
}

#[test]
fn noise_alone_gives_no_frame() {
    let mut random = Rng::new(12);
    let samples: Vec<Cf32> = (0..1_500_000)
        .map(|_| Cf32::new(random.gaussian() as f32, random.gaussian() as f32))
        .collect();
    let mut receiver = receiver(&Channel::default());
    receiver.process(&samples, |f| unreachable!("{:?}", f.header));
    let status = receiver.status();
    assert_eq!(
        (status.losses, status.carrier_offset_hz.is_some()),
        (0, false)
    );
}

#[test]
fn modes_without_soft_bits_are_followed_and_named() {
    for (mode, name) in [
        ((5, false, false), "QPSK 3/5, normal frames, no pilots"),
        ((5, true, true), "QPSK 3/5, short frames, pilots"),
        ((13, false, true), "8PSK 2/3, normal frames, pilots"),
        ((0, false, false), "dummy frames"),
    ] {
        let (_, symbols) = signal(mode, 8, 13);
        let channel = Channel {
            es_n0_db: Some(8.0),
            ..Channel::default()
        };
        // Twice, so that short frames too outlast the coarse estimate.
        let symbols = [&symbols[..symbols.len() - 2000]; 3].concat();
        let mut receiver = receiver(&channel);
        receiver.process(&channel.samples(&symbols), |_| unreachable!());
        let status = receiver.status();
        assert_eq!(status.state, ReceiverState::Unsupported, "{name}");
        assert_eq!(status.header.unwrap().to_string(), name);
        assert!(
            status.frames > 5 && status.missed_headers == 0,
            "{status:?}"
        );
    }
}

#[test]
fn other_qpsk_codes_give_soft_bits_too() {
    let channel = Channel::default();
    let (sent, symbols) = signal((7, false, true), 18, 14);
    let mut found = 0;
    receiver(&channel).process(&channel.samples(&symbols), |f| {
        assert_eq!(f.header.to_string(), "QPSK 3/4, normal frames, pilots");
        assert_eq!(identify(&f, &sent).wrong, 0);
        found += 1;
    });
    assert!(found > 0);
}

#[test]
fn parameters_out_of_range_are_refused() {
    let good = ReceiverConfig {
        sample_rate: 6e6,
        symbol_rate: 2_586_148.0,
        roll_off: 0.2,
        max_offset_hz: 1e6,
    };
    assert!(Receiver::new(good).is_ok());
    for (config, name) in [
        (
            ReceiverConfig {
                symbol_rate: 0.0,
                ..good
            },
            "symbol_rate",
        ),
        (
            ReceiverConfig {
                symbol_rate: f64::NAN,
                ..good
            },
            "symbol_rate",
        ),
        (
            ReceiverConfig {
                sample_rate: 5e6,
                ..good
            },
            "sample_rate",
        ),
        (
            ReceiverConfig {
                sample_rate: 3e7,
                ..good
            },
            "sample_rate",
        ),
        (
            ReceiverConfig {
                roll_off: 0.0,
                ..good
            },
            "roll_off",
        ),
        (
            ReceiverConfig {
                max_offset_hz: 1.5e6,
                ..good
            },
            "max_offset_hz",
        ),
        (
            ReceiverConfig {
                max_offset_hz: -1.0,
                ..good
            },
            "max_offset_hz",
        ),
    ] {
        let error = Receiver::new(config).unwrap_err();
        assert!(error.to_string().contains(name), "{error}");
    }
}
