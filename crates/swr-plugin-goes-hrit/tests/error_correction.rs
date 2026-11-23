// SPDX-License-Identifier: GPL-3.0-or-later

//! The error correction stage `goes-hrit.error_correction` (task 080) on the known vectors kept in
//! the repository (`goes19-hrit-softbits-nominal`: goesrecv's soft symbols of frames 1340–1379 and
//! the 38 VCDUs goesrecv decoded from them), through the frame synchronization stage of task 079:
//! the corrected frames are bit-exact; the channel coding of the parameter set against
//! `docs/protocols/goes-hrit.md`; the stage contract; uncorrectable frames, statistics and lock.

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
use std::time::Duration;

use swr_core::{FrameUnit, PerformanceProfile, ProfileId, SelectionReason, SoftBitsUnit, Unit};
use swr_decoder::correction::ConcatenatedDecoder;
use swr_plugin::testing::check_stage;
use swr_plugin::{
    BuildContext, DataKind, KnownCounters, Outcome, Output, Stage, StageFactory, StageStatus,
    WellKnown, resolve,
};
use swr_plugin_goes_hrit::error_correction::{
    CorrectionReport, ErrorCorrectionFactory, KIND, correction_config,
};
use swr_plugin_goes_hrit::frame_sync::{FrameSyncFactory, SyncReport};
use swr_plugin_goes_hrit::protocol::{
    CVCDU_OCTETS, HritCoding, HritSignal, PN_INITIAL_STATE, PN_POLYNOMIAL, SYMBOL_RATE,
    VCDU_OCTETS, frame_symbols,
};

const SET: &str = "tests/data/goes-hrit/goes19-hrit-softbits-nominal";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None)
}

