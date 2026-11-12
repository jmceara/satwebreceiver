// SPDX-License-Identifier: GPL-3.0-or-later

//! An execution unit (task 070): consecutive stages run in sequence on one worker thread. It takes
//! units from its input (the processing queue for the first unit, a link otherwise), passes each
//! through its stages depth first and hands the results to its exit (a link, the product sink, or
//! nothing when the chain ends at a stage). Per batch: no allocation, no log, no lock.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use swr_core::{IqBlock, PopTimeoutError, Receiver, StopToken, Unit};
use swr_plugin::{Outcome, Output, StageError};

use super::link::{LinkRx, LinkTx, Sent, WAIT_SLICE};
use super::watch::StageProbe;
use super::{Fault, ProductSink};
use crate::build::{Applied, BuiltStage};

/// Consecutive `OutputFull` answers, with the output drained each time, after which a stage is
/// considered stuck.
const MAX_OUTPUT_FULL: u32 = 1024;

/// The engine's error for a stage that keeps answering `OutputFull` without progress.
pub(crate) const OUTPUT_STALLED: StageError = StageError {
    code: "pipeline.output_stalled",
    message: "the stage reported a full output again and again although it was drained",
};

/// State shared by the units of one run and its supervisor. Written at batch boundaries and at
/// the end of a unit only.
#[derive(Debug, Default)]
pub(crate) struct RunControl {
    /// Raised by the supervisor once per sampling window: at their next batch boundary the
    /// units copy the status and counters of their stages into `probes` (task 071).
    sample_request: AtomicU64,
    /// One per stage of the instance, in execution order.
    probes: Box<[StageProbe]>,
    /// Stop taking blocks from the source (graceful stop).
    intake_stopped: AtomicBool,
    /// Stop now: process nothing more, discard and count what is held.
    forced: AtomicBool,
    /// Units discarded inside the pipeline.
    discarded: AtomicU64,
    /// Blocks still in the processing queue when the first unit stopped taking them.
    left_in_source: AtomicU64,
    /// Parameter changes a stage refused.
    refused_changes: AtomicU64,
    /// The first fatal stage error of the run.
    fault: Mutex<Option<Fault>>,
}

impl RunControl {
    /// The control of a run over `stages` stages.
    pub(crate) fn new(stages: usize) -> Self {
        Self {
            probes: (0..stages).map(|_| StageProbe::default()).collect(),
            ..Self::default()
        }
    }

    /// Asks the units for a sample of their stages.
    pub(crate) fn request_sample(&self) {
        self.sample_request.fetch_add(1, Ordering::Release);
    }

    /// The last sample of each stage.
    pub(crate) fn probes(&self) -> &[StageProbe] {
        &self.probes
    }

    pub(crate) fn stop_intake(&self) {
        self.intake_stopped.store(true, Ordering::Release);
    }

    pub(crate) fn force(&self) {
        self.forced.store(true, Ordering::Release);
    }

    fn intake_stopped(&self) -> bool {
        self.intake_stopped.load(Ordering::Acquire)
    }

    fn forced(&self) -> bool {
        self.forced.load(Ordering::Acquire)
    }

    fn discard(&self, count: u64) {
        if count > 0 {
            self.discarded.fetch_add(count, Ordering::Relaxed);
        }
    }

    fn record(&self, fault: Fault) {
        let mut slot = self.fault.lock().unwrap_or_else(PoisonError::into_inner);
        if slot.is_none() {
            *slot = Some(fault);
        }
    }

    pub(crate) fn discarded(&self) -> u64 {
        self.discarded.load(Ordering::Relaxed)
    }

    pub(crate) fn left_in_source(&self) -> u64 {
        self.left_in_source.load(Ordering::Relaxed)
    }

    pub(crate) fn refused_changes(&self) -> u64 {
        self.refused_changes.load(Ordering::Relaxed)
    }

