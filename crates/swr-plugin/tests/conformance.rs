// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance kit of the stage contract against the test-only stages, a stage that breaks
//! the contract in each way the kit checks, and split invariance as a property
//! (docs/modules/swr-plugin.md#conformance-kit). No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_precision_loss)]

use std::time::Duration;

use proptest::prelude::*;
use swr_core::{BitsUnit, Cf32, ComplexUnit, FileUnit, FrameUnit, PacketUnit, Unit, UnitKind};
use swr_plugin::testing::{
    CounterStage, FailingStage, PassThrough, SlowStage, check_stage, copy_unit, drive,
};
use swr_plugin::{
    ContractVersion, DataKind, Outcome, Output, ParameterError, ParameterValue, Stage,
    StageCounters, StageInfo,
};

fn complex(sequence: u64, values: &[f32]) -> Unit {
    let mut unit = ComplexUnit::with_bound(4096).unwrap();
    unit.header.sequence = sequence;
    unit.rate = 1000.0;
    let samples: Vec<Cf32> = values.iter().map(|v| Cf32::new(*v, -v)).collect();
    unit.extend(&samples).unwrap();
    Unit::Complex(unit)
}

fn complex_stream(units: usize) -> Vec<Unit> {
    (0..units)
        .map(|n| complex(n as u64, &[n as f32, n as f32 + 0.5, 1.0]))
        .collect()
}

fn frames() -> Vec<Unit> {
    (0..4u8)
        .map(|n| {
            let mut frame = FrameUnit::with_bound(16).unwrap();
            frame.header.sequence = u64::from(n);
            frame.set(&[n; 16]).unwrap();
            frame.sync_errors = u32::from(n);
            Unit::Frame(frame)
        })
        .collect()
}

#[test]
fn the_test_stages_pass_the_kit() {
    let report = check_stage(
        &|| Box::new(PassThrough::new(DataKind::Complex, 4096)),
        &complex_stream(6),
    );
    assert!(report.passed(), "{report}");
    let report = check_stage(
        &|| Box::new(PassThrough::new(DataKind::Frames, 16)),
        &frames(),
    );
    assert!(report.passed(), "{report}");
    let packets: Vec<Unit> = (0..3u32)
        .map(|n| {
            let mut p = PacketUnit::with_bound(64).unwrap();
            p.channel = n;
            p.extend(&[1, 2, 3]).unwrap();
            Unit::Packet(p)
        })
        .collect();
    assert!(
        check_stage(
            &|| Box::new(PassThrough::new(DataKind::Packets, 64)),
            &packets
        )
        .passed()
    );
    let files: Vec<Unit> = (0..2)
        .map(|n| {
            let mut f = FileUnit::with_bound(64).unwrap();
            f.set_name(&format!("product-{n}.bin"), "image").unwrap();
            f.extend(b"content").unwrap();
            f.complete = n == 0;
            Unit::File(f)
        })
        .collect();
    assert!(
        check_stage(
            &|| Box::new(PassThrough::new(DataKind::Products, 64)),
            &files
        )
        .passed()
    );
    let bits: Vec<Unit> = (0..2)
        .map(|_| {
            let mut b = BitsUnit::with_bound(16).unwrap();
            for i in 0..11 {
                b.push(i % 3 == 0).unwrap();
            }
            Unit::Bits(b)
        })
        .collect();
    assert!(check_stage(&|| Box::new(PassThrough::new(DataKind::Bits, 16)), &bits).passed());
    let report = check_stage(
        &|| Box::new(CounterStage::new(DataKind::Complex)),
        &complex_stream(5),
    );
    assert!(report.passed(), "{report}");
    let report = check_stage(
        &|| Box::new(FailingStage::new(DataKind::Complex, 4096, 3, None)),
        &complex_stream(7),
    );
    assert!(report.passed(), "{report}");
    let report = check_stage(
        &|| {
            Box::new(SlowStage::new(
                DataKind::Complex,
                4096,
                Duration::from_millis(1),
            ))
        },
        &complex_stream(3),
    );
    assert!(report.passed(), "{report}");
}

#[test]
fn the_counter_writes_its_count_at_the_flush_and_data_errors_are_counted() {
    let mut counter = CounterStage::new(DataKind::Complex);
    let run = drive(&mut counter, &complex_stream(5), false);
    assert_eq!(run.outputs.len(), 1);
    assert_eq!(run.outputs[0].origin, 5, "written by the flush");
    let Unit::Packet(packet) = &run.outputs[0].unit else {
        panic!()
    };
    assert_eq!(packet.payload(), 5u64.to_le_bytes());

    let mut failing = FailingStage::new(DataKind::Complex, 4096, 2, Some(5));
    let run = drive(&mut failing, &complex_stream(8), false);
    assert_eq!(run.data_errors, 2, "units 2 and 4");
    assert_eq!(run.outputs.len(), 2, "units 1 and 3");
    assert!(run.fatal.is_some(), "unit 5");
    assert_eq!(failing.counters().data_errors, 2);
}

