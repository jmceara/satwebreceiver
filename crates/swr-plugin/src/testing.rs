// SPDX-License-Identifier: GPL-3.0-or-later

//! The conformance kit of the stage contract (task 068, feature `test-support`, never in the
//! binary): a harness that drives a stage as the engine will, the checks every stage must pass,
//! and test-only stages (pass-through, counter, failing, slow) that are never registered in
//! production. A new stage is validated with [`check_stage`] and its own inputs.

use std::time::Duration;

use swr_core::{
    BitsUnit, ComplexUnit, FileUnit, FrameUnit, PacketUnit, RealUnit, SoftBitsUnit, Unit,
    UnitError, UnitKind,
};

use crate::pipeline::{DataKind, Version};
use crate::stage::{
    Outcome, Output, ParameterError, ParameterValue, PortAttributes, PortSpec, STAGE_CONTRACT,
    Stage, StageCounters, StageError, StageInfo, check_contract, unit_kind,
};

/// Copies `input` into `spare` (when it is of the same kind) or into a new unit of `bound`; an IQ
/// block is shared, not copied.
///
/// # Errors
///
/// [`UnitError`] when the content exceeds `bound`.
pub fn copy_unit(input: &Unit, bound: usize, spare: Option<Unit>) -> Result<Unit, UnitError> {
    Ok(match input {
        Unit::Iq(block) => Unit::Iq(block.clone()),
        Unit::Complex(u) => {
            let mut out = match spare {
                Some(Unit::Complex(out)) => out,
                _ => ComplexUnit::with_bound(bound)?,
            };
            out.header = u.header;
            out.rate = u.rate;
            out.center_frequency_hz = u.center_frequency_hz;
            out.extend(u.data())?;
            Unit::Complex(out)
        }
        Unit::Real(u) => {
            let mut out = match spare {
                Some(Unit::Real(out)) => out,
                _ => RealUnit::with_bound(bound)?,
            };
            out.header = u.header;
            out.rate = u.rate;
            out.center_frequency_hz = u.center_frequency_hz;
            out.extend(u.data())?;
            Unit::Real(out)
        }
        Unit::SoftBits(u) => {
            let mut out = match spare {
                Some(Unit::SoftBits(out)) => out,
                _ => SoftBitsUnit::with_bound(bound)?,
            };
            out.header = u.header;
            out.rate = u.rate;
            out.extend(u.data())?;
            Unit::SoftBits(out)
        }
        Unit::Bits(u) => {
            let mut out = match spare {
                Some(Unit::Bits(out)) => out,
                _ => BitsUnit::with_bound(bound)?,
            };
            out.header = u.header;
            for index in 0..u.len() {
                out.push(u.bit(index).unwrap_or(false))?;
            }
            Unit::Bits(out)
        }
        Unit::Frame(u) => {
            let mut out = match spare {
                Some(Unit::Frame(out)) => out,
                _ => FrameUnit::with_bound(bound)?,
            };
            out.header = u.header;
            out.sync_errors = u.sync_errors;
            out.ambiguity = u.ambiguity;
            out.corrected = u.corrected;
            out.set(u.data())?;
            Unit::Frame(out)
        }
        Unit::Packet(u) => {
            let mut out = match spare {
                Some(Unit::Packet(out)) => out,
                _ => PacketUnit::with_bound(bound)?,
            };
            out.header = u.header;
            out.channel = u.channel;
            out.application = u.application;
            out.extend(u.payload())?;
            Unit::Packet(out)
        }
        Unit::File(u) => {
            let mut out = match spare {
                Some(Unit::File(out)) => out,
                _ => FileUnit::with_bound(bound)?,
            };
            out.header = u.header;
            if !u.name().is_empty() {
                out.set_name(u.name(), u.kind())?;
            }
            out.extend(u.content())?;
            out.complete = u.complete;
            Unit::File(out)
        }
    })
}

