// SPDX-License-Identifier: GPL-3.0-or-later

//! Stage management (docs/modules/swr-pipeline.md#stage-management): building an instance from a
//! definition, atomic failure, parameters and run-time changes, and the engine catalog against the
//! conformance kit and the wrapped `swr-dsp` blocks. No hardware.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use swr_core::{
    BlockMetadata, BlockPool, Cf32, ComplexUnit, Cs16, ErrorClass, IqBlock, OsFamily, Parameter,
    Platform, PlatformDescription, PlatformInfo, ProfileOverrides, Unit,
};
use swr_pipeline::catalog::{Catalog, factories};
use swr_pipeline::{
    BuildFailure, BuildRequest, ChangeError, PipelineGraph, StageRegistry, StageValues, build,
    validate,
};
use swr_plugin::testing::{PassThrough, check_stage, drive};
use swr_plugin::{
    BuildContext, BuildError, CONTRACT_VERSION, CapacityClass, ContractVersion, DataKind, Endpoint,
    LinkCapacity, LinkDescriptor, Outcome, Output, ParameterDescriptor, ParameterError,
    ParameterSet, ParameterValue, PipelineDescriptor, PortDescriptor, Requirement, Stage,
    StageCounters, StageDescriptor, StageFactory, StageInfo, Version, resolve,
};

const RATE: f64 = 2_000_000.0;

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    )
}

/// source → stages (in order, each one input and one output) with the given kinds.
fn chain(stages: &[(&str, &str, DataKind, DataKind)]) -> PipelineGraph {
    let mut links = Vec::new();
    let mut previous = Endpoint::Source;
    for (id, _, _, _) in stages {
        links.push(LinkDescriptor::new(
            previous,
            Endpoint::stage(*id, "in"),
            LinkCapacity::Class(CapacityClass::Processing),
        ));
        previous = Endpoint::stage(*id, "out");
    }
    validate(&PipelineDescriptor {
        id: "test".to_owned(),
        name: "Test".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        // The chain ends at the last stage: its output is not linked.
        stages: stages
            .iter()
            .enumerate()
            .map(|(n, (id, kind, input, output))| StageDescriptor {
                id: (*id).to_owned(),
                kind: (*kind).to_owned(),
                inputs: vec![PortDescriptor::new("in", *input)],
                outputs: if n + 1 == stages.len() {
                    Vec::new()
                } else {
                    vec![PortDescriptor::new("out", *output)]
                },
            })
            .collect(),
        links,
    })
    .unwrap_or_else(|e| panic!("{:?}", e.issues()))
}

fn catalog_chain() -> PipelineGraph {
    chain(&[
        ("convert", "engine.convert", DataKind::Iq, DataKind::Complex),
        (
            "dc",
            "engine.dc_block",
            DataKind::Complex,
            DataKind::Complex,
        ),
        (
            "shift",
            "engine.frequency_shift",
            DataKind::Complex,
            DataKind::Complex,
        ),
        (
            "filter",
            "engine.lowpass",
            DataKind::Complex,
            DataKind::Complex,
        ),
        (
            "resample",
            "engine.resample",
            DataKind::Complex,
            DataKind::Complex,
        ),
    ])
}

fn values(pairs: &[(&str, &str, ParameterValue)]) -> StageValues {
    let mut values = StageValues::new();
    for (stage, key, value) in pairs {
        values
            .entry((*stage).to_owned())
            .or_default()
            .insert((*key).to_owned(), value.clone());
    }
    values
}

fn build_with(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    values: &StageValues,
) -> Result<swr_pipeline::Instance, BuildFailure> {
    let platform = platform();
    build(
        &BuildRequest {
            graph,
            values,
            profile: platform.profile(),
            source_rate: RATE,
        },
        registry,
    )
}

