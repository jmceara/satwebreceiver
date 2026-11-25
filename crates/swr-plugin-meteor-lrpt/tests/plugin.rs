// SPDX-License-Identifier: GPL-3.0-or-later

//! The plugin metadata, its pipeline definition and its stage adapters (task 291), on
//! **synthetic** signals and passes (fixed seeds): every item of the plugin contract is declared
//! and valid; the pipeline is one chain from the source to the product sink through a factory of
//! every kind it names; each stage passes the conformance kit of `swr-plugin`; the `mode`
//! parameter selects the demodulation and coding (the same plugin with different profile modes);
//! and the four stages chained give exactly what the library components of tasks 289 and 290 give
//! on the same signal. The engine's validator and the registration in the application are tested
//! in `crates/app` (`src/plugins.rs`, `src/meteor_lrpt.rs`); the reference recording through the
//! stages is in `tests/reference_recording.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]

mod common;
#[rustfmt::skip]
#[path = "common/msumr_vectors.rs"]
mod msumr_vectors;
#[path = "common/pass.rs"]
mod pass;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use common::{Transmitter, iq, level};
use swr_core::{
    Cf32, ComplexUnit, FrameUnit, PacketUnit, Parameter, PerformanceProfile, ProfileId,
    SelectionReason, SoftBitsUnit, Unit,
};
use swr_plugin::testing::{check_stage, drive};
use swr_plugin::{
    BuildContext, DataKind, Endpoint, Field, NoActivity, ParameterIssue, ParameterValue,
    PlatformTarget, Plugin, PluginState, RegistryBuilder, Stage, StageFactory, resolve,
};
use swr_plugin_meteor_lrpt::demod::{DemodConfig, Demodulator};
use swr_plugin_meteor_lrpt::image::{ChannelImages, ImageConfig};
use swr_plugin_meteor_lrpt::link::{LinkConfig, LinkDecoder};
use swr_plugin_meteor_lrpt::packets::{PacketConfig, PacketDecoder};
use swr_plugin_meteor_lrpt::plugin::{
    CAPABILITIES, MODE_STAGES, OUTPUT_FORMATS, PROTOCOL, hardware_requirements, pipeline,
};
use swr_plugin_meteor_lrpt::protocol::{
    LrptMode, MODE_NAMES, MODE_OQPSK_72K, MODE_QPSK_72K, ROLL_OFF, SYMBOL_RATE,
};
use swr_plugin_meteor_lrpt::stages::{
    DEMOD_KIND, IMAGES_KIND, LINK_KIND, MODE_PARAMETER, PACKETS_KIND, PACKETS_PRODUCT, RECORD_KIND,
};
use swr_plugin_meteor_lrpt::{MeteorLrptPlugin, PIPELINE_ID, PLUGIN_ID, Reports, stage_factories};

/// Sample rate of the synthetic signals (`common::iq`).
const RATE: f64 = 180_000.0;
/// The image APIDs of the satellites in service (channels 1, 2 and 4).
const APIDS: [u16; 3] = [64, 65, 67];

fn profile() -> PerformanceProfile {
    PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None)
}

/// Samples per complex unit given to the demodulator stage: the block size of the profile, as the
/// conversion stage writes them.
fn piece() -> usize {
    profile().count(Parameter::BlockSizeSamples)
}

fn reports() -> Reports {
    Reports::new(Duration::from_millis(10))
}

/// The factory of `kind` among the plugin's.
fn factory(reports: &Reports, kind: &str) -> Arc<dyn StageFactory> {
    stage_factories(reports)
        .into_iter()
        .find(|f| f.kind() == kind)
        .unwrap()
}

/// A stage of `kind` built with the parameters `given` (defaults for the rest).
fn build(
    reports: &Reports,
    kind: &str,
    given: &[(&str, ParameterValue)],
    input_rate: f64,
) -> Box<dyn Stage> {
    let factory = factory(reports, kind);
    let given: BTreeMap<String, ParameterValue> = given
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let parameters = resolve(factory.parameters(), &given).unwrap();
    let profile = profile();
    let context = BuildContext {
        profile: &profile,
        input_rate,
    };
    factory.build(&parameters, &context).unwrap()
}

