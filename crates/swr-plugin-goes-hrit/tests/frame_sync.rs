// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame synchronization stage `goes-hrit.frame_sync` (task 079): the known vectors kept in
//! the repository (`goes19-hrit-softbits-nominal/input/softbits-1340-40.s8`: goesrecv's soft
//! symbols of 40 frames, both marker polarities), the same stream inverted, the coded pattern
//! against `docs/protocols/goes-hrit.md`, the stage contract, reporting, noise, and a **synthetic**
//! end-to-end run (coded frames modulated at 3 MS/s, demodulated by the task 078 stages).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap,
    clippy::print_stdout
)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use swr_core::{PerformanceProfile, ProfileId, SelectionReason, SoftBitsUnit, Unit};
use swr_decoder::code::{ConvolutionalCode, nrzm_encode};
use swr_decoder::sync::SyncState;
use swr_dsp::demod::testing::{BpskSpec, Rng, bpsk_signal};
use swr_plugin::testing::check_stage;
use swr_plugin::{
    BuildContext, DataKind, KnownCounters, Outcome, Output, Stage, StageFactory, StageStatus,
    WellKnown, resolve,
};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::frame_sync::{FrameSyncFactory, KIND, SyncReport};
use swr_plugin_goes_hrit::protocol::{
    CONSTRAINT_LENGTH, HritSignal, POLYNOMIAL_G1, POLYNOMIAL_G2, SYMBOL_RATE, SYNC_MARKER,
    coded_sync_pattern, frame_symbols,
};

const FRAME: usize = 16_384;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None)
}

fn build(report: &Arc<SyncReport>) -> Box<dyn Stage> {
    let factory = FrameSyncFactory::new(&HritSignal::GOES_R, Arc::clone(report));
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile = profile();
    factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap()
}

fn units(symbols: &[i8], size: usize) -> Vec<Unit> {
    symbols
        .chunks(size)
        .enumerate()
        .map(|(n, piece)| {
            let mut unit = SoftBitsUnit::with_bound(16_448).unwrap();
            unit.extend(piece).unwrap();
            unit.header.sequence = n as u64;
            unit.rate = SYMBOL_RATE;
            Unit::SoftBits(unit)
        })
        .collect()
}

struct Frame {
    data: Vec<i8>,
    sync_errors: u32,
    ambiguity: Option<u8>,
    discontinuity: bool,
}

/// Runs the stage over `inputs` as the engine does; returns the frames.
fn run(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Frame> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut frames = Vec::new();
    for unit in inputs {
        let outcome = stage.process(unit, &mut output);
        assert!(
            !matches!(outcome, Outcome::DataError { .. } | Outcome::OutputFull),
            "{outcome:?}"
        );
        let drained: Vec<Unit> = output.drain().collect();
        for u in drained {
            if let Unit::Frame(f) = &u {
                frames.push(Frame {
                    data: f.data().iter().map(|&b| b.cast_signed()).collect(),
                    sync_errors: f.sync_errors,
                    ambiguity: f.ambiguity,
                    discontinuity: f.header.discontinuity,
                });
            }
            output.recycle(u);
        }
    }
    frames
}

fn slice() -> Vec<i8> {
    let path =
        root().join("tests/data/goes-hrit/goes19-hrit-softbits-nominal/input/softbits-1340-40.s8");
    std::fs::read(path)
        .unwrap()
        .into_iter()
        .map(u8::cast_signed)
        .collect()
}

#[test]
fn the_coded_pattern_is_the_one_of_the_protocol_document() {
    let (pattern, offset) = coded_sync_pattern();
    assert_eq!(offset, 12);
    assert_eq!(pattern.len(), 52);
    let document = std::fs::read_to_string(root().join("docs/protocols/goes-hrit.md")).unwrap();
    let row = document
        .lines()
        .find(|l| l.starts_with("| HRIT-SYNC-04 |"))
        .unwrap();
    let text: String = pattern.iter().map(|b| char::from(b'0' + b)).collect();
    assert!(row.contains(&format!("`{text}`")), "{text} not in the row");
    assert_eq!(frame_symbols(), FRAME);
}

