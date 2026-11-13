// SPDX-License-Identifier: GPL-3.0-or-later

//! The file reconstruction stage `goes-hrit.file_reconstruction` (task 083) after the frame (081)
//! and packet (082) stages, on the known VCDUs kept in the repository: the 44 LRIT files goeslrit
//! wrote (`goes19-hrit-lrit-nominal`) byte for byte, with their headers, kinds and counters; the
//! dropped-frames and truncated cases rebuilt in memory from their manifests give goeslrit's file
//! counts; the handler contract; the recovery rule on a synthetic image; the limits (eviction,
//! oversize, timeout); the stage contract.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::print_stdout
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{
    FileUnit, FrameUnit, Gap, PacketUnit, PerformanceProfile, ProfileId, SelectionReason, Unit,
};
use swr_decoder::lrit::LritHeaders;
use swr_decoder::packet::{Crc16, PacketHeader};
use swr_plugin::testing::check_stage;
use swr_plugin::{
    BuildContext, KnownCounters, Output, ParameterValue, Stage, StageFactory, WellKnown, resolve,
};
use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport, KIND};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport};
use swr_plugin_goes_hrit::lrit::{
    ProductHandler, ProductKind, ReconstructedFile, classify, noaa_header,
};
use swr_plugin_goes_hrit::packet_reconstruction::{PacketReconstructionFactory, PacketReport};
use swr_plugin_goes_hrit::protocol::{
    CRC_INITIAL, CRC_POLYNOMIAL, HritSignal, SYMBOL_RATE, VCDU_OCTETS,
};

const VCDU_SET: &str = "tests/data/goes-hrit/goes19-hrit-vcdu-nominal";
const LRIT_SET: &str = "tests/data/goes-hrit/goes19-hrit-lrit-nominal";

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn build_with(factory: &dyn StageFactory, overrides: &[(&str, ParameterValue)]) -> Box<dyn Stage> {
    let given: BTreeMap<String, ParameterValue> = overrides
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let parameters = resolve(factory.parameters(), &given).unwrap();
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

fn vcdus() -> Vec<Vec<u8>> {
    std::fs::read(root().join(VCDU_SET).join("input/vcdu.raw"))
        .unwrap()
        .chunks(VCDU_OCTETS)
        .map(<[u8]>::to_vec)
        .collect()
}

/// VCDUs through the frame and packet stages.
fn packets(vcdus: &[Vec<u8>]) -> Vec<Unit> {
    let mut frames = build_with(
        &FrameDecodingFactory::new(&HritSignal::GOES_R, Arc::new(FrameReport::default())),
        &[],
    );
    let mut packets = build_with(
        &PacketReconstructionFactory::new(&HritSignal::GOES_R, Arc::new(PacketReport::default())),
        &[],
    );
    let inputs: Vec<Unit> = vcdus
        .iter()
        .map(|v| {
            let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
            f.set(v).unwrap();
            f.corrected = Some(true);
            Unit::Frame(f)
        })
        .collect();
    let frames = drive(frames.as_mut(), &inputs);
    drive(packets.as_mut(), &frames)
}

fn files(units: Vec<Unit>) -> Vec<FileUnit> {
    units
        .into_iter()
        .map(|u| match u {
            Unit::File(f) => f,
            other => panic!("not a file: {other:?}"),
        })
        .collect()
}

fn reference() -> BTreeMap<String, Vec<u8>> {
    std::fs::read_dir(root().join(LRIT_SET).join("input/lrit"))
        .unwrap()
        .map(|e| {
            let path = e.unwrap().path();
            (
                path.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(path).unwrap(),
            )
        })
        .collect()
}

fn file_stage(report: &Arc<FileReport>) -> Box<dyn Stage> {
    build_with(&FileReconstructionFactory::new(Arc::clone(report)), &[])
}

#[test]
fn the_reference_packets_give_goeslrit_files_byte_for_byte() {
    let report = Arc::new(FileReport::default());
    let mut stage = file_stage(&report);
    let files = files(drive(stage.as_mut(), &packets(&vcdus())));
    let expected = reference();
    assert_eq!(files.len(), 44);
    let mut kinds = BTreeMap::new();
    for f in &files {
        // goeslrit names its files from the annotation, as this stage does.
        let want = expected
            .get(f.name())
            .unwrap_or_else(|| panic!("{} is not a reference file", f.name()));
        assert_eq!(f.content(), want.as_slice(), "{}", f.name());
        assert!(f.complete);
        *kinds.entry(f.kind().to_owned()).or_insert(0) += 1;
        let headers = LritHeaders::parse(f.content()).unwrap();
        let noaa = noaa_header(&headers).unwrap();
        assert_eq!(noaa.agency, "NOAA");
        assert_eq!(
            headers.primary.data_field_bits,
            ((f.content().len() - headers.len()) * 8) as u64
        );
    }
    let names: BTreeSet<&str> = files.iter().map(FileUnit::name).collect();
    assert_eq!(names.len(), 44);
    assert_eq!(
        kinds,
        BTreeMap::from([("lrit-dcs".to_owned(), 14), ("lrit-emwin".to_owned(), 30)])
    );
    let status = report.snapshot().unwrap();
    println!("nominal: {status:?}");
    assert_eq!(status.files_reconstructed, 44);
    assert_eq!(
        (
            status.files_recovered,
            status.files_discarded,
            status.header_errors,
            status.length_mismatches,
            status.unknown_records,
            status.not_decompressed
        ),
        (0, 0, 0, 0, 0, 0)
    );
    assert_eq!(status.by_kind[ProductKind::Emwin.index()], 30);
    assert_eq!(status.unhandled[ProductKind::Dcs.index()], 14);
    assert_eq!(status.assembly.orphan_packets, 0);
    assert_eq!(status.open_files, 0);
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::FilesReconstructed), Some(44));
}

