// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT error correction (task 080) on the reference data of task 077
//! (`tests/data/goes-hrit/README.md`):
//!
//! - goesrecv's soft bits of the whole nominal recording through the synchronizer and the
//!   concatenated decoder: every VCDU goesrecv decoded comes out bit-exact, in order, and at least
//!   the manifest's count of frames passes Reed-Solomon;
//! - each IQ recording through the IQ file source, the demodulator stages of task 078, the stage
//!   `goes-hrit.frame_sync` (079) and the stage `goes-hrit.error_correction` (080): the corrected
//!   frames of the nominal recording are goesrecv's VCDUs; frames on the marginal recording; none on
//!   noise; the matched filter's roll-off 0.3 and 0.5 compared by decoded frames and channel error
//!   rate estimate (divergence D1 of `docs/protocols/goes-hrit.md`).
//!
//! External data only (ignored by default; "Not executed" when a file is absent):
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_error_correction -- --ignored --nocapture --test-threads 1
//! ```

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use common::reference_sets::{self, external_input, root};
use swr_core::{Cf32, PerformanceProfile, ProfileId, SelectionReason, SoftBitsUnit, Unit};
use swr_decoder::correction::ConcatenatedDecoder;
use swr_decoder::sync::{FrameSync, SyncOutput, write_frame};
use swr_plugin::{BuildContext, Output, ParameterValue, Stage, StageFactory, StageStatus, resolve};
use swr_plugin_goes_hrit::demod::DemodStage;
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::error_correction::{
    CorrectionReport, CorrectionStatus, ErrorCorrectionFactory, correction_config,
};
use swr_plugin_goes_hrit::frame_sync::{FrameSyncFactory, SyncReport, default_sync_config};
use swr_plugin_goes_hrit::protocol::{
    HritCoding, HritSignal, ROLL_OFF, ROLL_OFF_IMPLEMENTATIONS, SYMBOL_RATE, VCDU_OCTETS,
};

const SOFT: &str = "goes19-hrit-softbits-nominal";

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, None)
}

