// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT frame synchronization (task 079) on the reference data of task 077
//! (`tests/data/goes-hrit/README.md`):
//!
//! - goesrecv's soft bits of the nominal recording through the synchronizer: every frame goesrecv
//!   decoded is delivered at the position goesrecv found it (known vectors, both polarities);
//! - each IQ recording through the IQ file source, the demodulator stages of task 078 and the
//!   stage `goes-hrit.frame_sync`: lock reached and kept on the good and the marginal recordings,
//!   no lock on noise and on the recording without usable signal.
//!
//! External data only (ignored by default; "Not executed" when a file is absent):
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_synchronization -- --ignored --nocapture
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

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use common::reference_sets::{self, external_input, root};
use swr_core::{Cf32, PerformanceProfile, ProfileId, SelectionReason, SoftBitsUnit, Unit};
use swr_decoder::sync::{FrameSync, SyncOutput, SyncState};
use swr_plugin::{BuildContext, Output, StageFactory, StageStatus, resolve};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::frame_sync::{
    FrameSyncFactory, FrameSyncStatus, SyncReport, default_sync_config,
};
use swr_plugin_goes_hrit::protocol::{HritSignal, SYMBOL_RATE};

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, None)
}

/// goesrecv's soft bits and the frames it decoded.
fn reference() -> (Vec<i8>, Vec<usize>) {
    let id = "goes19-hrit-softbits-nominal";
    let soft: Vec<i8> = std::fs::read(external_input(id, "softbits.s8"))
        .unwrap()
        .into_iter()
        .map(u8::cast_signed)
        .collect();
    let frames = std::fs::read_to_string(root().join(id).join("expected/frames.csv")).unwrap();
    let mut lines = frames.lines();
    let header: Vec<&str> = lines.next().unwrap().split(',').collect();
    let column = |name: &str| header.iter().position(|c| *c == name).unwrap();
    let (offset, ok) = (column("offset"), column("ok"));
    let decoded = lines
        .map(|l| l.split(',').collect::<Vec<_>>())
        .filter(|f| f[ok] == "1")
        .map(|f| f[offset].parse().unwrap())
        .collect();
    (soft, decoded)
}

#[test]
#[ignore = "external-data: goes19-hrit-softbits-nominal"]
fn ext_goesrecv_soft_bits_give_the_frames_goesrecv_decoded() {
    let (soft, decoded) = reference();
    let mut sync = FrameSync::new(&default_sync_config().unwrap()).unwrap();
    let mut starts = BTreeSet::new();
    let mut ambiguities = [0usize; 2];
    let mut transitions = Vec::new();
    for block in soft.chunks(16_384) {
        sync.push(block, &mut |o| match o {
            SyncOutput::Frame(info, _) => {
                starts.insert(info.start);
                ambiguities[usize::from(info.ambiguity.index())] += 1;
            }
            SyncOutput::Transition(t) => transitions.push(t),
        });
    }
    let missing: Vec<usize> = decoded
        .iter()
        .copied()
        .filter(|&o| !starts.contains(&(o as u64)))
        .collect();
    let c = sync.counters();
    println!(
        "goesrecv soft bits: {} frames delivered, {} decoded by goesrecv, missing {}, ambiguities {:?}, {c:?}",
        starts.len(),
        decoded.len(),
        missing.len(),
        ambiguities
    );
    assert!(missing.is_empty(), "frames not delivered: {missing:?}");
    assert!(ambiguities[0] > 1000 && ambiguities[1] > 1000);
    assert_eq!(transitions.len(), 1, "{transitions:?}");
    assert_eq!(c.losses, 0);
}

struct Synchronized {
    status: FrameSyncStatus,
    stage_status: StageStatus,
    distances: BTreeMap<u32, usize>,
    frames: usize,
    soft: usize,
}

