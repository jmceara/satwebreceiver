// SPDX-License-Identifier: GPL-3.0-or-later

//! The supervisor of one pipeline (task 070): a thread that owns the instance while it does not
//! run and executes the commands of a bounded control queue one at a time, so commands never
//! interleave. Callers hold a [`Controller`]: blocking or asynchronous, each command with a
//! timeout. It derives and publishes the states (task 071) and manages failures (task 072):
//! bounded automatic recovery through the normal start path, unresponsive stages, error records
//! and rate-limited notices.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    DegradationState, EventBus, IqBlock, OverflowPolicy, PopTimeoutError, Pushed, QueueMonitor,
    QueueStats, Receiver, Sender, StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec,
    Unit, bounded,
};

use super::clock::{Clock, SystemClock};
use super::failure::{
    ErrorNotice, ErrorRecord, ErrorReport, FailureClass, Notices, Observed, RecoveryPolicy,
    RecoveryView, StageErrors,
};
use super::guard::{STAGE_PANICKED, contain};
use super::link::link;
use super::metrics::{Collector, LiveRun, MetricsPolicy, PipelineMetrics, Totals};
use super::placement::ExecutionPlan;
use super::unit::{ExecutionUnit, Exit, Input, ReturnSlot, RunControl};
use super::watch::{StageSample, StatePolicy, Watch, Window};
use super::{
    COMMAND_QUEUE, Command, CommandError, CommandOutcome, Fault, PipelineIo, ProductSink, RunEvent,
    RunObserver, RunStatus, SetupError, SourceOpener, StopReport, UnitView,
};
use crate::build::{Instance, ParameterControl};
use crate::state::{Reason, State, StateCell, StateSnapshot, Transition, reasons};

/// Longest wait of an idle supervisor before it checks whether the run ended by itself.
const TICK: Duration = Duration::from_millis(50);
/// Most of a stop deadline kept for the forced phase.
const FORCE_GRACE: Duration = Duration::from_millis(250);
/// Deadline of the stop when the pipeline is dropped or its supervisor is stopped, and of the
/// forced stop of a run with an unresponsive stage.
const DROP_DEADLINE: Duration = Duration::from_secs(1);
/// Margin over a stop deadline given to the command that carries it.
const COMMAND_MARGIN: Duration = Duration::from_secs(1);

/// The engine's error for a stage found unresponsive.
const STAGE_UNRESPONSIVE: (&str, &str) = (
    "pipeline.stage_unresponsive",
    "the stage made no progress and was abandoned",
);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Reply = Result<CommandOutcome, CommandError>;

/// A command with its expiry and where to answer.
struct Envelope {
    command: Command,
    expires: Instant,
    reply: async_channel::Sender<Reply>,
}

/// The answer to a submitted command.
#[derive(Debug)]
pub struct Ticket {
    reply: async_channel::Receiver<Reply>,
}

impl Ticket {
    /// Waits for the answer on the Tokio runtime (or any executor): never blocks the thread.
    ///
    /// # Errors
    ///
    /// The command's [`CommandError`], or `Closed` when the supervisor ended without answering.
    pub async fn outcome(self) -> Reply {
        self.reply.recv().await.unwrap_or(Err(CommandError::Closed))
    }

    /// Waits for the answer, blocking the calling thread (never on a runtime worker). The
    /// supervisor answers every command within its timeout plus the end of the command before it.
    ///
    /// # Errors
    ///
    /// As [`Ticket::outcome`].
    pub fn wait(self) -> Reply {
        self.reply
            .recv_blocking()
            .unwrap_or(Err(CommandError::Closed))
    }
}

/// What the status reads, updated by the supervisor at each transition.
struct StatusInner {
    running: bool,
    source: Option<QueueMonitor<IqBlock>>,
    links: Vec<QueueMonitor<Unit>>,
    last: Option<StopReport>,
    errors: ErrorReport,
    metrics: Option<PipelineMetrics>,
}

struct StatusCell {
    plan: ExecutionPlan,
    inner: Mutex<StatusInner>,
}

/// How a pipeline is supervised: its state thresholds (task 071), its recovery policy and
/// failure thresholds (task 072), where its transitions and error notices are published, and the
/// clock of its delays.
#[derive(Clone, Debug)]
pub struct SupervisorOptions {
    /// Thresholds of the warning conditions.
    pub states: StatePolicy,
    /// Automatic recovery and failure thresholds.
    pub recovery: RecoveryPolicy,
    /// Where every transition is published; `None` keeps them in the history only.
    pub events: Option<EventBus<Transition>>,
    /// Where the rate-limited error notices are published (the log subscribes).
    pub errors: Option<EventBus<ErrorNotice>>,
    /// The clock of the recovery delays, the reset window, the unresponsive threshold and the
    /// summaries.
    pub clock: Arc<dyn Clock>,
    /// Collection and snapshot interval of the metrics (task 073).
    pub metrics: MetricsPolicy,
    /// Where every metrics snapshot is published; `None` keeps the latest only.
    pub metrics_bus: Option<EventBus<PipelineMetrics>>,
    /// The system load level: the snapshot interval stretches when operational information is
    /// reduced (`None`: never stretched).
    pub load: Option<DegradationState>,
}

