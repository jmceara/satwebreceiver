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

/// Serializes the tests of one binary that run pipelines on worker threads. A pipeline hands
/// each unit from thread to thread, and on a saturated machine every handoff waits for the
/// scheduler: several pipelines at once, each with its feeder and supervisor, slow each other down
/// by far more than their share and conditions the tests wait for take minutes. One pipeline at a
/// time keeps the time a test needs proportional to the machine's load, never worse.
pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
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
    fn deliver(&mut self, unit: Unit) -> Result<(), swr_pipeline::Refused> {
        if let Unit::File(mut file) = unit {
            let header = file.header;
            self.products.lock().unwrap().push(Product {
                sequence: header.sequence,
                discontinuity: header.discontinuity,
                content: file.take_content(),
            });
        }
        Ok(())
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

// ---------------------------------------------------------------------------------------------
// Fault injection (task 072)

/// What the fault-injection stage does, changeable while it runs. Counts from 1; 0 is never.
#[derive(Default)]
pub struct FaultControl {
    /// Fatal failure at this unit of each run (since the last reset).
    pub fatal_after: AtomicU64,
    /// Panic at this unit of each run.
    pub panic_after: AtomicU64,
    /// A recoverable failure every n-th unit (counted over all runs).
    pub recoverable_every: AtomicU64,
    /// A data error every n-th unit (counted over all runs).
    pub data_error_every: AtomicU64,
    /// While set, a call never returns (a stage that hangs).
    pub stall: AtomicBool,
    /// Units seen, over all runs.
    pub seen: AtomicU64,
    /// Resets of the stage.
    pub resets: AtomicU64,
}

pub const INJECTED_FATAL: swr_plugin::StageError = swr_plugin::StageError {
    code: "test.injected_fatal",
    message: "the test stage failed as asked",
};

pub const INJECTED_RECOVERABLE: swr_plugin::StageError = swr_plugin::StageError {
    code: "test.injected_recoverable",
    message: "the test stage lost its state as asked",
};

/// Test stage `test.fault`: a complex pass-through that fails as its [`FaultControl`] says.
pub struct FaultStage {
    inner: PassThrough,
    info: StageInfo,
    control: Arc<FaultControl>,
    local: u64,
    data_errors: u64,
}

impl Stage for FaultStage {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        let c = &self.control;
        while c.stall.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.local += 1;
        let global = c.seen.fetch_add(1, Ordering::Relaxed) + 1;
        let at = |n: &AtomicU64, count: u64| {
            let n = n.load(Ordering::Relaxed);
            n > 0 && count == n
        };
        let every = |n: &AtomicU64| {
            let n = n.load(Ordering::Relaxed);
            n > 0 && global.is_multiple_of(n)
        };
        // The injected defect.
        assert!(
            !at(&c.panic_after, self.local),
            "injected defect in the test stage"
        );
        if at(&c.fatal_after, self.local) {
            return Outcome::Fatal(INJECTED_FATAL);
        }
        if every(&c.recoverable_every) {
            return Outcome::Recoverable(INJECTED_RECOVERABLE);
        }
        if every(&c.data_error_every) {
            self.data_errors += 1;
            return Outcome::DataError { count: 1 };
        }
        self.inner.process(input, output)
    }

    fn flush(&mut self, output: &mut Output) -> Outcome {
        self.inner.flush(output)
    }

    fn reset(&mut self) {
        self.control.resets.fetch_add(1, Ordering::Relaxed);
        self.inner.reset();
        self.local = 0;
        self.data_errors = 0;
    }

    fn apply(&mut self, name: &str, value: &ParameterValue) -> Result<(), ParameterError> {
        self.inner.apply(name, value)
    }

    fn counters(&self) -> StageCounters {
        let mut counters = self.inner.counters();
        counters.units_in += self.data_errors;
        counters.data_errors += self.data_errors;
        counters
    }
}

