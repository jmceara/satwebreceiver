// SPDX-License-Identifier: GPL-3.0-or-later

//! Execution control (task 070, `docs/modules/swr-pipeline.md#execution-control`): a built instance
//! runs on worker threads placed by the performance profile, fed by the processing queue reserved
//! for it, its execution units linked by bounded queues with backpressure; one supervisor thread
//! per pipeline executes the start, stop and restart commands one at a time.

mod clock;
mod failure;
mod guard;
mod link;
mod metrics;
mod placement;
mod registry;
mod supervisor;
mod unbuildable;
mod unit;
mod watch;

use std::fmt;
use std::time::Duration;

use swr_core::{ErrorClass, IqBlock, QueueStats, Receiver, Unit};
use swr_plugin::StageError;

pub use clock::{Clock, ManualClock, SystemClock};
pub use failure::{
    ErrorNotice, ErrorRecord, ErrorReport, FailureClass, RecoveryPolicy, RecoveryView, StageErrors,
};
pub use metrics::{
    LatencyMetrics, LinkMetrics, MetricsPolicy, PipelineMetrics, RunMetrics, StageMetrics,
    item_unit,
};
pub use placement::{ExecutionPlan, Placement, PlacementPolicy, UnitPlan};
pub use registry::{Pipelines, SourceFactory};
pub use supervisor::{Controller, Pipeline, SupervisorOptions, Ticket};
pub use unbuildable::Unbuildable;
pub use watch::{Hysteresis, StatePolicy};

/// Default drain deadline of a stop.
pub const DEFAULT_STOP_DEADLINE: Duration = Duration::from_secs(5);

/// Commands waiting for the supervisor of one pipeline; one more is refused as `Busy`.
pub const COMMAND_QUEUE: usize = 4;

/// Opens the source of a run: a fresh processing subscription of the pipeline's device (its queue
/// sized by `processingQueueCapacity`, `DropNewest`). Called by the supervisor at each start; the
/// subscription is dropped when the run ends.
pub type SourceOpener = Box<dyn FnMut() -> Result<Receiver<IqBlock>, Box<swr_core::Error>> + Send>;

/// The exit of the products, injected by the composition root: the pipeline never knows where
/// products go (`docs/architecture/pipelines.md`).
pub trait ProductSink: Send {
    /// Takes one unit from the end of the chain. Called on the thread of the last execution unit:
    /// it may wait for room in its own bounded queue (backpressure, which then reaches the
    /// processing queue), never for disk or network I/O.
    ///
    /// # Errors
    ///
    /// [`Refused`], with the unit, when the sink cannot take it now (its storage failed or is
    /// full): a resource failure (task 072). The engine keeps the unit and offers it again every
    /// 20 ms, so the pipeline holds (backpressure up to the processing queue); the refusals are
    /// counted and shown as `Warning` (`pipeline.sink_refused`). Nothing is discarded unless the
    /// run is stopped.
    #[allow(
        clippy::result_large_err,
        reason = "the unit is handed back by value: a refusal allocates nothing"
    )]
    fn deliver(&mut self, unit: Unit) -> Result<(), Refused>;
}

/// A unit the product sink could not take, handed back.
#[derive(Debug)]
pub struct Refused {
    /// The unit.
    pub unit: Unit,
}

/// What a pipeline is connected to.
pub struct PipelineIo {
    /// Its source.
    pub source: SourceOpener,
    /// Its product sink, required when the chain ends at the sink.
    pub sink: Option<Box<dyn ProductSink>>,
    /// The receiver of its run events.
    pub observer: Option<std::sync::Arc<dyn RunObserver>>,
}

impl fmt::Debug for PipelineIo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PipelineIo")
            .field("sink", &self.sink.is_some())
            .field("observer", &self.observer.is_some())
            .finish_non_exhaustive()
    }
}

/// A fatal error (or a panic) of a stage that ended a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fault {
    /// Identifier of the stage.
    pub stage: String,
    /// Its error.
    pub error: StageError,
}

/// How a run ended.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StopReport {
    /// Every unit drained, flushed and ended before the deadline.
    pub graceful: bool,
    /// Time from the stop request (or from the end of the input) to the last unit joined.
    pub duration: Duration,
    /// Units discarded inside the pipeline: still in a link or held by a unit when a stop was
    /// forced, or behind a failed stage. Never silently lost.
    pub discarded: u64,
    /// Blocks still in the processing queue when the first unit stopped taking them; they
    /// returned to the pool with the subscription.
    pub left_in_source: u64,
    /// Execution units still inside a stage call when the deadline passed (their thread is left
    /// to end on its own; its stages are back only once it did).
    pub stragglers: Vec<String>,
    /// Parameter changes a stage refused during the run.
    pub refused_changes: u64,
    /// The stage failure that ended the run, if any.
    pub fault: Option<Fault>,
}

/// A command of the supervisor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Start: open the source, reset every stage, start the units.
    Start,
    /// Stop: stop intake, drain within `deadline`, flush, join; forced after it.
    Stop {
        /// Total time the stop may take.
        deadline: Duration,
    },
    /// Stop (when running), then start with the same definition and parameters.
    Restart {
        /// Deadline of the stop.
        deadline: Duration,
    },
}

/// What a command did. Repeating a command in the state it produces is a success.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandOutcome {
    /// The run started.
    Started,
    /// It was running already.
    AlreadyRunning,
    /// The run stopped.
    Stopped(StopReport),
    /// It was not running.
    AlreadyStopped,
    /// Stopped (when it was running), then started.
    Restarted(Option<StopReport>),
}