fn build_with(factory: &dyn StageFactory) -> Box<dyn Stage> {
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

fn build(report: &Arc<CorrectionReport>) -> Box<dyn Stage> {
    build_with(&ErrorCorrectionFactory::new(
        &HritSignal::GOES_R,
        &HritCoding::GOES_R,
        Arc::clone(report),
    ))
}

/// The frames of the reference slice, as the frame synchronization stage delivers them.
fn reference_frames() -> Vec<Unit> {
    let soft: Vec<i8> = std::fs::read(root().join(SET).join("input/softbits-1340-40.s8"))
        .unwrap()
        .into_iter()
        .map(u8::cast_signed)
        .collect();
    let mut sync = build_with(&FrameSyncFactory::new(
        &HritSignal::GOES_R,
        Arc::new(SyncReport::default()),
    ));
    let mut output = Output::with_capacity(sync.info().max_outputs_per_input);
    let mut frames = Vec::new();
    for piece in soft.chunks(16_448) {
        let mut unit = SoftBitsUnit::with_bound(16_448).unwrap();
        unit.extend(piece).unwrap();
        unit.rate = SYMBOL_RATE;
        sync.process(&Unit::SoftBits(unit), &mut output);
        frames.extend(output.drain());
    }
    assert_eq!(frames.len(), 40);
    frames
}

/// Runs the stage over `inputs`; returns the output frames and the outcomes.
fn run(stage: &mut dyn Stage, inputs: &[Unit]) -> (Vec<FrameUnit>, Vec<Outcome>) {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut frames = Vec::new();
    let mut outcomes = Vec::new();
    for unit in inputs {
        outcomes.push(stage.process(unit, &mut output));
        for u in output.drain().collect::<Vec<_>>() {
            if let Unit::Frame(f) = &u {
                frames.push(f.clone());
            }
            output.recycle(u);
        }
    }
    (frames, outcomes)
}

fn expected_vcdus() -> Vec<Vec<u8>> {
    std::fs::read(root().join(SET).join("expected/vcdu-1340-40.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(<[u8]>::to_vec)
        .collect()
}

/// goesrecv's per-frame statistics of frames 1340–1379: (Viterbi corrections, Reed-Solomon
/// corrections or −1).
fn goesrecv_statistics() -> Vec<(i64, i64)> {
    let text = std::fs::read_to_string(root().join(SET).join("expected/frames.csv")).unwrap();
    text.lines()
        .skip(1)
        .map(|l| {
            l.split(',')
                .map(|f| f.parse::<i64>().unwrap())
                .collect::<Vec<_>>()
        })
        .filter(|f| (1340..1380).contains(&f[0]))
        .map(|f| (f[3], f[4]))
        .collect()
}

#[test]
fn the_channel_coding_is_the_one_of_the_protocol_document() {
    let coding = HritCoding::GOES_R;
    // HRIT-RAND-02: the sequence begins FF 48 0E C0 9A.
    let pn =
        swr_decoder::randomizer::PnSequence::new(PN_POLYNOMIAL, PN_INITIAL_STATE, 1020).unwrap();
    assert_eq!(&pn.octets()[..5], &[0xFF, 0x48, 0x0E, 0xC0, 0x9A]);
    // HRIT-FRAME-01/02, HRIT-VCDU-07, HRIT-RS-02: 32-bit marker + 1020 octets, 892 after RS.
    let decoder = ConcatenatedDecoder::new(&correction_config(&coding).unwrap()).unwrap();
    assert_eq!(decoder.frame_symbols(), frame_symbols());
    assert_eq!(decoder.data_octets(), VCDU_OCTETS);
    assert_eq!(CVCDU_OCTETS - VCDU_OCTETS, 128);
    let document = std::fs::read_to_string(root().join("docs/protocols/goes-hrit.md")).unwrap();
    let row = |id: &str| {
        document
            .lines()
            .find(|l| l.starts_with(&format!("| {id} |")))
            .unwrap()
            .to_owned()
    };
    assert!(
        row("HRIT-RS-09").contains("117"),
        "the dual basis is documented"
    );
    assert!(row("HRIT-RS-09").contains("x⁸ + x⁷ + x² + x + 1"));
}

#[test]
fn the_reference_frames_are_corrected_bit_exact() {
    let report = Arc::new(CorrectionReport::new(Duration::from_millis(10)));
    let mut stage = build(&report);
    let inputs = reference_frames();
    let (frames, outcomes) = run(stage.as_mut(), &inputs);
    assert!(
        outcomes.iter().all(|o| *o == Outcome::Processed),
        "{outcomes:?}"
    );
    // Every frame passes; goesrecv decoded 38 (frames 1360 and 1361 failed its Reed-Solomon).
    assert_eq!(frames.len(), 40);
    let expected = expected_vcdus();
    assert_eq!(expected.len(), 38);
    let ours: Vec<&FrameUnit> = frames
        .iter()
        .enumerate()
        .filter(|(k, _)| *k != 20 && *k != 21)
        .map(|(_, f)| f)
        .collect();
    for (k, (got, want)) in ours.iter().zip(&expected).enumerate() {
        assert_eq!(got.data(), &want[..], "VCDU {k}");
        assert_eq!(got.corrected, Some(true));
    }
    // Frames 1360 and 1361, which goesrecv lost, fit their channel's VCDU counter sequence.
    let channel = |d: &[u8]| d[1] & 0x3F;
    let counter = |d: &[u8]| u32::from_be_bytes([0, d[2], d[3], d[4]]);
    for k in [20, 21] {
        let d = frames[k].data();
        let before = frames[..k]
            .iter()
            .rev()
            .find(|f| channel(f.data()) == channel(d))
            .unwrap();
        assert_eq!(
            counter(d),
            (counter(before.data()) + 1) % (1 << 24),
            "frame {}",
            1340 + k
        );
    }
    // Per-frame counts against goesrecv's: our Viterbi starts from the known state after the
    // marker and corrects at least as well; both find the same frames clean or nearly.
    let reference = goesrecv_statistics();
    let mut ours_rs = 0;
    let mut theirs_rs = 0;
    for (f, &(viterbi, rs)) in frames.iter().zip(&reference) {
        let rate = f64::from(f.header.quality.error_rate.unwrap());
        assert!((0.01..0.07).contains(&rate), "{rate}");
        assert!((rate * 16_320.0) < viterbi as f64 + 60.0);
        ours_rs += i64::from(f.header.quality.corrected.unwrap());
        if rs >= 0 {
            theirs_rs += rs;
        }
    }
    println!("Reed-Solomon octets corrected: ours {ours_rs}, goesrecv {theirs_rs}");
    assert!(ours_rs <= theirs_rs);
    // Statistics and lock.
    let status = report.snapshot();
    assert_eq!(status.totals.frames, 40);
    assert_eq!(status.totals.frames_valid, 40);
    assert_eq!(status.totals.frames_uncorrectable, 0);
    assert_eq!(status.locked, Some(true));
    let interval = status.last_interval.unwrap();
    assert!(interval.channel_error_rate_estimate.unwrap() > 0.01);
    assert_eq!(stage.status(), StageStatus::Nominal);
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::DecodingErrors), Some(0));
}

#[test]
fn the_stage_passes_the_conformance_kit() {
    let report = Arc::new(CorrectionReport::default());
    let result = check_stage(&|| build(&report), &reference_frames()[..6]);
    assert!(result.passed(), "{result}");
    let stage = build(&report);
    let info = stage.info();
    assert_eq!(info.kind, KIND);
    assert_eq!(info.input.unwrap().kind, DataKind::Frames);
    assert_eq!(info.input.unwrap().attributes.unit_size, Some(16_384));
    assert_eq!(info.output.unwrap().kind, DataKind::Frames);
    assert_eq!(info.output.unwrap().attributes.unit_size, Some(VCDU_OCTETS));
    assert!(stage.well_known().contains(&WellKnown::DecodingErrors));
}

#[test]
fn uncorrectable_frames_are_counted_and_never_forwarded() {
    let report = Arc::new(CorrectionReport::new(Duration::from_millis(10)));
    let mut stage = build(&report);
    assert_eq!(stage.status(), StageStatus::LockLost, "no frame yet");
    let mut inputs = reference_frames();
    // Frames 3 and 4 destroyed (noise in place of the data), frame 5 marked as following a gap.
    let mut x = 0x5EED_u64;
    for k in [3, 4] {
        let Unit::Frame(f) = &mut inputs[k] else {
            panic!()
        };
        for b in &mut f.data_mut()[64..] {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x >> 56) as u8;
        }
    }
    if let Unit::Frame(f) = &mut inputs[5] {
        f.header.discontinuity = true;
    }
    let mut output = Output::with_capacity(1);
    let mut outputs = Vec::new();
    for (k, unit) in inputs.iter().take(8).enumerate() {
        let outcome = stage.process(unit, &mut output);
        if k == 3 || k == 4 {
            assert_eq!(outcome, Outcome::DataError { count: 1 });
            assert_eq!(stage.status(), StageStatus::LockLost);
        } else {
            assert_eq!(outcome, Outcome::Processed);
            assert_eq!(stage.status(), StageStatus::Nominal);
        }
        for u in output.drain().collect::<Vec<_>>() {
            if let Unit::Frame(f) = &u {
                outputs.push((f.header.sequence, f.header.discontinuity, f.corrected));
            }
        }
    }
    assert_eq!(
        outputs.len(),
        6,
        "the two uncorrectable frames are not forwarded"
    );
    assert!(outputs.iter().all(|o| o.2 == Some(true)));
    assert_eq!(
        outputs.iter().map(|o| o.0).collect::<Vec<_>>(),
        [0, 1, 2, 3, 4, 5]
    );
    // The gap marker reaches the next output (frame 5 → output 3), and only it.
    assert_eq!(
        outputs.iter().map(|o| o.1).collect::<Vec<_>>(),
        [false, false, false, true, false, false]
    );
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::DecodingErrors), Some(2));
    assert_eq!(stage.counters().data_errors, 2);
    let status = report.snapshot();
    assert_eq!(status.totals.frames, 8);
    assert_eq!(status.totals.frames_uncorrectable, 2);
    assert_eq!(status.locked, Some(true));
    // A unit of the wrong kind or length is a data error, not a panic.
    let wrong = Unit::Frame(FrameUnit::with_bound(100).unwrap());
    assert_eq!(
        stage.process(&wrong, &mut output),
        Outcome::DataError { count: 1 }
    );
    stage.reset();
    assert_eq!(stage.status(), StageStatus::LockLost);
    assert_eq!(stage.counters().units_in, 0);
}