#[test]
fn a_unit_over_the_bound_is_a_data_error_never_a_growth() {
    let mut stage = PassThrough::new(DataKind::Complex, 2);
    let run = drive(&mut stage, &[complex(0, &[1.0, 2.0, 3.0])], false);
    assert_eq!(run.data_errors, 1);
    assert!(run.outputs.is_empty());
}

/// A stage that breaks one rule of the contract, chosen by `fault`.
struct Broken {
    info: StageInfo,
    fault: &'static str,
    counters: StageCounters,
    calls: u64,
}

impl Broken {
    fn new(fault: &'static str) -> Self {
        let mut info = PassThrough::new(DataKind::Complex, 4).info().clone();
        "test.broken".clone_into(&mut info.kind);
        if fault == "contract" {
            info.contract = ContractVersion { major: 9, minor: 0 };
        }
        Self {
            info,
            fault,
            counters: StageCounters::default(),
            calls: 0,
        }
    }
}

impl Stage for Broken {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        self.calls += 1;
        self.counters.units_in += 1;
        let bound = if self.fault == "bounds" { 4096 } else { 4 };
        let mut unit = copy_unit(input, bound, None).unwrap();
        // Depends on the instance's address: differs between instances.
        let address = std::ptr::from_ref(self) as u64;
        if self.fault == "random"
            && let Some(header) = unit.header_mut()
        {
            header.sequence = address;
        }
        if self.fault == "kind" {
            unit = Unit::Frame(FrameUnit::with_bound(4).unwrap());
        }
        if self.fault != "discontinuity" && input.header().discontinuity {
            output.mark_discontinuity();
        }
        if self.fault == "discontinuity"
            && let Some(header) = unit.header_mut()
        {
            header.discontinuity = false;
        }
        self.counters.units_out += 1;
        assert!(output.push(unit).is_none());
        Outcome::Processed
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        if self.fault == "flush" {
            let _ = output.push(complex(99, &[0.0]));
        }
        Outcome::Processed
    }

    fn reset(&mut self) {
        if self.fault != "reset" {
            self.counters = StageCounters::default();
        }
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }
}

#[test]
fn the_kit_finds_each_broken_rule() {
    let inputs: Vec<Unit> = (0..4).map(|n| complex(n, &[1.0])).collect();
    let big: Vec<Unit> = (0..4).map(|n| complex(n, &[1.0; 8])).collect();
    for (fault, check, inputs) in [
        ("contract", "contract", &inputs),
        ("bounds", "bounds", &big),
        ("random", "deterministic", &inputs),
        ("kind", "output_kind", &inputs),
        ("discontinuity", "discontinuity", &inputs),
        ("flush", "flush_once", &inputs),
        ("reset", "reset_counters", &inputs),
    ] {
        let report = check_stage(&|| Box::new(Broken::new(fault)), inputs);
        assert!(report.violated(check), "{fault}: {report}");
    }
}

/// Splits a stream of complex units into units of at most `size` samples, numbered again.
fn split(units: &[Unit], size: usize) -> Vec<Unit> {
    let mut all: Vec<Cf32> = Vec::new();
    for unit in units {
        if let Unit::Complex(u) = unit {
            all.extend_from_slice(u.data());
        }
    }
    all.chunks(size.max(1))
        .enumerate()
        .map(|(n, chunk)| {
            let mut unit = ComplexUnit::with_bound(4096).unwrap();
            unit.header.sequence = n as u64;
            unit.extend(chunk).unwrap();
            Unit::Complex(unit)
        })
        .collect()
}

fn samples_of(outputs: &[swr_plugin::testing::Produced]) -> Vec<Cf32> {
    outputs
        .iter()
        .filter_map(|p| match &p.unit {
            Unit::Complex(u) => Some(u.data().to_vec()),
            _ => None,
        })
        .flatten()
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn any_batch_split_gives_the_same_samples(
        values in prop::collection::vec(-1.0f32..1.0, 1..400),
        first in 1usize..64,
        second in 1usize..64,
    ) {
        let original = vec![complex(0, &values)];
        let a = drive(&mut PassThrough::new(DataKind::Complex, 4096), &split(&original, first), false);
        let b = drive(&mut PassThrough::new(DataKind::Complex, 4096), &split(&original, second), false);
        prop_assert_eq!(samples_of(&a.outputs), samples_of(&b.outputs));
        prop_assert_eq!(samples_of(&a.outputs).len(), values.len());
        // The counter counts units, so its output follows the split, as documented.
        let counted = drive(&mut CounterStage::new(DataKind::Complex), &split(&original, first), false);
        prop_assert_eq!(counted.outputs.len(), 1);
    }
}

#[test]
fn a_spare_is_reused_once_the_pipeline_is_warm() {
    let mut output = Output::with_capacity(1);
    let mut stage = PassThrough::new(DataKind::Frames, 16);
    let inputs = frames();
    assert_eq!(stage.process(&inputs[0], &mut output), Outcome::Processed);
    let unit = output.drain().next().unwrap();
    output.recycle(unit);
    assert!(output.spare(UnitKind::Frame).is_some());
}