fn removed_from(manifest: &str) -> BTreeSet<usize> {
    let text = std::fs::read_to_string(root().join(manifest)).unwrap();
    let start = text.find("removed=[").unwrap() + "removed=[".len();
    let end = start + text[start..].find(']').unwrap();
    text[start..end]
        .split(", ")
        .map(|n| n.parse().unwrap())
        .collect()
}

#[test]
fn dropped_and_truncated_streams_give_goeslrit_file_counts() {
    let expected = reference();
    let all = vcdus();
    // goes19-hrit-vcdu-dropped: 35 files (manifest metric `lrit_files`).
    let removed = removed_from("tests/data/goes-hrit/goes19-hrit-vcdu-dropped/manifest.json");
    let kept: Vec<Vec<u8>> = all
        .iter()
        .enumerate()
        .filter(|(i, _)| !removed.contains(i))
        .map(|(_, v)| v.clone())
        .collect();
    let report = Arc::new(FileReport::default());
    let files_dropped = files(drive(file_stage(&report).as_mut(), &packets(&kept)));
    assert_eq!(files_dropped.len(), 35);
    for f in &files_dropped {
        assert_eq!(Some(&f.content().to_vec()), expected.get(f.name()));
    }
    let status = report.snapshot().unwrap();
    println!("dropped: {status:?}");
    // goes19-hrit-vcdu-truncated: the first 1 700 VCDUs, 31 files.
    let report = Arc::new(FileReport::default());
    let files_truncated = files(drive(file_stage(&report).as_mut(), &packets(&all[..1700])));
    assert_eq!(files_truncated.len(), 31);
    assert!(files_truncated.iter().all(|f| f.complete));
    println!("truncated: {:?}", report.snapshot().unwrap());
}

struct Collect {
    kind: ProductKind,
    seen: Arc<std::sync::Mutex<Vec<String>>>,
}

impl ProductHandler for Collect {
    fn kind(&self) -> ProductKind {
        self.kind
    }

    fn max_outputs(&self) -> usize {
        1
    }

    fn handle(&mut self, file: &ReconstructedFile, _output: &mut Output) -> usize {
        let headers = file.headers().unwrap();
        assert_eq!(classify(&headers), self.kind);
        assert!(file.complete && file.filled.is_empty() && !file.compressed);
        assert_eq!(file.data_field().len(), file.bytes.len() - headers.len());
        self.seen.lock().unwrap().push(file.name.clone());
        0
    }
}

#[test]
fn files_reach_the_handler_of_their_kind() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shared = Arc::clone(&seen);
    let report = Arc::new(FileReport::default());
    let factory =
        FileReconstructionFactory::new(Arc::clone(&report)).with_handler(Arc::new(move || {
            Box::new(Collect {
                kind: ProductKind::Emwin,
                seen: Arc::clone(&shared),
            }) as Box<dyn ProductHandler>
        }));
    let mut stage = build_with(&factory, &[]);
    let out = files(drive(stage.as_mut(), &packets(&vcdus())));
    assert_eq!(seen.lock().unwrap().len(), 30);
    assert_eq!(out.len(), 14);
    assert!(out.iter().all(|f| f.kind() == "lrit-dcs"));
    let status = report.snapshot().unwrap();
    assert_eq!(status.unhandled[ProductKind::Emwin.index()], 0);
    assert_eq!(status.unhandled[ProductKind::Dcs.index()], 14);
}

