// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared pieces of the execution tests and benchmark (docs/modules/swr-pipeline.md#execution-control):
//! a synthetic processing queue fed from a block pool, test stages registered as factories, a
//! collecting product sink and an event recorder. No hardware.

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss
)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use swr_core::{
    BlockMetadata, BlockPool, Cs16, FileUnit, IqBlock, OsFamily, OverflowPolicy, Platform,
    PlatformDescription, PlatformInfo, ProfileOverrides, QueueMonitor, Sender, Unit, UnitKind,
    bounded,
};
use swr_pipeline::{
    ExecutionPlan, Instance, Pipeline, PipelineGraph, PipelineIo, PlacementPolicy, ProductSink,
    RunEvent, RunObserver, SourceOpener, StageRegistry, StageValues, build, validate,
};
use swr_plugin::testing::{FailingStage, PassThrough, SlowStage};
use swr_plugin::{
    BuildContext, BuildError, CONTRACT_VERSION, CapacityClass, DataKind, Endpoint, LinkCapacity,
    LinkDescriptor, Outcome, Output, ParameterDescriptor, ParameterError, ParameterSet,
    ParameterValue, PipelineDescriptor, PortAttributes, PortDescriptor, PortSpec, STAGE_CONTRACT,
    Stage, StageCounters, StageDescriptor, StageFactory, StageInfo, StageStatus, Version,
};

/// Sample rate of the synthetic stream.
pub const RATE: f64 = 2_000_000.0;
/// Samples per synthetic block.
pub const BLOCK: usize = 1024;
/// Longest wait for a condition: generous, so a loaded machine never fails a test by time.
pub const PATIENCE: Duration = Duration::from_secs(120);

pub fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(PlatformInfo::detect(), OsFamily::Linux),
        &ProfileOverrides::new(),
    )
}