fn synchronize(id: &str) -> Synchronized {
    let m = reference_sets::manifest(&root().join(id));
    let rate = m["signal"]["sample_rate"].as_f64().unwrap();
    let profile = profile();
    let mut chain = StageChain::new(rate, &profile, &[]).unwrap();
    let report = Arc::new(SyncReport::default());
    let factory = FrameSyncFactory::new(&HritSignal::GOES_R, Arc::clone(&report));
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let mut stage = factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: SYMBOL_RATE,
            },
        )
        .unwrap();
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut input = Some(Unit::SoftBits(SoftBitsUnit::with_bound(1 << 17).unwrap()));
    let mut work = vec![Cf32::default(); 1 << 16];
    let mut distances = BTreeMap::new();
    let mut frames = 0usize;
    let mut soft = 0usize;
    let mut first = true;
    reference_sets::stream_recording(id, &mut |block, discontinuity| {
        let work = &mut work[..block.len()];
        swr_dsp::cs16_to_cf32(block, work).unwrap();
        let mut symbols = Vec::new();
        chain.push(work, discontinuity && !first, &mut |s| {
            symbols.extend_from_slice(s);
        });
        first = false;
        soft += symbols.len();
        for piece in symbols.chunks(16_384) {
            let Some(Unit::SoftBits(mut unit)) = input.take() else {
                unreachable!()
            };
            unit.clear();
            unit.extend(piece).unwrap();
            let u = Unit::SoftBits(unit);
            stage.process(&u, &mut output);
            let drained: Vec<Unit> = output.drain().collect();
            for f in drained {
                if let Unit::Frame(frame) = &f {
                    frames += 1;
                    *distances.entry(frame.sync_errors).or_insert(0) += 1;
                }
                output.recycle(f);
            }
            input = Some(u);
        }
    });
    stage.flush(&mut output);
    Synchronized {
        status: report.snapshot(),
        stage_status: stage.status(),
        distances,
        frames,
        soft,
    }
}

fn print(id: &str, s: &Synchronized) {
    println!(
        "{id}: {} soft symbols, {} frames, stage {:?}, {:?}",
        s.soft, s.frames, s.stage_status, s.status
    );
    println!(
        "{id}: marker distances of the delivered frames {:?}",
        s.distances
    );
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal"]
fn ext_nominal_recording_locks_once_and_keeps_the_lock() {
    let id = "goes19-hrit-iq-nominal";
    let s = synchronize(id);
    print(id, &s);
    // goesrecv found 3 394 frames in this recording and decoded 3 371.
    assert!(s.frames >= 3_380, "{} frames", s.frames);
    assert_eq!((s.status.acquisitions, s.status.losses), (1, 0));
    assert_eq!(s.status.slips, 0);
    assert_eq!(s.status.state, Some(SyncState::Locked));
    assert_eq!(s.stage_status, StageStatus::Nominal);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal-awgn25"]
fn ext_marginal_recording_locks_and_keeps_the_lock() {
    // goesrecv decoded 914 of the 1 124 frames it found here (task 077): the frames are there,
    // with more errors; synchronization must not depend on their decoding.
    let id = "goes19-hrit-iq-nominal-awgn25";
    let s = synchronize(id);
    print(id, &s);
    assert!(s.frames >= 1_120, "{} frames", s.frames);
    assert_eq!((s.status.acquisitions, s.status.losses), (1, 0));
    assert_eq!(s.status.state, Some(SyncState::Locked));
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-degraded"]
fn ext_degraded_recording_never_locks() {
    let id = "goes19-hrit-iq-degraded";
    let s = synchronize(id);
    print(id, &s);
    assert_eq!((s.frames, s.status.acquisitions), (0, 0));
    assert_eq!(s.status.state, Some(SyncState::Searching));
    assert_eq!(s.stage_status, StageStatus::LockLost);
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-noise"]
fn ext_noise_recording_never_locks() {
    let id = "goes19-hrit-iq-noise";
    let s = synchronize(id);
    print(id, &s);
    assert_eq!((s.frames, s.status.acquisitions), (0, 0));
    assert_eq!(s.stage_status, StageStatus::LockLost);
}
