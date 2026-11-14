// SPDX-License-Identifier: GPL-3.0-or-later

//! The file reconstruction stage `goes-hrit.file_reconstruction` (task 083) after the frame (081)
//! and packet (082) stages, on the known VCDUs kept in the repository: the 44 LRIT files goeslrit
//! wrote (`goes19-hrit-lrit-nominal`) byte for byte, with their headers, kinds and counters; the
//! dropped-frames and truncated cases rebuilt in memory from their manifests give goeslrit's file
//! counts; the handler contract; the recovery rule on a synthetic image; Rice-compressed images
//! (task 202): decompression with the record's parameters or its defaults, the decompressed copy
//! given to the handler, lost packets, a missing tail and a packet that does not decompress
//! recovered with fill only when asked, images that are not Rice left as received; the limits
//! (eviction, oversize, timeout); the stage contract.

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
use swr_decoder::rice::RiceParameters;
use swr_decoder::rice::testing::{Choice, encode};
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
    packets_of(&pieces, apid, count)
}

/// One packet per piece of file data (the transport header before the first).
fn packetize_pieces(
    pieces: &[Vec<u8>],
    apid: u16,
    count: &mut u16,
    counter: u16,
) -> Vec<PacketUnit> {
    let total: usize = pieces.iter().map(Vec::len).sum();
    let mut first = counter.to_be_bytes().to_vec();
    first.extend_from_slice(&((total * 8) as u64).to_be_bytes());
    first.extend_from_slice(&pieces[0]);
    let mut all: Vec<&[u8]> = vec![&first];
    all.extend(pieces[1..].iter().map(Vec::as_slice));
    packets_of(&all, apid, count)
}