impl Default for SupervisorOptions {
    fn default() -> Self {
        Self {
            states: StatePolicy::default(),
            recovery: RecoveryPolicy::default(),
            events: None,
            errors: None,
            clock: Arc::new(SystemClock),
            metrics: MetricsPolicy::default(),
            metrics_bus: None,
            load: None,
        }
    }
}

/// Commands and status of one pipeline; cheap to clone, usable from any thread.
#[derive(Clone)]
pub struct Controller {
    id: Arc<str>,
    commands: Arc<Mutex<Sender<Envelope>>>,
    status: Arc<StatusCell>,
    parameters: ParameterControl,
    states: StateCell,
}

impl std::fmt::Debug for Controller {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Controller")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Controller {
    /// Identifier of the pipeline.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Queues `command`; never blocks. A command still queued when `timeout` ends is answered
    /// `TimedOut` without being executed, and the drain deadline of a stop is cut to what is left
    /// of `timeout`, so the answer comes within `timeout` once the command before it ended.
    ///
    /// # Errors
    ///
    /// `Busy` when [`COMMAND_QUEUE`] commands wait already; `Closed` after shutdown.
    pub fn submit(&self, command: Command, timeout: Duration) -> Result<Ticket, CommandError> {
        let (reply, receiver) = async_channel::bounded(1);
        let now = Instant::now();
        let expires = now
            .checked_add(timeout)
            .unwrap_or_else(|| now + Duration::from_hours(24));
        match lock(&self.commands).push(Envelope {
            command,
            expires,
            reply,
        }) {
            Pushed::Accepted | Pushed::DroppedOldest => Ok(Ticket { reply: receiver }),
            Pushed::Closed(_) => Err(CommandError::Closed),
            Pushed::Rejected(_) | Pushed::DroppedNewest => Err(CommandError::Busy),
        }
    }

    /// Executes `command` from an asynchronous caller (the API on the Tokio runtime).
    ///
    /// # Errors
    ///
    /// [`CommandError`].
    pub async fn execute(&self, command: Command, timeout: Duration) -> Reply {
        self.submit(command, timeout)?.outcome().await
    }

    /// Executes `command`, blocking the calling thread.
    ///
    /// # Errors
    ///
    /// [`CommandError`].
    pub fn execute_blocking(&self, command: Command, timeout: Duration) -> Reply {
        self.submit(command, timeout)?.wait()
    }

    /// The control of the stages' parameters (task 069).
    #[must_use]
    pub fn parameters(&self) -> ParameterControl {
        self.parameters.clone()
    }

    /// A snapshot of the execution: placement, units, queue counters, how the last run ended.
    #[must_use]
    pub fn status(&self) -> RunStatus {
        let plan = &self.status.plan;
        let inner = lock(&self.status.inner);
        RunStatus {
            running: inner.running,
            placement: Some(plan.policy().placement),
            units: plan
                .units()
                .iter()
                .map(|u| UnitView {
                    thread: u.thread.clone(),
                    stages: plan.stage_ids()[u.stages.clone()].to_vec(),
                })
                .collect(),
            source: inner.source.as_ref().map(QueueMonitor::stats),
            links: inner.links.iter().map(QueueMonitor::stats).collect(),
            last: inner.last.clone(),
        }
    }

    /// The error counters and last errors per stage, the sink refusals, the abandoned threads and
    /// the recovery (task 072). Updated by the supervisor once per sampling window and at the end
    /// of each run.
    #[must_use]
    pub fn errors(&self) -> ErrorReport {
        lock(&self.status.inner).errors.clone()
    }

    /// The latest metrics snapshot (task 073): taken when the pipeline is created, then once per
    /// interval (stretched under load) and at the end of each run.
    #[must_use]
    pub fn metrics(&self) -> PipelineMetrics {
        lock(&self.status.inner).metrics.clone().unwrap_or_else(|| {
            unreachable!("the first snapshot is taken before the controller is handed out")
        })
    }

    /// The states of the pipeline and its stages (task 071).
    #[must_use]
    pub fn state(&self) -> StateSnapshot {
        self.states.snapshot()
    }

    /// The latest state transitions of the pipeline and its stages, oldest first.
    #[must_use]
    pub fn transitions(&self) -> Vec<Transition> {
        self.states.transitions()
    }

    /// State changes the transition table refused: always 0 unless the engine has a defect.
    #[must_use]
    pub fn refused_transitions(&self) -> u64 {
        self.states.refused()
    }

    /// Closes the command queue: the supervisor executes what is queued, stops the run and ends.
    fn close(&self) {
        lock(&self.commands).close();
    }
}

/// A pipeline instance under its supervisor. Dropping it stops the run (short deadline) and ends
/// the supervisor; [`Pipeline::shutdown`] does it with a chosen deadline and waits.
pub struct Pipeline {
    controller: Controller,
    supervisor: ThreadHandle,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Pipeline")
            .field("id", &self.controller.id)
            .finish_non_exhaustive()
    }
}

impl Pipeline {
    /// Puts `instance` under a new supervisor thread (`swr-plc-<pipeline>`) with the default
    /// [`SupervisorOptions`]; nothing runs until a `Start` command.
    ///
    /// # Errors
    ///
    /// `PlanMismatch` when `plan` is not the plan of the instance's graph; `MissingSink` when
    /// the chain ends at the sink and `io` has none; `Thread` when the system refuses the thread.
    pub fn spawn(
        instance: Instance,
        plan: ExecutionPlan,
        io: PipelineIo,
        threads: &ThreadManager,
    ) -> Result<Self, SetupError> {
        Self::spawn_with(instance, plan, io, threads, SupervisorOptions::default())
    }