#[test]
fn a_catalog_chain_is_built_in_one_call_with_its_inventory() {
    let registry = StageRegistry::with_catalog();
    assert_eq!(
        registry.kinds(),
        [
            "engine.convert",
            "engine.dc_block",
            "engine.frequency_shift",
            "engine.lowpass",
            "engine.resample"
        ]
    );
    let instance = build_with(
        &catalog_chain(),
        &registry,
        &values(&[
            ("shift", "shift_hz", ParameterValue::Float(-12_500.0)),
            ("resample", "interpolation", ParameterValue::Integer(2)),
            ("resample", "decimation", ParameterValue::Integer(5)),
        ]),
    )
    .unwrap();
    assert_eq!(instance.len(), 5);
    let inventory = instance.inventory();
    assert_eq!(inventory[2].kind, "engine.frequency_shift");
    assert_eq!(inventory[2].contract, swr_plugin::STAGE_CONTRACT);
    let shift = &inventory[2].parameters[0];
    assert_eq!(shift.value, ParameterValue::Float(-12_500.0));
    assert_eq!(shift.descriptor.unit.as_deref(), Some("Hz"));
    assert!(shift.descriptor.live);
    // Every parameter of every catalog stage has a descriptor with type, range and default.
    for factory in factories() {
        for d in factory.parameters() {
            assert!(swr_plugin::check_value(d, &d.default).is_ok(), "{}", d.key);
            assert!(d.description_key.starts_with("stage.engine."));
        }
    }
    // The filter's default passband fits 2 MS/s; the default parameters were filled in.
    let filter = &inventory[3].parameters;
    assert_eq!(filter.len(), 3);
}

/// A factory of test stages that counts its live stages, fails on demand, and declares a
/// requirement or a contract version.
struct Probe {
    kind: &'static str,
    live: Arc<AtomicUsize>,
    fail: bool,
    contract: ContractVersion,
    requirements: Vec<Requirement>,
    parameters: Vec<ParameterDescriptor>,
}

impl Probe {
    fn new(kind: &'static str, live: &Arc<AtomicUsize>) -> Self {
        Self {
            kind,
            live: Arc::clone(live),
            fail: false,
            contract: swr_plugin::STAGE_CONTRACT,
            requirements: Vec::new(),
            parameters: Vec::new(),
        }
    }
}

struct Alive {
    inner: PassThrough,
    info: StageInfo,
    live: Arc<AtomicUsize>,
}

impl Drop for Alive {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Stage for Alive {
    fn info(&self) -> &StageInfo {
        &self.info
    }
    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        self.inner.process(input, output)
    }
    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.inner.flush(output)
    }
    fn reset(&mut self) {
        self.inner.reset();
    }
    fn apply(&mut self, _: &str, _: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }
    fn counters(&self) -> StageCounters {
        self.inner.counters()
    }
}

impl StageFactory for Probe {
    fn kind(&self) -> &str {
        self.kind
    }
    fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }
    fn requirements(&self) -> &[Requirement] {
        &self.requirements
    }
    fn build(&self, _: &ParameterSet, _: &BuildContext<'_>) -> Result<Box<dyn Stage>, BuildError> {
        if self.fail {
            return Err(BuildError {
                code: "pipeline.stage_build_failed",
                message: "the probe failed as asked".to_owned(),
            });
        }
        self.live.fetch_add(1, Ordering::SeqCst);
        let inner = PassThrough::new(DataKind::Iq, 64);
        let mut info = inner.info().clone();
        self.kind.clone_into(&mut info.kind);
        info.contract = self.contract;
        Ok(Box::new(Alive {
            inner,
            info,
            live: Arc::clone(&self.live),
        }))
    }
}