// ---- Synthetic files: recovery and limits. ----

const APID: u16 = 300;

/// An uncompressed 8-bit image of `columns × lines` as an LRIT file (primary header, image
/// structure, annotation, data).
fn image_file(columns: u16, lines: u16, name: &str) -> Vec<u8> {
    let data: Vec<u8> = (0..usize::from(columns) * usize::from(lines))
        .map(|i| (i % 251) as u8 + 1)
        .collect();
    let mut annotation = vec![4, 0, (3 + name.len()) as u8];
    annotation.extend_from_slice(name.as_bytes());
    let total = 16 + 9 + annotation.len();
    let mut f = vec![0, 0, 16, 0];
    f.extend_from_slice(&(total as u32).to_be_bytes());
    f.extend_from_slice(&((data.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(&[1, 0, 9, 8]);
    f.extend_from_slice(&columns.to_be_bytes());
    f.extend_from_slice(&lines.to_be_bytes());
    f.push(0);
    f.extend_from_slice(&annotation);
    f.extend_from_slice(&data);
    f
}

/// The packets of `file` (transport header, segments of `size` octets, CRC), as packet units of
/// channel 9 from sequence count `count`.
fn packetize(
    file: &[u8],
    size: usize,
    apid: u16,
    count: &mut u16,
    counter: u16,
) -> Vec<PacketUnit> {
    let mut transport = counter.to_be_bytes().to_vec();
    transport.extend_from_slice(&((file.len() * 8) as u64).to_be_bytes());
    transport.extend_from_slice(file);
    let pieces: Vec<&[u8]> = transport.chunks(size).collect();
    let crc = Crc16::new(CRC_POLYNOMIAL, CRC_INITIAL);
    pieces
        .iter()
        .enumerate()
        .map(|(i, piece)| {
            let flags = match (i == 0, i == pieces.len() - 1) {
                (true, true) => 3,
                (true, false) => 1,
                (false, true) => 2,
                (false, false) => 0,
            };
            let mut bytes = PacketHeader {
                apid,
                sequence_flags: flags,
                sequence_count: *count,
                data_length: (piece.len() + 1) as u16,
                ..PacketHeader::default()
            }
            .to_bytes()
            .to_vec();
            *count = (*count + 1) & 0x3FFF;
            bytes.extend_from_slice(piece);
            bytes.extend_from_slice(&crc.compute(piece).to_be_bytes());
            let mut unit = PacketUnit::with_bound(bytes.len()).unwrap();
            unit.extend(&bytes).unwrap();
            unit.channel = 9;
            unit.application = u32::from(apid);
            unit
        })
        .collect()
}

fn lose(packets: &mut Vec<PacketUnit>, index: usize) {
    packets.remove(index);
    packets[index].header.gap = Some(Gap {
        missing: Some(1),
        estimate: false,
    });
    packets[index].header.discontinuity = true;
}

#[test]
fn an_incomplete_uncompressed_image_is_recovered_only_when_asked() {
    let file = image_file(100, 40, "IMAGE_TEST.lrit");
    let mut count = 0;
    let mut packets = packetize(&file, 500, APID, &mut count, 7);
    assert_eq!(packets.len(), 9);
    lose(&mut packets, 4);
    let inputs: Vec<Unit> = packets.into_iter().map(Unit::Packet).collect();
    // Off (the default): discarded.
    let report = Arc::new(FileReport::default());
    assert!(drive(file_stage(&report).as_mut(), &inputs).is_empty());
    assert_eq!(report.snapshot().unwrap().files_discarded, 1);
    // On: the missing 500 octets are zero fill at their place, marked.
    let report = Arc::new(FileReport::default());
    let mut stage = build_with(
        &FileReconstructionFactory::new(Arc::clone(&report)),
        &[("fill_missing", ParameterValue::Bool(true))],
    );
    let out = files(drive(stage.as_mut(), &inputs));
    assert_eq!(out.len(), 1);
    let got = &out[0];
    assert!(!got.complete);
    assert_eq!(got.name(), "IMAGE_TEST.lrit");
    assert_eq!(got.kind(), "lrit-image");
    assert_eq!(got.content().len(), file.len());
    // Packet 4 carried transport octets 2000..2500, file octets 1990..2490.
    let hole = 1990..2490;
    assert!(got.content()[hole.clone()].iter().all(|&b| b == 0));
    assert_eq!(&got.content()[..hole.start], &file[..hole.start]);
    assert_eq!(&got.content()[hole.end..], &file[hole.end..]);
    assert_eq!(report.snapshot().unwrap().files_recovered, 1);
}

#[test]
fn a_text_file_with_a_hole_and_a_lost_first_packet_are_discarded() {
    let mut file = image_file(100, 40, "TEXT.lrit");
    file[3] = 2; // file type: alphanumeric text
    let mut count = 0;
    let mut packets = packetize(&file, 500, APID, &mut count, 1);
    lose(&mut packets, 2);
    // A second file whose first packet is lost: its packets are orphans.
    let mut second = packetize(&file, 500, APID, &mut count, 2);
    lose(&mut second, 0);
    packets.extend(second);
    let report = Arc::new(FileReport::default());
    let mut stage = build_with(
        &FileReconstructionFactory::new(Arc::clone(&report)),
        &[("fill_missing", ParameterValue::Bool(true))],
    );
    let inputs: Vec<Unit> = packets.into_iter().map(Unit::Packet).collect();
    assert!(drive(stage.as_mut(), &inputs).is_empty());
    let status = report.snapshot().unwrap();
    assert_eq!(status.files_discarded, 1);
    assert_eq!(status.assembly.orphan_packets, 8);
}

#[test]
fn limits_bound_the_open_files() {
    // Raspberry Pi 3: 8 open files; 12 interleaved files: the oldest are evicted (incomplete,
    // discarded), the others complete.
    let mut count = [0u16; 12];
    let streams: Vec<Vec<PacketUnit>> = (0..12)
        .map(|k| {
            packetize(
                &image_file(50, 10, &format!("F{k}.lrit")),
                200,
                400 + k,
                &mut count[usize::from(k)],
                k,
            )
        })
        .collect();
    let mut inputs = Vec::new();
    for i in 0..streams[0].len() {
        for s in &streams {
            inputs.push(Unit::Packet(s[i].clone()));
        }
    }
    let report = Arc::new(FileReport::default());
    let out = files(drive(file_stage(&report).as_mut(), &inputs));
    let status = report.snapshot().unwrap();
    assert_eq!(out.len() + status.files_discarded as usize, 12);
    assert_eq!(out.len(), 8);
    assert!(out.iter().all(|f| f.complete));
    assert_eq!(status.files_discarded, status.assembly.evictions);
    // An oversize file is refused before it grows; a timeout closes an abandoned file.
    let big = image_file(1000, 100, "BIG.lrit");
    let mut c = 0;
    let big_packets = packetize(&big, 8000, 500, &mut c, 1);
    let report = Arc::new(FileReport::default());
    let mut stage = build_with(
        &FileReconstructionFactory::new(Arc::clone(&report)),
        &[("max_file_kib", ParameterValue::Integer(64))],
    );
    let inputs: Vec<Unit> = big_packets.into_iter().map(Unit::Packet).collect();
    assert!(drive(stage.as_mut(), &inputs).is_empty());
    assert_eq!(report.snapshot().unwrap().assembly.files_refused, 1);
    let t0 = Instant::now();
    let mut c = 0;
    let mut abandoned = packetize(&image_file(50, 10, "A.lrit"), 200, 600, &mut c, 1);
    abandoned.truncate(2);
    let mut later = packetize(&image_file(50, 10, "B.lrit"), 1000, 601, &mut c, 2);
    for (i, p) in abandoned.iter_mut().enumerate() {
        p.header.time = Some(t0 + Duration::from_secs(i as u64));
    }
    later[0].header.time = Some(t0 + Duration::from_secs(400));
    let inputs: Vec<Unit> = abandoned
        .into_iter()
        .chain(later)
        .map(Unit::Packet)
        .collect();
    let report = Arc::new(FileReport::default());
    let mut stage = file_stage(&report);
    let mut output = Output::with_capacity(stage.info().max_outputs_per_input);
    for u in &inputs {
        stage.process(u, &mut output);
    }
    let status = report.snapshot().unwrap();
    assert_eq!(status.assembly.timeouts, 1);
    assert_eq!(status.files_discarded, 1);
}

#[test]
fn the_stage_follows_the_contract() {
    let report = Arc::new(FileReport::default());
    let inputs: Vec<Unit> = packets(&vcdus()).into_iter().take(12).collect();
    let result = check_stage(&|| file_stage(&report), &inputs);
    assert!(result.passed(), "{result}");
    let stage = file_stage(&report);
    assert_eq!(stage.info().kind, KIND);
    assert_eq!(stage.well_known(), &[WellKnown::FilesReconstructed]);
}
