// SPDX-License-Identifier: GPL-3.0-or-later

//! The metadata, the pipeline and the stages (task 374) on **synthetic** signals: every item of the
//! contract; the conformance kit on each stage; the chain from samples to products against the files
//! that were sent; a break in the reception.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation
)]

use std::collections::BTreeMap;
use std::sync::Arc;

use swr_core::{ComplexUnit, PacketUnit, PerformanceProfile, ProfileId, SelectionReason, Unit};
use swr_plugin::testing::{check_stage, drive};
use swr_plugin::{
    BuildContext, DataKind, Endpoint, KnownCounters, NoActivity, PlatformTarget,
    PluginState, RegistryBuilder, Stage, StageStatus, WellKnown, resolve,
};
use swr_plugin_himawaricast::images::{HRIT_IMAGE, OTHER_FILE, PRODUCT_TYPES};
use swr_plugin_himawaricast::plugin::{CAPABILITIES, PROTOCOL, hardware_requirements, pipeline};
use swr_plugin_himawaricast::stages::{
    DEMOD_KIND, FEC_KIND, PRODUCTS_KIND, RECORD_KIND, TRANSPORT_KIND,
};
use swr_plugin_himawaricast::testing::{contents, image_segment, information, transmission};
use swr_plugin_himawaricast::{HimawariCastPlugin, PIPELINE_ID, PLUGIN_ID, stage_factories};

const RATE: f64 = 6_000_000.0;
const BLOCK: usize = 32_768;

fn build_at(kind: &str, input_rate: f64) -> Result<Box<dyn Stage>, swr_plugin::BuildError> {
    let factory = stage_factories()
        .into_iter()
        .find(|f| f.kind() == kind)
        .unwrap();
    let parameters = resolve(factory.parameters(), &BTreeMap::new()).unwrap();
    let profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
    factory.build(
        &parameters,
        &BuildContext {
            profile: &profile,
            input_rate,
        },
    )
}

fn build(kind: &str) -> Box<dyn Stage> {
    build_at(kind, RATE).unwrap()
}

fn run(stage: &mut dyn Stage, inputs: &[Unit]) -> Vec<Unit> {
    let driven = drive(stage, inputs, false);
    assert!(driven.fatal.is_none());
    driven.outputs.into_iter().map(|p| p.unit).collect()
}

/// The files sent, and the samples of the carrier in units of at most the block of the profile.
fn signal() -> (Vec<(String, Vec<u8>)>, Vec<Unit>) {
    let mut files: Vec<_> = (1..=10)
        .map(|n| {
            let name = format!("IMG_DK01IR1_202612231500_{n:03}.bz2");
            (name, image_segment(n, 10, 60, 6, |x, y| x * 3 + y * 5))
        })
        .collect();
    files.push(("notice.bz2".to_owned(), vec![0x5A; 5_000]));
    let bound = build(DEMOD_KIND).info().input.unwrap().max_unit;
    let units = transmission(&files, RATE)
        .chunks(BLOCK.min(bound))
        .map(|chunk| {
            let mut unit = ComplexUnit::with_bound(bound).unwrap();
            unit.extend(chunk).unwrap();
            unit.rate = RATE;
            Unit::Complex(unit)
        })
        .collect();
    (files, units)
}

fn names(products: &[Unit]) -> Vec<(&str, &str)> {
    products
        .iter()
        .map(|u| match u {
            Unit::File(f) => (f.name(), f.kind()),
            _ => panic!("not a file"),
        })
        .collect()
}