    /// As [`Pipeline::spawn`], supervised with `options`. The pipeline starts `Available`.
    ///
    /// # Errors
    ///
    /// As [`Pipeline::spawn`].
    pub fn spawn_with(
        mut instance: Instance,
        plan: ExecutionPlan,
        io: PipelineIo,
        threads: &ThreadManager,
        options: SupervisorOptions,
    ) -> Result<Self, SetupError> {
        if instance.stage_ids() != plan.stage_ids() || plan.pipeline() != instance.id().as_str() {
            return Err(SetupError::PlanMismatch);
        }
        if plan.has_sink() && io.sink.is_none() {
            return Err(SetupError::MissingSink);
        }
        let (commands, receiver) = bounded(COMMAND_QUEUE, OverflowPolicy::Reject)
            .unwrap_or_else(|_| unreachable!("capacity above 0"));
        let ids: Vec<Arc<str>> = plan
            .stage_ids()
            .iter()
            .map(|s| Arc::from(s.as_str()))
            .collect();
        let totals: Vec<StageErrors> = plan
            .stage_ids()
            .iter()
            .map(|s| StageErrors {
                stage: s.clone(),
                ..StageErrors::default()
            })
            .collect();
        let status = Arc::new(StatusCell {
            plan: plan.clone(),
            inner: Mutex::new(StatusInner {
                running: false,
                source: None,
                links: Vec::new(),
                last: None,
                errors: ErrorReport {
                    stages: totals.clone(),
                    ..ErrorReport::default()
                },
                metrics: None,
            }),
        });
        let id: Arc<str> = Arc::from(instance.id().as_str());
        let cell = StateCell::new(&id, plan.stage_ids(), &State::Available, options.events);
        let controller = Controller {
            id: Arc::clone(&id),
            commands: Arc::new(Mutex::new(commands)),
            status: Arc::clone(&status),
            parameters: instance.control(),
            states: cell.clone(),
        };
        let stage_count = plan.stage_ids().len();
        let collector = Collector::new(&id, options.metrics, options.load, options.metrics_bus);
        let collector = first_snapshot(&mut instance, &plan, &status, collector);
        let supervisor = Supervisor {
            id: Arc::clone(&id),
            ids,
            sink: if plan.has_sink() { io.sink } else { None },
            instance,
            plan,
            source: io.source,
            threads: threads.clone(),
            observer: io.observer,
            status,
            run: None,
            leftover: None,
            lost: false,
            states: cell,
            policy: options.states,
            phase: Phase::Idle,
            watch: Watch::new(options.states, stage_count),
            recovery: options.recovery,
            clock: options.clock,
            attempts: 0,
            running_since: None,
            totals,
            sink_refusals: 0,
            abandoned: 0,
            restarts: 0,
            exhausted: 0,
            notices: Notices::default(),
            notice_bus: options.errors,
            collector,
            discarded: 0,
        };
        let mut cell = Some((supervisor, receiver));
        let handle = threads
            .spawn(
                ThreadSpec::new(format!("swr-plc-{id}"), ThreadRole::Service),
                move |stop| {
                    if let Some((supervisor, mut receiver)) = cell.take() {
                        supervisor.serve(&mut receiver, stop);
                    }
                    Ok(())
                },
            )
            .map_err(|e| SetupError::Thread(e.to_string()))?;
        Ok(Self {
            controller,
            supervisor: handle,
        })
    }

    /// Its controller.
    #[must_use]
    pub fn controller(&self) -> Controller {
        self.controller.clone()
    }

    /// Identifier of the pipeline.
    #[must_use]
    pub fn id(&self) -> &str {
        self.controller.id()
    }

    /// Stops the run (if any) within `deadline`, then ends the supervisor and waits for it.
    ///
    /// # Errors
    ///
    /// The stop command's [`CommandError`].
    pub fn shutdown(self, deadline: Duration) -> Reply {
        let ticket = self.begin_shutdown(deadline);
        self.finish_shutdown(ticket, deadline)
    }

    /// Submits the stop of a shutdown.
    pub(crate) fn begin_shutdown(&self, deadline: Duration) -> Result<Ticket, CommandError> {
        self.controller
            .submit(Command::Stop { deadline }, deadline + COMMAND_MARGIN)
    }

    /// Waits for the stop, closes the commands and joins the supervisor.
    pub(crate) fn finish_shutdown(
        self,
        ticket: Result<Ticket, CommandError>,
        deadline: Duration,
    ) -> Reply {
        let result = ticket.and_then(Ticket::wait);
        self.controller.close();
        let _ = self.supervisor.join_timeout(deadline + COMMAND_MARGIN);
        result
    }
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        self.controller.close();
    }
}

/// One worker thread of a run.
struct Worker {
    handle: ThreadHandle,
    slot: ReturnSlot,
    joined: bool,
}

/// A run in progress (or a stopped run whose units have not all ended).
struct Run {
    control: Arc<RunControl>,
    workers: Vec<Worker>,
    /// Counters of its processing queue.
    source: Option<QueueMonitor<IqBlock>>,
    /// Counters of its links, in order.
    links: Vec<QueueMonitor<Unit>>,
    /// When the warning conditions are sampled next.
    next_sample: Instant,
    /// Per unit, the last progress beat seen and since when (supervisor clock).
    beats: Vec<(u64, Instant)>,
}

