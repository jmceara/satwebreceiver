// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference recording of task 288 (set `meteor-m2-lrpt-iq-72k-third-party`, Meteor-M N2
//! mode, QPSK 72k, third-party, external and not redistributable) through the demodulator and the
//! link decoder (task 289), then the packet decoder and the channel images (task 290), and through
//! the four stages of the plugin's pipeline as the engine runs them (task 291). Ignored by
//! default: the file is external. Run with
//! `cargo test --release -p swr-plugin-meteor-lrpt --test reference_recording -- --ignored --nocapture`
//! after placing the file as `tests/data/meteor-lrpt/README.md` says (or under
//! `$SWR_REFERENCE_DATA/<set>/external/`). An absent file fails with "Not executed".

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use swr_core::{Cf32, Cs16};
use swr_decoder::frame::FrameHeader;
use swr_plugin_meteor_lrpt::demod::{DemodConfig, Demodulator};
use swr_plugin_meteor_lrpt::image::{ChannelImages, FULL_BLOCK, ImageConfig};
use swr_plugin_meteor_lrpt::link::{CorrectedFrame, LinkConfig, LinkDecoder};
use swr_plugin_meteor_lrpt::packets::{PacketConfig, PacketDecoder};
use swr_plugin_meteor_lrpt::protocol::LrptMode;

const SET: &str = "meteor-m2-lrpt-iq-72k-third-party";
const FILE: &str = "external/meteor_m2_72k.wav";

fn path() -> PathBuf {
    let root = std::env::var_os("SWR_REFERENCE_DATA").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/meteor-lrpt"),
        PathBuf::from,
    );
    root.join(SET).join(FILE)
}

/// The samples and the rate of a 16-bit stereo (I, Q) WAV file: the `fmt ` and `data` chunks are
/// looked up, not assumed at fixed offsets.
fn read_wav(bytes: &[u8]) -> (u32, Vec<Cf32>) {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut at = 12;
    let mut rate = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        if id == b"fmt " {
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            assert_eq!((channels, bits), (2, 16), "16-bit I/Q expected");
            rate = Some(u32::from_le_bytes(body[4..8].try_into().unwrap()));
        } else if id == b"data" {
            let raw: Vec<Cs16> = body
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Cs16 {
                    i: i16::from_le_bytes([c[0], c[1]]),
                    q: i16::from_le_bytes([c[2], c[3]]),
                })
                .collect();
            let mut samples = vec![Cf32::default(); raw.len()];
            swr_dsp::cs16_to_cf32(&raw, &mut samples).unwrap();
            return (rate.unwrap(), samples);
        }
        at += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

#[derive(Default, Debug)]
struct Tally {
    frames: u64,
    valid: u64,
    phases: BTreeMap<u16, u64>,
    /// (version, spacecraft, virtual channel) of the valid frames.
    channels: BTreeMap<(u8, u8, u8), u64>,
    /// Frame counters of the first and the last valid frame.
    counters: Option<(u32, u32)>,
}

/// Measured on 2026-11-25 (task 289, `docs/modules/swr-plugin-meteor-lrpt.md#reference-recording`):
/// 924 frames, 922 valid, 2 uncorrectable at a 90° slip of the carrier loop, 2 lost, counters
/// 638 822 to 639 745 (the bounds of the manifest's `frames_valid` and `frames_uncorrectable`).
/// The bounds leave room for a change of the loops, not for a regression.
const MIN_VALID: u64 = 900;
const MAX_UNCORRECTABLE: u64 = 4;
const MAX_MEAN_ERROR_RATE: f64 = 0.002;