fn mode(name: &str) -> [(&'static str, ParameterValue); 1] {
    [(MODE_PARAMETER, ParameterValue::Text(name.to_owned()))]
}

fn complex_units(x: &[Cf32]) -> Vec<Unit> {
    let piece = piece();
    x.chunks(piece)
        .enumerate()
        .map(|(n, chunk)| {
            let mut unit = ComplexUnit::with_bound(piece).unwrap();
            unit.extend(chunk).unwrap();
            unit.rate = RATE;
            unit.header.sequence = n as u64;
            Unit::Complex(unit)
        })
        .collect()
}

/// Runs `stage` over `inputs` as the engine does and returns its outputs.
fn run(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    drive(stage, inputs, false)
        .outputs
        .into_iter()
        .map(|p| p.unit)
        .collect()
}

/// A synthetic pass of `blocks` line blocks of the three channels, as transfer frames, and its
/// IQ in `mode` (carrier offset 1.5 kHz falling by 300 Hz/s, Es/N0 8 dB per component).
fn pass_signal(mode: &LrptMode, blocks: usize) -> (pass::Pass, Vec<Cf32>) {
    let pass = pass::build(&(0..blocks).collect::<Vec<_>>(), &APIDS, 0, 1000);
    let mut tx = Transmitter::new(mode);
    let mut bits = Vec::new();
    for frame in &pass.frames {
        bits.extend(tx.encode(frame));
    }
    let x = iq(mode, &bits, 1_500.0, -300.0, 8.0);
    (pass, x)
}

// ---------------------------------------------------------------------------------------------
// Metadata and pipeline

#[test]
fn every_required_item_is_declared_and_the_plugin_registers() {
    let plugin = MeteorLrptPlugin::new(vec!["sat-a".to_owned(), "sat-b".to_owned()]);
    let metadata = plugin.metadata();
    assert_eq!(Field::ALL.len(), 13);
    assert!(metadata.id.is_some() && metadata.name.is_some() && metadata.version.is_some());
    assert!(metadata.description.is_some() && metadata.protocol.is_some());
    assert!(metadata.supported_satellites.is_some() && metadata.capabilities.is_some());
    assert!(metadata.hardware_requirements.is_some());
    assert!(metadata.configuration_parameters.is_some());
    assert!(metadata.available_pipelines.is_some() && metadata.output_formats.is_some());
    assert!(metadata.dependencies.is_some() && metadata.compatibility.is_some());

    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), PlatformTarget::current());
    assert_eq!(builder.register(&plugin), Ok(()));
    let registry = builder.build(Arc::new(NoActivity));
    let entry = registry.get(PLUGIN_ID).unwrap();
    assert_eq!(registry.state(entry), PluginState::Available);
    let info = entry.info().unwrap();
    assert_eq!(info.protocol, PROTOCOL);
    assert_eq!(info.supported_satellites, ["sat-a", "sat-b"]);
    assert_eq!(info.capabilities, CAPABILITIES);
    assert_eq!(info.output_formats, OUTPUT_FORMATS);
    assert_eq!(info.dependencies, []);
    assert_eq!(info.configuration_parameters, []);
    assert_eq!(info.available_pipelines.len(), 1);
    assert_eq!(info.available_pipelines[0].id, PIPELINE_ID);
    // Image files are task 302: no image product is declared before it exists.
    assert!(!info.capabilities.iter().any(|c| c == "image-products"));
    assert!(!info.output_formats.iter().any(|f| f.starts_with("image")));
    assert!(info.output_formats.iter().any(|f| f == PACKETS_PRODUCT));
}

#[test]
fn the_hardware_requirements_come_from_the_parameter_set() {
    let requirements = hardware_requirements();
    let sps = DemodConfig::new(1.0).samples_per_symbol as f64;
    assert!((requirements.min_sample_rate - sps * SYMBOL_RATE).abs() < 1e-6);
    assert!((requirements.min_bandwidth_hz - SYMBOL_RATE * (1.0 + ROLL_OFF)).abs() < 1e-6);
    assert!(requirements.min_bandwidth_hz < requirements.min_sample_rate);
    assert_eq!(requirements.platforms, []);
}