/// Why a command did not complete.
#[derive(Debug)]
pub enum CommandError {
    /// The command queue is full; try again.
    Busy,
    /// The pipeline is shut down.
    Closed,
    /// The command waited in the queue beyond its timeout and was not executed.
    TimedOut,
    /// The source could not be opened (device not connected, subscriber limit).
    Source(Box<swr_core::Error>),
    /// The system refused a worker thread.
    Thread(String),
    /// A unit of the previous run is still inside a stage call: its stages are not back yet.
    StillStopping,
    /// A unit of a previous run ended without handing its stages back (it panicked): the
    /// instance must be built again.
    StagesLost,
    /// The definition cannot be built on this version or machine; the state's reason says why.
    Unbuildable(crate::state::State),
    /// A stage failed while the run was set up (its reset panicked).
    StageFailed(Fault),
}

impl CommandError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Busy => "pipeline.busy",
            Self::Closed => "pipeline.closed",
            Self::TimedOut => "pipeline.command_timeout",
            Self::Source(_) => "pipeline.source_unavailable",
            Self::Thread(_) => "pipeline.thread_unavailable",
            Self::StillStopping => "pipeline.still_stopping",
            Self::StagesLost => "pipeline.stages_lost",
            Self::StageFailed(fault) => fault.error.code,
            Self::Unbuildable(state) => match state.kind() {
                crate::state::StateKind::NotImplemented => "pipeline.not_implemented",
                crate::state::StateKind::Unsupported => "pipeline.unsupported",
                _ => "pipeline.not_buildable",
            },
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Busy | Self::TimedOut | Self::StillStopping | Self::Source(_) => {
                ErrorClass::TemporarilyUnavailable
            }
            Self::Closed => ErrorClass::Conflict,
            Self::Thread(_) | Self::StagesLost | Self::StageFailed(_) => ErrorClass::Internal,
            Self::Unbuildable(state) => match state.kind() {
                crate::state::StateKind::NotImplemented => ErrorClass::NotImplemented,
                crate::state::StateKind::Unsupported => ErrorClass::Unsupported,
                _ => ErrorClass::InvalidInput,
            },
        }
    }
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => f.write_str("the pipeline has too many pending commands"),
            Self::Closed => f.write_str("the pipeline is shut down"),
            Self::TimedOut => f.write_str("the command was not executed in time"),
            Self::Source(error) => write!(f, "the sample source cannot be opened: {error}"),
            Self::Thread(error) => write!(f, "a worker thread cannot be created: {error}"),
            Self::StillStopping => f.write_str("the previous run has not ended yet"),
            Self::StagesLost => f.write_str("the stages of a previous run were lost"),
            Self::Unbuildable(state) => write!(f, "the pipeline cannot run: {state}"),
            Self::StageFailed(fault) => {
                write!(f, "stage `{}` failed: {}", fault.stage, fault.error.message)
            }
        }
    }
}

impl std::error::Error for CommandError {}

/// Why a pipeline could not be set up.
#[derive(Debug)]
pub enum SetupError {
    /// The chain ends at the sink and no sink was given.
    MissingSink,
    /// The plan and the instance do not describe the same stages.
    PlanMismatch,
    /// A pipeline already runs on this source (one active pipeline per source).
    SourceInUse(String),
    /// The system refused the supervisor thread.
    Thread(String),
}

impl SetupError {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::MissingSink => "pipeline.sink_missing",
            Self::PlanMismatch => "pipeline.plan_mismatch",
            Self::SourceInUse(_) => "pipeline.source_in_use",
            Self::Thread(_) => "pipeline.thread_unavailable",
        }
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::MissingSink | Self::PlanMismatch => ErrorClass::InvalidInput,
            Self::SourceInUse(_) => ErrorClass::Conflict,
            Self::Thread(_) => ErrorClass::Internal,
        }
    }
}

impl fmt::Display for SetupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSink => f.write_str("the pipeline ends at the product sink but has none"),
            Self::PlanMismatch => {
                f.write_str("the execution plan is not the plan of this instance")
            }
            Self::SourceInUse(source) => write!(f, "a pipeline already runs on `{source}`"),
            Self::Thread(error) => write!(f, "the supervisor thread cannot be created: {error}"),
        }
    }
}

impl std::error::Error for SetupError {}

/// A change of a run, for the state machine of task 071. Delivered on the supervisor thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunEvent {
    /// A run started.
    Started,
    /// A run stopped on command.
    Stopped(StopReport),
    /// A run ended by itself: its source closed and it drained, or a stage failed
    /// (`StopReport::fault`).
    Ended(StopReport),
}

/// Receives the run events of a pipeline (hook of task 071).
pub trait RunObserver: Send + Sync {
    /// One event of pipeline `pipeline`.
    fn on_event(&self, pipeline: &str, event: &RunEvent);
}

/// One execution unit, for the status.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitView {
    /// Name of its thread.
    pub thread: String,
    /// Identifiers of its stages.
    pub stages: Vec<String>,
}

/// A snapshot of a pipeline's execution, readable at any time (hook of tasks 071 and 073).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunStatus {
    /// Whether a run is in progress.
    pub running: bool,
    /// The placement used.
    pub placement: Option<Placement>,
    /// The execution units.
    pub units: Vec<UnitView>,
    /// Counters of the processing queue of the current run.
    pub source: Option<QueueStats>,
    /// Counters of the links between units of the current run, in order.
    pub links: Vec<QueueStats>,
    /// How the last run ended.
    pub last: Option<StopReport>,
}