fn packets_of(pieces: &[&[u8]], apid: u16, count: &mut u16) -> Vec<PacketUnit> {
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

// ---- Synthetic Rice-compressed images (task 202). ----

/// A compressed image: the packets' data (the headers, then the coded lines of each packet) and
/// the decompressed file goeslrit would write (the headers with the data field length of the
/// decompressed data, then the pixels).
struct Compressed {
    pieces: Vec<Vec<u8>>,
    decompressed: Vec<u8>,
    header_octets: usize,
    line_octets: usize,
}

/// Options of a synthetic compressed image.
struct Options {
    columns: u16,
    lines: u16,
    /// The Rice record (flags, pixels per block, lines per packet), or none (defaults).
    rice: Option<(u16, u8, u8)>,
    /// NOAA-specific compression of the NOAA header.
    noaa: u8,
}

fn pixels(columns: u16, lines: u16) -> Vec<Vec<u32>> {
    (0..lines)
        .map(|y| {
            (0..columns)
                .map(|x| match y % 4 {
                    // Flat: zero blocks.
                    0 => 90,
                    // A ramp with small steps: second extension and small k.
                    1 => (u32::from(x) / 3 + u32::from(y)) % 256,
                    // Noise: large k or no compression.
                    2 => (u32::from(x) * 7919 + u32::from(y) * 104_729) % 256,
                    _ => 200 - u32::from(x % 50),
                })
                .collect()
        })
        .collect()
}

fn compressed_image(o: &Options, name: &str) -> Compressed {
    let (flags, block, per_packet) = o.rice.unwrap_or((49, 16, 1));
    let parameters = RiceParameters {
        bits_per_sample: 8,
        block_size: usize::from(block),
        samples_per_line: usize::from(o.columns),
        preprocess: flags & 32 != 0,
        msb_first: true,
    };
    let image = pixels(o.columns, o.lines);
    let mut headers = vec![1, 0, 9, 8];
    headers.extend_from_slice(&o.columns.to_be_bytes());
    headers.extend_from_slice(&o.lines.to_be_bytes());
    headers.push(1);
    headers.extend_from_slice(&[129, 0, 14]);
    headers.extend_from_slice(b"NOAA");
    headers.extend_from_slice(&[0, 19, 0, 0, 0, 0, o.noaa]);
    if let Some((flags, block, per_packet)) = o.rice {
        headers.extend_from_slice(&[131, 0, 7]);
        headers.extend_from_slice(&flags.to_be_bytes());
        headers.extend_from_slice(&[block, per_packet]);
    }
    headers.extend_from_slice(&[4, 0, (3 + name.len()) as u8]);
    headers.extend_from_slice(name.as_bytes());
    let header_octets = 16 + headers.len();
    let data_octets = usize::from(o.columns) * usize::from(o.lines);
    let primary = |bits: usize| {
        let mut p = vec![0, 0, 16, 0];
        p.extend_from_slice(&(header_octets as u32).to_be_bytes());
        p.extend_from_slice(&(bits as u64).to_be_bytes());
        p
    };
    let mut first = primary(0);
    first.extend_from_slice(&headers);
    let mut pieces = vec![first];
    for lines in image.chunks(usize::from(per_packet)) {
        pieces.push(encode(&parameters, lines, Choice::Best));
    }
    // The transmitted data field length is the compressed one; goeslrit corrects it.
    let coded: usize = pieces[1..].iter().map(Vec::len).sum();
    pieces[0][8..16].copy_from_slice(&((coded * 8) as u64).to_be_bytes());
    let mut decompressed = primary(data_octets * 8);
    decompressed.extend_from_slice(&headers);
    decompressed.extend(image.iter().flatten().map(|&v| v as u8));
    Compressed {
        pieces,
        decompressed,
        header_octets,
        line_octets: usize::from(o.columns),
    }
}

const GOES: Options = Options {
    columns: 100,
    lines: 12,
    rice: Some((177, 32, 1)),
    noaa: 1,
};

fn rice_stage(report: &Arc<FileReport>, fill_missing: bool) -> Box<dyn Stage> {
    build_with(
        &FileReconstructionFactory::new(Arc::clone(report)),
        &[("fill_missing", ParameterValue::Bool(fill_missing))],
    )
}

fn units(packets: Vec<PacketUnit>) -> Vec<Unit> {
    packets.into_iter().map(Unit::Packet).collect()
}

#[test]
fn a_compressed_image_is_decompressed_packet_by_packet() {
    for (options, name) in [
        (GOES, "RICE_GOES.lrit"),
        // No Rice record: the defaults (flags 49, 16 pixels per block, one line per packet).
        (
            Options {
                columns: 64,
                lines: 9,
                rice: None,
                noaa: 1,
            },
            "RICE_DEFAULTS.lrit",
        ),
        // Three lines per packet; the last packet carries the one line left.
        (
            Options {
                columns: 37,
                lines: 10,
                rice: Some((49, 8, 3)),
                noaa: 1,
            },
            "RICE_THREE_LINES.lrit",
        ),
        // No preprocessing.
        (
            Options {
                columns: 128,
                lines: 6,
                rice: Some((16, 64, 2)),
                noaa: 1,
            },
            "RICE_RAW_SAMPLES.lrit",
        ),
    ] {
        let image = compressed_image(&options, name);
        let mut count = 0;
        let packets = packetize_pieces(&image.pieces, APID, &mut count, 3);
        let report = Arc::new(FileReport::default());
        let out = files(drive(file_stage(&report).as_mut(), &units(packets)));
        assert_eq!(out.len(), 1, "{name}");
        let got = &out[0];
        assert!(got.complete, "{name}");
        assert_eq!((got.name(), got.kind()), (name, "lrit-image"));
        assert_eq!(got.content(), image.decompressed.as_slice(), "{name}");
        let status = report.snapshot().unwrap();
        assert_eq!(
            (
                status.files_reconstructed,
                status.files_decompressed,
                status.not_decompressed,
                status.decompression_failures,
                status.length_mismatches
            ),
            (1, 1, 0, 0, 0),
            "{name}"
        );
    }
}

struct Inspect(Arc<std::sync::Mutex<Vec<ReconstructedFile>>>);

impl ProductHandler for Inspect {
    fn kind(&self) -> ProductKind {
        ProductKind::Image
    }

    fn max_outputs(&self) -> usize {
        1
    }

    fn handle(&mut self, file: &ReconstructedFile, _output: &mut Output) -> usize {
        self.0.lock().unwrap().push(file.clone());
        0
    }
}

#[test]
fn the_handler_receives_the_received_and_the_decompressed_file() {
    let image = compressed_image(&GOES, "RICE_HANDLER.lrit");
    let mut count = 0;
    let packets = packetize_pieces(&image.pieces, APID, &mut count, 4);
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let shared = Arc::clone(&seen);
    let factory = FileReconstructionFactory::new(Arc::new(FileReport::default())).with_handler(
        Arc::new(move || Box::new(Inspect(Arc::clone(&shared))) as Box<dyn ProductHandler>),
    );
    assert!(drive(build_with(&factory, &[]).as_mut(), &units(packets)).is_empty());
    let seen = seen.lock().unwrap();
    let file = &seen[0];
    assert!(file.compressed && file.complete && file.filled.is_empty());
    assert_eq!(file.bytes, image.pieces.concat());
    assert_eq!(
        file.decompressed.as_deref(),
        Some(image.decompressed.as_slice())
    );
    assert_eq!(file.content(), image.decompressed.as_slice());
    // The header records are unchanged but for the data field length.
    assert_eq!(
        &file.bytes[16..image.header_octets],
        &image.decompressed[16..image.header_octets]
    );
}

#[test]
fn a_compressed_image_with_lost_packets_is_recovered_only_when_asked() {
    let image = compressed_image(&GOES, "RICE_LOST.lrit");
    let mut count = 0;
    let mut packets = packetize_pieces(&image.pieces, APID, &mut count, 5);
    // Packet 6 carries line 5 (packet 0 is the headers).
    lose(&mut packets, 6);
    let inputs = units(packets);
    let report = Arc::new(FileReport::default());
    assert!(drive(rice_stage(&report, false).as_mut(), &inputs).is_empty());
    assert_eq!(report.snapshot().unwrap().files_discarded, 1);
    let report = Arc::new(FileReport::default());
    let out = files(drive(rice_stage(&report, true).as_mut(), &inputs));
    assert_eq!(out.len(), 1);
    let got = out[0].content();
    let hole =
        image.header_octets + 5 * image.line_octets..image.header_octets + 6 * image.line_octets;
    assert!(!out[0].complete);
    assert_eq!(got.len(), image.decompressed.len());
    assert!(got[hole.clone()].iter().all(|&b| b == 0));
    assert_eq!(&got[..hole.start], &image.decompressed[..hole.start]);
    assert_eq!(&got[hole.end..], &image.decompressed[hole.end..]);
    let status = report.snapshot().unwrap();
    assert_eq!((status.files_recovered, status.files_decompressed), (1, 1));
}

#[test]
fn a_compressed_image_cut_short_takes_the_lines_left_as_fill() {
    let image = compressed_image(&GOES, "RICE_CUT.lrit");
    let mut count = 0;
    let mut packets = packetize_pieces(&image.pieces, APID, &mut count, 6);
    // The last two packets never come; a new file on the stream closes it.
    packets.truncate(packets.len() - 2);
    let next = compressed_image(&GOES, "RICE_NEXT.lrit");
    packets.extend(packetize_pieces(&next.pieces, APID, &mut count, 7));
    let report = Arc::new(FileReport::default());
    let out = files(drive(rice_stage(&report, true).as_mut(), &units(packets)));
    assert_eq!(out.len(), 2);
    let cut = out.iter().find(|f| f.name() == "RICE_CUT.lrit").unwrap();
    assert!(!cut.complete);
    let tail = image.decompressed.len() - 2 * image.line_octets;
    assert_eq!(cut.content().len(), image.decompressed.len());
    assert_eq!(&cut.content()[..tail], &image.decompressed[..tail]);
    assert!(cut.content()[tail..].iter().all(|&b| b == 0));
    let status = report.snapshot().unwrap();
    assert_eq!((status.files_recovered, status.files_reconstructed), (1, 1));
}

#[test]
fn a_packet_that_does_not_decompress_is_a_hole() {
    let image = compressed_image(&GOES, "RICE_BAD.lrit");
    let mut pieces = image.pieces.clone();
    // Line 3: zeros never end a fundamental sequence (a valid CRC, an invalid stream).
    pieces[4] = vec![0; pieces[4].len()];
    let mut count = 0;
    let packets = units(packetize_pieces(&pieces, APID, &mut count, 8));
    let report = Arc::new(FileReport::default());
    assert!(drive(rice_stage(&report, false).as_mut(), &packets).is_empty());
    let status = report.snapshot().unwrap();
    assert_eq!(
        (status.files_discarded, status.decompression_failures),
        (1, 1)
    );
    let report = Arc::new(FileReport::default());
    let out = files(drive(rice_stage(&report, true).as_mut(), &packets));
    let got = out[0].content();
    let hole =
        image.header_octets + 3 * image.line_octets..image.header_octets + 4 * image.line_octets;
    assert!(!out[0].complete);
    assert!(got[hole.clone()].iter().all(|&b| b == 0));
    assert_eq!(&got[hole.end..], &image.decompressed[hole.end..]);
    let status = report.snapshot().unwrap();
    assert_eq!(
        (status.files_recovered, status.decompression_failures),
        (1, 1)
    );
}

#[test]
fn a_compressed_image_that_is_not_rice_is_delivered_as_received() {
    // The NWS images of the capture of task 200: compression flag 1, NOAA compression 5 (GIF), no
    // Rice record.
    let image = compressed_image(
        &Options {
            columns: 40,
            lines: 4,
            rice: None,
            noaa: 5,
        },
        "NWS_GIF.lrit",
    );
    let mut count = 0;
    let packets = packetize_pieces(&image.pieces, APID, &mut count, 9);
    let report = Arc::new(FileReport::default());
    let out = files(drive(file_stage(&report).as_mut(), &units(packets)));
    assert_eq!(out[0].content(), image.pieces.concat().as_slice());
    let status = report.snapshot().unwrap();
    assert_eq!((status.not_decompressed, status.files_decompressed), (1, 0));
}

#[test]
fn rice_parameters_out_of_range_leave_the_file_compressed() {
    // 12 pixels per block is not a block size of the standard.
    let mut image = compressed_image(&GOES, "RICE_ODD.lrit");
    let rice = image.pieces[0]
        .windows(3)
        .position(|w| w == [131, 0, 7])
        .unwrap();
    image.pieces[0][rice + 5] = 12;
    let mut count = 0;
    let packets = packetize_pieces(&image.pieces, APID, &mut count, 10);
    let report = Arc::new(FileReport::default());
    let out = files(drive(file_stage(&report).as_mut(), &units(packets)));
    assert_eq!(out[0].content(), image.pieces.concat().as_slice());
    assert_eq!(report.snapshot().unwrap().not_decompressed, 1);
}

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]

    /// Hostile coded data in the packets of a compressed image (the stable counterpart of the
    /// `rice` fuzz target): no panic, at most one file, never larger than its headers plus the
    /// image structure's size, fill inside it.
    #[test]
    fn hostile_compressed_files_stay_bounded(
        lines in proptest::collection::vec(proptest::collection::vec(proptest::prelude::any::<u8>(), 0..120), 1..14),
        lost in proptest::option::of(1usize..14),
    ) {
        let image = compressed_image(&GOES, "RICE_HOSTILE.lrit");
        let mut pieces = vec![image.pieces[0].clone()];
        pieces.extend(lines.into_iter().map(|l| if l.is_empty() { vec![0] } else { l }));
        let mut count = 0;
        let mut packets = packetize_pieces(&pieces, APID, &mut count, 11);
        if let Some(i) = lost.filter(|&i| i + 1 < packets.len()) {
            lose(&mut packets, i);
        }
        let report = Arc::new(FileReport::default());
        let out = files(drive(rice_stage(&report, true).as_mut(), &units(packets)));
        proptest::prop_assert!(out.len() <= 1);
        if let Some(f) = out.first() {
            proptest::prop_assert!(f.content().len() <= image.decompressed.len());
        }
    }
}

// ---- Limits. ----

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
