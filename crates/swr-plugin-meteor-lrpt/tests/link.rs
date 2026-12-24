// SPDX-License-Identifier: GPL-3.0-or-later

//! The demodulator and the link decoder on **synthetic** streams of each mode (fixed seeds): the
//! four carrier phases, a dropped frame, the whole chain from IQ with a carrier offset, a Doppler
//! ramp, a timing offset and noise, and fuzzing of the frame path with arbitrary input and
//! splits. The reference recording is in `tests/reference_recording.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

mod common;

use common::{FRAME_OCTETS, iq, level, offset_phase, rotate, stream};
use proptest::prelude::*;
use swr_core::Cf32;
use swr_decoder::frame::FrameHeader;
use swr_dsp::demod::testing::Rng;
use swr_plugin_meteor_lrpt::demod::{DemodConfig, Demodulator};
use swr_plugin_meteor_lrpt::link::{LinkConfig, LinkDecoder, LinkMetrics, Phase};
use swr_plugin_meteor_lrpt::protocol::{LrptMode, Modulation};

const MODES: [(&str, LrptMode); 2] = [
    ("QPSK 72k", LrptMode::QPSK_72K),
    ("OQPSK 72k", LrptMode::OQPSK_72K),
];

/// Soft symbols of the coded bits at magnitude 50 with Gaussian noise of `sigma`.
fn soft(bits: &[u8], sigma: f64, seed: u64) -> Vec<i8> {
    let mut rng = Rng::new(seed);
    bits.iter()
        .map(|&b| {
            let v = 50.0 * f64::from(level(b)) + sigma * rng.gaussian();
            v.round().clamp(-127.0, 127.0) as i8
        })
        .collect()
}

/// Decodes `soft` in pieces of `piece`; returns the valid frames (data) and the metrics.
fn decode(mode: &LrptMode, soft: &[i8], piece: usize) -> (Vec<Vec<u8>>, Vec<Phase>, LinkMetrics) {
    let mut link = LinkDecoder::new(mode, &LinkConfig::default()).unwrap();
    let mut frames = Vec::new();
    let mut phases = Vec::new();
    for chunk in soft.chunks(piece) {
        link.push(chunk, &mut |f| {
            phases.push(f.phase);
            if f.result.valid {
                frames.push(f.data.to_vec());
            }
        });
    }
    (frames, phases, link.metrics())
}

#[test]
fn every_phase_of_each_mode_decodes_to_the_frames_sent() {
    for (name, mode) in MODES {
        let (sent, bits) = stream(&mode, 8, 11);
        for quarter in 0..4u8 {
            let mut s = soft(&bits, 25.0, u64::from(quarter));
            // The stream the demodulator of the mode delivers at that carrier phase.
            match mode.modulation {
                Modulation::Qpsk => rotate(&mut s, quarter),
                Modulation::Oqpsk => offset_phase(&mut s, quarter),
            }
            let (frames, phases, metrics) = decode(&mode, &s, 4097);
            // The first frame is delivered once the second marker confirms the lock. In offset
            // QPSK at 90° and 270° the re-paired stream is one soft symbol late: the last frame
            // is one symbol short at the end of the stream and is not delivered.
            let expected = if mode.modulation == Modulation::Oqpsk && quarter % 2 == 1 {
                &sent[..sent.len() - 1]
            } else {
                &sent[..]
            };
            assert_eq!(
                frames.len(),
                expected.len(),
                "{name}, {quarter}×90°: {metrics:?}"
            );
            assert_eq!(frames, expected, "{name}, {quarter}×90°");
            // With NRZ-M an inversion is also the encoder state before a marker: only the phase
            // modulo 180° is meaningful.
            let modulo = if mode.differential { 180 } else { 360 };
            assert!(
                phases
                    .iter()
                    .all(|p| p.degrees() % modulo == u16::from(quarter) * 90 % modulo),
                "{name}, {quarter}: {phases:?}"
            );
            assert_eq!(metrics.correction.frames_uncorrectable, 0);
            assert_eq!(metrics.frames_lost, 0);
            assert!(
                metrics.mean_error_rate().unwrap() > 0.0,
                "noise gives errors"
            );
        }
    }
}