#[test]
#[ignore = "external reference recording (task 288); run with --ignored"]
fn ext_meteor_m2_reference_recording_decodes_to_corrected_frames() {
    let file = path();
    assert!(
        file.is_file(),
        "Not executed: {} is absent; obtain it as tests/data/meteor-lrpt/README.md says",
        file.display()
    );
    let bytes = std::fs::read(&file).unwrap();
    let (rate, samples) = read_wav(&bytes);
    assert_eq!(rate, 187_500);
    let mode = LrptMode::QPSK_72K;
    let mut demod = Demodulator::new(&mode, &DemodConfig::new(f64::from(rate))).unwrap();
    let mut link = LinkDecoder::new(&mode, &LinkConfig::default()).unwrap();
    let block = 65_536;
    let mut soft = vec![0i8; demod.max_outputs(block)];
    let mut tally = Tally::default();
    let mut offsets = Vec::new();
    for (k, chunk) in samples.chunks(block).enumerate() {
        let n = demod.process(chunk, &mut soft).unwrap();
        link.push(&soft[..n], &mut |f| {
            tally.frames += 1;
            *tally.phases.entry(f.phase.degrees()).or_default() += 1;
            if f.result.valid {
                tally.valid += 1;
                let h = FrameHeader::parse(f.data).unwrap();
                *tally
                    .channels
                    .entry((h.version, h.spacecraft_id, h.virtual_channel))
                    .or_default() += 1;
                let first = tally.counters.map_or(h.counter, |c| c.0);
                tally.counters = Some((first, h.counter));
            }
        });
        if k % 30 == 29 {
            offsets.push(demod.estimates().carrier_offset_hz.unwrap_or_default());
        }
    }
    let e = demod.estimates();
    let m = link.metrics();
    println!("{tally:?}");
    println!("carrier offset every 10.5 s (Hz): {offsets:.0?}");
    println!("final estimates: {e:?}");
    println!("{m:#?}");
    println!("mean Viterbi error rate: {:?}", m.mean_error_rate());

    assert!(e.carrier_locked && e.timing_locked, "{e:?}");
    assert!(tally.valid >= MIN_VALID, "{} valid frames", tally.valid);
    assert!(m.correction.frames_uncorrectable <= MAX_UNCORRECTABLE);
    assert!(m.mean_error_rate().unwrap() < MAX_MEAN_ERROR_RATE);
    // Every valid frame is on one virtual channel of a version-2 (AOS) structure.
    assert_eq!(tally.channels.len(), 1, "{:?}", tally.channels);
    // The counters of the valid frames and the frames counted lost cover the span exactly.
    let (first, last) = tally.counters.unwrap();
    assert_eq!(u64::from(last - first) + 1, tally.valid + m.frames_lost);
}