#[test]
fn every_item_is_declared_and_the_plugin_registers() {
    let plugin = HimawariCastPlugin::new(vec!["sat-a".to_owned()]);
    let mut builder = RegistryBuilder::new(Box::new(|_| Ok(())), PlatformTarget::current());
    assert_eq!(builder.register(&plugin), Ok(()));
    let registry = builder.build(Arc::new(NoActivity));
    let entry = registry.get(PLUGIN_ID).unwrap();
    assert_eq!(registry.state(entry), PluginState::Available);
    let info = entry.info().unwrap();
    assert_eq!(info.protocol, PROTOCOL);
    assert_eq!(info.capabilities, CAPABILITIES);
    assert_eq!(info.available_pipelines[0].id, PIPELINE_ID);
    assert_eq!(info.output_formats[..7], PRODUCT_TYPES);
    // What is not verified is said where the plugin is chosen.
    assert!(info.description.contains("Never tested on a real signal"));
    let needs = hardware_requirements();
    assert!((needs.min_sample_rate - 5_172_296.0).abs() < 1e-6);
    assert!((needs.min_bandwidth_hz - 3_103_377.6).abs() < 1e-6);
}

#[test]
fn the_pipeline_is_one_chain_through_a_factory_of_every_kind() {
    let pipeline = pipeline();
    let factories = stage_factories();
    for stage in &pipeline.stages {
        assert!(
            stage.kind.starts_with("engine.") || factories.iter().any(|f| f.kind() == stage.kind)
        );
    }
    assert_eq!(pipeline.links.len(), pipeline.stages.len() + 1);
    assert_eq!(pipeline.links[0].from, Endpoint::Source);
    assert_eq!(pipeline.links.last().unwrap().to, Endpoint::Sink);
    assert_eq!(pipeline.stages[0].inputs[0].kind, DataKind::Iq);
    for pair in pipeline.stages.windows(2) {
        assert_eq!(pair[0].outputs[0].kind, pair[1].inputs[0].kind);
    }
}

#[test]
fn a_sample_rate_that_does_not_fit_the_carrier_is_refused() {
    for rate in [2_560_000.0, 5_000_000.0, 25_000_000.0, 0.0] {
        let error = build_at(DEMOD_KIND, rate).err().unwrap();
        assert_eq!(error.code, "himawaricast.invalid_configuration");
        assert!(error.message.contains("sample rate"), "{}", error.message);
    }
    for rate in [5_250_000.0, 6_000_000.0, 10_000_000.0] {
        assert!(build_at(DEMOD_KIND, rate).is_ok());
    }
}

/// The conformance kit on every stage, each fed with the outputs of the one before, and the products
/// of the chain against the files sent.
#[test]
fn the_stages_conform_and_the_chain_gives_the_files_sent() {
    let (files, samples) = signal();
    let mut inputs = samples;
    for kind in [DEMOD_KIND, FEC_KIND, TRANSPORT_KIND] {
        let mut stage = build(kind);
        let outputs = run(stage.as_mut(), &inputs);
        assert!(!outputs.is_empty(), "{kind}");
        assert_eq!(stage.status(), StageStatus::Nominal, "{kind}");
        assert_eq!(stage.counters().data_errors, 0, "{kind}");
        // The frames that carry the first files are enough for the kit.
        let part = if kind == DEMOD_KIND { inputs.len() } else { 6 };
        let report = check_stage(&|| build(kind), &inputs[..part]);
        assert!(report.passed(), "{report}");
        inputs = outputs;
    }
    let mut stage = build(PRODUCTS_KIND);
    let products = run(stage.as_mut(), &inputs);
    assert_eq!(
        names(&products),
        [
            ("IMG_DK01IR1_202612231500.png", HRIT_IMAGE),
            ("IMG_DK01IR1_202612231500.png.record", RECORD_KIND),
            ("notice.bz2", OTHER_FILE),
            ("notice.bz2.record", RECORD_KIND),
        ]
    );
    let (Unit::File(image), Unit::File(notice)) = (&products[0], &products[2]) else {
        panic!("not files");
    };
    assert!(image.complete);
    assert_eq!(notice.content(), files[10].1);
    let mut known = KnownCounters::default();
    stage.known_counters(&mut known);
    assert_eq!(known.get(WellKnown::FilesReconstructed), Some(11));
    assert_eq!(known.get(WellKnown::ImagesReceived), Some(1));
}

