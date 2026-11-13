// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame decoding stage `goes-hrit.frame_decoding` (task 081) on the known VCDUs kept in the
//! repository (`goes19-hrit-vcdu-nominal`: the 3 371 VCDUs goesrecv decoded and the per-channel
//! streams goespackets wrote): per-channel streams byte for byte, fill and spacecraft counts; the
//! dropped-frames case rebuilt in memory from the manifest of `goes19-hrit-vcdu-dropped` (expected
//! markers and loss counts); uncorrectable inputs; the stage contract.

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{FrameUnit, Gap, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_plugin::testing::check_stage;
use swr_plugin::{BuildContext, DataKind, Output, Stage, StageFactory, resolve};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport, KIND};
use swr_plugin_goes_hrit::protocol::{HritSignal, SYMBOL_RATE, VCDU_OCTETS};

const SET: &str = "tests/data/goes-hrit/goes19-hrit-vcdu-nominal";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build(report: &Arc<FrameReport>) -> Box<dyn Stage> {
    let factory = FrameDecodingFactory::new(&HritSignal::GOES_R, Arc::clone(report));
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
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

fn vcdus() -> Vec<Vec<u8>> {
    std::fs::read(root().join(SET).join("input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(<[u8]>::to_vec)
        .collect()
}

fn unit(bytes: &[u8], time: Option<Instant>) -> Unit {
    let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
    f.set(bytes).unwrap();
    f.corrected = Some(true);
    f.header.time = time;
    Unit::Frame(f)
}

fn run(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<FrameUnit> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut frames = Vec::new();
    for u in inputs {
        stage.process(u, &mut output);
        for o in output.drain().collect::<Vec<_>>() {
            if let Unit::Frame(f) = &o {
                frames.push(f.clone());
            }
            output.recycle(o);
        }
    }
    stage.flush(&mut output);
    frames
}

fn vcid(frame: &[u8]) -> u8 {
    frame[1] & 0x3F
}

#[test]
fn the_reference_vcdus_give_goespackets_streams_byte_for_byte() {
    let report = Arc::new(FrameReport::default());
    let mut stage = build(&report);
    let inputs: Vec<Unit> = vcdus().iter().map(|v| unit(v, None)).collect();
    let frames = run(stage.as_mut(), &inputs);
    let mut per: BTreeMap<u8, Vec<u8>> = BTreeMap::new();
    for f in &frames {
        per.entry(vcid(f.data()))
            .or_default()
            .extend_from_slice(f.data());
    }
    assert_eq!(per.keys().copied().collect::<Vec<_>>(), [20, 22, 32]);
    for (channel, bytes) in &per {
        let path = root()
            .join(SET)
            .join(format!("expected/vcid-{channel}.raw"));
        // The fill channel (63) is never output; channel 32 is in the manifest by its SHA-256 only.
        if path.is_file() {
            assert_eq!(bytes, &std::fs::read(path).unwrap(), "channel {channel}");
        }
    }
    assert_eq!(per[&32].len() / VCDU_OCTETS, 134);
    // The first frame of each channel carries the start marker; no other frame carries a gap.
    let mut seen = BTreeSet::new();
    for f in &frames {
        let first = seen.insert(vcid(f.data()));
        assert_eq!(f.header.gap, first.then(Gap::default));
        assert_eq!(f.header.discontinuity, first);
    }
    let status = report.snapshot().unwrap();
    let link = status.link;
    assert_eq!(link.frames, 3_371);
    assert_eq!(link.fill_frames, 3_166);
    assert_eq!(link.data_frames, 205);
    assert_eq!(link.spacecraft_id, Some(0));
    assert_eq!(
        (link.rejected, link.frames_lost, link.gaps, link.resets),
        (0, 0, 0, 0)
    );
    assert_eq!(
        status
            .channels
            .iter()
            .map(|c| (c.virtual_channel, c.frames))
            .collect::<Vec<_>>(),
        [(32, 134), (20, 60), (22, 11)]
    );
    assert_eq!(stage.counters().units_out, 205);
}

#[test]
fn removed_frames_are_reported_in_band_and_counted() {
    // goes19-hrit-vcdu-dropped: the frames tools/derive.py removed from the nominal stream.
    let manifest = std::fs::read_to_string(
        root().join("tests/data/goes-hrit/goes19-hrit-vcdu-dropped/manifest.json"),
    )
    .unwrap();
    let start = manifest.find("removed=[").unwrap() + "removed=[".len();
    let end = start + manifest[start..].find(']').unwrap();
    let removed: BTreeSet<usize> = manifest[start..end]
        .split(", ")
        .map(|n| n.parse().unwrap())
        .collect();
    assert_eq!(removed.len(), 12);
    let all = vcdus();
    let mut expected_lost: BTreeMap<u8, u64> = BTreeMap::new();
    for &i in &removed {
        // A frame removed after the last kept frame of its channel cannot be detected.
        let channel = vcid(&all[i]);
        if (i + 1..all.len()).any(|j| !removed.contains(&j) && vcid(&all[j]) == channel) {
            *expected_lost.entry(channel).or_default() += 1;
        }
    }
    assert_eq!(expected_lost.values().sum::<u64>(), 11);
    // A frame time paced at the link rate, so the time rule applies.
    let t0 = Instant::now();
    let frame_time = Duration::from_secs_f64(16_384.0 / SYMBOL_RATE);
    let inputs: Vec<Unit> = all
        .iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(i, v)| unit(v, Some(t0 + frame_time * i as u32)))
        .collect();
    let report = Arc::new(FrameReport::new(Duration::from_millis(10)));
    let mut stage = build(&report);
    let frames = run(stage.as_mut(), &inputs);
    assert_eq!(frames.len(), 205 - 12);
    let mut marked: BTreeMap<u8, u64> = BTreeMap::new();
    let mut last: BTreeMap<u8, u32> = BTreeMap::new();
    for f in &frames {
        let d = f.data();
        let counter = u32::from_be_bytes([0, d[2], d[3], d[4]]);
        if let Some(previous) = last.insert(vcid(d), counter) {
            let missing = u64::from(counter - previous - 1);
            if missing == 0 {
                assert_eq!(f.header.gap, None);
            } else {
                let gap = f.header.gap.unwrap();
                assert_eq!(gap.missing, Some(missing));
                assert!(!gap.estimate);
                assert!(f.header.discontinuity);
                *marked.entry(vcid(d)).or_default() += missing;
            }
        }
    }
    assert_eq!(marked, expected_lost);
    let status = report.snapshot().unwrap();
    assert_eq!(status.link.frames_lost, 11);
    for c in &status.channels {
        assert_eq!(
            c.frames_lost,
            expected_lost.get(&c.virtual_channel).copied().unwrap_or(0)
        );
        assert!(!c.lost_estimate);
        assert!(c.last_time.is_some());
    }
}

#[test]
fn uncorrectable_and_malformed_frames_are_counted_not_forwarded() {
    let report = Arc::new(FrameReport::default());
    let mut stage = build(&report);
    let all = vcdus();
    let data: Vec<&Vec<u8>> = all.iter().filter(|v| vcid(v) == 20).take(3).collect();
    let mut bad = unit(data[1], None);
    if let Unit::Frame(f) = &mut bad {
        f.corrected = Some(false);
    }
    let mut short = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
    short.set(&data[2][..100]).unwrap();
    let mut version = data[2].clone();
    version[0] &= 0x3F;
    let inputs = [
        unit(data[0], None),
        bad,
        Unit::Frame(short),
        unit(&version, None),
        unit(data[2], None),
    ];
    let frames = run(stage.as_mut(), &inputs);
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[1].header.gap.unwrap().missing, Some(1));
    let link = report.snapshot().unwrap().link;
    assert_eq!(
        (
            link.uncorrectable,
            link.rejected_length,
            link.rejected_version,
            link.frames_lost
        ),
        (1, 1, 1, 1)
    );
    assert_eq!(stage.counters().data_errors, 2);
}

#[test]
fn the_stage_follows_the_contract() {
    let report = Arc::new(FrameReport::default());
    let all = vcdus();
    let inputs: Vec<Unit> = all
        .iter()
        .filter(|v| vcid(v) != 63)
        .take(12)
        .map(|v| unit(v, None))
        .collect();
    let result = check_stage(&|| build(&report), &inputs);
    assert!(result.passed(), "{result}");
    let stage = build(&report);
    let info = stage.info();
    assert_eq!(info.kind, KIND);
    assert_eq!(info.input.unwrap().kind, DataKind::Frames);
    assert_eq!(info.output.unwrap().attributes.unit_size, Some(VCDU_OCTETS));
}