#[test]
fn a_failure_at_the_nth_stage_leaves_no_stage_alive() {
    let live = Arc::new(AtomicUsize::new(0));
    let mut registry = StageRegistry::new();
    registry
        .register(Arc::new(Probe::new("test.a", &live)))
        .unwrap();
    registry
        .register(Arc::new(Probe::new("test.b", &live)))
        .unwrap();
    let mut failing = Probe::new("test.c", &live);
    failing.fail = true;
    registry.register(Arc::new(failing)).unwrap();
    let graph = chain(&[
        ("s0", "test.a", DataKind::Iq, DataKind::Iq),
        ("s1", "test.b", DataKind::Iq, DataKind::Iq),
        ("s2", "test.c", DataKind::Iq, DataKind::Iq),
    ]);
    let failure = build_with(&graph, &registry, &StageValues::new()).unwrap_err();
    assert_eq!(failure.stage(), "s2");
    assert_eq!(failure.code(), "pipeline.stage_build_failed");
    assert_eq!(
        live.load(Ordering::SeqCst),
        0,
        "the two stages built were dropped"
    );
}

#[test]
fn missing_factories_requirements_contracts_and_ports_are_refused_with_the_stage() {
    let live = Arc::new(AtomicUsize::new(0));
    let mut registry = StageRegistry::with_catalog();
    let mut demanding = Probe::new("test.demanding", &live);
    demanding.requirements = vec![Requirement {
        parameter: Parameter::FftMaxSize,
        minimum: u32::MAX,
    }];
    registry.register(Arc::new(demanding)).unwrap();
    let mut old = Probe::new("test.old", &live);
    old.contract = ContractVersion { major: 2, minor: 0 };
    registry.register(Arc::new(old)).unwrap();
    assert!(
        registry
            .register(Arc::new(Probe::new("test.old", &live)))
            .is_err()
    );

    let missing = chain(&[("x", "plugin.unknown", DataKind::Iq, DataKind::Iq)]);
    let failure = build_with(&missing, &registry, &StageValues::new()).unwrap_err();
    assert_eq!(failure.class(), ErrorClass::NotImplemented);
    assert_eq!(failure.stage(), "x");

    let demanding = chain(&[("d", "test.demanding", DataKind::Iq, DataKind::Iq)]);
    let failure = build_with(&demanding, &registry, &StageValues::new()).unwrap_err();
    assert_eq!(failure.class(), ErrorClass::Unsupported);
    assert!(failure.to_string().contains("fftMaxSize"));

    let old = chain(&[("o", "test.old", DataKind::Iq, DataKind::Iq)]);
    let failure = build_with(&old, &registry, &StageValues::new()).unwrap_err();
    assert_eq!(failure.code(), "pipeline.contract_mismatch");

    // The definition says the converter gives real samples; the built stage gives complex ones.
    let wrong = chain(&[
        ("c", "engine.convert", DataKind::Iq, DataKind::Real),
        ("p", "engine.dc_block", DataKind::Real, DataKind::Real),
    ]);
    let failure = build_with(&wrong, &registry, &StageValues::new()).unwrap_err();
    assert_eq!(failure.code(), "pipeline.stage_port_mismatch");
    assert_eq!(live.load(Ordering::SeqCst), 0);
}

#[test]
fn parameters_are_validated_before_any_stage_is_built() {
    let registry = StageRegistry::with_catalog();
    let graph = catalog_chain();
    let failure = build_with(
        &graph,
        &registry,
        &values(&[
            ("filter", "attenuation_db", ParameterValue::Float(500.0)),
            ("filter", "taps", ParameterValue::Integer(3)),
            (
                "dc",
                "time_constant_s",
                ParameterValue::Text("x".to_owned()),
            ),
        ]),
    )
    .unwrap_err();
    // The first stage in order with a problem is reported, with every issue it has.
    assert_eq!(failure.stage(), "dc");
    assert_eq!(failure.code(), "pipeline.invalid_parameters");
    let failure = build_with(
        &graph,
        &registry,
        &values(&[("filter", "taps", ParameterValue::Integer(3))]),
    )
    .unwrap_err();
    let BuildFailure::Parameters { issues, .. } = &failure else {
        panic!("{failure:?}")
    };
    assert_eq!(issues[0].code(), "pipeline.unknown_parameter");
    assert!(failure.to_string().contains("taps"));
    let failure = build_with(
        &graph,
        &registry,
        &values(&[("ghost", "x", ParameterValue::Bool(true))]),
    )
    .unwrap_err();
    assert_eq!(failure.code(), "pipeline.unknown_stage_values");
    // A value the block itself refuses at this rate is a build failure naming the parameter.
    let failure = build_with(
        &graph,
        &registry,
        &values(&[("shift", "shift_hz", ParameterValue::Float(3e6))]),
    )
    .unwrap_err();
    assert_eq!(failure.stage(), "shift");
    assert!(failure.to_string().contains("shift_hz"));
}