#[test]
fn the_pipeline_is_one_chain_through_a_factory_of_every_plugin_kind() {
    let pipeline = pipeline();
    let factories = stage_factories(&reports());
    let kinds: BTreeSet<&str> = factories.iter().map(|f| f.kind()).collect();
    assert_eq!(
        kinds,
        BTreeSet::from([DEMOD_KIND, LINK_KIND, PACKETS_KIND, IMAGES_KIND])
    );
    for stage in &pipeline.stages {
        assert!(
            stage.kind.starts_with("engine.") || kinds.contains(stage.kind.as_str()),
            "{}",
            stage.kind
        );
    }
    // Source → each stage in order → sink, kinds matching on every link.
    assert_eq!(pipeline.links.len(), pipeline.stages.len() + 1);
    assert_eq!(pipeline.links[0].from, Endpoint::Source);
    assert_eq!(pipeline.links.last().unwrap().to, Endpoint::Sink);
    assert_eq!(pipeline.stages[0].inputs[0].kind, DataKind::Iq);
    assert_eq!(
        pipeline.stages.last().unwrap().outputs[0].kind,
        DataKind::Products
    );
    for pair in pipeline.stages.windows(2) {
        assert_eq!(pair[0].outputs[0].kind, pair[1].inputs[0].kind);
    }
    // The stages the profile mode reaches exist and declare the parameter.
    for id in MODE_STAGES {
        let stage = pipeline.stages.iter().find(|s| s.id == id).unwrap();
        let factory = factories.iter().find(|f| f.kind() == stage.kind).unwrap();
        let parameter = factory
            .parameters()
            .iter()
            .find(|p| p.key == MODE_PARAMETER)
            .unwrap();
        assert_eq!(
            parameter.default,
            ParameterValue::Text(MODE_OQPSK_72K.to_owned())
        );
    }
}

#[test]
fn a_mode_the_plugin_does_not_have_is_refused_before_the_build() {
    let factory = factory(&reports(), DEMOD_KIND);
    let given = BTreeMap::from([(
        MODE_PARAMETER.to_owned(),
        ParameterValue::Text("bpsk-80k".to_owned()),
    )]);
    let issues = resolve(factory.parameters(), &given).unwrap_err();
    assert!(matches!(&issues[0], ParameterIssue::NotAChoice(k) if k == MODE_PARAMETER));
    for name in MODE_NAMES {
        assert!(LrptMode::named(name).is_some());
    }
    assert!(LrptMode::named("bpsk-80k").is_none());
    // A sample rate that is not an integer is refused with the parameter named.
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile = profile();
    let refused = factory
        .build(
            &parameters,
            &BuildContext {
                profile: &profile,
                input_rate: 180_000.5,
            },
        )
        .err()
        .unwrap();
    assert_eq!(refused.code, "meteor_lrpt.invalid_configuration");
}

// ---------------------------------------------------------------------------------------------
// Conformance kit

#[test]
fn the_demodulator_stage_passes_the_conformance_kit() {
    let mode_ = LrptMode::OQPSK_72K;
    let (_, bits) = common::stream(&mode_, 3, 11);
    let x = iq(&mode_, &bits, 500.0, 0.0, 10.0);
    let inputs = complex_units(&x);
    let reports = reports();
    let result = check_stage(
        &|| build(&reports, DEMOD_KIND, &[], RATE),
        &inputs[..inputs.len().min(48)],
    );
    assert!(result.passed(), "{result}");
    assert!(reports.demod.snapshot().is_some());
}

#[test]
fn the_link_stage_passes_the_conformance_kit() {
    let mode_ = LrptMode::OQPSK_72K;
    let (_, bits) = common::stream(&mode_, 6, 12);
    let soft: Vec<i8> = bits.iter().map(|&b| (level(b) * 50.0) as i8).collect();
    let inputs: Vec<Unit> = soft
        .chunks(8192)
        .map(|chunk| {
            let mut unit = SoftBitsUnit::with_bound(8192).unwrap();
            unit.extend(chunk).unwrap();
            Unit::SoftBits(unit)
        })
        .collect();
    let reports = reports();
    let result = check_stage(&|| build(&reports, LINK_KIND, &[], 0.0), &inputs);
    assert!(result.passed(), "{result}");
    let frames = run(build(&reports, LINK_KIND, &[], 0.0).as_mut(), &inputs);
    assert!(frames.len() >= 4, "{} frames", frames.len());
    assert!(
        frames
            .iter()
            .all(|f| matches!(f, Unit::Frame(u) if u.corrected == Some(true)))
    );
}