    pub(crate) fn fault(&self) -> Option<Fault> {
        self.fault
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// Where a unit takes its input.
pub(crate) enum Input {
    /// The processing queue of the device (first unit).
    Source(Receiver<IqBlock>),
    /// The link from the previous unit.
    Link(LinkRx),
}

/// Where a unit's results go.
pub(crate) enum Exit {
    /// The link to the next unit.
    Link(LinkTx),
    /// The product sink (last unit of a chain that ends at the sink).
    Sink(Box<dyn ProductSink>),
    /// Nowhere: the chain ends at its last stage.
    End,
}

/// What a unit hands back when it ends: its stages and, for the last unit, the sink.
pub(crate) struct Returned {
    pub(crate) stages: Vec<BuiltStage>,
    pub(crate) sink: Option<Box<dyn ProductSink>>,
}

/// The slot through which a unit hands its stages back to the supervisor.
pub(crate) type ReturnSlot = Arc<Mutex<Option<Returned>>>;

/// How processing went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flow {
    Continue,
    /// The next unit is gone (it failed or was forced to stop).
    Closed,
    /// A stop was forced while waiting.
    Aborted,
    /// A stage failed (index in the unit).
    Fatal(usize, StageError),
}

/// How the main loop ended.
enum End {
    /// The input is closed and drained (or the intake stopped): flush.
    Drained,
    /// Forced stop, the next unit gone, or a stage failure: no flush.
    Interrupted,
}

/// Borrowed pieces a unit passes down its stages.
struct Ctx<'a> {
    exit: &'a mut Exit,
    control: &'a RunControl,
    stop: &'a StopToken,
}

impl Ctx<'_> {
    fn aborted(&self) -> bool {
        self.control.forced() || self.stop.is_stopped()
    }
}

/// One execution unit.
pub(crate) struct ExecutionUnit {
    stages: Vec<BuiltStage>,
    outputs: Vec<Output>,
    /// Per stage, room to take the produced units out of its output before passing them on.
    held: Vec<Vec<Unit>>,
    input: Option<Input>,
    exit: Exit,
    control: Arc<RunControl>,
    /// A gap of the processing queue to mark on the next unit the first stage writes.
    gap: bool,
    applied: Applied,
    /// Index of its first stage in the instance (its probes).
    first: usize,
    /// The last sample request served.
    sampled: u64,
}

impl ExecutionUnit {
    /// A unit over `stages` (not empty). Every buffer of the unit is allocated here: each output
    /// has room for what its stage writes per input; the last one also keeps, as spares, the
    /// units of the outgoing link (`link_capacity`) given back by the next unit.
    pub(crate) fn new(
        stages: Vec<BuiltStage>,
        input: Input,
        exit: Exit,
        link_capacity: Option<usize>,
        control: Arc<RunControl>,
        first: usize,
    ) -> Self {
        let last = stages.len().saturating_sub(1);
        let mut outputs = Vec::with_capacity(stages.len());
        let mut held = Vec::with_capacity(stages.len());
        for (n, stage) in stages.iter().enumerate() {
            let room = stage.info().max_outputs_per_input.max(1);
            let capacity = match link_capacity {
                // In the link, being processed by the next unit, and coming back.
                Some(link) if n == last => room + link + 2,
                _ => room,
            };
            outputs.push(Output::with_capacity(capacity));
            held.push(Vec::with_capacity(capacity));
        }
        Self {
            stages,
            outputs,
            held,
            input: Some(input),
            exit,
            control,
            gap: false,
            applied: Applied::default(),
            first,
            sampled: 0,
        }
    }

    /// Runs until the input ends, a stop or a failure; then hands the stages back through
    /// `slot`.
    pub(crate) fn run(mut self, stop: &StopToken, slot: &ReturnSlot) {
        if let End::Drained = self.main_loop(stop)
            && let Flow::Fatal(index, error) = self.flush(stop)
        {
            self.fail(index, error);
        }
        // A last sample: the counters of the run as it ended.
        let probes = self.control.probes.get(self.first..).unwrap_or_default();
        for (stage, probe) in self.stages.iter().zip(probes) {
            probe.store(stage.stage().status(), stage.stage().counters());
        }
        // Whatever is still queued for this unit will never be processed.
        match self.input.take() {
            Some(Input::Source(receiver)) => {
                let left = receiver.stats().len as u64;
                self.control
                    .left_in_source
                    .fetch_add(left, Ordering::Relaxed);
                // Dropping the subscription detaches it; its blocks return to the pool.
                drop(receiver);
            }
            Some(Input::Link(mut link)) => {
                let count = link.discard();
                self.control.discard(count);
            }
            None => {}
        }
        let sink = match std::mem::replace(&mut self.exit, Exit::End) {
            Exit::Sink(sink) => Some(sink),
            // Dropping the link closes it: the next unit drains it, then ends.
            Exit::Link(_) | Exit::End => None,
        };
        *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(Returned {
            stages: std::mem::take(&mut self.stages),
            sink,
        });
    }

