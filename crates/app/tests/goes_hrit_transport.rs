// SPDX-License-Identifier: GPL-3.0-or-later

//! GOES-R HRIT frames, packets and files (tasks 081–083) on the external reference data of task
//! 077 (`tests/data/goes-hrit/README.md`):
//!
//! - the derived VCDU streams (`goes19-hrit-vcdu-dropped`, `-corrupted`, `-truncated`) through the
//!   stages `goes-hrit.frame_decoding`, `goes-hrit.packet_reconstruction` and
//!   `goes-hrit.file_reconstruction`: the files are goeslrit's, by count (`lrit_files`) and by the
//!   SHA-256 of every expected file;
//! - the nominal IQ recording through the whole chain (demodulator 078, frame synchronization 079,
//!   error correction 080 and the three stages): the 44 LRIT files goeslrit wrote, byte for byte,
//!   and any further complete file assembled from frames goesrecv lost, listed;
//! - the 40-minute VCDU capture of task 200 (`goes19-hrit-vcdu-long`) through the three stages:
//!   goeslrit's file count, and the Rice-compressed images decompressed (task 202) equal to
//!   goeslrit's decompressed files of the image sets, by SHA-256.
//!
//! External data only (ignored by default; "Not executed" when a file is absent):
//!
//! ```text
//! cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture --test-threads 1
//! ```

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stdout,
    clippy::cast_precision_loss
)]

mod common;

use std::collections::BTreeMap;
use std::sync::Arc;

use common::reference_sets::{self, external_input, metric, root, sha256_of};
use sha2::{Digest, Sha256};
use swr_core::{
    Cf32, FileUnit, FrameUnit, PerformanceProfile, ProfileId, SelectionReason, SoftBitsUnit, Unit,
};
use swr_decoder::lrit::LritHeaders;
use swr_plugin::{BuildContext, Output, Stage, StageFactory, resolve};
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::error_correction::{CorrectionReport, ErrorCorrectionFactory};
use swr_plugin_goes_hrit::file_reconstruction::{FileReconstructionFactory, FileReport};
use swr_plugin_goes_hrit::frame_decoding::{FrameDecodingFactory, FrameReport};
use swr_plugin_goes_hrit::frame_sync::{FrameSyncFactory, SyncReport};
use swr_plugin_goes_hrit::lrit::{noaa_header, rice_compression, segment_identification};
use swr_plugin_goes_hrit::packet_reconstruction::{PacketReconstructionFactory, PacketReport};
use swr_plugin_goes_hrit::protocol::{HritCoding, HritSignal, SYMBOL_RATE, VCDU_OCTETS};

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, None)
}