impl Run {
    /// Waits until every worker ended or `until` passed; whether they all ended.
    fn wait_until(&mut self, until: Instant) -> bool {
        for worker in &mut self.workers {
            if !worker.joined {
                let remaining = until.saturating_duration_since(Instant::now());
                worker.joined = worker.handle.join_timeout(remaining).is_some();
            }
        }
        self.workers.iter().all(|w| w.joined)
    }

    /// Whether every worker ended, without waiting.
    fn poll(&mut self) -> bool {
        self.wait_until(Instant::now())
    }
}

/// Where the supervisor is, from which the states are derived (tasks 071 and 072).
#[derive(Clone, Debug)]
enum Phase {
    /// Not started, or its source ended: `Available`.
    Idle,
    /// Started, no block taken yet: `Initializing`.
    Starting,
    /// Blocks taken: `Running` (or `Warning`).
    Running,
    /// Stopped by a command: `Stopped`.
    Stopped,
    /// After a fatal failure, restarting automatically: `Warning` with the attempt. `due` is
    /// the time of the next attempt while waiting for it, `None` once restarted and awaiting data.
    Recovering {
        reason: Reason,
        due: Option<Instant>,
    },
    /// Failed: `Error`, with the stage named when a stage failed.
    Failed(Reason),
}

/// The supervisor thread's state.
struct Supervisor {
    id: Arc<str>,
    ids: Vec<Arc<str>>,
    instance: Instance,
    plan: ExecutionPlan,
    source: SourceOpener,
    sink: Option<Box<dyn ProductSink>>,
    threads: ThreadManager,
    observer: Option<Arc<dyn RunObserver>>,
    status: Arc<StatusCell>,
    run: Option<Run>,
    /// A stopped run with a unit still inside a stage call.
    leftover: Option<Run>,
    /// The stages of a run never came back: the instance must be built again.
    lost: bool,
    /// The states of the instance (only the supervisor writes them).
    states: StateCell,
    policy: StatePolicy,
    phase: Phase,
    /// The warning conditions of the current run.
    watch: Watch,
    recovery: RecoveryPolicy,
    clock: Arc<dyn Clock>,
    /// Automatic attempts since the counter was last reset.
    attempts: u32,
    /// When the current run reached `Running` (supervisor clock).
    running_since: Option<Instant>,
    /// Error counters of the runs that ended, per stage.
    totals: Vec<StageErrors>,
    sink_refusals: u64,
    abandoned: u64,
    restarts: u64,
    exhausted: u64,
    notices: Notices,
    notice_bus: Option<EventBus<ErrorNotice>>,
    /// The metrics snapshots (task 073).
    collector: Collector,
    /// Units discarded by the runs that ended.
    discarded: u64,
}

impl Supervisor {
    fn serve(mut self, commands: &mut Receiver<Envelope>, stop: &StopToken) {
        while !stop.is_stopped() {
            match commands.pop_timeout(TICK.min(self.watch.window())) {
                Ok(received) => self.handle(&received.item),
                Err(PopTimeoutError::Timeout) => {}
                Err(PopTimeoutError::Closed) => break,
            }
            self.check_ended();
            self.observe();
        }
        let _ = self.stop(DROP_DEADLINE);
    }

    /// Low-rate observation: a due recovery attempt, the first block taken, the reset window,
    /// then once per window the warning conditions, the unresponsive stages, the error records
    /// and the notices; finally the states.
    fn observe(&mut self) {
        let now = self.clock.now();
        if let Phase::Recovering { due: Some(due), .. } = &self.phase
            && now >= *due
            && self.run.is_none()
        {
            self.attempt_restart();
        }
        let mut stalled = None;
        if let Some(run) = self.run.as_mut() {
            let source = run.source.as_ref().map(QueueMonitor::stats);
            let starting = matches!(
                self.phase,
                Phase::Starting | Phase::Recovering { due: None, .. }
            );
            if starting && source.is_some_and(|s| s.delivered > 0) {
                self.phase = Phase::Running;
                self.running_since = Some(now);
            }
            if matches!(self.phase, Phase::Running)
                && self.attempts > 0
                && self.running_since.is_some_and(|since| {
                    now.saturating_duration_since(since) >= self.recovery.reset_window
                })
            {
                self.attempts = 0;
            }
            let instant = Instant::now();
            if instant >= run.next_sample {
                run.next_sample = instant + self.watch.window();
                let samples: Vec<StageSample> =
                    run.control.probes().iter().map(StageSample::of).collect();
                self.watch.sample(
                    &Window {
                        source,
                        stages: &samples,
                        sink_refusals: run.control.sink_refusals(),
                        running: matches!(self.phase, Phase::Running),
                    },
                    SystemTime::now(),
                );
                run.control.request_sample();
                stalled = stalled_stage(run, now, self.recovery.stall_after);
            }
        }
        if let Some(stage) = stalled {
            self.abandon(stage);
        }
        self.record_errors();
        self.publish();
        if self.collector.due(Instant::now()) {
            self.snapshot_metrics();
        }
    }