#[test]
fn a_dropped_frame_is_counted_lost_and_a_damaged_one_uncorrectable() {
    let mode = LrptMode::QPSK_72K;
    let (sent, bits) = stream(&mode, 10, 5);
    let frame = 1024 * 8 * 2;
    let mut s = soft(&bits, 10.0, 1);
    // Frame 6 removed; the middle of frame 3 overwritten by noise.
    s.drain(6 * frame..7 * frame);
    let mut rng = Rng::new(9);
    for v in &mut s[3 * frame + 2000..3 * frame + 6000] {
        *v = (rng.next_u64() >> 56) as i8;
    }
    let (frames, _, metrics) = decode(&mode, &s, 1 << 20);
    assert_eq!(metrics.correction.frames_uncorrectable, 1, "{metrics:?}");
    assert_eq!(
        metrics.frames_lost, 2,
        "frame 3 (uncorrectable) and frame 6 (dropped)"
    );
    let expected: Vec<Vec<u8>> = sent
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != 3 && *k != 6)
        .map(|(_, f)| f.clone())
        .collect();
    assert_eq!(frames, expected);
}

#[test]
fn the_chain_decodes_a_synthetic_pass_signal_of_each_mode() {
    // 24 frames (2.7 s); offset 1.5 kHz falling by 300 Hz/s (ten times the largest Doppler rate
    // of a pass, LRPT-RX-05); Es/N0 8 dB per component.
    for (name, mode) in MODES {
        let (sent, bits) = stream(&mode, 24, 21);
        let x = iq(&mode, &bits, 1_500.0, -300.0, 8.0);
        let mut demod = Demodulator::new(&mode, &DemodConfig::new(180_000.0)).unwrap();
        let mut link = LinkDecoder::new(&mode, &LinkConfig::default()).unwrap();
        let mut out = vec![0i8; demod.max_outputs(10_000)];
        let mut received = Vec::new();
        for chunk in x.chunks(10_000) {
            let n = demod.process(chunk, &mut out).unwrap();
            link.push(&out[..n], &mut |f| {
                if f.result.valid {
                    received.push(f.data.to_vec());
                }
            });
        }
        let e = demod.estimates();
        let m = link.metrics();
        assert!(e.carrier_locked && e.timing_locked, "{name}: {e:?}");
        // Measured offset at the end: 1500 − 300 × 2.7 ≈ 690 Hz.
        let offset = e.carrier_offset_hz.unwrap();
        assert!((offset - 690.0).abs() < 60.0, "{name}: {offset} Hz");
        // Acquisition takes the first frames; every frame after it is valid and intact.
        assert!(
            received.len() >= 18,
            "{name}: {} valid, {m:?}",
            received.len()
        );
        assert_eq!(m.correction.frames_uncorrectable, 0, "{name}: {m:?}");
        let first = FrameHeader::parse(&received[0]).unwrap().counter;
        let start = sent
            .iter()
            .position(|f| FrameHeader::parse(f).unwrap().counter == first)
            .unwrap();
        assert_eq!(received, sent[start..start + received.len()], "{name}");
        assert!(received.iter().all(|f| f.len() == FRAME_OCTETS));
    }
}

#[test]
fn the_demodulator_output_does_not_depend_on_the_block_split() {
    let mode = LrptMode::OQPSK_72K;
    let (_, bits) = stream(&mode, 2, 4);
    let x = iq(&mode, &bits, 700.0, 0.0, 10.0);
    let run = |piece: usize| {
        let mut demod = Demodulator::new(&mode, &DemodConfig::new(180_000.0)).unwrap();
        let mut out = vec![0i8; demod.max_outputs(piece)];
        let mut all = Vec::new();
        for chunk in x.chunks(piece) {
            let n = demod.process(chunk, &mut out).unwrap();
            all.extend_from_slice(&out[..n]);
        }
        all
    };
    let whole = run(x.len());
    assert!(!whole.is_empty());
    assert_eq!(run(1000), whole);
    assert_eq!(run(4093), whole);
}