fn packet_units(files: &[(String, Vec<u8>)]) -> Vec<Unit> {
    let mut units = Vec::new();
    for (file, (name, data)) in (1..).zip(files) {
        let contents = contents(file, data, 0);
        let parts = contents.len() as u32;
        let information = information(file, name, data.len(), parts);
        for datagram in std::iter::once(information).chain(contents) {
            let mut unit = PacketUnit::with_bound(4096).unwrap();
            unit.extend(&datagram).unwrap();
            units.push(Unit::Packet(unit));
        }
    }
    units
}

/// The products are made by another thread, so when one appears is not fixed: the kit gets files
/// whose image closes at the end of the stream.
#[test]
fn the_product_stage_passes_the_conformance_kit() {
    let files: Vec<_> = [1, 4]
        .map(|n| {
            let name = format!("IMG_DK01B09_202612231500_{n:03}.bz2");
            (name, image_segment(n, 10, 60, 6, |x, _| x))
        })
        .into();
    let report = check_stage(&|| build(PRODUCTS_KIND), &packet_units(&files));
    assert!(report.passed(), "{report}");
}

#[test]
fn a_refused_datagram_is_counted_and_a_reset_starts_again() {
    let file = [("a.bz2".to_owned(), vec![1; 2_000])];
    let mut stage = build(PRODUCTS_KIND);
    let mut units = packet_units(&file);
    let mut wrong = PacketUnit::with_bound(4096).unwrap();
    wrong.extend(&[9; 40]).unwrap();
    units.insert(1, Unit::Packet(wrong));
    let first = drive(stage.as_mut(), &units, false);
    assert_eq!((first.data_errors, first.outputs.len()), (1, 2));
    // A second run after a stop, and one after a reset in the middle of a file.
    stage.reset();
    assert_eq!(run(stage.as_mut(), &units[..2]).len(), 0);
    stage.reset();
    assert_eq!(run(stage.as_mut(), &packet_units(&file)).len(), 2);
}

/// Samples are missing in the middle: what was sent whole on either side is delivered, the file cut
/// by the break is not, and nothing wrong is.
#[test]
fn a_break_in_the_samples_costs_only_the_files_it_cuts() {
    let files: Vec<_> = (0_u8..8)
        .map(|n| (format!("file-{n}.bz2"), vec![n; 40_000]))
        .collect();
    let bound = build(DEMOD_KIND).info().input.unwrap().max_unit;
    let samples = transmission(&files, RATE);
    let (cut, after) = (samples.len() * 35 / 100, samples.len() * 37 / 100);
    let mut units = Vec::new();
    for part in [&samples[..cut], &samples[after..]] {
        for (n, chunk) in part.chunks(BLOCK.min(bound)).enumerate() {
            let mut unit = ComplexUnit::with_bound(bound).unwrap();
            unit.extend(chunk).unwrap();
            unit.header.discontinuity = n == 0 && !units.is_empty();
            units.push(Unit::Complex(unit));
        }
    }
    for kind in [DEMOD_KIND, FEC_KIND, TRANSPORT_KIND, PRODUCTS_KIND] {
        units = run(build(kind).as_mut(), &units);
    }
    let received: Vec<_> = names(&units)
        .into_iter()
        .filter(|(_, kind)| *kind == OTHER_FILE)
        .map(|(name, _)| name.to_owned())
        .collect();
    assert!(received.contains(&"file-0.bz2".to_owned()), "{received:?}");
    assert!(received.contains(&"file-7.bz2".to_owned()), "{received:?}");
    assert!((3..8).contains(&received.len()), "{received:?}");
    for unit in &units {
        let Unit::File(file) = unit else { continue };
        if let Some((_, sent)) = files.iter().find(|(name, _)| name == file.name()) {
            assert_eq!(file.content(), sent);
        }
    }
}