    /// A periodic metrics snapshot: the run in progress, or the last one.
    fn snapshot_metrics(&mut self) {
        let time_running = match self.phase {
            Phase::Running => self
                .running_since
                .map(|since| self.clock.now().saturating_duration_since(since)),
            _ => None,
        };
        let mut status = lock(&self.status.inner);
        let errors = &status.errors;
        match &self.run {
            Some(run) => {
                let links: Vec<QueueStats> = run.links.iter().map(QueueMonitor::stats).collect();
                let discarded = run.control.discarded();
                self.collector.snapshot(
                    Some(&LiveRun {
                        meter: run.control.meter(),
                        stages: run.control.meters(),
                        links: &links,
                        discarded,
                        time_running,
                    }),
                    &Totals {
                        errors,
                        discarded: self.discarded + discarded,
                    },
                );
            }
            None => self.collector.snapshot(
                None,
                &Totals {
                    errors,
                    discarded: self.discarded,
                },
            ),
        }
        status.metrics = self.collector.latest();
    }

    /// Derives the states from the phase and the conditions and applies them.
    fn publish(&mut self) {
        let now = SystemTime::now();
        let ids = &self.ids;
        let each = |state: State| vec![state; ids.len()];
        let (own, stages) = match &self.phase {
            Phase::Idle => (State::Available, each(State::Available)),
            Phase::Stopped => (State::Stopped, each(State::Stopped)),
            Phase::Starting => (
                self.watch
                    .pipeline_warning(now)
                    .map_or(State::Initializing, State::Warning),
                each(State::Initializing),
            ),
            Phase::Running => (
                self.watch
                    .pipeline_warning(now)
                    .map_or(State::Running, State::Warning),
                ids.iter()
                    .enumerate()
                    .map(|(n, id)| {
                        self.watch
                            .stage_warning(n, now)
                            .map_or(State::Running, |r| State::Warning(r.at_stage(&**id)))
                    })
                    .collect(),
            ),
            // Every stage waits for the restart with the pipeline.
            Phase::Recovering { reason, .. } => (
                State::Warning(reason.clone()),
                each(State::Warning(reason.clone())),
            ),
            Phase::Failed(reason) => (
                State::Error(reason.clone()),
                ids.iter()
                    .map(|id| {
                        if reason.stage() == Some(&**id) {
                            State::Error(reason.clone())
                        } else {
                            State::Available
                        }
                    })
                    .collect(),
            ),
        };
        // An illegal transition is a defect of the derivation: refused and counted, never shown.
        let _ = self.states.apply(&own, &stages);
    }

    fn enter(&mut self, phase: Phase) {
        self.phase = phase;
        self.publish();
    }

    /// A manual start that could not complete: `Error` (no automatic retry of an operator's
    /// start; the reason says why).
    fn fail_start(&mut self, error: &CommandError) {
        let mut reason = Reason::new(error.code(), reasons::START_FAILED_KEY);
        if let CommandError::StageFailed(fault) = error {
            reason = reason.at_stage(fault.stage.as_str());
        }
        self.enter(Phase::Failed(reason));
    }

    /// A fatal failure of a run (or of a recovery attempt): the next attempt after its delay, or
    /// `Error` when the attempts are exhausted.
    fn on_fault(&mut self, code: &str, stage: Option<&str>) {
        self.attempts += 1;
        let with_stage = |reason: Reason| match stage {
            Some(stage) => reason.at_stage(stage.to_owned()),
            None => reason,
        };
        if self.attempts > self.recovery.max_attempts {
            let key = if self.recovery.max_attempts == 0 {
                reasons::STAGE_FAILED_KEY
            } else {
                self.exhausted += 1;
                reasons::RECOVERY_EXHAUSTED_KEY
            };
            let mut reason = with_stage(Reason::new(code.to_owned(), key));
            if self.recovery.max_attempts > 0 {
                reason = reason.with_attempt(self.recovery.max_attempts);
            }
            self.attempts = 0;
            self.enter(Phase::Failed(reason));
        } else {
            let due = self.clock.now() + self.recovery.delay(self.attempts);
            let reason = with_stage(
                Reason::new(code.to_owned(), reasons::RECOVERING_KEY).with_attempt(self.attempts),
            );
            self.enter(Phase::Recovering {
                reason,
                due: Some(due),
            });
        }
    }

    /// The automatic restart: the normal start path, the state staying `Warning` with the attempt
    /// until data flows. A failure to start is another failed attempt.
    fn attempt_restart(&mut self) {
        let Phase::Recovering { reason, .. } = self.phase.clone() else {
            return;
        };
        if !self.reclaim_leftover() || self.lost {
            self.enter(Phase::Failed(Reason::new(
                reasons::STAGES_LOST.0,
                reasons::STAGES_LOST.1,
            )));
            return;
        }
        self.restarts += 1;
        self.phase = Phase::Recovering { reason, due: None };
        match self.start_run() {
            Ok(()) => self.notify(&RunEvent::Started),
            Err(error) => {
                let stage = match &error {
                    CommandError::StageFailed(fault) => Some(fault.stage.clone()),
                    _ => None,
                };
                self.on_fault(error.code(), stage.as_deref());
            }
        }
    }

