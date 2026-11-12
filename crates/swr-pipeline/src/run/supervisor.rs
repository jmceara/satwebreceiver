// SPDX-License-Identifier: GPL-3.0-or-later

//! The supervisor of one pipeline (task 070): a thread that owns the instance while it does not
//! run and executes the commands of a bounded control queue one at a time, so commands never
//! interleave. Callers hold a [`Controller`]: blocking or asynchronous, each command with a
//! timeout.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use swr_core::{
    EventBus, IqBlock, OverflowPolicy, PopTimeoutError, Pushed, QueueMonitor, Receiver, Sender,
    StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec, Unit, bounded,
};
use swr_plugin::StageStatus;

use super::link::link;
use super::placement::ExecutionPlan;
use super::unit::{ExecutionUnit, Exit, Input, ReturnSlot, RunControl};
use super::watch::{StageProbe, StatePolicy, Watch};
use super::{
    COMMAND_QUEUE, Command, CommandError, CommandOutcome, PipelineIo, ProductSink, RunEvent,
    RunObserver, RunStatus, SetupError, SourceOpener, StopReport, UnitView,
};
use crate::build::{Instance, ParameterControl};
use crate::state::{Reason, State, StateCell, StateSnapshot, Transition, reasons};

/// Longest wait of an idle supervisor before it checks whether the run ended by itself.
const TICK: Duration = Duration::from_millis(50);
/// Most of a stop deadline kept for the forced phase.
const FORCE_GRACE: Duration = Duration::from_millis(250);
/// Deadline of the stop when the pipeline is dropped or its supervisor is stopped.
const DROP_DEADLINE: Duration = Duration::from_secs(1);
/// Margin over a stop deadline given to the command that carries it.
const COMMAND_MARGIN: Duration = Duration::from_secs(1);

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
}

struct StatusCell {
    plan: ExecutionPlan,
    inner: Mutex<StatusInner>,
}