#[test]
fn the_reference_frames_come_out_aligned_and_oriented_in_both_cases() {
    // goesrecv's frames 1340–1379: frame k starts at symbol 1 024 + 16 384·k of the slice.
    let input = slice();
    assert_eq!(input.len(), 1024 + 40 * FRAME + 64);
    let (pattern, offset) = coded_sync_pattern();
    let report = Arc::new(SyncReport::default());
    let mut stage = build(&report);
    let frames = run(stage.as_mut(), &units(&input, 16_448));
    assert_eq!(frames.len(), 40, "every frame, the confirming one included");
    let mut seen = [0usize; 2];
    for (k, frame) in frames.iter().enumerate() {
        let start = 1024 + k * FRAME;
        let received = &input[start..start + FRAME];
        let inverted = frame.ambiguity == Some(1);
        seen[usize::from(inverted)] += 1;
        for (got, &raw) in frame.data.iter().zip(received) {
            let expected = if inverted { raw.saturating_neg() } else { raw };
            assert_eq!(*got, expected, "frame {k}");
        }
        // The marker of every output frame is the pattern as given.
        let distance = pattern
            .iter()
            .enumerate()
            .filter(|(i, b)| (frame.data[offset + i] < 0) != (**b == 1))
            .count();
        assert_eq!(distance as u32, frame.sync_errors, "frame {k}");
        assert!(frame.sync_errors <= 12);
    }
    assert!(
        seen[0] > 0 && seen[1] > 0,
        "both polarities in the vectors: {seen:?}"
    );
    assert_eq!(stage.status(), StageStatus::Nominal);

    // The 180° case: the same symbols negated give the same frames, the ambiguity swapped.
    let negated: Vec<i8> = input.iter().map(|s| s.saturating_neg()).collect();
    let mut stage = build(&Arc::new(SyncReport::default()));
    let again = run(stage.as_mut(), &units(&negated, 4096));
    assert_eq!(again.len(), 40);
    for (a, b) in frames.iter().zip(&again) {
        assert_eq!(a.ambiguity.map(|x| 1 - x), b.ambiguity);
        assert_eq!(a.sync_errors, b.sync_errors);
        for (x, y) in a.data.iter().zip(&b.data) {
            // −128 has no positive twin: it saturates to 127.
            assert!((i16::from(*x) - i16::from(*y)).abs() <= 1);
        }
    }
}

#[test]
fn the_stage_passes_the_conformance_kit() {
    let input = slice();
    let report = Arc::new(SyncReport::default());
    let result = check_stage(&|| build(&report), &units(&input, 8192));
    assert!(result.passed(), "{result}");
    let stage = build(&report);
    let info = stage.info();
    assert_eq!(info.kind, KIND);
    assert_eq!(info.input.unwrap().kind, DataKind::SoftSymbols);
    assert_eq!(info.output.unwrap().kind, DataKind::Frames);
    assert_eq!(info.output.unwrap().attributes.unit_size, Some(FRAME));
}

#[test]
fn state_counters_and_one_event_per_change_are_reported() {
    let report = Arc::new(SyncReport::new(std::time::Duration::from_millis(10)));
    let events = report.events().subscribe(16);
    let mut stage = build(&report);
    let mut rng = Rng::new(4);
    let noise: Vec<i8> = (0..3 * FRAME)
        .map(|_| (rng.next_u64() >> 56) as i8)
        .collect();
    // Before any lock: searching, reported as lock lost.
    assert_eq!(run(stage.as_mut(), &units(&noise, 16_384)).len(), 0);
    assert_eq!(stage.status(), StageStatus::LockLost);
    assert_eq!(report.snapshot().state, Some(SyncState::Searching));
    // Locked on the vectors, lost on noise, locked again.
    let input = slice();
    let mut stream = input.clone();
    stream.extend(&noise[..]);
    stream.extend(&noise[..]);
    stream.extend(&input);
    let frames = run(stage.as_mut(), &units(&stream, 16_448));
    let mut transitions = Vec::new();
    while let Some(d) = events.try_recv() {
        transitions.push((d.event.transition.from, d.event.transition.to));
    }
    assert_eq!(
        transitions,
        [
            (SyncState::Searching, SyncState::Locked),
            (SyncState::Locked, SyncState::Lost),
            (SyncState::Lost, SyncState::Locked),
        ]
    );
    // The first frame after the re-acquisition is marked: frames are missing before it.
    let marked: Vec<usize> = frames
        .iter()
        .enumerate()
        .filter(|(_, f)| f.discontinuity)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(marked.len(), 1);
    let snapshot = report.snapshot();
    assert_eq!(snapshot.state, Some(SyncState::Locked));
    assert_eq!((snapshot.acquisitions, snapshot.losses), (2, 1));
    assert!(snapshot.last_marker_distance.unwrap() <= 12);
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(
        stage.well_known(),
        [
            WellKnown::FramesSynchronized,
            WellKnown::SyncLosses,
            WellKnown::SyncSlips,
            WellKnown::MarkersWithErrors
        ]
    );
    assert_eq!(
        known.get(WellKnown::FramesSynchronized),
        Some(snapshot.frames)
    );
    assert_eq!(known.get(WellKnown::SyncLosses), Some(1));
    assert_eq!(frames.len() as u64, snapshot.frames);
    stage.reset();
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::FramesSynchronized), Some(0));
}