/// The recording through the demodulator and the link decoder, each corrected frame to `on_frame`.
fn decode_recording(on_frame: &mut dyn FnMut(&CorrectedFrame<'_>)) {
    let file = path();
    assert!(
        file.is_file(),
        "Not executed: {} is absent; obtain it as tests/data/meteor-lrpt/README.md says",
        file.display()
    );
    let (rate, samples) = read_wav(&std::fs::read(&file).unwrap());
    let mode = LrptMode::QPSK_72K;
    let mut demod = Demodulator::new(&mode, &DemodConfig::new(f64::from(rate))).unwrap();
    let mut link = LinkDecoder::new(&mode, &LinkConfig::default()).unwrap();
    let mut soft = vec![0i8; demod.max_outputs(65_536)];
    for chunk in samples.chunks(65_536) {
        let n = demod.process(chunk, &mut soft).unwrap();
        link.push(&soft[..n], &mut |f| on_frame(f));
    }
}

/// FNV-1a, 64 bits: a fingerprint of the pixels to notice any change of the decoded images.
fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// Measured on 2026-11-25 (task 290, `docs/modules/swr-plugin-meteor-lrpt.md#reference-recording`):
/// channels 1, 2 and 5 (APIDs 64, 65, 68), 85 line blocks (680 × 1568 pixels), every segment
/// received decoded. Gaps: the segments sent before the first frame (channel 1 and 12 of channel
/// 2 in the first block) and after the last (2 of channel 2, 14 of channel 5), and the 8 packets
/// of channel 1 lost with the 2 uncorrectable frames at the 90° slip. The images were inspected and match an
/// independent prototype of the decoder (see the module document).
const LINE_BLOCKS: usize = 85;
const SEGMENTS: [(u8, u64, u64); 3] = [(1, 1168, 22), (2, 1176, 14), (5, 1176, 14)];
/// Fingerprints of the three images as decoded on 2026-11-25 (the transform uses written-out
/// constants and a fixed order of operations, so they do not depend on the platform).
const FINGERPRINTS: [u64; 3] = [
    0x4e86_99eb_f706_db09,
    0xb78a_3ad1_8def_75e3,
    0x0f63_5acb_258d_fcc0,
];

#[test]
#[ignore = "external reference recording (task 288); run with --ignored"]
fn ext_meteor_m2_reference_recording_decodes_to_channel_images() {
    let mut packets = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut images = ChannelImages::new(&ImageConfig::default()).unwrap();
    let mut apids = BTreeMap::<u16, u64>::new();
    decode_recording(&mut |f| {
        packets.push_frame(f.data, f.result.valid, &mut |p| {
            *apids.entry(p.apid).or_default() += 1;
            images.push(p.apid, p.data);
        });
    });
    let metrics = packets.metrics();
    let counters = images.counters();
    println!("{metrics:#?}");
    println!("{counters:#?}");
    println!("packets per APID: {apids:?}");
    let out = std::env::var_os("SWR_LRPT_IMAGE_DIR").map(PathBuf::from);
    for image in images.channels() {
        let incomplete = image
            .coverage()
            .iter()
            .filter(|&&c| c != FULL_BLOCK)
            .count();
        println!(
            "channel {} ({} x {}): {} segments received, {} missing, {} incomplete line blocks, fingerprint {:016x}",
            image.channel(),
            image.width(),
            image.height(),
            image.segments_received(),
            image.segments_missing(),
            incomplete,
            fingerprint(image.pixels())
        );
        if let Some(dir) = &out {
            // A binary PGM (P5) to look at the image.
            let mut pgm = format!(
                "P5
{} {}
255
",
                image.width(),
                image.height()
            )
            .into_bytes();
            pgm.extend_from_slice(image.pixels());
            std::fs::write(
                dir.join(format!("meteor-m2-channel-{}.pgm", image.channel())),
                pgm,
            )
            .unwrap();
        }
    }

    assert_eq!(metrics.frames_uncorrectable, 2);
    // The 2 uncorrectable frames are the only gaps of the frame counter.
    assert_eq!(metrics.frames_lost, 2);
    assert_eq!(metrics.packets_lost, 8);
    assert_eq!((metrics.invalid_headers, metrics.boundary_errors), (0, 0));
    assert_eq!(
        (counters.invalid, counters.out_of_range, counters.duplicates),
        (0, 0, 0)
    );
    assert_eq!(images.line_blocks(), LINE_BLOCKS);
    let found: Vec<(u8, u64, u64)> = images
        .channels()
        .map(|i| (i.channel(), i.segments_received(), i.segments_missing()))
        .collect();
    assert_eq!(found, SEGMENTS);
    let prints: Vec<u64> = images.channels().map(|i| fingerprint(i.pixels())).collect();
    assert_eq!(prints, FINGERPRINTS);
    // The telemetry packet of each line block is the only other APID.
    assert_eq!(apids.keys().copied().collect::<Vec<_>>(), [64, 65, 68, 70]);
}

/// The recording through the four stages of the plugin's pipeline (task 291), built by their
/// factories with the `qpsk-72k` mode, as the engine runs them (units of the block size of the
/// Raspberry Pi 3 profile; the engine's conversion, DC and shift stages are left out: the samples
/// are already complex and centred). The result is that of the library components above.
#[test]
#[ignore = "external reference recording (task 288); run with --ignored"]
fn ext_meteor_m2_reference_recording_through_the_pipeline_stages() {
    use swr_core::{ComplexUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
    use swr_plugin::testing::drive;
    use swr_plugin::{BuildContext, ParameterValue, resolve};
    use swr_plugin_meteor_lrpt::protocol::MODE_QPSK_72K;
    use swr_plugin_meteor_lrpt::stages::{MODE_PARAMETER, PACKETS_PRODUCT};
    use swr_plugin_meteor_lrpt::{Reports, stage_factories};

    let file = path();
    assert!(
        file.is_file(),
        "Not executed: {} is absent; obtain it as tests/data/meteor-lrpt/README.md says",
        file.display()
    );
    let (rate, samples) = read_wav(&std::fs::read(&file).unwrap());
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    let piece = profile.count(swr_core::Parameter::BlockSizeSamples);
    let mut units: Vec<Unit> = samples
        .chunks(piece)
        .map(|chunk| {
            let mut unit = ComplexUnit::with_bound(piece).unwrap();
            unit.extend(chunk).unwrap();
            unit.rate = f64::from(rate);
            Unit::Complex(unit)
        })
        .collect();
    let reports = Reports::new(std::time::Duration::from_millis(10));
    let mode = BTreeMap::from([(
        MODE_PARAMETER.to_owned(),
        ParameterValue::Text(MODE_QPSK_72K.to_owned()),
    )]);
    let mut input_rate = f64::from(rate);
    for factory in stage_factories(&reports) {
        let given = if factory.parameters().iter().any(|p| p.key == MODE_PARAMETER) {
            mode.clone()
        } else {
            BTreeMap::new()
        };
        let parameters = resolve(factory.parameters(), &given).unwrap();
        let context = BuildContext {
            profile: &profile,
            input_rate,
        };
        let mut stage = factory.build(&parameters, &context).unwrap();
        input_rate = factory.output_rate(&parameters, input_rate);
        let driven = drive(stage.as_mut(), &units, false);
        assert_eq!(driven.data_errors, 0, "{}", factory.kind());
        units = driven.outputs.into_iter().map(|p| p.unit).collect();
    }
    let parts: Vec<&swr_core::FileUnit> = units
        .iter()
        .filter_map(|u| match u {
            Unit::File(f) if f.kind() == PACKETS_PRODUCT => Some(f),
            _ => None,
        })
        .collect();
    let packets = reports.packets.snapshot().unwrap();
    let progress = reports.images.snapshot().unwrap();
    println!("{packets:#?}");
    println!("{progress:#?}");
    assert_eq!(parts.len(), 1);
    assert!(!parts[0].complete, "8 packets are lost");
    assert_eq!(packets.packets, 3_604);
    assert_eq!(packets.packets_lost, 8);
    assert_eq!(progress.line_blocks, LINE_BLOCKS);
    let found: Vec<(u8, u64, u64)> = progress
        .channels
        .iter()
        .filter(|c| c.channel > 0)
        .map(|c| (c.channel, c.segments_received, c.segments_missing))
        .collect();
    assert_eq!(found, SEGMENTS);
}