    fn fail(&mut self, index: usize, error: StageError) {
        let stage = self
            .stages
            .get(index)
            .map(|s| s.id().to_string())
            .unwrap_or_default();
        self.control.record(Fault { stage, error });
    }

    fn main_loop(&mut self, stop: &StopToken) -> End {
        loop {
            if self.control.forced() || stop.is_stopped() {
                return End::Interrupted;
            }
            self.boundary();
            let next = match self.input.as_mut() {
                Some(Input::Source(source)) => {
                    if self.control.intake_stopped() {
                        return End::Drained;
                    }
                    match source.pop_timeout(WAIT_SLICE) {
                        Ok(received) => {
                            self.gap |= received.lost > 0;
                            Some(Unit::Iq(received.item))
                        }
                        Err(PopTimeoutError::Timeout) => None,
                        Err(PopTimeoutError::Closed) => return End::Drained,
                    }
                }
                Some(Input::Link(link)) => match link.recv() {
                    Ok(unit) => Some(unit),
                    Err(PopTimeoutError::Timeout) => None,
                    Err(PopTimeoutError::Closed) => return End::Drained,
                },
                None => return End::Drained,
            };
            // No data is not an error: the unit waits on its input.
            let Some(unit) = next else { continue };
            let flow = {
                let mut ctx = Ctx {
                    exit: &mut self.exit,
                    control: &self.control,
                    stop,
                };
                feed(
                    &mut self.stages,
                    &mut self.outputs,
                    &mut self.held,
                    0,
                    &mut self.gap,
                    &mut ctx,
                    &unit,
                )
            };
            if let Some(Input::Link(link)) = self.input.as_mut() {
                link.give_back(unit);
            }
            match flow {
                Flow::Continue => {}
                Flow::Closed | Flow::Aborted => return End::Interrupted,
                Flow::Fatal(index, error) => {
                    self.fail(index, error);
                    return End::Interrupted;
                }
            }
        }
    }

    /// Batch boundary: parameter changes, units given back by the next unit, a sample of the
    /// stages when the supervisor asked for one (one atomic load otherwise).
    fn boundary(&mut self) {
        let request = self.control.sample_request.load(Ordering::Acquire);
        if request != self.sampled {
            self.sampled = request;
            let probes = self.control.probes.get(self.first..).unwrap_or_default();
            for (stage, probe) in self.stages.iter().zip(probes) {
                probe.store(stage.stage().status(), stage.stage().counters());
            }
        }
        for stage in &mut self.stages {
            stage.apply_pending(&mut self.applied);
        }
        if !self.applied.refused.is_empty() {
            self.control
                .refused_changes
                .fetch_add(self.applied.refused.len() as u64, Ordering::Relaxed);
            self.applied.refused.clear();
        }
        if let (Exit::Link(link), Some(output)) = (&mut self.exit, self.outputs.last_mut()) {
            link.reclaim(output);
        }
    }

    /// End of stream: each stage in order writes what it still holds, which passes through the
    /// stages after it.
    fn flush(&mut self, stop: &StopToken) -> Flow {
        let mut ctx = Ctx {
            exit: &mut self.exit,
            control: &self.control,
            stop,
        };
        for index in 0..self.stages.len() {
            let stages = &mut self.stages[index..];
            let outputs = &mut self.outputs[index..];
            let held = &mut self.held[index..];
            let mut attempts = 0;
            loop {
                if ctx.aborted() {
                    return Flow::Aborted;
                }
                let outcome = stages[0].stage_mut().flush(&mut outputs[0]);
                let mut no_gap = false;
                let flow = pass_on(stages, outputs, held, index, &mut no_gap, &mut ctx);
                if flow != Flow::Continue {
                    return flow;
                }
                match outcome {
                    Outcome::OutputFull => {
                        attempts += 1;
                        if attempts > MAX_OUTPUT_FULL {
                            return Flow::Fatal(index, OUTPUT_STALLED);
                        }
                    }
                    Outcome::Fatal(error) => return Flow::Fatal(index, error),
                    Outcome::Processed | Outcome::NeedsMoreInput | Outcome::DataError { .. } => {
                        break;
                    }
                }
            }
        }
        Flow::Continue
    }
}