/// Whether two units have the same kind, header (time aside) and content.
#[must_use]
pub fn same_unit(a: &Unit, b: &Unit) -> bool {
    let (ha, hb) = (a.header(), b.header());
    let header = ha.sequence == hb.sequence
        && ha.discontinuity == hb.discontinuity
        && ha.quality == hb.quality;
    header
        && match (a, b) {
            (Unit::Iq(x), Unit::Iq(y)) => x.metadata() == y.metadata() && x.len() == y.len(),
            (Unit::Complex(x), Unit::Complex(y)) => x.data() == y.data() && x.rate.eq(&y.rate),
            (Unit::Real(x), Unit::Real(y)) => x.data() == y.data(),
            (Unit::SoftBits(x), Unit::SoftBits(y)) => x.data() == y.data(),
            (Unit::Bits(x), Unit::Bits(y)) => x.len() == y.len() && x.bytes() == y.bytes(),
            (Unit::Frame(x), Unit::Frame(y)) => {
                x.data() == y.data()
                    && x.sync_errors == y.sync_errors
                    && x.ambiguity == y.ambiguity
                    && x.corrected == y.corrected
            }
            (Unit::Packet(x), Unit::Packet(y)) => {
                x.payload() == y.payload()
                    && x.channel == y.channel
                    && x.application == y.application
            }
            (Unit::File(x), Unit::File(y)) => {
                x.name() == y.name() && x.content() == y.content() && x.complete == y.complete
            }
            _ => false,
        }
}

/// One output of a driven stage and the input that produced it (`inputs.len()` for the flush).
#[derive(Debug)]
pub struct Produced {
    /// Index of the input being processed, or the number of inputs for the flush.
    pub origin: usize,
    /// The unit.
    pub unit: Unit,
}

/// What driving a stage gave.
#[derive(Debug, Default)]
pub struct Driven {
    /// Every output, in order.
    pub outputs: Vec<Produced>,
    /// Data errors reported, summed.
    pub data_errors: u64,
    /// The fatal error, when the stage stopped.
    pub fatal: Option<StageError>,
    /// Recoverable failures reported (the kit resets the stage, as the engine does).
    pub recoverable: u64,
    /// Calls that returned `OutputFull` although the output had the declared room.
    pub undeclared_full: usize,
}

/// Drives `stage` over `inputs` as the engine does: an output with room for the stage's
/// `max_outputs_per_input` units, drained after each call, `OutputFull` answered by draining and
/// calling again with the same input, then a flush. Consumed outputs go back as spares when
/// `recycle` is set (the steady state of the engine).
pub fn drive(stage: &mut dyn Stage, inputs: &[Unit], recycle: bool) -> Driven {
    let room = stage.info().max_outputs_per_input.max(1);
    let mut output = Output::with_capacity(room);
    let mut driven = Driven::default();
    let mut collected: Vec<Produced> = Vec::new();
    let take = |output: &mut Output, origin: usize, collected: &mut Vec<Produced>| {
        let units: Vec<Unit> = output.drain().collect();
        for unit in units {
            if recycle {
                // The engine hands the unit downstream and gets it back once consumed: here a
                // copy is kept for the checks and the original is recycled.
                collected.push(Produced {
                    origin,
                    unit: unit.clone(),
                });
                output.recycle(unit);
            } else {
                collected.push(Produced { origin, unit });
            }
        }
    };
    'inputs: for (index, input) in inputs.iter().enumerate() {
        for _ in 0..1024 {
            match stage.process(input, &mut output) {
                Outcome::OutputFull => {
                    if output.room() > 0 {
                        driven.undeclared_full += 1;
                    }
                    take(&mut output, index, &mut collected);
                }
                Outcome::DataError { count } => {
                    driven.data_errors += u64::from(count);
                    break;
                }
                Outcome::Recoverable(_) => {
                    take(&mut output, index, &mut collected);
                    driven.recoverable += 1;
                    stage.reset();
                    break;
                }
                Outcome::Fatal(error) => {
                    take(&mut output, index, &mut collected);
                    driven.fatal = Some(error);
                    break 'inputs;
                }
                Outcome::Processed | Outcome::NeedsMoreInput => break,
            }
        }
        take(&mut output, index, &mut collected);
    }
    if driven.fatal.is_none() {
        for _ in 0..1024 {
            let outcome = stage.flush(&mut output);
            take(&mut output, inputs.len(), &mut collected);
            if outcome != Outcome::OutputFull {
                break;
            }
        }
    }
    driven.outputs = collected;
    driven
}