#[test]
fn noise_alone_never_locks() {
    // Synthetic noise: 30 million soft symbols (32 s at the symbol rate).
    let report = Arc::new(SyncReport::default());
    let mut stage = build(&report);
    let mut rng = Rng::new(77);
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut unit = SoftBitsUnit::with_bound(16_448).unwrap();
    let mut block = vec![0i8; 16_384];
    for _ in 0..1831 {
        for s in &mut block {
            *s = (rng.next_u64() >> 56) as i8;
        }
        unit.clear();
        unit.extend(&block).unwrap();
        let u = Unit::SoftBits(unit);
        let outcome = stage.process(&u, &mut output);
        assert!(matches!(outcome, Outcome::NeedsMoreInput), "{outcome:?}");
        let Unit::SoftBits(back) = u else {
            unreachable!()
        };
        unit = back;
    }
    stage.flush(&mut output);
    let s = report.snapshot();
    assert_eq!((s.frames, s.acquisitions), (0, 0));
    assert_eq!(stage.status(), StageStatus::LockLost);
    println!("noise: {} candidates refused", s.candidates_rejected);
}

/// Bits of `frames` HRIT-like frames: the marker then random data, NRZ-M encoded and
/// convolutionally encoded as one continuous stream (synthetic), as ±1 symbols (1 → −1).
fn coded_frames(rng: &mut Rng, frames: usize) -> Vec<f32> {
    let mut bits = Vec::with_capacity(frames * 8192);
    for _ in 0..frames {
        bits.extend((0..32).map(|i| u8::from((SYNC_MARKER >> (31 - i)) & 1 == 1)));
        bits.extend((0..8160).map(|_| (rng.next_u64() >> 63) as u8));
    }
    let differential = nrzm_encode(&bits, 1);
    let code = ConvolutionalCode::new(
        CONSTRAINT_LENGTH,
        &[POLYNOMIAL_G1, POLYNOMIAL_G2],
        &[false, false],
    )
    .unwrap();
    code.encode(&differential, 0)
        .into_iter()
        .map(|b| if b == 1 { -1.0 } else { 1.0 })
        .collect()
}

#[test]
fn a_synthetic_signal_is_demodulated_and_framed() {
    // Synthetic: 24 coded frames at 3 MS/s, carrier +5 kHz, timing offset 0.3, Es/N0 6 dB
    // (about the nominal reference recording); the demodulator stages of task 078, then the
    // synchronizer.
    let mut rng = Rng::new(31);
    let symbols = coded_frames(&mut rng, 24);
    let rate = 3_000_000.0;
    let spec = BpskSpec {
        samples_per_symbol: rate / SYMBOL_RATE,
        timing_offset: 0.3,
        frequency: 5_000.0 / rate,
        amplitude: 0.05,
        es_n0_db: Some(6.0),
        ..BpskSpec::default()
    };
    let signal = bpsk_signal(&spec, &symbols, &mut rng);
    let mut chain = StageChain::new(rate, &profile(), &[]).unwrap();
    let mut soft = Vec::new();
    chain.push(&signal, false, &mut |s| soft.extend_from_slice(s));
    let report = Arc::new(SyncReport::default());
    let mut stage = build(&report);
    let frames = run(stage.as_mut(), &units(&soft, 16_000));
    // The loops settle within the first frame; every later frame is synchronized.
    assert!(frames.len() >= 22, "{} frames", frames.len());
    let s = report.snapshot();
    assert_eq!((s.acquisitions, s.losses, s.slips), (1, 0, 0), "{s:?}");
    let (pattern, offset) = coded_sync_pattern();
    for f in &frames {
        let d = pattern
            .iter()
            .enumerate()
            .filter(|(i, b)| (f.data[offset + i] < 0) != (**b == 1))
            .count();
        assert!(d <= 6, "marker distance {d}");
    }
}