/// The 3 371 VCDUs goesrecv decoded from the nominal recording.
fn goesrecv_vcdus() -> Vec<Vec<u8>> {
    std::fs::read(root().join("goes19-hrit-vcdu-nominal/input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(<[u8]>::to_vec)
        .collect()
}

/// goesrecv's per-frame statistics: (offset, Viterbi corrections, Reed-Solomon corrections or −1).
fn goesrecv_frames() -> Vec<(u64, i64, i64)> {
    let text = std::fs::read_to_string(root().join(SOFT).join("expected/frames.csv")).unwrap();
    text.lines()
        .skip(1)
        .map(|l| {
            l.split(',')
                .map(|f| f.parse::<i64>().unwrap())
                .collect::<Vec<_>>()
        })
        .map(|f| (f[1] as u64, f[3], f[4]))
        .collect()
}

/// Checks that `ours` contains `theirs` in order (a frame goesrecv lost may be in `ours`);
/// returns the VCDUs of `ours` that goesrecv does not have.
fn contains_in_order(ours: &[Vec<u8>], theirs: &[Vec<u8>]) -> usize {
    let mut j = 0;
    let mut extra = 0;
    for v in ours {
        if j < theirs.len() && *v == theirs[j] {
            j += 1;
        } else {
            extra += 1;
        }
    }
    assert_eq!(j, theirs.len(), "goesrecv VCDU {j} not found in order");
    extra
}

#[test]
#[ignore = "external-data: goes19-hrit-softbits-nominal, goes19-hrit-vcdu-nominal"]
fn ext_goesrecv_soft_bits_give_every_goesrecv_vcdu_bit_exact() {
    let soft: Vec<i8> = std::fs::read(external_input(SOFT, "softbits.s8"))
        .unwrap()
        .into_iter()
        .map(u8::cast_signed)
        .collect();
    let mut sync = FrameSync::new(&default_sync_config().unwrap()).unwrap();
    let mut decoder =
        ConcatenatedDecoder::new(&correction_config(&HritCoding::GOES_R).unwrap()).unwrap();
    let mut frame = vec![0u8; decoder.frame_symbols()];
    let mut symbols = vec![0i8; decoder.frame_symbols()];
    let mut vcdus = Vec::new();
    let mut per_frame: BTreeMap<u64, (u32, Option<u32>)> = BTreeMap::new();
    let mut decode_time = Duration::ZERO;
    for block in soft.chunks(16_384) {
        sync.push(block, &mut |o| {
            if let SyncOutput::Frame(info, f) = o {
                write_frame(f, info.ambiguity, &mut frame);
                for (s, &b) in symbols.iter_mut().zip(&frame) {
                    *s = b.cast_signed();
                }
                let start = Instant::now();
                let r = decoder.decode(&symbols).unwrap();
                decode_time += start.elapsed();
                per_frame.insert(
                    info.start,
                    (r.viterbi_corrected, r.valid.then_some(r.rs_corrected)),
                );
                if r.valid {
                    vcdus.push(decoder.data().to_vec());
                }
            }
        });
    }
    let c = decoder.counters();
    let theirs = goesrecv_vcdus();
    let extra = contains_in_order(&vcdus, &theirs);
    // Per-frame comparison with goesrecv's statistics.
    let reference = goesrecv_frames();
    let (mut both, mut only_ours, mut only_theirs, mut rs_ours, mut rs_theirs) = (0, 0, 0, 0, 0);
    let (mut viterbi_ours, mut viterbi_theirs) = (0u64, 0i64);
    for &(offset, viterbi, rs) in &reference {
        let Some(&(v, ours)) = per_frame.get(&offset) else {
            continue;
        };
        viterbi_ours += u64::from(v);
        viterbi_theirs += viterbi;
        match (ours, rs >= 0) {
            (Some(o), true) => {
                both += 1;
                rs_ours += i64::from(o);
                rs_theirs += rs;
            }
            (Some(_), false) => only_ours += 1,
            (None, true) => only_theirs += 1,
            (None, false) => {}
        }
    }
    let seconds = soft.len() as f64 / SYMBOL_RATE;
    println!(
        "soft bits: {} frames, {} valid ({} not in goesrecv's output), {} uncorrectable; {c:?}",
        c.frames, c.frames_valid, extra, c.frames_uncorrectable
    );
    println!(
        "per frame vs goesrecv: both valid {both}, only ours {only_ours}, only goesrecv {only_theirs}; \
         RS octets on frames both decoded: ours {rs_ours}, goesrecv {rs_theirs}; Viterbi corrections ours {viterbi_ours}, goesrecv {viterbi_theirs}"
    );
    println!(
        "channel symbol error rate estimate {:.3} %; decoding {:.2} s for {seconds:.1} s of signal ({:.1}× real time)",
        100.0 * c.viterbi_corrected as f64 / c.channel_symbols as f64,
        decode_time.as_secs_f64(),
        seconds / decode_time.as_secs_f64()
    );
    // Manifest bound: at least 3 337 frames pass Reed-Solomon (goesrecv: 3 371).
    assert!(c.frames_valid >= 3_337, "{}", c.frames_valid);
    assert_eq!(only_theirs, 0, "a frame goesrecv decoded failed here");
    assert!(rs_ours <= rs_theirs);
}

struct Decoded {
    vcdus: Vec<Vec<u8>>,
    status: CorrectionStatus,
    stage_status: StageStatus,
    seconds: f64,
}

fn build(factory: &dyn StageFactory, profile: &PerformanceProfile) -> Box<dyn Stage> {
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    factory
        .build(
            &parameters,
            &BuildContext {
                profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap()
}

/// The IQ recording `id` through the demodulator (matched filter roll-off `roll_off`), frame
/// synchronization and error correction.
fn decode(id: &str, roll_off: f64) -> Decoded {
    let m = reference_sets::manifest(&root().join(id));
    let rate = m["signal"]["sample_rate"].as_f64().unwrap();
    let profile = profile();
    let mut chain = StageChain::new(
        rate,
        &profile,
        &[(
            DemodStage::MatchedFilter,
            "roll_off",
            ParameterValue::Float(roll_off),
        )],
    )
    .unwrap();
    let mut sync = build(
        &FrameSyncFactory::new(&HritSignal::GOES_R, Arc::new(SyncReport::default())),
        &profile,
    );
    let report = Arc::new(CorrectionReport::default());
    let mut correction = build(
        &ErrorCorrectionFactory::new(
            &HritSignal::GOES_R,
            &HritCoding::GOES_R,
            Arc::clone(&report),
        ),
        &profile,
    );
    let mut frames = Output::with_capacity(sync.info().max_outputs_per_input);
    let mut corrected = Output::with_capacity(1);
    let mut input = Some(Unit::SoftBits(SoftBitsUnit::with_bound(1 << 17).unwrap()));
    let mut work = vec![Cf32::default(); 1 << 16];
    let mut vcdus = Vec::new();
    let mut first = true;
    let mut samples = 0usize;
    reference_sets::stream_recording(id, &mut |block, discontinuity| {
        samples += block.len();
        let work = &mut work[..block.len()];
        swr_dsp::cs16_to_cf32(block, work).unwrap();
        let mut symbols = Vec::new();
        chain.push(work, discontinuity && !first, &mut |s| {
            symbols.extend_from_slice(s);
        });
        first = false;
        for piece in symbols.chunks(16_384) {
            let Some(Unit::SoftBits(mut unit)) = input.take() else {
                unreachable!()
            };
            unit.clear();
            unit.extend(piece).unwrap();
            let u = Unit::SoftBits(unit);
            sync.process(&u, &mut frames);
            for f in frames.drain().collect::<Vec<_>>() {
                correction.process(&f, &mut corrected);
                for v in corrected.drain().collect::<Vec<_>>() {
                    if let Unit::Frame(vcdu) = &v {
                        vcdus.push(vcdu.data().to_vec());
                    }
                }
                frames.recycle(f);
            }
            input = Some(u);
        }
    });
    correction.flush(&mut corrected);
    Decoded {
        vcdus,
        status: report.snapshot(),
        stage_status: correction.status(),
        seconds: samples as f64 / rate,
    }
}

fn print(id: &str, roll_off: f64, d: &Decoded) {
    let t = d.status.totals;
    println!(
        "{id} (roll-off {roll_off}): {:.1} s, {} frames, {} valid, {} uncorrectable, RS octets {}, \
         channel symbol error rate estimate {:.3} %, stage {:?}",
        d.seconds,
        t.frames,
        t.frames_valid,
        t.frames_uncorrectable,
        t.rs_corrected,
        if t.channel_symbols == 0 {
            0.0
        } else {
            100.0 * t.viterbi_corrected as f64 / t.channel_symbols as f64
        },
        d.stage_status
    );
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal, goes19-hrit-vcdu-nominal"]
fn ext_nominal_recording_gives_goesrecv_vcdus_with_both_roll_offs() {
    let id = "goes19-hrit-iq-nominal";
    let theirs = goesrecv_vcdus();
    let mut results = Vec::new();
    for roll_off in [ROLL_OFF, ROLL_OFF_IMPLEMENTATIONS] {
        let d = decode(id, roll_off);
        print(id, roll_off, &d);
        let t = d.status.totals;
        // goesrecv decoded 3 371 of the 3 394 frames it found; measured here: 3 394 (2026-11-13).
        assert!(t.frames_valid >= 3_380, "{}", t.frames_valid);
        let extra = contains_in_order(&d.vcdus, &theirs);
        println!("  {extra} valid frames goesrecv lost");
        assert_eq!(d.status.locked, Some(true));
        results.push(t);
    }
    // D1: the official roll-off gives no more channel errors than the implementations' one.
    let rate = |t: &swr_decoder::correction::CorrectionCounters| {
        t.viterbi_corrected as f64 / t.channel_symbols as f64
    };
    println!(
        "D1: channel error rate estimate 0.3 → {:.4} %, 0.5 → {:.4} %",
        100.0 * rate(&results[0]),
        100.0 * rate(&results[1])
    );
    assert!(rate(&results[0]) <= rate(&results[1]));
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal-awgn25"]
fn ext_marginal_recording_is_decoded_beyond_goesrecv() {
    // goesrecv decoded 914 of the 1 124 frames it found here (task 077); measured here: every
    // one of the 1 131 frames synchronized (2026-11-13).
    let id = "goes19-hrit-iq-nominal-awgn25";
    for roll_off in [ROLL_OFF, ROLL_OFF_IMPLEMENTATIONS] {
        let d = decode(id, roll_off);
        print(id, roll_off, &d);
        assert!(
            d.status.totals.frames_valid >= 1_100,
            "{:?}",
            d.status.totals
        );
        assert_eq!(d.status.locked, Some(true));
    }
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-degraded, goes19-hrit-iq-noise"]
fn ext_no_frame_from_noise() {
    for id in ["goes19-hrit-iq-degraded", "goes19-hrit-iq-noise"] {
        let d = decode(id, ROLL_OFF);
        print(id, ROLL_OFF, &d);
        assert_eq!(d.vcdus.len(), 0);
        assert_eq!(d.status.totals.frames_valid, 0);
        assert_eq!(d.stage_status, StageStatus::LockLost);
    }
}