fn build(factory: &dyn StageFactory) -> Box<dyn Stage> {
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

/// The three stages of tasks 081–083 and their reports.
struct Transport {
    stages: [Box<dyn Stage>; 3],
    outputs: [Output; 3],
    frames: Arc<FrameReport>,
    packets: Arc<PacketReport>,
    files: Arc<FileReport>,
    out: Vec<FileUnit>,
}

impl Transport {
    fn new() -> Self {
        let frames = Arc::new(FrameReport::default());
        let packets = Arc::new(PacketReport::default());
        let files = Arc::new(FileReport::default());
        let stages = [
            build(&FrameDecodingFactory::new(
                &HritSignal::GOES_R,
                Arc::clone(&frames),
            )),
            build(&PacketReconstructionFactory::new(
                &HritSignal::GOES_R,
                Arc::clone(&packets),
            )),
            build(&FileReconstructionFactory::new(Arc::clone(&files))),
        ];
        let outputs =
            std::array::from_fn(|i| Output::with_capacity(stages[i].info().max_outputs_per_input));
        Self {
            stages,
            outputs,
            frames,
            packets,
            files,
            out: Vec::new(),
        }
    }

    fn run(&mut self, level: usize, unit: &Unit) {
        if level == 3 {
            if let Unit::File(f) = unit {
                self.out.push(f.clone());
            }
            return;
        }
        self.stages[level].process(unit, &mut self.outputs[level]);
        let produced: Vec<Unit> = self.outputs[level].drain().collect();
        for u in &produced {
            self.run(level + 1, u);
        }
    }

    fn vcdu(&mut self, bytes: &[u8]) {
        let mut f = FrameUnit::with_bound(VCDU_OCTETS).unwrap();
        f.set(bytes).unwrap();
        f.corrected = Some(true);
        self.run(0, &Unit::Frame(f));
    }

    fn finish(mut self) -> (Vec<FileUnit>, String) {
        for level in 0..3 {
            self.stages[level].flush(&mut self.outputs[level]);
            let produced: Vec<Unit> = self.outputs[level].drain().collect();
            for u in &produced {
                self.run(level + 1, u);
            }
        }
        let summary = format!(
            "frames {:?}\npackets {:?}\nfiles {:?}",
            self.frames.snapshot().map(|s| s.link),
            self.packets.snapshot().map(|s| s.totals),
            self.files.snapshot()
        );
        (self.out, summary)
    }
}

/// The derived VCDU set `id` gives the files goeslrit wrote from it.
fn check_derived(id: &str) {
    let m = reference_sets::manifest(&root().join(id));
    let raw = std::fs::read(external_input(id, "vcdu.raw")).unwrap();
    let mut transport = Transport::new();
    for v in raw.chunks(VCDU_OCTETS) {
        transport.vcdu(v);
    }
    let (files, summary) = transport.finish();
    println!("{id}: {} files\n{summary}", files.len());
    let (min, max) = metric(&m, "lrit_files");
    assert!(min.is_none_or(|n| files.len() as u64 >= n), "{id}");
    assert!(max.is_none_or(|n| files.len() as u64 <= n), "{id}");
    let expected: BTreeMap<String, String> = m["expected"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| {
            let path = e["path"].as_str()?;
            let name = path.strip_prefix("output/lrit/")?;
            Some((name.to_owned(), e["sha256"].as_str()?.to_owned()))
        })
        .collect();
    assert_eq!(expected.len(), files.len(), "{id}");
    let dir = std::env::temp_dir().join(format!("swr-transport-{id}"));
    std::fs::create_dir_all(&dir).unwrap();
    for f in &files {
        assert!(f.complete);
        let path = dir.join(f.name());
        std::fs::write(&path, f.content()).unwrap();
        let (_, sha) = sha256_of(&path);
        assert_eq!(Some(&sha), expected.get(f.name()), "{id}: {}", f.name());
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-dropped"]
fn ext_dropped_vcdus_give_goeslrit_files() {
    check_derived("goes19-hrit-vcdu-dropped");
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-corrupted"]
fn ext_corrupted_vcdus_give_goeslrit_files() {
    check_derived("goes19-hrit-vcdu-corrupted");
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-truncated"]
fn ext_truncated_vcdus_give_goeslrit_files() {
    check_derived("goes19-hrit-vcdu-truncated");
}

#[test]
#[ignore = "external-data: goes19-hrit-iq-nominal"]
fn ext_nominal_recording_gives_the_reference_lrit_files() {
    let id = "goes19-hrit-iq-nominal";
    let m = reference_sets::manifest(&root().join(id));
    let rate = m["signal"]["sample_rate"].as_f64().unwrap();
    let profile = profile();
    let mut chain = StageChain::new(rate, &profile, &[]).unwrap();
    let mut sync = build(&FrameSyncFactory::new(
        &HritSignal::GOES_R,
        Arc::new(SyncReport::default()),
    ));
    let mut correction = build(&ErrorCorrectionFactory::new(
        &HritSignal::GOES_R,
        &HritCoding::GOES_R,
        Arc::new(CorrectionReport::default()),
    ));
    let mut frames = Output::with_capacity(sync.info().max_outputs_per_input);
    let mut corrected = Output::with_capacity(1);
    let mut work = vec![Cf32::default(); 1 << 16];
    let mut transport = Transport::new();
    let mut first = true;
    reference_sets::stream_recording(id, &mut |block, discontinuity| {
        let work = &mut work[..block.len()];
        swr_dsp::cs16_to_cf32(block, work).unwrap();
        let mut symbols = Vec::new();
        chain.push(work, discontinuity && !first, &mut |s| {
            symbols.extend_from_slice(s);
        });
        first = false;
        for piece in symbols.chunks(16_384) {
            let mut unit = SoftBitsUnit::with_bound(16_384).unwrap();
            unit.extend(piece).unwrap();
            sync.process(&Unit::SoftBits(unit), &mut frames);
            for f in frames.drain().collect::<Vec<_>>() {
                correction.process(&f, &mut corrected);
                for v in corrected.drain().collect::<Vec<_>>() {
                    transport.run(0, &v);
                }
            }
        }
    });
    let (files, summary) = transport.finish();
    println!("{id}: {} files\n{summary}", files.len());
    let reference: BTreeMap<String, Vec<u8>> =
        std::fs::read_dir(root().join("goes19-hrit-lrit-nominal/input/lrit"))
            .unwrap()
            .map(|e| {
                let p = e.unwrap().path();
                (
                    p.file_name().unwrap().to_string_lossy().into_owned(),
                    std::fs::read(p).unwrap(),
                )
            })
            .collect();
    // Every file goeslrit wrote is here, byte for byte. The chain decodes the 23 frames goesrecv
    // lost (task 080), so it may assemble files goeslrit could not: they are listed, complete.
    let ours: BTreeMap<&str, &FileUnit> = files.iter().map(|f| (f.name(), f)).collect();
    assert_eq!(ours.len(), files.len(), "no file twice");
    for (name, bytes) in &reference {
        let f = ours
            .get(name.as_str())
            .unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(f.content(), bytes.as_slice(), "{name}");
    }
    for f in files.iter().filter(|f| !reference.contains_key(f.name())) {
        assert!(f.complete);
        println!(
            "beyond goeslrit: {} ({}, {} octets)",
            f.name(),
            f.kind(),
            f.content().len()
        );
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        })
}

#[test]
#[ignore = "external-data: goes19-hrit-vcdu-long"]
fn ext_long_capture_images_decompress_like_goeslrit() {
    let id = "goes19-hrit-vcdu-long";
    let m = reference_sets::manifest(&root().join(id));
    let raw = std::fs::read(external_input(id, "vcdu-capture.raw")).unwrap();
    // goeslrit's decompressed image files: the SHA-256 of the inputs of the image sets.
    let mut expected = BTreeMap::new();
    for set in [
        "goes19-hrit-image-mesoscale",
        "goes19-hrit-image-fulldisk",
        "goes18-hrit-image-fulldisk",
    ] {
        let sm = reference_sets::manifest(&root().join(set));
        for input in sm["inputs"].as_array().unwrap() {
            let path = input["path"].as_str().unwrap();
            let name = path.rsplit('/').next().unwrap().to_owned();
            expected.insert(name, input["sha256"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(expected.len(), 34);
    let mut transport = Transport::new();
    let mut images: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
    let mut gif = 0;
    let mut take = |files: &mut Vec<FileUnit>| {
        for f in files.drain(..) {
            *kinds.entry(f.kind().to_owned()).or_insert(0) += 1;
            if f.kind() != "lrit-image" {
                continue;
            }
            assert!(f.complete, "{}", f.name());
            let headers = LritHeaders::parse(f.content()).unwrap();
            let data = &f.content()[headers.len()..];
            if rice_compression(&headers).is_none() {
                // The NWS images: compression flag 1, NOAA compression 5, a GIF data field,
                // delivered as received.
                assert_eq!(noaa_header(&headers).unwrap().compression, 5);
                assert!(data.starts_with(b"GIF8"), "{}", f.name());
                gif += 1;
                continue;
            }
            // Decompressed: the corrected length is the image structure's size.
            let s = headers.image_structure().unwrap();
            assert_eq!(data.len(), usize::from(s.columns) * usize::from(s.lines));
            assert_eq!(headers.primary.data_field_bits, data.len() as u64 * 8);
            // goeslrit appends the segment number to the annotation of a segmented image.
            let name = match segment_identification(&headers) {
                Some(seg) => format!(
                    "{}_{:03}.lrit",
                    f.name().trim_end_matches(".lrit"),
                    seg.segment_number
                ),
                None => f.name().to_owned(),
            };
            images
                .entry(name)
                .or_default()
                .push(sha256_hex(f.content()));
        }
    };
    for v in raw.chunks(VCDU_OCTETS) {
        transport.vcdu(v);
        take(&mut transport.out);
    }
    let files = Arc::clone(&transport.files);
    let (mut rest, summary) = transport.finish();
    take(&mut rest);
    let status = files.snapshot().unwrap();
    println!(
        "{id}: {kinds:?}
{summary}"
    );
    let total: u64 = kinds.values().sum();
    let (min, max) = metric(&m, "lrit_files");
    assert!(
        min.is_none_or(|n| total >= n) && max.is_none_or(|n| total <= n),
        "{total} files"
    );
    for (name, sha) in &expected {
        assert_eq!(
            images.get(name).map(Vec::as_slice),
            Some(std::slice::from_ref(sha)),
            "{name}"
        );
    }
    assert_eq!(images.values().map(Vec::len).sum::<usize>(), 190);
    assert_eq!(gif, 6);
    assert_eq!(
        (
            status.files_decompressed,
            status.not_decompressed,
            status.decompression_failures,
            status.length_mismatches,
        ),
        (190, 6, 0, 0)
    );
}