/// A check a stage failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Stable name of the check.
    pub check: &'static str,
    /// What was seen.
    pub detail: String,
}

/// Result of the kit for one stage.
#[derive(Clone, Debug, Default)]
pub struct ConformanceReport {
    /// Stage kind.
    pub stage: String,
    /// Checks evaluated.
    pub checks: usize,
    /// Checks failed.
    pub violations: Vec<Violation>,
}

impl ConformanceReport {
    /// Whether every check passed.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.checks > 0 && self.violations.is_empty()
    }

    /// Whether the named check failed.
    #[must_use]
    pub fn violated(&self, check: &str) -> bool {
        self.violations.iter().any(|v| v.check == check)
    }

    fn expect(&mut self, check: &'static str, ok: bool, detail: impl FnOnce() -> String) {
        self.checks += 1;
        if !ok {
            self.violations.push(Violation {
                check,
                detail: detail(),
            });
        }
    }
}

impl std::fmt::Display for ConformanceReport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        writeln!(
            f,
            "conformance of {}: {} checks, {} violations",
            self.stage,
            self.checks,
            self.violations.len()
        )?;
        for v in &self.violations {
            writeln!(f, "  [{}] {}", v.check, v.detail)?;
        }
        Ok(())
    }
}

fn same_run(a: &Driven, b: &Driven) -> bool {
    a.outputs.len() == b.outputs.len()
        && a.outputs
            .iter()
            .zip(&b.outputs)
            .all(|(x, y)| x.origin == y.origin && same_unit(&x.unit, &y.unit))
}

/// Runs the kit: `factory` gives fresh instances of the stage, `inputs` a representative stream
/// of its input kind (at least two units, the first one not marked as a discontinuity, none an IQ
/// block for the discontinuity check to apply).
pub fn check_stage(factory: &dyn Fn() -> Box<dyn Stage>, inputs: &[Unit]) -> ConformanceReport {
    let mut stage = factory();
    let info = stage.info().clone();
    let mut report = ConformanceReport {
        stage: info.kind.clone(),
        ..ConformanceReport::default()
    };
    report.expect("contract", check_contract(info.contract).is_ok(), || {
        format!("contract {:?} is refused", info.contract)
    });
    if let Some(input) = info.input {
        let wanted = unit_kind(input.kind);
        report.expect("inputs", inputs.iter().all(|u| u.kind() == wanted), || {
            "the kit was given inputs of another kind".to_owned()
        });
    }
    let first = drive(stage.as_mut(), inputs, true);
    report.expect("declared_room", first.undeclared_full == 0, || {
        format!(
            "OutputFull returned {} times with room left",
            first.undeclared_full
        )
    });
    if let Some(port) = info.output {
        let wanted = unit_kind(port.kind);
        for produced in &first.outputs {
            report.expect("output_kind", produced.unit.kind() == wanted, || {
                format!("{:?} written on a {:?} port", produced.unit.kind(), wanted)
            });
            report.expect("bounds", produced.unit.len() <= port.max_unit, || {
                format!(
                    "a unit of {} over the bound {}",
                    produced.unit.len(),
                    port.max_unit
                )
            });
        }
    } else {
        report.expect("no_output", first.outputs.is_empty(), || {
            "a stage without output wrote units".to_owned()
        });
    }
    let counters = stage.counters();
    report.expect(
        "counters",
        counters.data_errors == first.data_errors
            && (first.fatal.is_some() || counters.units_in == inputs.len() as u64)
            && counters.units_out == first.outputs.len() as u64,
        || format!("counters {counters:?} for {} outputs", first.outputs.len()),
    );
    // A second flush writes nothing.
    let mut output = Output::with_capacity(info.max_outputs_per_input.max(1));
    let _ = stage.flush(&mut output);
    report.expect("flush_once", output.drain().count() == 0, || {
        "a second flush wrote units".to_owned()
    });
    // Determinism: a fresh instance gives the same outputs.
    let second = drive(factory().as_mut(), inputs, false);
    report.expect("deterministic", same_run(&first, &second), || {
        "two instances gave different outputs".to_owned()
    });
    // Reset: back to a new instance.
    stage.reset();
    report.expect(
        "reset_counters",
        stage.counters() == StageCounters::default(),
        || "the counters survived the reset".to_owned(),
    );
    let after_reset = drive(stage.as_mut(), inputs, false);
    report.expect("reset", same_run(&first, &after_reset), || {
        "the outputs after a reset differ from a new instance".to_owned()
    });
    // Discontinuity: marked on an input, it reaches the next output.
    if inputs.len() >= 2 && inputs.iter().all(|u| u.kind() != UnitKind::Iq) && first.fatal.is_none()
    {
        let mut marked: Vec<Unit> = inputs.to_vec();
        let at = inputs.len() / 2;
        if let Some(header) = marked[at].header_mut() {
            header.discontinuity = true;
        }
        let run = drive(factory().as_mut(), &marked, false);
        if let Some(next) = run.outputs.iter().find(|p| p.origin >= at) {
            report.expect("discontinuity", next.unit.header().discontinuity, || {
                format!("the output after input {at} lost the marker")
            });
        }
    }
    report
}