#[test]
fn invalid_configurations_are_refused() {
    let mode = LrptMode::QPSK_72K;
    let bad = |c: DemodConfig| Demodulator::new(&mode, &c).is_err();
    assert!(bad(DemodConfig {
        samples_per_symbol: 3,
        ..DemodConfig::new(180_000.0)
    }));
    assert!(bad(DemodConfig::new(180_000.5)));
    assert!(bad(DemodConfig {
        max_block: 0,
        ..DemodConfig::new(180_000.0)
    }));
    assert!(bad(DemodConfig {
        max_offset_hz: 1e9,
        ..DemodConfig::new(180_000.0)
    }));
    let e = LinkDecoder::new(
        &mode,
        &LinkConfig {
            confirm: 0,
            ..LinkConfig::default()
        },
    )
    .unwrap_err();
    assert_eq!(e.code(), "meteor_lrpt.invalid_configuration");
    let mut demod = Demodulator::new(&mode, &DemodConfig::new(180_000.0)).unwrap();
    assert!(
        demod
            .process(&[Cf32::default(); 100], &mut [0i8; 1])
            .is_err()
    );
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Fuzzing of the frame path: arbitrary soft symbols (−128 included), alone or mixed into a
    /// valid stream, in arbitrary splits: nothing panics, and the frames are those of the
    /// unsplit input.
    #[test]
    fn arbitrary_input_in_any_split_never_panics_and_gives_the_same_frames(
        noise in proptest::collection::vec(any::<i8>(), 0..40_000),
        splits in proptest::collection::vec(1usize..9_000, 1..12),
        quarter in 0u8..4,
    ) {
        let mode = LrptMode::QPSK_72K;
        let (_, bits) = stream(&mode, 3, 8);
        let mut s = noise.clone();
        let mut valid = soft(&bits, 20.0, 2);
        rotate(&mut valid, quarter);
        s.extend_from_slice(&valid);
        s.extend_from_slice(&noise);
        let (whole, _, m) = decode(&mode, &s, s.len().max(1));
        let mut link = LinkDecoder::new(&mode, &LinkConfig::default()).unwrap();
        let mut frames = Vec::new();
        let mut at = 0;
        for size in splits.iter().cycle() {
            if at >= s.len() {
                break;
            }
            let end = (at + size).min(s.len());
            link.push(&s[at..end], &mut |f| {
                if f.result.valid {
                    frames.push(f.data.to_vec());
                }
            });
            at = end;
        }
        prop_assert_eq!(frames, whole);
        prop_assert_eq!(link.metrics(), m);
    }
}

#[test]
fn the_constellation_is_copied_only_on_request_is_bounded_and_does_not_change_the_output() {
    use std::sync::Arc;
    use swr_core::{SNAPSHOT_CAPACITY, SymbolSnapshot};
    let mode = LrptMode::OQPSK_72K;
    let (_, bits) = stream(&mode, 6, 4);
    let x = iq(&mode, &bits, 700.0, 0.0, 12.0);
    let run = |snapshot: Option<Arc<SymbolSnapshot>>| {
        let mut demod = Demodulator::new(&mode, &DemodConfig::new(180_000.0)).unwrap();
        if let Some(snapshot) = snapshot {
            demod.set_constellation(snapshot);
        }
        let mut out = vec![0i8; demod.max_outputs(10_000)];
        let mut all = Vec::new();
        for chunk in x.chunks(10_000) {
            let n = demod.process(chunk, &mut out).unwrap();
            all.extend_from_slice(&out[..n]);
        }
        all
    };
    let plain = run(None);

    // Nobody asked: nothing is copied.
    let snapshot = Arc::new(SymbolSnapshot::with_interval(std::time::Duration::ZERO));
    assert_eq!(run(Some(Arc::clone(&snapshot))), plain);
    let mut points = Vec::new();
    assert!(!snapshot.take(&mut points), "no request, no copy");

    // Asked: one frame of at most the capacity, and the soft symbols are the same.
    snapshot.request();
    assert_eq!(run(Some(Arc::clone(&snapshot))), plain);
    assert!(snapshot.take(&mut points));
    assert!(
        (64..=SNAPSHOT_CAPACITY).contains(&points.len()),
        "{}",
        points.len()
    );
}