/// The frames of a synthetic pass as the link stage writes them.
fn frame_units(pass: &pass::Pass) -> Vec<Unit> {
    pass.frames
        .iter()
        .map(|frame| {
            let mut unit = FrameUnit::with_bound(frame.len()).unwrap();
            unit.set(frame).unwrap();
            unit.corrected = Some(true);
            Unit::Frame(unit)
        })
        .collect()
}

#[test]
fn the_packets_stage_passes_the_conformance_kit_and_writes_whole_packets() {
    let pass = pass::build(&[0, 1], &APIDS, 0, 1000);
    let inputs = frame_units(&pass);
    let reports = reports();
    let result = check_stage(&|| build(&reports, PACKETS_KIND, &[], 0.0), &inputs);
    assert!(result.passed(), "{result}");
    let packets = run(build(&reports, PACKETS_KIND, &[], 0.0).as_mut(), &inputs);
    // 14 segments of 3 channels per block and one telemetry packet per block; idle not written.
    assert_eq!(packets.len(), 2 * (3 * 14 + 1));
    for unit in &packets {
        let Unit::Packet(p) = unit else { panic!() };
        let apid = u32::from(u16::from_be_bytes([p.payload()[0], p.payload()[1]]) & 0x7FF);
        assert_eq!(p.application, apid);
        assert_eq!(p.channel, 5);
        let length = usize::from(u16::from_be_bytes([p.payload()[4], p.payload()[5]])) + 7;
        assert_eq!(p.payload().len(), length);
    }
    assert_eq!(reports.packets.snapshot().unwrap().packets, 86);
}

/// The packets of a synthetic pass as the packets stage writes them.
fn packet_units(pass: &pass::Pass) -> Vec<Unit> {
    let mut decoder = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut units = Vec::new();
    for frame in &pass.frames {
        decoder.push_frame(frame, true, &mut |p| {
            let mut unit = PacketUnit::with_bound(4096).unwrap();
            unit.extend(p.bytes).unwrap();
            unit.channel = u32::from(p.virtual_channel);
            unit.application = u32::from(p.apid);
            units.push(Unit::Packet(unit));
        });
    }
    units
}