fn port(kind: DataKind, max_unit: usize) -> PortSpec {
    PortSpec {
        kind,
        attributes: PortAttributes::default(),
        max_unit,
    }
}

fn info(kind: &str, input: DataKind, output: Option<DataKind>, bound: usize) -> StageInfo {
    StageInfo {
        kind: kind.to_owned(),
        name: kind.to_owned(),
        version: Version::new(1, 0, 0),
        contract: STAGE_CONTRACT,
        input: Some(port(input, bound)),
        output: output.map(|k| port(k, bound)),
        max_outputs_per_input: 1,
    }
}

/// Test-only stage: writes a copy of each input (an IQ block is shared).
pub struct PassThrough {
    info: StageInfo,
    counters: StageCounters,
}

impl PassThrough {
    /// A pass-through of `kind` units of at most `bound`.
    #[must_use]
    pub fn new(kind: DataKind, bound: usize) -> Self {
        Self {
            info: info("test.pass_through", kind, Some(kind), bound),
            counters: StageCounters::default(),
        }
    }

    fn pass(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        let bound = self.info.output.map_or(1, |p| p.max_unit);
        let spare = output.spare(input.kind());
        let Ok(unit) = copy_unit(input, bound, spare) else {
            self.counters.units_in += 1;
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        if input.header().discontinuity {
            output.mark_discontinuity();
        }
        self.counters.units_in += 1;
        self.counters.units_out += 1;
        if output.push(unit).is_some() {
            return Outcome::OutputFull;
        }
        Outcome::Processed
    }
}

impl Stage for PassThrough {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        self.pass(input, output)
    }

    fn flush(&mut self, _output: &mut Output) -> Outcome {
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.counters = StageCounters::default();
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }
}

/// Test-only stage: consumes every unit and, at the flush, writes one packet holding the count
/// (8 bytes, little-endian).
pub struct CounterStage {
    info: StageInfo,
    counters: StageCounters,
    seen: u64,
    discontinuity: bool,
    flushed: bool,
}

impl CounterStage {
    /// A counter of `kind` units.
    #[must_use]
    pub fn new(kind: DataKind) -> Self {
        Self {
            info: info("test.counter", kind, Some(DataKind::Packets), 8),
            counters: StageCounters::default(),
            seen: 0,
            discontinuity: false,
            flushed: false,
        }
    }
}