    /// The run with an unresponsive stage: forced to stop; the unit inside the call is
    /// abandoned (counted; its stages come back if it ever returns) and the instance turns to
    /// `Error`. Acquisition holds nothing of the pipeline, so it is not affected.
    fn abandon(&mut self, stage: usize) {
        let Some(mut run) = self.run.take() else {
            return;
        };
        run.control.force();
        let _ = run.wait_until(Instant::now() + DROP_DEADLINE);
        let report = self.finish(run, false, DROP_DEADLINE);
        self.abandoned += report.stragglers.len() as u64;
        let id = self
            .ids
            .get(stage)
            .cloned()
            .unwrap_or_else(|| Arc::from(""));
        if let Some(total) = self.totals.get_mut(stage) {
            total.stalls += 1;
            total.last = Some(ErrorRecord {
                class: FailureClass::Stall,
                code: STAGE_UNRESPONSIVE.0.to_owned(),
                message: STAGE_UNRESPONSIVE.1.to_owned(),
                time: SystemTime::now(),
            });
        }
        self.attempts = 0;
        self.enter(Phase::Failed(
            Reason::new(STAGE_UNRESPONSIVE.0, reasons::STAGE_UNRESPONSIVE_KEY).at_stage(id),
        ));
        self.notify(&RunEvent::Ended(report));
    }

    fn handle(&mut self, envelope: &Envelope) {
        let now = Instant::now();
        let reply = if now > envelope.expires {
            Err(CommandError::TimedOut)
        } else {
            let left = envelope.expires - now;
            match envelope.command {
                Command::Start => self.start(),
                Command::Stop { deadline } => Ok(self.stop(deadline.min(left))),
                Command::Restart { deadline } => self.restart(deadline.min(left)),
            }
        };
        let _ = envelope.reply.try_send(reply);
    }

    fn notify(&self, event: &RunEvent) {
        if let Some(observer) = &self.observer {
            observer.on_event(&self.id, event);
        }
    }

    /// Whether the units of a stopped run have all returned (their stages are back).
    fn reclaim_leftover(&mut self) -> bool {
        if let Some(mut leftover) = self.leftover.take() {
            if !leftover.poll() {
                self.leftover = Some(leftover);
                return false;
            }
            self.reclaim(&leftover);
        }
        true
    }

    /// A run that ended by itself (its source closed and it drained, or a stage failed).
    fn check_ended(&mut self) {
        if let Some(mut leftover) = self.leftover.take() {
            if leftover.poll() {
                self.reclaim(&leftover);
            } else {
                self.leftover = Some(leftover);
            }
        }
        let ended = self.run.as_mut().is_some_and(Run::poll);
        if ended && let Some(run) = self.run.take() {
            let report = self.finish(run, true, Duration::ZERO);
            if let Some(fault) = &report.fault {
                let (code, stage) = (fault.error.code, fault.stage.clone());
                self.on_fault(code, Some(&stage));
            } else if self.lost {
                self.enter(Phase::Failed(Reason::new(
                    reasons::STAGES_LOST.0,
                    reasons::STAGES_LOST.1,
                )));
            } else {
                self.enter(Phase::Idle);
            }
            self.notify(&RunEvent::Ended(report));
        }
    }

    fn start(&mut self) -> Reply {
        if self.run.is_some() {
            return Ok(CommandOutcome::AlreadyRunning);
        }
        if !self.reclaim_leftover() {
            return Err(CommandError::StillStopping);
        }
        if self.lost {
            return Err(CommandError::StagesLost);
        }
        // An operator's start: a fresh recovery budget.
        self.attempts = 0;
        self.watch = Watch::new(self.policy, self.ids.len());
        self.enter(Phase::Starting);
        match self.start_run() {
            Ok(()) => {
                self.notify(&RunEvent::Started);
                Ok(CommandOutcome::Started)
            }
            Err(error) => {
                self.fail_start(&error);
                Err(error)
            }
        }
    }

    /// The start path shared by an operator's start and an automatic restart: open the source,
    /// reset every stage (through the panic boundary), create the links and one thread per unit.
    fn start_run(&mut self) -> Result<(), CommandError> {
        self.watch = Watch::new(self.policy, self.ids.len());
        let receiver = (self.source)().map_err(CommandError::Source)?;
        let source_monitor = receiver.monitor();
        let mut stages = self.instance.take_stages();
        let mut broken = None;
        for stage in &mut stages {
            if contain(|| stage.stage_mut().reset()).is_none() {
                broken = Some(stage.id().to_string());
                break;
            }
        }
        if let Some(stage) = broken {
            self.instance.restore_stages(stages);
            let fault = Fault {
                stage,
                error: STAGE_PANICKED,
            };
            self.count_fault(&fault);
            return Err(CommandError::StageFailed(fault));
        }
        let units = self.plan.units().len();
        let control = Arc::new(RunControl::new(
            self.ids.len(),
            units,
            self.collector.enabled(),
        ));
        let mut first = 0;
        let mut workers: Vec<Worker> = Vec::with_capacity(units);
        let mut links = Vec::new();
        let mut run_links = Vec::new();
        let mut input = Some(Input::Source(receiver));
        let mut failure = None;
        for (index, planned) in self.plan.units().iter().enumerate() {
            let tail = stages.split_off(planned.stages.len());
            let own = std::mem::replace(&mut stages, tail);
            let (exit, next) = match planned.link_capacity {
                Some(capacity) => {
                    let (tx, rx) = link(capacity);
                    links.push(tx.monitor());
                    run_links.push(tx.monitor());
                    (Exit::Link(tx), Some(Input::Link(rx)))
                }
                None => (self.sink.take().map_or(Exit::End, Exit::Sink), None),
            };
            let Some(this_input) = std::mem::replace(&mut input, next) else {
                unreachable!("every unit has an input")
            };
            let unit = ExecutionUnit::new(
                own,
                this_input,
                exit,
                planned.link_capacity,
                Arc::clone(&control),
                (first, index),
            );
            first += planned.stages.len();
            let slot: ReturnSlot = Arc::new(Mutex::new(None));
            let body_slot = Arc::clone(&slot);
            let mut cell = Some(unit);
            match self.threads.spawn(
                ThreadSpec::new(planned.thread.clone(), ThreadRole::Dsp),
                move |stop| {
                    if let Some(unit) = cell.take() {
                        unit.run(stop, &body_slot);
                    }
                    Ok(())
                },
            ) {
                Ok(handle) => workers.push(Worker {
                    handle,
                    slot,
                    joined: false,
                }),
                Err(error) => {
                    // The unit (and its stages) went with the refused thread.
                    failure = Some(error.to_string());
                    break;
                }
            }
        }
        let now = self.clock.now();
        let mut run = Run {
            control,
            beats: vec![(0, now); workers.len()],
            workers,
            source: Some(source_monitor.clone()),
            links: run_links,
            next_sample: Instant::now(),
        };
        if let Some(error) = failure {
            run.control.force();
            let _ = run.wait_until(Instant::now() + DROP_DEADLINE);
            self.lost = true;
            self.instance.set_running(false);
            return Err(CommandError::Thread(error));
        }
        self.install(run, source_monitor, links);
        Ok(())
    }

