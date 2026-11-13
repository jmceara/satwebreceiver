// SPDX-License-Identifier: GPL-3.0-or-later

//! The packet reconstruction stage `goes-hrit.packet_reconstruction` (task 082) on the known VCDUs
//! kept in the repository (`goes19-hrit-vcdu-nominal`), through the frame decoding stage of task
//! 081: the packets of each stream, concatenated as the transport layer does (user data without the
//! CRC octets, transport header removed), give the 44 LRIT files goeslrit wrote
//! (`goes19-hrit-lrit-nominal`) byte for byte; statistics on the nominal stream; the dropped-frames
//! case rebuilt in memory (loss markers, partial packets, nothing damaged forwarded); a corrupted
//! packet becomes a loss marker; the stage contract.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use swr_core::{FrameUnit, PacketUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_decoder::packet::{Crc16, PacketHeader};
use swr_plugin::testing::check_stage;
use swr_plugin::{
    BuildContext, DataKind, KnownCounters, Output, Stage, StageFactory, WellKnown, resolve,
};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport};
use swr_plugin_goes_hrit::packet_reconstruction::{
    KIND, PacketReconstructionFactory, PacketReport,
};
use swr_plugin_goes_hrit::protocol::{
    CRC_INITIAL, CRC_POLYNOMIAL, HritSignal, MAX_PACKET_OCTETS, SYMBOL_RATE, VCDU_OCTETS,
};

const VCDU_SET: &str = "tests/data/goes-hrit/goes19-hrit-vcdu-nominal";
const LRIT_SET: &str = "tests/data/goes-hrit/goes19-hrit-lrit-nominal";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build_with(factory: &dyn StageFactory) -> Box<dyn Stage> {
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

fn build(report: &Arc<PacketReport>) -> Box<dyn Stage> {
    build_with(&PacketReconstructionFactory::new(
        &HritSignal::GOES_R,
        Arc::clone(report),
    ))
}

fn vcdus() -> Vec<Vec<u8>> {
    std::fs::read(root().join(VCDU_SET).join("input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(<[u8]>::to_vec)
        .collect()
}

fn drive(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    let mut out = Vec::new();
    for u in inputs {
        stage.process(u, &mut output);
        out.extend(output.drain());
    }
    stage.flush(&mut output);
    out.extend(output.drain());
    out
}

/// The VCDUs through the frame decoding stage.
fn frames(vcdus: &[Vec<u8>]) -> Vec<Unit> {
    let mut stage = build_with(&FrameDecodingFactory::new(
        &HritSignal::GOES_R,
        Arc::new(FrameReport::default()),
    ));
    let inputs: Vec<Unit> = vcdus
        .iter()
        .map(|v| {
            let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            f.set(v).unwrap();
            f.corrected = Some(true);
            Unit::Frame(f)
        })
        .collect();
    drive(stage.as_mut(), &inputs)
}

fn packets(units: Vec<Unit>) -> Vec<PacketUnit> {
    units
        .into_iter()
        .map(|u| match u {
            Unit::Packet(p) => p,
            other => panic!("not a packet: {other:?}"),
        })
        .collect()
}

/// The transport files of the packets (HRIT-XPORT-03/05): per stream, user data without the CRC,
/// from a first (or whole) segment to a last (or whole) one, the 10-octet transport header removed.
/// Files with a loss inside are dropped.
fn transport_files(packets: &[PacketUnit]) -> Vec<Vec<u8>> {
    let mut open: BTreeMap<(u32, u32), Vec<u8>> = BTreeMap::new();
    let mut files = Vec::new();
    for p in packets {
        let key = (p.channel, p.application);
        if p.header.gap.is_some() {
            open.remove(&key);
        }
        if p.payload().is_empty() {
            continue;
        }
        let h = PacketHeader::parse(p.payload()).unwrap();
        let user = &p.payload()[6..p.payload().len() - 2];
        match h.sequence_flags {
            3 => files.push(user[10..].to_vec()),
            1 => {
                open.insert(key, user[10..].to_vec());
            }
            0 => {
                if let Some(f) = open.get_mut(&key) {
                    f.extend_from_slice(user);
                }
            }
            _ => {
                if let Some(mut f) = open.remove(&key) {
                    f.extend_from_slice(user);
                    files.push(f);
                }
            }
        }
    }
    files
}

fn reference_files() -> BTreeSet<Vec<u8>> {
    std::fs::read_dir(root().join(LRIT_SET).join("input/lrit"))
        .unwrap()
        .map(|e| std::fs::read(e.unwrap().path()).unwrap())
        .collect()
}

#[test]
fn the_reference_packets_form_goeslrit_files_byte_for_byte() {
    let report = Arc::new(PacketReport::default());
    let mut stage = build(&report);
    let packets = packets(drive(stage.as_mut(), &frames(&vcdus())));
    let crc = Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL);
    for p in &packets {
        let user = &p.payload()[6..];
        let (data, check) = user.split_at(user.len() - 2);
        assert_eq!(crc.compute(data).to_be_bytes(), check);
        assert!(p.payload().len() <= MAX_PACKET_OCTETS);
    }
    let files = transport_files(&packets);
    let expected = reference_files();
    assert_eq!(expected.len(), 44);
    let ours: BTreeSet<Vec<u8>> = files.iter().cloned().collect();
    assert_eq!(files.len(), ours.len(), "no file twice");
    assert_eq!(ours, expected);
    let status = report.snapshot().unwrap();
    let t = status.totals;
    println!("nominal: {t:?}");
    for s in &status.streams {
        println!("stream {s:?}");
    }
    assert_eq!(t.packets, packets.len() as u64);
    assert_eq!(
        (
            t.packets_lost,
            t.crc_failed,
            t.invalid_headers,
            t.boundary_errors,
            t.partial_discarded,
            t.duplicates
        ),
        (0, 0, 0, 0, 0, 0)
    );
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::PacketsReceived), Some(t.packets));
    assert_eq!(known.get(WellKnown::PacketsLost), Some(0));
}