/// Test stage `test.split`, a hostile parser: from each IQ block it writes one packet per sample
/// (at most 16), of a length taken from the sample (0 to 1 023 bytes) although it declares
/// packets of at most 256 bytes; `hostile` counts the packets beyond 256.
pub struct Splitter {
    info: StageInfo,
    counters: StageCounters,
    hostile: Arc<AtomicU64>,
}

impl Stage for Splitter {
    fn info(&self) -> &StageInfo {
        &self.info
    }

    fn process(&mut self, input: &Unit, output: &mut Output) -> Outcome {
        let Unit::Iq(IqBlock::Cs16(block)) = input else {
            self.counters.data_errors += 1;
            return Outcome::DataError { count: 1 };
        };
        self.counters.units_in += 1;
        let read = block.read();
        for sample in read.samples().iter().take(16) {
            let length = usize::from(sample.i.unsigned_abs() & 0x3ff);
            let mut packet = match output.spare(UnitKind::Packet) {
                Some(Unit::Packet(packet)) => packet,
                _ => swr_core::PacketUnit::with_bound(1024).unwrap(),
            };
            let bytes = [sample.q.to_le_bytes()[0]; 1024];
            if packet.extend(&bytes[..length]).is_err() {
                // A spare of a smaller bound: the bytes do not fit, the packet is dropped.
                self.counters.data_errors += 1;
                continue;
            }
            if length > 256 {
                self.hostile.fetch_add(1, Ordering::Relaxed);
            }
            if output.push(Unit::Packet(packet)).is_some() {
                return Outcome::OutputFull;
            }
            self.counters.units_out += 1;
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

/// A stage of another kind with the same behaviour (the registry checks the kind).
pub struct Renamed {
    inner: Box<dyn Stage>,
    info: StageInfo,
}

impl Renamed {
    pub fn new(kind: &str, inner: Box<dyn Stage>) -> Self {
        let mut info = inner.info().clone();
        kind.clone_into(&mut info.kind);
        Self { inner, info }
    }
}

impl Stage for Renamed {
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
}

/// [`registry`] plus `test.fault` (complex, driven by `control`), `test.split` (the hostile
/// parser, counting into `hostile`) and `test.packets` (a packet pass-through of 256 bytes).
pub fn fault_registry(control: &Arc<FaultControl>, hostile: &Arc<AtomicU64>) -> StageRegistry {
    let mut registry = registry(Duration::ZERO, None);
    let control = Arc::clone(control);
    registry
        .register(TestFactory::new("test.fault", move || {
            let inner = PassThrough::new(DataKind::Complex, BLOCK * 4);
            let mut info = inner.info().clone();
            "test.fault".clone_into(&mut info.kind);
            Box::new(FaultStage {
                inner,
                info,
                control: Arc::clone(&control),
                local: 0,
                data_errors: 0,
            })
        }))
        .unwrap();
    let hostile = Arc::clone(hostile);
    registry
        .register(TestFactory::new("test.split", move || {
            let mut info = PassThrough::new(DataKind::Packets, 256).info().clone();
            "test.split".clone_into(&mut info.kind);
            if let Some(input) = info.input.as_mut() {
                input.kind = DataKind::Iq;
                input.max_unit = BLOCK;
            }
            info.max_outputs_per_input = 16;
            Box::new(Splitter {
                info,
                counters: StageCounters::default(),
                hostile: Arc::clone(&hostile),
            })
        }))
        .unwrap();
    registry
        .register(TestFactory::new("test.packets", || {
            Box::new(Renamed::new(
                "test.packets",
                Box::new(PassThrough::new(DataKind::Packets, 256)),
            ))
        }))
        .unwrap();
    registry
}

/// A product sink that refuses every unit while `refuse` is set, and counts what it takes.
#[derive(Clone, Default)]
pub struct RefusingSink {
    pub refuse: Arc<AtomicBool>,
    pub taken: Arc<AtomicU64>,
}

impl ProductSink for RefusingSink {
    fn deliver(&mut self, unit: Unit) -> Result<(), swr_pipeline::Refused> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(swr_pipeline::Refused { unit });
        }
        self.taken.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}