impl Stage for CounterStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, _output: &mut Output) -> Outcome {
        self.seen += 1;
        self.discontinuity |= input.header().discontinuity;
        self.counters.units_in += 1;
        Outcome::NeedsMoreInput
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        if self.flushed {
            return Outcome::Processed;
        }
        let mut packet = match output.spare(swr_core::UnitKind::Packet) {
            Some(Unit::Packet(packet)) => packet,
            _ => match PacketUnit::with_bound(8) {
                Ok(packet) => packet,
                Err(_) => return Outcome::Fatal(BOUND_ERROR),
            },
        };
        if packet.extend(&self.seen.to_le_bytes()).is_err() {
            return Outcome::Fatal(BOUND_ERROR);
        }
        if std::mem::take(&mut self.discontinuity) {
            output.mark_discontinuity();
        }
        if output.push(Unit::Packet(packet)).is_some() {
            return Outcome::OutputFull;
        }
        self.flushed = true;
        self.counters.units_out += 1;
        Outcome::Processed
    }

    fn reset(&mut self) {
        self.counters = StageCounters::default();
        self.seen = 0;
        self.discontinuity = false;
        self.flushed = false;
    }

    fn apply(&mut self, _name: &str, _value: &ParameterValue) -> Result<(), ParameterError> {
        Err(ParameterError::Unknown)
    }

    fn counters(&self) -> StageCounters {
        self.counters
    }
}

const BOUND_ERROR: StageError = StageError {
    code: "pipeline.stage_failed",
    message: "the test stage could not build its output",
};

/// Test-only stage: a pass-through that drops every `every`th unit as a data error and stops with
/// a fatal error at unit `fatal_at` (counted from 1), when set.
pub struct FailingStage {
    inner: PassThrough,
    every: u64,
    fatal_at: Option<u64>,
    seen: u64,
}

impl FailingStage {
    /// The failing stage.
    #[must_use]
    pub fn new(kind: DataKind, bound: usize, every: u64, fatal_at: Option<u64>) -> Self {
        let mut inner = PassThrough::new(kind, bound);
        "test.failing".clone_into(&mut inner.info.kind);
        Self {
            inner,
            every: every.max(1),
            fatal_at,
            seen: 0,
        }
    }
}

impl Stage for FailingStage {
    fn info(&self) -> &StageInfo {
        &self.inner.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        self.seen += 1;
        if self.fatal_at == Some(self.seen) {
            return Outcome::Fatal(StageError {
                code: "pipeline.stage_failed",
                message: "the test stage failed as asked",
            });
        }
        if self.seen.is_multiple_of(self.every) {
            self.inner.counters.units_in += 1;
            self.inner.counters.data_errors += 1;
            if input.header().discontinuity {
                output.mark_discontinuity();
            }
            return Outcome::DataError { count: 1 };
        }
        self.inner.pass(input, output)
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.inner.flush(output)
    }

    fn reset(&mut self) {
        self.inner.reset();
        self.seen = 0;
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.inner.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        self.inner.counters
    }
}

/// Test-only stage: a pass-through that takes `delay` per unit (a slow stage for backpressure
/// tests of the engine).
pub struct SlowStage {
    inner: PassThrough,
    delay: Duration,
}

impl SlowStage {
    /// The slow stage.
    #[must_use]
    pub fn new(kind: DataKind, bound: usize, delay: Duration) -> Self {
        let mut inner = PassThrough::new(kind, bound);
        "test.slow".clone_into(&mut inner.info.kind);
        Self { inner, delay }
    }
}

impl Stage for SlowStage {
    fn info(&self) -> &StageInfo {
        &self.inner.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        std::thread::sleep(self.delay);
        self.inner.pass(input, output)
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.inner.flush(output)
    }

    fn reset(&mut self) {
        self.inner.reset();
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.inner.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        self.inner.counters
    }
}

/// A test-only plugin (task 164): never registered by the application. Its metadata is complete
/// and valid; tests take fields out or change them through [`TestPlugin::with`].
#[derive(Clone, Debug, PartialEq)]
pub struct TestPlugin {
    metadata: crate::PluginMetadata,
}