/// Runs `input` through `stages[0]` (index `base` in the unit) and the stages after it. A stage
/// that answers `OutputFull` gets its output drained and the same input again.
fn feed(
    stages: &mut [BuiltStage],
    outputs: &mut [Output],
    held: &mut [Vec<Unit>],
    base: usize,
    gap: &mut bool,
    ctx: &mut Ctx<'_>,
    input: &Unit,
) -> Flow {
    let mut attempts = 0;
    loop {
        let outcome = stages[0].stage_mut().process(input, &mut outputs[0]);
        let flow = pass_on(stages, outputs, held, base, gap, ctx);
        if flow != Flow::Continue {
            return flow;
        }
        match outcome {
            Outcome::OutputFull => {
                attempts += 1;
                if attempts > MAX_OUTPUT_FULL {
                    return Flow::Fatal(base, OUTPUT_STALLED);
                }
            }
            Outcome::Fatal(error) => return Flow::Fatal(base, error),
            // A data error is counted by the stage; processing continues.
            Outcome::Processed | Outcome::NeedsMoreInput | Outcome::DataError { .. } => {
                return Flow::Continue;
            }
        }
    }
}

/// Takes what `stages[0]` wrote and passes each unit to the next stage, or to the exit after the
/// last one. A unit consumed by the next stage returns to the output as a spare.
fn pass_on(
    stages: &mut [BuiltStage],
    outputs: &mut [Output],
    held: &mut [Vec<Unit>],
    base: usize,
    gap: &mut bool,
    ctx: &mut Ctx<'_>,
) -> Flow {
    let next_stages = &mut stages[1..];
    let (output, next_outputs) = outputs.split_at_mut(1);
    let (taken, next_held) = held.split_at_mut(1);
    let (output, taken) = (&mut output[0], &mut taken[0]);
    taken.extend(output.drain());
    let mut flow = Flow::Continue;
    for mut unit in taken.drain(..) {
        if flow != Flow::Continue {
            // Not passed on after a failure or a stop: counted, kept as a spare.
            ctx.control.discard(1);
            output.recycle(unit);
            continue;
        }
        // The processing queue lost blocks before this one: the first stage cannot see it in
        // the shared block, so the engine marks its next output.
        if std::mem::take(gap)
            && let Some(header) = unit.header_mut()
        {
            header.discontinuity = true;
        }
        if next_stages.is_empty() {
            flow = emit(ctx, unit, output);
        } else {
            let mut no_gap = false;
            flow = feed(
                next_stages,
                next_outputs,
                next_held,
                base + 1,
                &mut no_gap,
                ctx,
                &unit,
            );
            output.recycle(unit);
        }
    }
    flow
}

/// Hands a finished unit to the exit of the execution unit.
fn emit(ctx: &mut Ctx<'_>, unit: Unit, output: &mut Output) -> Flow {
    let control = ctx.control;
    let stop = ctx.stop;
    match ctx.exit {
        Exit::Link(link) => match link.send(unit, || control.forced() || stop.is_stopped()) {
            Sent::Delivered => Flow::Continue,
            Sent::Closed(unit) => {
                control.discard(1);
                output.recycle(unit);
                Flow::Closed
            }
            Sent::Aborted(unit) => {
                control.discard(1);
                output.recycle(unit);
                Flow::Aborted
            }
        },
        Exit::Sink(sink) => {
            sink.deliver(unit);
            Flow::Continue
        }
        Exit::End => {
            output.recycle(unit);
            Flow::Continue
        }
    }
}