/// How the states of a pipeline are watched and published (task 071).
#[derive(Clone, Debug, Default)]
pub struct StateOptions {
    /// Thresholds of the warning conditions.
    pub policy: StatePolicy,
    /// Where every transition is published; `None` keeps them in the history only.
    pub events: Option<EventBus<Transition>>,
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
    /// Puts `instance` under a new supervisor thread (`swr-plc-<pipeline>`); nothing runs until
    /// a `Start` command.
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
        Self::spawn_with(instance, plan, io, threads, StateOptions::default())
    }

    /// As [`Pipeline::spawn`], with the state thresholds and the event bus of `states`. The
    /// pipeline starts `Available`.
    ///
    /// # Errors
    ///
    /// As [`Pipeline::spawn`].
    pub fn spawn_with(
        instance: Instance,
        plan: ExecutionPlan,
        io: PipelineIo,
        threads: &ThreadManager,
        options: StateOptions,
    ) -> Result<Self, SetupError> {
        if instance.stage_ids() != plan.stage_ids() || plan.pipeline() != instance.id().as_str() {
            return Err(SetupError::PlanMismatch);
        }
        if plan.has_sink() && io.sink.is_none() {
            return Err(SetupError::MissingSink);
        }
        let (commands, receiver) = bounded(COMMAND_QUEUE, OverflowPolicy::Reject)
            .unwrap_or_else(|_| unreachable!("capacity above 0"));
        let status = Arc::new(StatusCell {
            plan: plan.clone(),
            inner: Mutex::new(StatusInner {
                running: false,
                source: None,
                links: Vec::new(),
                last: None,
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
        let supervisor = Supervisor {
            id: id.to_string(),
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
            policy: options.policy,
            phase: Phase::Idle,
            watch: Watch::new(options.policy, stage_count),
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
    /// When the warning conditions are sampled next.
    next_sample: Instant,
}

/// Where the supervisor is, from which the states are derived (task 071).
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
    /// Failed: `Error`, with the stage named when a stage failed.
    Failed(Reason),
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

/// The supervisor thread's state.
struct Supervisor {
    id: String,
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

    /// Low-rate observation of the run: the first block taken, the warning conditions once per
    /// window (measured counters and stage reports only), then the states.
    fn observe(&mut self) {
        if let Some(run) = self.run.as_mut() {
            let source = run.source.as_ref().map(QueueMonitor::stats);
            if matches!(self.phase, Phase::Starting) && source.is_some_and(|s| s.delivered > 0) {
                self.phase = Phase::Running;
            }
            let now = Instant::now();
            if now >= run.next_sample {
                run.next_sample = now + self.watch.window();
                let statuses: Vec<StageStatus> = run
                    .control
                    .probes()
                    .iter()
                    .map(StageProbe::status)
                    .collect();
                let running = matches!(self.phase, Phase::Running);
                self.watch
                    .sample(source, &statuses, running, SystemTime::now());
                run.control.request_sample();
            }
        }
        self.publish();
    }

    /// Derives the states from the phase and the conditions and applies them.
    fn publish(&mut self) {
        let now = SystemTime::now();
        let ids = self.plan.stage_ids();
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
                            .map_or(State::Running, |r| State::Warning(r.at_stage(id.as_str())))
                    })
                    .collect(),
            ),
            Phase::Failed(reason) => (
                State::Error(reason.clone()),
                ids.iter()
                    .map(|id| {
                        if reason.stage() == Some(id.as_str()) {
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

    /// The start proper: `Initializing`, a fresh watch, the source opened (`Error` when it
    /// cannot be).
    fn open_source(&mut self) -> Result<Receiver<IqBlock>, CommandError> {
        self.watch = Watch::new(self.policy, self.plan.stage_ids().len());
        self.enter(Phase::Starting);
        (self.source)().map_err(|error| {
            let error = CommandError::Source(error);
            self.fail_start(&error);
            error
        })
    }

    /// A start that could not complete.
    fn fail_start(&mut self, error: &CommandError) {
        self.enter(Phase::Failed(Reason::new(
            error.code(),
            reasons::START_FAILED_KEY,
        )));
    }

    /// The phase after a run ended by itself.
    fn ended_phase(&self, report: &StopReport) -> Phase {
        if let Some(fault) = &report.fault {
            Phase::Failed(
                Reason::new(fault.error.code, reasons::STAGE_FAILED_KEY)
                    .at_stage(fault.stage.as_str()),
            )
        } else if self.lost {
            Phase::Failed(Reason::new(reasons::STAGES_LOST.0, reasons::STAGES_LOST.1))
        } else {
            Phase::Idle
        }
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
            let phase = self.ended_phase(&report);
            self.enter(phase);
            self.notify(&RunEvent::Ended(report));
        }
    }

    fn start(&mut self) -> Reply {
        if self.run.is_some() {
            return Ok(CommandOutcome::AlreadyRunning);
        }
        if let Some(mut leftover) = self.leftover.take() {
            if !leftover.poll() {
                self.leftover = Some(leftover);
                return Err(CommandError::StillStopping);
            }
            self.reclaim(&leftover);
        }
        if self.lost {
            return Err(CommandError::StagesLost);
        }
        let receiver = self.open_source()?;
        let source_monitor = receiver.monitor();
        let mut stages = self.instance.take_stages();
        for stage in &mut stages {
            stage.stage_mut().reset();
        }
        let control = Arc::new(RunControl::new(self.plan.stage_ids().len()));
        let mut first = 0;
        let mut workers: Vec<Worker> = Vec::with_capacity(self.plan.units().len());
        let mut links = Vec::new();
        let mut input = Some(Input::Source(receiver));
        let mut failure = None;
        for planned in self.plan.units() {
            let tail = stages.split_off(planned.stages.len());
            let own = std::mem::replace(&mut stages, tail);
            let (exit, next) = match planned.link_capacity {
                Some(capacity) => {
                    let (tx, rx) = link(capacity);
                    links.push(tx.monitor());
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
                first,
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
        let mut run = Run {
            control,
            workers,
            source: Some(source_monitor.clone()),
            next_sample: Instant::now(),
        };
        if let Some(error) = failure {
            run.control.force();
            let _ = run.wait_until(Instant::now() + DROP_DEADLINE);
            self.lost = true;
            self.instance.set_running(false);
            let error = CommandError::Thread(error);
            self.fail_start(&error);
            return Err(error);
        }
        self.instance.set_running(true);
        {
            let mut status = lock(&self.status.inner);
            status.running = true;
            status.source = Some(source_monitor);
            status.links = links;
        }
        self.run = Some(run);
        self.notify(&RunEvent::Started);
        Ok(CommandOutcome::Started)
    }

    fn stop(&mut self, deadline: Duration) -> CommandOutcome {
        let Some(mut run) = self.run.take() else {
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

    /// Ends a run whose workers were waited for: the report, the stages back.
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
        if report.stragglers.is_empty() {
            self.reclaim(&run);
        } else {
            self.leftover = Some(run);
        }
        self.instance.set_running(false);
        let mut status = lock(&self.status.inner);
        status.running = false;
        status.source = None;
        status.links.clear();
        status.last = Some(report.clone());
        report
    }

    /// Puts the stages of an ended run back into the instance, in order.
    fn reclaim(&mut self, run: &Run) {
        let mut stages = Vec::with_capacity(self.plan.stage_ids().len());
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
        if complete && stages.len() == self.plan.stage_ids().len() {
            self.instance.restore_stages(stages);
        } else {
            self.lost = true;
        }
    }
}