#[test]
fn run_time_changes_are_checked_and_applied_at_a_batch_boundary() {
    let registry = StageRegistry::with_catalog();
    let mut instance = build_with(&catalog_chain(), &registry, &StageValues::new()).unwrap();
    let control = instance.control();
    instance.set_running(true);
    assert_eq!(
        control.request("filter", "passband_hz", ParameterValue::Float(1e5)),
        Err(ChangeError::RestartRequired("passband_hz".to_owned()))
    );
    assert!(matches!(
        control.request("shift", "shift_hz", ParameterValue::Integer(5)),
        Err(ChangeError::Parameter(_))
    ));
    assert!(matches!(
        control.request("nobody", "shift_hz", ParameterValue::Float(5.0)),
        Err(ChangeError::UnknownStage(_))
    ));
    control
        .request("shift", "shift_hz", ParameterValue::Float(25_000.0))
        .unwrap();
    // Not applied until the executor reaches a batch boundary.
    assert_eq!(
        instance.inventory()[2].parameters[0].value,
        ParameterValue::Float(0.0)
    );
    let applied = instance.apply_pending();
    assert_eq!(applied.applied, 1);
    assert_eq!(
        instance.inventory()[2].parameters[0].value,
        ParameterValue::Float(25_000.0)
    );
    // Stopped, a restart-only parameter may be queued.
    instance.set_running(false);
    control
        .request("filter", "passband_hz", ParameterValue::Float(1e5))
        .unwrap();
    // The queue is bounded.
    let mut busy = false;
    for _ in 0..=swr_pipeline::CHANGE_QUEUE {
        if control.request("shift", "shift_hz", ParameterValue::Float(1.0))
            == Err(ChangeError::Busy)
        {
            busy = true;
        }
    }
    assert!(busy);
    let applied = instance.apply_pending();
    // The catalog's filter takes its passband at build only: the stage refuses the change.
    assert_eq!(
        applied.refused,
        [("filter".to_owned(), "passband_hz".to_owned())]
    );
}

fn complex_blocks(count: usize, len: usize) -> Vec<Unit> {
    (0..count)
        .map(|n| {
            let mut unit = ComplexUnit::with_bound(len).unwrap();
            unit.header.sequence = n as u64;
            unit.rate = RATE;
            let samples: Vec<Cf32> = (0..len)
                .map(|i| {
                    let t = (n * len + i) as f32;
                    Cf32::new((t * 0.01).cos() + 0.2, (t * 0.01).sin() - 0.1)
                })
                .collect();
            unit.extend(&samples).unwrap();
            Unit::Complex(unit)
        })
        .collect()
}

fn built(stage: Catalog, pairs: &[(&str, ParameterValue)]) -> Box<dyn Stage> {
    let factory = factories()
        .into_iter()
        .find(|f| f.kind() == stage.kind())
        .unwrap();
    let given: BTreeMap<String, ParameterValue> = pairs
        .iter()
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    let set = resolve(factory.parameters(), &given).unwrap();
    let platform = platform();
    factory
        .build(
            &set,
            &BuildContext {
                profile: platform.profile(),
                input_rate: RATE,
            },
        )
        .unwrap()
}