    /// A run whose threads all started: marked running, its counters shown, its metrics started
    /// at 0.
    fn install(&mut self, run: Run, source: QueueMonitor<IqBlock>, links: Vec<QueueMonitor<Unit>>) {
        self.instance.set_running(true);
        {
            let mut status = lock(&self.status.inner);
            status.running = true;
            status.source = Some(source);
            status.links = links;
        }
        self.running_since = None;
        self.run = Some(run);
        self.collector.begin_run();
        self.snapshot_metrics();
    }

    fn stop(&mut self, deadline: Duration) -> CommandOutcome {
        let Some(mut run) = self.run.take() else {
            // A recovery waiting for its next attempt is cancelled by the operator.
            if matches!(self.phase, Phase::Recovering { .. }) {
                self.attempts = 0;
                self.enter(Phase::Stopped);
            }
            return CommandOutcome::AlreadyStopped;
        };
        let begun = Instant::now();
        let grace = (deadline / 4).min(FORCE_GRACE);
        run.control.stop_intake();
        let graceful = run.wait_until(begun + deadline.saturating_sub(grace));
        if !graceful {
            run.control.force();
            let _ = run.wait_until(begun + deadline);
        }
        let report = self.finish(run, graceful, begun.elapsed());
        self.attempts = 0;
        self.enter(Phase::Stopped);
        self.notify(&RunEvent::Stopped(report.clone()));
        CommandOutcome::Stopped(report)
    }

    fn restart(&mut self, deadline: Duration) -> Reply {
        let report = match self.stop(deadline) {
            CommandOutcome::Stopped(report) => Some(report),
            _ => None,
        };
        self.start()?;
        Ok(CommandOutcome::Restarted(report))
    }

    /// Ends a run whose workers were waited for: the report, the error counters added to the
    /// totals, the stages back.
    fn finish(&mut self, run: Run, graceful: bool, duration: Duration) -> StopReport {
        let stragglers: Vec<String> = run
            .workers
            .iter()
            .filter(|w| !w.joined)
            .map(|w| w.handle.name().to_owned())
            .collect();
        let report = StopReport {
            graceful: graceful && stragglers.is_empty(),
            duration,
            discarded: run.control.discarded(),
            left_in_source: run.control.left_in_source(),
            stragglers,
            refused_changes: run.control.refused_changes(),
            fault: run.control.fault(),
        };
        self.add_run_errors(&run.control);
        if let Some(fault) = &report.fault {
            self.count_fault(fault);
        }
        self.discarded += report.discarded;
        let control = Arc::clone(&run.control);
        let links: Vec<QueueStats> = run.links.iter().map(QueueMonitor::stats).collect();
        if report.stragglers.is_empty() {
            self.reclaim(&run);
        } else {
            self.leftover = Some(run);
        }
        self.instance.set_running(false);
        {
            let mut status = lock(&self.status.inner);
            status.running = false;
            status.source = None;
            status.links.clear();
            status.last = Some(report.clone());
        }
        self.record_errors();
        // The final snapshot of the run: its counters as it ended.
        let mut status = lock(&self.status.inner);
        self.collector.end_run(
            &LiveRun {
                meter: control.meter(),
                stages: control.meters(),
                links: &links,
                discarded: report.discarded,
                time_running: None,
            },
            &Totals {
                errors: &status.errors,
                discarded: self.discarded,
            },
        );
        status.metrics = self.collector.latest();
        drop(status);
        report
    }

    /// Adds the counters of an ended run to the totals.
    fn add_run_errors(&mut self, control: &RunControl) {
        for (total, probe) in self.totals.iter_mut().zip(control.probes()) {
            let counters = probe.counters();
            total.data_errors += counters.data_errors;
            total.oversized += probe.oversized_count();
            total.recoverable += probe.recoverable_count();
            if let Some(last) = probe.last()
                && total.last.as_ref().is_none_or(|l| l.time <= last.time)
            {
                total.last = Some(last);
            }
        }
        self.sink_refusals += control.sink_refusals();
    }