#[test]
fn the_images_stage_passes_the_conformance_kit_and_writes_the_packets_product() {
    let pass = pass::build(&[0, 1, 2], &APIDS, 0, 1000);
    let inputs = packet_units(&pass);
    let reports = reports();
    let result = check_stage(&|| build(&reports, IMAGES_KIND, &[], 0.0), &inputs);
    assert!(result.passed(), "{result}");
    let products = run(build(&reports, IMAGES_KIND, &[], 0.0).as_mut(), &inputs);
    // One part (product and record) at the end of the pass.
    assert_eq!(products.len(), 2);
    let (Unit::File(part), Unit::File(record)) = (&products[0], &products[1]) else {
        panic!()
    };
    assert_eq!(part.kind(), PACKETS_PRODUCT);
    assert_eq!(part.name(), "lrpt-packets-000.ccsds");
    assert!(part.complete);
    let expected: Vec<u8> = inputs
        .iter()
        .flat_map(|u| match u {
            Unit::Packet(p) => p.payload().to_vec(),
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(part.content(), expected.as_slice());
    assert_eq!(record.kind(), RECORD_KIND);
    assert_eq!(record.name(), "lrpt-packets-000.ccsds.record");
    let text = std::str::from_utf8(record.content()).unwrap();
    assert!(text.starts_with("format=swr-product-record/1\n"), "{text}");
    assert!(
        text.contains("type=lrpt-packets\nstatus=complete\n"),
        "{text}"
    );
    assert!(
        text.contains(&format!("lrpt.packets={}\n", inputs.len())),
        "{text}"
    );
    // Every segment of the three channels placed: the progress published at the end.
    let progress = reports.images.snapshot().unwrap();
    assert_eq!(progress.counters.placed, 3 * 3 * 14);
    assert_eq!(progress.line_blocks, 3);
    let channels: Vec<u8> = progress
        .channels
        .iter()
        .map(|c| c.channel)
        .filter(|&c| c > 0)
        .collect();
    assert_eq!(channels, [1, 2, 4]);
    assert!(
        progress
            .channels
            .iter()
            .filter(|c| c.channel > 0)
            .all(|c| c.segments_received == 42 && c.segments_missing == 0)
    );
}

#[test]
fn the_packets_product_is_split_into_parts_and_marks_lost_packets() {
    // About 16 kB of packets per line block: 100 blocks are two parts of 1 MiB.
    let pass = pass::build(&(0..100).collect::<Vec<_>>(), &APIDS, 0, 1000);
    let mut inputs = packet_units(&pass);
    // A packet lost on the shared counter: the next one carries the gap.
    inputs.remove(5);
    if let Unit::Packet(p) = &mut inputs[5] {
        p.header.gap = Some(swr_core::Gap {
            missing: Some(1),
            estimate: false,
        });
        p.header.discontinuity = true;
    }
    let total: usize = inputs.iter().map(Unit::len).sum();
    let reports = reports();
    let part: usize = 1 << 20;
    let products = run(
        build(
            &reports,
            IMAGES_KIND,
            &[("part_octets", ParameterValue::Integer(1 << 20))],
            0.0,
        )
        .as_mut(),
        &inputs,
    );
    let parts: Vec<&swr_core::FileUnit> = products
        .iter()
        .filter_map(|u| match u {
            Unit::File(f) if f.kind() == PACKETS_PRODUCT => Some(f),
            _ => None,
        })
        .collect();
    let expected_parts = total.div_ceil(part);
    assert!(expected_parts >= 2, "{total} octets");
    assert_eq!(parts.len(), expected_parts);
    assert_eq!(products.len(), 2 * expected_parts);
    assert!(parts.iter().all(|p| p.content().len() <= part));
    assert_eq!(
        parts.iter().map(|p| p.content().len()).sum::<usize>(),
        total
    );
    assert!(!parts[0].complete, "the part with the gap is incomplete");
    assert!(parts[1..].iter().all(|p| p.complete));
}

// ---------------------------------------------------------------------------------------------
// The same plugin, different profile modes

#[test]
fn the_profile_mode_selects_the_demodulation_and_coding_of_the_stages() {
    for (signal, other) in [
        (MODE_OQPSK_72K, MODE_QPSK_72K),
        (MODE_QPSK_72K, MODE_OQPSK_72K),
    ] {
        let lrpt = LrptMode::named(signal).unwrap();
        // The signal of the library's chain test (`tests/link.rs`): 24 frames, offset 1.5 kHz
        // falling by 300 Hz/s, Es/N0 8 dB per component.
        let (sent, bits) = common::stream(&lrpt, 24, 21);
        let x = iq(&lrpt, &bits, 1_500.0, -300.0, 8.0);
        let inputs = complex_units(&x);
        let valid = |name: &str| {
            let reports = reports();
            let mut demod = build(&reports, DEMOD_KIND, &mode(name), RATE);
            let mut link = build(&reports, LINK_KIND, &mode(name), 0.0);
            let soft = run(demod.as_mut(), &inputs);
            run(link.as_mut(), &soft)
                .into_iter()
                .filter_map(|u| match u {
                    Unit::Frame(f) if f.corrected == Some(true) => Some(f.data().to_vec()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let matching = valid(signal);
        assert!(matching.len() >= 18, "{signal}: {} valid", matching.len());
        assert!(matching.iter().all(|f| sent.contains(f)), "{signal}");
        assert!(valid(other).is_empty(), "{signal} decoded as {other}");
    }
}

// ---------------------------------------------------------------------------------------------
// The stages chained against the library components

#[test]
fn the_chained_stages_give_what_the_library_components_give() {
    // The mode of the satellites in service (the stages' default).
    let lrpt = LrptMode::OQPSK_72K;
    let (pass, x) = pass_signal(&lrpt, 6);
    let mode_name = [(
        MODE_PARAMETER,
        ParameterValue::Text(MODE_OQPSK_72K.to_owned()),
    )];

    // The library components of tasks 289 and 290 on the same samples.
    let mut demod = Demodulator::new(&lrpt, &DemodConfig::new(RATE)).unwrap();
    let mut link = LinkDecoder::new(&lrpt, &LinkConfig::default()).unwrap();
    let mut packets = PacketDecoder::new(&PacketConfig::default()).unwrap();
    let mut images = ChannelImages::new(&ImageConfig::default()).unwrap();
    let mut expected = Vec::new();
    let mut soft = vec![0i8; demod.max_outputs(piece())];
    for chunk in x.chunks(piece()) {
        let n = demod.process(chunk, &mut soft).unwrap();
        link.push(&soft[..n], &mut |f| {
            packets.push_frame(f.data, f.result.valid, &mut |p| {
                expected.extend_from_slice(p.bytes);
                images.push(p.apid, p.data);
            });
        });
    }

    // The four stages of the pipeline, as the engine runs them.
    let reports = reports();
    let mut units = complex_units(&x);
    for (kind, given, rate) in [
        (DEMOD_KIND, &mode_name[..], RATE),
        (LINK_KIND, &mode_name[..], 0.0),
        (PACKETS_KIND, &[][..], 0.0),
        (IMAGES_KIND, &[][..], 0.0),
    ] {
        let mut stage = build(&reports, kind, given, rate);
        units = run(stage.as_mut(), &units);
    }
    let Unit::File(part) = &units[0] else {
        panic!()
    };
    assert_eq!(units.len(), 2);
    assert_eq!(part.content(), expected.as_slice());
    let progress = reports.images.snapshot().unwrap();
    assert_eq!(progress.counters, images.counters());
    assert_eq!(progress.line_blocks, images.line_blocks());
    // Acquisition takes the first frames; most of the pass is received.
    let sent = pass.segments.len() as u64;
    assert!(progress.counters.placed * 4 >= sent * 3, "{progress:?}");
    let link = reports.link.snapshot().unwrap();
    assert_eq!(link.correction.frames_uncorrectable, 0, "{link:?}");
    let demod = reports.demod.snapshot().unwrap();
    assert!(demod.carrier_locked && demod.timing_locked, "{demod:?}");
}

/// Task 305: the structured synthetic pass decodes in both modes with carrier offsets and a
/// Doppler ramp. Before the fix the offset-QPSK chain decoded none of its frames with an offset of
/// 500 Hz or more (found by task 291): its carrier loop settled at 90°, where the link decoder
/// rotated pairs whose components the demodulator had re-aligned the wrong way.
#[test]
fn a_structured_pass_decodes_in_both_modes_with_carrier_offsets_and_a_doppler_ramp() {
    let pass = pass::build(&[0, 1], &APIDS, 0, 1000);
    for lrpt in [LrptMode::OQPSK_72K, LrptMode::QPSK_72K] {
        let mut tx = Transmitter::new(&lrpt);
        let mut bits = Vec::new();
        for frame in &pass.frames {
            bits.extend(tx.encode(frame));
        }
        for (offset, ramp, es_n0) in [
            (500.0, 0.0, 15.0),
            (-3_000.0, 0.0, 10.0),
            (1_500.0, -300.0, 8.0),
        ] {
            let x = iq(&lrpt, &bits, offset, ramp, es_n0);
            let mut demod = Demodulator::new(&lrpt, &DemodConfig::new(RATE)).unwrap();
            let mut link = LinkDecoder::new(&lrpt, &LinkConfig::default()).unwrap();
            let mut out = vec![0i8; demod.max_outputs(x.len())];
            let n = demod.process(&x, &mut out).unwrap();
            let mut valid = 0;
            link.push(&out[..n], &mut |f| valid += usize::from(f.result.valid));
            // Acquisition takes the first frames.
            assert!(
                valid + 4 >= pass.frames.len(),
                "{:?} {offset} Hz {ramp} Hz/s: {valid} of {}",
                lrpt.modulation,
                pass.frames.len()
            );
        }
    }
}