#[test]
fn dropped_frames_lose_packets_in_band_and_forward_nothing_damaged() {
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
    let kept: Vec<Vec<u8>> = vcdus()
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(_, v)| v)
        .collect();
    let report = Arc::new(PacketReport::default());
    let mut stage = build(&report);
    let packets = packets(drive(stage.as_mut(), &frames(&kept)));
    let crc = Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL);
    let mut marked = 0;
    for p in &packets {
        if let Some(g) = p.header.gap {
            marked += g.missing.unwrap();
            assert!(p.header.discontinuity);
        }
        let user = &p.payload()[6..];
        let (data, check) = user.split_at(user.len() - 2);
        assert_eq!(
            crc.compute(data).to_be_bytes(),
            check,
            "damaged packet forwarded"
        );
    }
    let t = report.snapshot().unwrap().totals;
    println!("dropped: {t:?}");
    assert!(t.packets_lost > 0);
    assert_eq!(marked, t.packets_lost);
    assert!(t.partial_discarded > 0);
    assert_eq!(t.crc_failed, 0, "the frame layer reported every gap");
    // Every file the transport layer forms from what is left is one of goeslrit's files.
    let expected = reference_files();
    let files = transport_files(&packets);
    assert!(files.iter().all(|f| expected.contains(f)));
    println!("files from the dropped stream: {}", files.len());
}

#[test]
fn a_corrupted_packet_becomes_a_loss_marker() {
    let mut all = vcdus();
    // Corrupt user data of the first channel-20 VCDU that holds a whole packet after its pointer.
    let index = all.iter().position(|v| v[1] & 0x3F == 20).unwrap();
    let report = Arc::new(PacketReport::default());
    let mut clean = build(&report);
    let before = packets(drive(clean.as_mut(), &frames(&all)));
    let pointer = usize::from(u16::from_be_bytes([all[index][6], all[index][7]]) & 0x7FF);
    all[index][8 + pointer + 20] ^= 0x10;
    let report = Arc::new(PacketReport::default());
    let mut stage = build(&report);
    let after = packets(drive(stage.as_mut(), &frames(&all)));
    let t = report.snapshot().unwrap().totals;
    assert_eq!(t.crc_failed, 1);
    let markers: Vec<&PacketUnit> = after.iter().filter(|p| p.payload().is_empty()).collect();
    assert_eq!(markers.len(), t.packets_lost as usize);
    assert!(markers.len() <= 1);
    for m in markers {
        assert_eq!(m.header.gap.unwrap().missing, Some(1));
        assert!(m.header.discontinuity);
        assert_eq!(m.channel, 20);
    }
    assert_eq!(
        after.iter().filter(|p| !p.payload().is_empty()).count(),
        before.len() - 1
    );
}

#[test]
fn the_stage_follows_the_contract() {
    let report = Arc::new(PacketReport::default());
    let data: Vec<Vec<u8>> = vcdus()
        .into_iter()
        .filter(|v| v[1] & 0x3F == 20)
        .take(10)
        .collect();
    let inputs = frames(&data);
    let result = check_stage(&|| build(&report), &inputs);
    assert!(result.passed(), "{result}");
    let stage = build(&report);
    let info = stage.info();
    assert_eq!(info.kind, KIND);
    assert_eq!(info.output.unwrap().kind, DataKind::Packets);
    assert_eq!(
        stage.well_known(),
        &[WellKnown::PacketsReceived, WellKnown::PacketsLost]
    );
}