    /// Counts a fatal failure or a panic of a stage.
    fn count_fault(&mut self, fault: &Fault) {
        let Some(n) = self.ids.iter().position(|id| **id == *fault.stage) else {
            return;
        };
        let class = if fault.error == STAGE_PANICKED {
            FailureClass::Panic
        } else {
            FailureClass::Fatal
        };
        if let Some(total) = self.totals.get_mut(n) {
            match class {
                FailureClass::Panic => total.panics += 1,
                _ => total.fatal += 1,
            }
            total.last = Some(ErrorRecord {
                class,
                code: fault.error.code.to_owned(),
                message: fault.error.message.to_owned(),
                time: SystemTime::now(),
            });
        }
    }

    /// Publishes the error report (totals plus the current run) and the notices it calls for.
    fn record_errors(&mut self) {
        let mut stages = self.totals.clone();
        let mut sink_refusals = self.sink_refusals;
        if let Some(run) = &self.run {
            for (stage, probe) in stages.iter_mut().zip(run.control.probes()) {
                stage.data_errors += probe.counters().data_errors;
                stage.oversized += probe.oversized_count();
                stage.recoverable += probe.recoverable_count();
                if let Some(last) = probe.last()
                    && stage.last.as_ref().is_none_or(|l| l.time <= last.time)
                {
                    stage.last = Some(last);
                }
            }
            sink_refusals += run.control.sink_refusals();
        }
        let now = self.clock.now();
        let interval = self.recovery.summary_interval;
        for (n, stage) in stages.iter().enumerate() {
            for class in FailureClass::ALL {
                if class == FailureClass::Resource {
                    continue;
                }
                let last = stage.last.as_ref().filter(|r| r.class == class);
                self.notices.observe(
                    &self.id,
                    &Observed {
                        stage: self.ids.get(n).map(|id| (n, id)),
                        class,
                        total: stage.count(class),
                        last,
                    },
                    interval,
                    now,
                    self.notice_bus.as_ref(),
                );
            }
        }
        self.notices.observe(
            &self.id,
            &Observed {
                stage: None,
                class: FailureClass::Resource,
                total: sink_refusals,
                last: None,
            },
            interval,
            now,
            self.notice_bus.as_ref(),
        );
        let last = stages
            .iter()
            .filter_map(|s| s.last.as_ref().map(|r| (s.stage.clone(), r.clone())))
            .max_by_key(|(_, r)| r.time);
        let next_attempt_in = match &self.phase {
            Phase::Recovering { due: Some(due), .. } => Some(due.saturating_duration_since(now)),
            _ => None,
        };
        let report = ErrorReport {
            stages,
            sink_refusals,
            abandoned_threads: self.abandoned,
            recovery: RecoveryView {
                attempt: match &self.phase {
                    Phase::Recovering { reason, .. } => reason.attempt().unwrap_or(0),
                    _ => self.attempts,
                },
                next_attempt_in,
                restarts: self.restarts,
                exhausted: self.exhausted,
            },
            last,
        };
        lock(&self.status.inner).errors = report;
    }

    /// Puts the stages of an ended run back into the instance, in order.
    fn reclaim(&mut self, run: &Run) {
        let mut stages = Vec::with_capacity(self.ids.len());
        let mut complete = true;
        for worker in &run.workers {
            match lock(&worker.slot).take() {
                Some(returned) => {
                    stages.extend(returned.stages);
                    if returned.sink.is_some() {
                        self.sink = returned.sink;
                    }
                }
                None => complete = false,
            }
        }
        if complete && stages.len() == self.ids.len() {
            self.instance.restore_stages(stages);
        } else {
            self.lost = true;
        }
    }
}

/// The metrics collector of a new pipeline, with the item units of its stages and the threads of
/// its units, after its first snapshot (never ran: no run, every counter absent).
fn first_snapshot(
    instance: &mut Instance,
    plan: &ExecutionPlan,
    status: &StatusCell,
    collector: Collector,
) -> Collector {
    let kinds: Vec<_> = instance
        .stages_mut()
        .iter()
        .map(|s| {
            let info = s.info();
            (
                s.id().to_string(),
                info.input.map(|p| p.kind),
                info.output.map(|p| p.kind),
            )
        })
        .collect();
    let mut collector = collector.with_layout(
        &kinds,
        plan.units().iter().map(|u| u.thread.clone()).collect(),
    );
    let mut inner = lock(&status.inner);
    collector.snapshot(
        None,
        &Totals {
            errors: &inner.errors,
            discarded: 0,
        },
    );
    inner.metrics = collector.latest();
    collector
}

/// The stage (index in the instance) of a unit that has made no progress for `stall_after`,
/// outside the product sink; updates the beats seen.
fn stalled_stage(run: &mut Run, now: Instant, stall_after: Duration) -> Option<usize> {
    let mut stalled = None;
    for ((probe, seen), worker) in run
        .control
        .units()
        .iter()
        .zip(run.beats.iter_mut())
        .zip(&run.workers)
    {
        let beat = probe.beat();
        if worker.joined || beat != seen.0 || probe.in_sink() {
            *seen = (beat, now);
        } else if now.saturating_duration_since(seen.1) >= stall_after && stalled.is_none() {
            stalled = Some(probe.current());
        }
    }
    stalled
}