fn samples(run: &swr_plugin::testing::Driven) -> Vec<Cf32> {
    run.outputs
        .iter()
        .flat_map(|p| match &p.unit {
            Unit::Complex(u) => u.data().to_vec(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn every_catalog_stage_passes_the_conformance_kit() {
    let inputs = complex_blocks(4, 1024);
    for (stage, pairs) in [
        (Catalog::DcBlock, vec![]),
        (
            Catalog::FrequencyShift,
            vec![("shift_hz", ParameterValue::Float(10_000.0))],
        ),
        (Catalog::Lowpass, vec![]),
        (
            Catalog::Resample,
            vec![
                ("interpolation", ParameterValue::Integer(3)),
                ("decimation", ParameterValue::Integer(4)),
            ],
        ),
    ] {
        let report = check_stage(&|| built(stage, &pairs), &inputs);
        assert!(report.passed(), "{report}");
    }
    let pool = BlockPool::<Cs16>::new(8, 1024).unwrap();
    let iq: Vec<Unit> = (0..3)
        .map(|n| {
            let mut block = pool.try_acquire().unwrap();
            {
                let mut writer = block.write();
                for (i, s) in writer.buffer_mut().iter_mut().enumerate() {
                    *s = Cs16 {
                        i: (i as i16) * 3,
                        q: -(i as i16),
                    };
                }
                writer.set_len(1024).unwrap();
                *writer.metadata_mut() = BlockMetadata {
                    sequence: n,
                    sample_rate_hz: RATE,
                    center_frequency_hz: 1_694_100_000,
                    ..BlockMetadata::default()
                };
            }
            Unit::Iq(IqBlock::from(block.freeze()))
        })
        .collect();
    let report = check_stage(&|| built(Catalog::Convert, &[]), &iq);
    assert!(report.passed(), "{report}");
}

#[test]
fn the_converter_writes_an_iq_block_as_cache_sized_units() {
    const LEN: usize = 10_000;
    let pool = BlockPool::<Cs16>::new(2, 16_384).unwrap();
    let mut block = pool.try_acquire().unwrap();
    let mut source = vec![Cs16::default(); LEN];
    {
        let mut writer = block.write();
        for (i, (s, kept)) in writer.buffer_mut().iter_mut().zip(&mut source).enumerate() {
            *s = Cs16 {
                i: (i % 30_000) as i16,
                q: -((i % 7_000) as i16),
            };
            *kept = *s;
        }
        writer.set_len(LEN).unwrap();
        *writer.metadata_mut() = BlockMetadata {
            sample_rate_hz: RATE,
            center_frequency_hz: 1_694_100_000,
            discontinuity: true,
            ..BlockMetadata::default()
        };
    }
    let inputs = [Unit::Iq(IqBlock::from(block.freeze()))];
    let mut stage = built(Catalog::Convert, &[]);
    let run = drive(stage.as_mut(), &inputs, false);
    // Pieces of 4096 samples, in order, the same samples as one conversion of the block.
    let lengths: Vec<usize> = run.outputs.iter().map(|p| p.unit.len()).collect();
    assert_eq!(lengths, [4096, 4096, LEN - 8192]);
    let mut expected = vec![Cf32::default(); LEN];
    swr_dsp::cs16_to_cf32(&source, &mut expected).unwrap();
    assert_eq!(samples(&run), expected);
    // One input unit; the marker of the block on its first piece only; consecutive sequences.
    assert_eq!(run.undeclared_full, 0);
    let counters = stage.counters();
    assert_eq!((counters.units_in, counters.units_out), (1, 3));
    let marks: Vec<bool> = run
        .outputs
        .iter()
        .map(|p| p.unit.header().discontinuity)
        .collect();
    assert_eq!(marks, [true, false, false]);
    let sequences: Vec<u64> = run
        .outputs
        .iter()
        .map(|p| p.unit.header().sequence)
        .collect();
    assert_eq!(sequences, [0, 1, 2]);
    for produced in &run.outputs {
        let Unit::Complex(unit) = &produced.unit else {
            panic!()
        };
        assert!((unit.rate - RATE).abs() < 1e-9);
        assert_eq!(unit.center_frequency_hz, Some(1_694_100_000));
    }
}

#[test]
fn catalog_stages_give_exactly_what_their_block_gives() {
    let inputs = complex_blocks(3, 1000);
    let all: Vec<Cf32> = inputs
        .iter()
        .flat_map(|u| match u {
            Unit::Complex(c) => c.data().to_vec(),
            _ => Vec::new(),
        })
        .collect();

    let run = drive(
        built(
            Catalog::FrequencyShift,
            &[("shift_hz", ParameterValue::Float(-7_000.0))],
        )
        .as_mut(),
        &inputs,
        false,
    );
    let mut mixer = swr_dsp::freq::Mixer::new(RATE, -7_000.0).unwrap();
    let mut expected = vec![Cf32::default(); all.len()];
    for (input, output) in all.chunks(1000).zip(expected.chunks_mut(1000)) {
        mixer.process_into(input, output).unwrap();
    }
    assert_eq!(samples(&run), expected);

    let run = drive(built(Catalog::DcBlock, &[]).as_mut(), &inputs, false);
    let mut dc = swr_dsp::dc::DcBlocker::new(RATE, 0.05).unwrap();
    let mut expected = all.clone();
    for chunk in expected.chunks_mut(1000) {
        dc.process(chunk);
    }
    assert_eq!(samples(&run), expected);

    let run = drive(
        built(
            Catalog::Resample,
            &[
                ("interpolation", ParameterValue::Integer(2)),
                ("decimation", ParameterValue::Integer(3)),
            ],
        )
        .as_mut(),
        &inputs,
        false,
    );
    let mut resampler = swr_dsp::resample::RationalResampler::new(
        2,
        3,
        &swr_dsp::resample::ResamplerSpec::default(),
    )
    .unwrap();
    let mut expected = Vec::new();
    for chunk in all.chunks(1000) {
        let mut out = vec![Cf32::default(); resampler.outputs_for(chunk.len())];
        let n = resampler.process(chunk, &mut out).unwrap();
        expected.extend_from_slice(&out[..n]);
    }
    assert_eq!(samples(&run), expected);
    let Unit::Complex(first) = &run.outputs[0].unit else {
        panic!()
    };
    assert!((first.rate - RATE * 2.0 / 3.0).abs() < 1e-6);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn random_parameter_sets_are_accepted_or_refused_with_a_reason(
        stage in 0usize..5,
        picks in prop::collection::vec((0usize..6, any::<i64>(), any::<f64>(), any::<bool>(), 0u8..4), 0..6),
    ) {
        let factory = &factories()[stage];
        let keys: Vec<String> = factory
            .parameters()
            .iter()
            .map(|d| d.key.clone())
            .chain(["unknown".to_owned()])
            .collect();
        let mut given = BTreeMap::new();
        for (key, int, float, flag, which) in picks {
            let value = match which {
                0 => ParameterValue::Integer(int),
                1 => ParameterValue::Float(float),
                2 => ParameterValue::Bool(flag),
                _ => ParameterValue::Text("x".to_owned()),
            };
            given.insert(keys[key % keys.len()].clone(), value);
        }
        match resolve(factory.parameters(), &given) {
            Ok(set) => prop_assert_eq!(set.values().len(), factory.parameters().len()),
            Err(issues) => {
                prop_assert!(!issues.is_empty());
                for issue in issues {
                    prop_assert!(swr_pipeline::ERROR_CODES.contains(&issue.code()));
                    prop_assert!(!issue.to_string().is_empty());
                }
            }
        }
    }
}