/// Waits until `condition` holds; panics after [`PATIENCE`].
pub fn wait_for(what: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !condition() {
        assert!(Instant::now() < deadline, "never happened: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// ---------------------------------------------------------------------------------------------
// Test stages

/// A factory building a fresh test stage per call.
pub struct TestFactory {
    kind: String,
    make: Box<dyn Fn() -> Box<dyn Stage> + Send + Sync>,
}

impl TestFactory {
    pub fn new(kind: &str, make: impl Fn() -> Box<dyn Stage> + Send + Sync + 'static) -> Arc<Self> {
        Arc::new(Self {
            kind: kind.to_owned(),
            make: Box::new(make),
        })
    }
}

impl StageFactory for TestFactory {
    fn kind(&self) -> &str {
        &self.kind
    }

    fn parameters(&self) -> &[ParameterDescriptor] {
        &[]
    }

    fn build(
        &self,
        _parameters: &ParameterSet,
        _context: &BuildContext<'_>,
    ) -> Result<Box<dyn Stage>, BuildError> {
        Ok((self.make)())
    }
}

/// Test stage `test.to_product`: each complex unit becomes a product file holding its samples
/// (`f32` little-endian, real then imaginary), named after its sequence.
pub struct ToProduct {
    info: StageInfo,
    counters: StageCounters,
}

impl ToProduct {
    pub fn new() -> Self {
        let port = |kind, max_unit| PortSpec {
            kind,
            attributes: PortAttributes::default(),
            max_unit,
        };
        Self {
            info: StageInfo {
                kind: "test.to_product".to_owned(),
                name: "To product".to_owned(),
                version: Version::new(1, 0, 0),
                contract: STAGE_CONTRACT,
                input: Some(port(DataKind::Complex, BLOCK * 4)),
                output: Some(port(DataKind::Products, BLOCK * 32)),
                max_outputs_per_input: 1,
            },
            counters: StageCounters::default(),
        }
    }
}

impl Stage for ToProduct {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        if output.room() == 0 {
            return Outcome::OutputFull;
        }
        let Unit::Complex(unit) = input else {
            return Outcome::DataError { count: 1 };
        };
        self.counters.units_in += 1;
        let mut file = match output.spare(UnitKind::File) {
            Some(Unit::File(file)) => file,
            _ => FileUnit::with_bound(BLOCK * 32).unwrap(),
        };
        let _ = file.set_name("unit", "test");
        for sample in unit.data() {
            let _ = file.extend(&sample.re.to_le_bytes());
            let _ = file.extend(&sample.im.to_le_bytes());
        }
        file.header = unit.header;
        file.header.discontinuity = false;
        if unit.header.discontinuity {
            output.mark_discontinuity();
        }
        self.counters.units_out += 1;
        if output.push(Unit::File(file)).is_some() {
            return Outcome::OutputFull;
        }
        Outcome::Processed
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

/// The catalog, `test.to_product`, `test.pass_through` (products), `test.slow` (complex, `delay`
/// per unit) and `test.failing` (complex, fatal at unit `fatal_at`).
pub fn registry(delay: Duration, fatal_at: Option<u64>) -> StageRegistry {
    let mut registry = StageRegistry::with_catalog();
    registry
        .register(TestFactory::new("test.to_product", || {
            Box::new(ToProduct::new())
        }))
        .unwrap();
    registry
        .register(TestFactory::new("test.pass_through", || {
            Box::new(PassThrough::new(DataKind::Products, BLOCK * 32))
        }))
        .unwrap();
    registry
        .register(TestFactory::new("test.slow", move || {
            Box::new(SlowStage::new(DataKind::Complex, BLOCK * 4, delay))
        }))
        .unwrap();
    registry
        .register(TestFactory::new("test.failing", move || {
            Box::new(FailingStage::new(
                DataKind::Complex,
                BLOCK * 4,
                u64::MAX,
                fatal_at,
            ))
        }))
        .unwrap();
    registry
}

/// Test stage: a complex pass-through whose status reports a lost lock while `locked` is false.
pub struct LockStage {
    inner: PassThrough,
    info: StageInfo,
    locked: Arc<AtomicBool>,
}

impl Stage for LockStage {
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

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.inner.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        self.inner.counters()
    }

    fn status(&self) -> StageStatus {
        if self.locked.load(Ordering::Relaxed) {
            StageStatus::Nominal
        } else {
            StageStatus::LockLost
        }
    }
}

/// [`registry`] plus `test.lock` (complex), whose lock follows `locked`.
pub fn lock_registry(locked: &Arc<AtomicBool>) -> StageRegistry {
    let mut registry = registry(Duration::ZERO, None);
    let locked = Arc::clone(locked);
    registry
        .register(TestFactory::new("test.lock", move || {
            let inner = PassThrough::new(DataKind::Complex, BLOCK * 4);
            let mut info = inner.info().clone();
            "test.lock".clone_into(&mut info.kind);
            Box::new(LockStage {
                inner,
                info,
                locked: Arc::clone(&locked),
            })
        }))
        .unwrap();
    registry
}

// ---------------------------------------------------------------------------------------------
// Graphs

/// One stage of a test chain: identifier, kind, input and output kinds, capacity of its input
/// link (`None`: the `processing` class).
pub type Step<'a> = (&'a str, &'a str, DataKind, DataKind, Option<u32>);

/// source → steps → (sink).
pub fn chain(steps: &[Step<'_>], sink: bool) -> PipelineGraph {
    let mut links = Vec::new();
    let mut previous = Endpoint::Source;
    for (id, _, _, _, capacity) in steps {
        links.push(LinkDescriptor::new(
            previous,
            Endpoint::stage(*id, "in"),
            capacity.map_or(LinkCapacity::Class(CapacityClass::Processing), |n| {
                LinkCapacity::Fixed(n as usize)
            }),
        ));
        previous = Endpoint::stage(*id, "out");
    }
    if sink {
        links.push(LinkDescriptor::new(
            previous,
            Endpoint::Sink,
            LinkCapacity::Class(CapacityClass::Product),
        ));
    }
    validate(&PipelineDescriptor {
        id: "exec-test".to_owned(),
        name: "Execution test".to_owned(),
        version: Version::new(1, 0, 0),
        contract_version: CONTRACT_VERSION,
        stages: steps
            .iter()
            .enumerate()
            .map(|(n, (id, kind, input, output, _))| StageDescriptor {
                id: (*id).to_owned(),
                kind: (*kind).to_owned(),
                inputs: vec![PortDescriptor::new("in", *input)],
                outputs: if n + 1 == steps.len() && !sink {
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

/// `convert` → `dc` → `shift` → `filter` → `product` → `pass` (products) → sink: a signal part
/// and a decode part (`SignalDecode` splits before `pass_through`).
pub fn product_chain() -> PipelineGraph {
    chain(
        &[
            (
                "convert",
                "engine.convert",
                DataKind::Iq,
                DataKind::Complex,
                None,
            ),
            (
                "dc",
                "engine.dc_block",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
            (
                "shift",
                "engine.frequency_shift",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
            (
                "filter",
                "engine.lowpass",
                DataKind::Complex,
                DataKind::Complex,
                None,
            ),
            (
                "product",
                "test.to_product",
                DataKind::Complex,
                DataKind::Products,
                None,
            ),
            (
                "pass",
                "test.pass_through",
                DataKind::Products,
                DataKind::Products,
                Some(3),
            ),
        ],
        true,
    )
}

/// Builds `graph` with `registry` and `values`.
pub fn instance(graph: &PipelineGraph, registry: &StageRegistry, values: &StageValues) -> Instance {
    let platform = platform();
    build(
        &swr_pipeline::BuildRequest {
            graph,
            values,
            profile: platform.profile(),
            source_rate: RATE,
        },
        registry,
    )
    .unwrap()
}

/// Puts a new instance of `graph` under a supervisor.
pub fn pipeline(
    graph: &PipelineGraph,
    registry: &StageRegistry,
    values: &StageValues,
    policy: PlacementPolicy,
    io: PipelineIo,
    threads: &swr_core::ThreadManager,
) -> Pipeline {
    let platform = platform();
    let plan = ExecutionPlan::new(graph, platform.profile(), policy);
    Pipeline::spawn(instance(graph, registry, values), plan, io, threads).unwrap()
}

// ---------------------------------------------------------------------------------------------
// Source

/// A synthetic device: a pool of `cs16` blocks and the processing queue of each run.
#[derive(Clone)]
pub struct Feed {
    pool: BlockPool<Cs16>,
    /// The producer end of the current run's queue (the "acquisition").
    pub sender: Arc<Mutex<Option<Sender<IqBlock>>>>,
    /// Counters of the current run's queue.
    pub queue: Arc<Mutex<Option<QueueMonitor<IqBlock>>>>,
    /// Runs opened.
    pub opened: Arc<AtomicU64>,
}

impl Feed {
    pub fn new(pool_blocks: usize) -> Self {
        Self {
            pool: BlockPool::new(pool_blocks, BLOCK).unwrap(),
            sender: Arc::new(Mutex::new(None)),
            queue: Arc::new(Mutex::new(None)),
            opened: Arc::new(AtomicU64::new(0)),
        }
    }

    /// The pool (to check every block returned).
    pub fn pool(&self) -> &BlockPool<Cs16> {
        &self.pool
    }

    /// Block `n` of the stream: deterministic samples.
    pub fn block(&self, n: u64) -> Option<IqBlock> {
        let mut block = self.pool.try_acquire().ok()?;
        {
            let mut writer = block.write();
            for (i, s) in writer.buffer_mut().iter_mut().enumerate() {
                let x = (n as usize * BLOCK + i) as i64;
                *s = Cs16 {
                    i: ((x * 37) % 2001 - 1000) as i16,
                    q: ((x * 91) % 1501 - 750) as i16,
                };
            }
            writer.set_len(BLOCK).unwrap();
            *writer.metadata_mut() = BlockMetadata {
                sequence: n,
                sample_rate_hz: RATE,
                center_frequency_hz: 1_694_100_000,
                ..BlockMetadata::default()
            };
        }
        Some(IqBlock::from(block.freeze()))
    }

    /// An opener whose queue (`capacity`, `DropNewest`) holds blocks `0..prefill` at the start;
    /// with `close`, the queue is closed after them (the stream ends), otherwise its producer end
    /// stays in [`Feed::sender`].
    pub fn opener(&self, capacity: usize, prefill: u64, close: bool) -> SourceOpener {
        let feed = self.clone();
        Box::new(move || {
            feed.opened.fetch_add(1, Ordering::Relaxed);
            let (mut sender, receiver) = bounded(capacity, OverflowPolicy::DropNewest).unwrap();
            for n in 0..prefill {
                let Some(block) = feed.block(n) else {
                    panic!("the pool is too small for the prefill")
                };
                assert!(sender.push(block).is_queued());
            }
            *feed.queue.lock().unwrap() = Some(receiver.monitor());
            if close {
                drop(sender);
            } else {
                *feed.sender.lock().unwrap() = Some(sender);
            }
            Ok(receiver)
        })
    }

    /// Closes the current run's queue (the device went away).
    pub fn close(&self) {
        self.sender.lock().unwrap().take();
    }
}

// ---------------------------------------------------------------------------------------------
// Sink and events

/// What reached the sink.
#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub sequence: u64,
    pub discontinuity: bool,
    pub content: Vec<u8>,
}

/// A sink that keeps every product.
#[derive(Clone, Default)]
pub struct Collect {
    pub products: Arc<Mutex<Vec<Product>>>,
}

impl Collect {
    pub fn len(&self) -> usize {
        self.products.lock().unwrap().len()
    }

    pub fn take(&self) -> Vec<Product> {
        std::mem::take(&mut *self.products.lock().unwrap())
    }

    pub fn sink(&self) -> Box<dyn ProductSink> {
        Box::new(self.clone())
    }
}

impl ProductSink for Collect {
    fn deliver(&mut self, unit: Unit) {
        if let Unit::File(mut file) = unit {
            let header = file.header;
            self.products.lock().unwrap().push(Product {
                sequence: header.sequence,
                discontinuity: header.discontinuity,
                content: file.take_content(),
            });
        }
    }
}

/// Records the run events.
#[derive(Clone, Default)]
pub struct Events {
    pub events: Arc<Mutex<Vec<RunEvent>>>,
}

impl Events {
    pub fn observer(&self) -> Arc<dyn RunObserver> {
        Arc::new(self.clone())
    }

    pub fn snapshot(&self) -> Vec<RunEvent> {
        self.events.lock().unwrap().clone()
    }

    /// Waits for the `n`-th `Ended` event and returns its report.
    pub fn wait_ended(&self, n: usize) -> swr_pipeline::StopReport {
        let mut found = None;
        wait_for("the run ended by itself", || {
            found = self
                .snapshot()
                .into_iter()
                .filter_map(|e| match e {
                    RunEvent::Ended(report) => Some(report),
                    _ => None,
                })
                .nth(n - 1);
            found.is_some()
        });
        found.unwrap()
    }
}

impl RunObserver for Events {
    fn on_event(&self, _pipeline: &str, event: &RunEvent) {
        self.events.lock().unwrap().push(event.clone());
    }
}