#[test]
fn the_interval_statistics_cover_one_interval() {
    // 20 ms of signal is one frame (16 384 symbols at 927 000/s = 17.7 ms): every frame closes an
    // interval, so the last interval holds exactly the last frame.
    let report = Arc::new(CorrectionReport::new(Duration::from_millis(20)));
    let mut stage = build(&report);
    let inputs = reference_frames();
    let _ = run(stage.as_mut(), &inputs[..3]);
    let interval = report.snapshot().last_interval.unwrap();
    assert_eq!(interval.frames, 1);
    assert_eq!(interval.frames_uncorrectable, 0);
    let rate = interval.channel_error_rate_estimate.unwrap();
    assert!(
        (rate * 16_320.0 - interval.viterbi_symbols_corrected as f64).abs() < 1e-6,
        "{rate}"
    );
}

#[test]
fn the_age_of_the_last_interval_is_known_from_its_storage() {
    let report = Arc::new(CorrectionReport::new(Duration::from_millis(20)));
    assert_eq!(report.last_interval_age(), None);
    let mut stage = build(&report);
    let _ = run(stage.as_mut(), &reference_frames()[..3]);
    let age = report.last_interval_age().unwrap();
    assert!(age < Duration::from_secs(5), "{age:?}");
    std::thread::sleep(Duration::from_millis(30));
    assert!(report.last_interval_age().unwrap() >= age + Duration::from_millis(30));
}