impl TestPlugin {
    /// The complete test plugin `id`, with one pipeline `<id>-chain`.
    #[must_use]
    pub fn new(id: &str) -> Self {
        Self {
            metadata: test_plugin_metadata(id),
        }
    }

    /// The same plugin with its metadata changed by `change`.
    #[must_use]
    pub fn with(mut self, change: impl FnOnce(&mut crate::PluginMetadata)) -> Self {
        change(&mut self.metadata);
        self
    }
}

impl crate::Plugin for TestPlugin {
    fn metadata(&self) -> crate::PluginMetadata {
        self.metadata.clone()
    }
}

/// A valid linear definition `id`: source → `test.convert` (iq → complex) → `test.decode`
/// (complex → products) → sink.
#[must_use]
pub fn test_pipeline(id: &str) -> crate::PipelineDescriptor {
    use crate::{
        CONTRACT_VERSION, CapacityClass, Endpoint, LinkCapacity, LinkDescriptor, PortDescriptor,
        StageDescriptor, Version,
    };
    let stage = |name: &str, input: DataKind, output: DataKind| StageDescriptor {
        id: name.to_owned(),
        kind: format!("test.{name}"),
        inputs: vec![PortDescriptor::new("in", input)],
        outputs: vec![PortDescriptor::new("out", output)],
    };
    crate::PipelineDescriptor {
        id: id.to_owned(),
        name: "Test chain".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: vec![
            stage("convert", DataKind::Iq, DataKind::Complex),
            stage("decode", DataKind::Complex, DataKind::Products),
        ],
        links: vec![
            LinkDescriptor::new(
                Endpoint::Source,
                Endpoint::stage("convert", "in"),
                LinkCapacity::Class(CapacityClass::Processing),
            ),
            LinkDescriptor::new(
                Endpoint::stage("convert", "out"),
                Endpoint::stage("decode", "in"),
                LinkCapacity::Class(CapacityClass::Decode),
            ),
            LinkDescriptor::new(
                Endpoint::stage("decode", "out"),
                Endpoint::Sink,
                LinkCapacity::Class(CapacityClass::Product),
            ),
        ],
    }
}

/// The complete metadata of the test plugin `id`, marked as a test in its name and description.
#[must_use]
pub fn test_plugin_metadata(id: &str) -> crate::PluginMetadata {
    use crate::{
        Compatibility, HardwareRequirements, PLUGIN_CONTRACT, ParameterDescriptor, ParameterKind,
        ParameterValue, STAGE_CONTRACT, Version,
    };
    crate::PluginMetadata {
        id: Some(id.to_owned()),
        name: Some("Test plugin".to_owned()),
        version: Some(Version::new(0, 1, 0)),
        description: Some("Test-only plugin; never registered by the application.".to_owned()),
        protocol: Some("test-protocol".to_owned()),
        supported_satellites: Some(vec!["test-satellite".to_owned()]),
        capabilities: Some(vec!["decode-frames".to_owned()]),
        hardware_requirements: Some(HardwareRequirements {
            min_sample_rate: 2_000_000.0,
            min_bandwidth_hz: 1_200_000.0,
            platforms: Vec::new(),
        }),
        configuration_parameters: Some(vec![
            ParameterDescriptor::new(
                "symbol_rate",
                ParameterKind::Float {
                    min: 1_000.0,
                    max: 1_000_000.0,
                },
                ParameterValue::Float(927_000.0),
            )
            .unit("Bd"),
        ]),
        available_pipelines: Some(vec![test_pipeline(&format!("{id}-chain"))]),
        output_formats: Some(vec!["test-file".to_owned()]),
        dependencies: Some(Vec::new()),
        compatibility: Some(Compatibility {
            plugin_contract: PLUGIN_CONTRACT,
            pipeline_contract: crate::CONTRACT_VERSION,
            stage_contract: STAGE_CONTRACT,
            validated_platforms: Vec::new(),
        }),
    }
}
