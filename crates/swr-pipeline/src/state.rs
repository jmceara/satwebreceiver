// SPDX-License-Identifier: GPL-3.0-or-later

//! Pipeline and stage states (task 071, `docs/modules/swr-pipeline.md#states`): only the eight
//! standard states of `docs/frontend/navigation.md`, a closed transition table, the aggregation
//! of stage states into the pipeline state, and the cell that holds the current snapshot and the
//! latest transitions of one instance. The supervisor is the only writer; readers take a snapshot
//! under a lock the data path never touches. Every transition is published once, in order.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

use swr_core::{EventBus, StandardState, StateReason};

/// Transitions kept per instance for the query (oldest dropped first).
pub const TRANSITION_HISTORY: usize = 64;

/// Why a state is what it is: a machine-readable code, the translation key of its message, the
/// stage concerned, the recovery attempt (task 072) and when the condition began.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
    code: Arc<str>,
    key: &'static str,
    stage: Option<Arc<str>>,
    attempt: Option<u32>,
    since: SystemTime,
}

impl Reason {
    /// A reason beginning now.
    #[must_use]
    pub fn new(code: impl Into<Arc<str>>, key: &'static str) -> Self {
        Self {
            code: code.into(),
            key,
            stage: None,
            attempt: None,
            since: SystemTime::now(),
        }
    }

    /// The same reason, about `stage`.
    #[must_use]
    pub fn at_stage(mut self, stage: impl Into<Arc<str>>) -> Self {
        self.stage = Some(stage.into());
        self
    }

    /// The same reason, for recovery attempt `attempt`.
    #[must_use]
    pub fn with_attempt(mut self, attempt: u32) -> Self {
        self.attempt = Some(attempt);
        self
    }

    /// The same reason, begun at `since`.
    #[must_use]
    pub fn since_time(mut self, since: SystemTime) -> Self {
        self.since = since;
        self
    }

    /// Stable code (`pipeline.*`, or the code of a stage's own error).
    #[must_use]
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Translation key of the message shown to the operator (`pipelines.reason.*`).
    #[must_use]
    pub fn key(&self) -> &'static str {
        self.key
    }

    /// The stage concerned, if any.
    #[must_use]
    pub fn stage(&self) -> Option<&str> {
        self.stage.as_deref()
    }

    /// The recovery attempt, while recovering.
    #[must_use]
    pub fn attempt(&self) -> Option<u32> {
        self.attempt
    }

    /// When the condition began.
    #[must_use]
    pub fn since(&self) -> SystemTime {
        self.since
    }

    /// Same condition (everything but `since`).
    #[must_use]
    pub fn same_condition(&self, other: &Self) -> bool {
        self.code == other.code
            && self.key == other.key
            && self.stage == other.stage
            && self.attempt == other.attempt
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.code)?;
        if let Some(stage) = &self.stage {
            write!(f, " (stage `{stage}`)")?;
        }
        if let Some(attempt) = self.attempt {
            write!(f, " (attempt {attempt})")?;
        }
        Ok(())
    }
}

/// The reasons the engine itself gives: code and translation key.
pub mod reasons {
    /// No block arrived from the source for longer than the threshold.
    pub const NO_INPUT: (&str, &str) = ("pipeline.no_input", "pipelines.reason.noInput");
    /// The processing queue kept dropping blocks.
    pub const INPUT_DROPS: (&str, &str) = ("pipeline.input_drops", "pipelines.reason.inputDrops");
    /// A stage reported the loss of its signal lock.
    pub const LOCK_LOST: (&str, &str) = ("pipeline.lock_lost", "pipelines.reason.lockLost");
    /// A stage kept finding invalid input (task 072).
    pub const DATA_ERRORS: (&str, &str) = ("pipeline.data_errors", "pipelines.reason.dataErrors");
    /// The product sink kept refusing data (task 072).
    pub const SINK_REFUSED: (&str, &str) =
        ("pipeline.sink_refused", "pipelines.reason.sinkRefused");
    /// Restarting after a failure; the code is the failure's, with the attempt (task 072).
    pub const RECOVERING_KEY: &str = "pipelines.reason.recovering";
    /// The automatic restarts are exhausted; the code is the last failure's (task 072).
    pub const RECOVERY_EXHAUSTED_KEY: &str = "pipelines.reason.recoveryExhausted";
    /// A stage made no progress and was abandoned (task 072).
    pub const STAGE_UNRESPONSIVE_KEY: &str = "pipelines.reason.stageUnresponsive";
    /// A stage failed (the code is the stage's own error code).
    pub const STAGE_FAILED_KEY: &str = "pipelines.reason.stageFailed";
    /// A start could not complete (the code is the command error's).
    pub const START_FAILED_KEY: &str = "pipelines.reason.startFailed";
    /// The stages of a run never came back.
    pub const STAGES_LOST: (&str, &str) = ("pipeline.stages_lost", "pipelines.reason.stagesLost");
    /// A stage kind does not exist in this version.
    pub const NOT_IMPLEMENTED_KEY: &str = "pipelines.reason.notImplemented";
    /// A requirement is not met by this machine.
    pub const UNSUPPORTED_KEY: &str = "pipelines.reason.unsupported";
    /// The definition cannot be built (parameters, contract, ports, factory).
    pub const BUILD_FAILED_KEY: &str = "pipelines.reason.buildFailed";
}

/// One of the eight standard states. `Warning` and `Error` cannot exist without a reason;
/// `Not Implemented` and `Unsupported` keep the reason of the builder (refused starts give it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    /// Valid and ready, not started (also after a run whose source ended).
    Available,
    /// Start requested: building, allocating, starting threads, awaiting data.
    Initializing,
    /// Processing data.
    Running,
    /// Running with a condition that requires attention.
    Warning(Reason),
    /// Stopped by operator action.
    Stopped,
    /// Failed.
    Error(Reason),
    /// Declared with stages that do not exist in this version (terminal).
    NotImplemented(Reason),
    /// Requirements not met by this hardware or platform (terminal).
    Unsupported(Reason),
}

/// The state without its reason: the key of the transition table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StateKind {
    /// `Available`.
    Available,
    /// `Initializing`.
    Initializing,
    /// `Running`.
    Running,
    /// `Warning`.
    Warning,
    /// `Stopped`.
    Stopped,
    /// `Error`.
    Error,
    /// `Not Implemented`.
    NotImplemented,
    /// `Unsupported`.
    Unsupported,
}

impl StateKind {
    /// Every state.
    pub const ALL: [Self; 8] = [
        Self::Available,
        Self::Initializing,
        Self::Running,
        Self::Warning,
        Self::Stopped,
        Self::Error,
        Self::NotImplemented,
        Self::Unsupported,
    ];

    /// Exact name, as in `docs/frontend/navigation.md`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Available => "Available",
            Self::Initializing => "Initializing",
            Self::Running => "Running",
            Self::Warning => "Warning",
            Self::Stopped => "Stopped",
            Self::Error => "Error",
            Self::NotImplemented => "Not Implemented",
            Self::Unsupported => "Unsupported",
        }
    }

    /// Severity for the aggregation: the pipeline shows the most severe state of its stages.
    /// `Available` 0 < `Stopped` 1 < `Running` 2 < `Initializing` 3 < `Warning` 4 < `Error` 5 <
    /// `Not Implemented` 6 < `Unsupported` 7.
    #[must_use]
    pub fn severity(self) -> u8 {
        match self {
            Self::Available => 0,
            Self::Stopped => 1,
            Self::Running => 2,
            Self::Initializing => 3,
            Self::Warning => 4,
            Self::Error => 5,
            Self::NotImplemented => 6,
            Self::Unsupported => 7,
        }
    }

    /// The states reachable from this one (the transition table). A state is never followed by
    /// itself, except `Warning` by another `Warning` reason.
    #[must_use]
    pub fn successors(self) -> &'static [Self] {
        use StateKind::{Available, Error, Initializing, Running, Stopped, Warning};
        match self {
            // Only a start leaves these; a failed run is left by a manual start.
            Self::Available | Self::Stopped | Self::Error => &[Initializing],
            // `Warning` may follow `Warning` with another reason (a recovery attempt).
            Self::Initializing => &[Running, Warning, Error, Stopped, Available],
            // An operator's start during a recovery wait.
            Self::Warning => &[Running, Warning, Error, Stopped, Available, Initializing],
            Self::Running => &[Warning, Error, Stopped, Available],
            // Terminal for the definition on this version or platform.
            Self::NotImplemented | Self::Unsupported => &[],
        }
    }

    /// Whether the table allows `self` → `next`.
    #[must_use]
    pub fn allows(self, next: Self) -> bool {
        self.successors().contains(&next)
    }
}

impl fmt::Display for StateKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl State {
    /// Its kind.
    #[must_use]
    pub fn kind(&self) -> StateKind {
        match self {
            Self::Available => StateKind::Available,
            Self::Initializing => StateKind::Initializing,
            Self::Running => StateKind::Running,
            Self::Warning(_) => StateKind::Warning,
            Self::Stopped => StateKind::Stopped,
            Self::Error(_) => StateKind::Error,
            Self::NotImplemented(_) => StateKind::NotImplemented,
            Self::Unsupported(_) => StateKind::Unsupported,
        }
    }

    /// Exact name, as in `docs/frontend/navigation.md`.
    #[must_use]
    pub fn name(&self) -> &'static str {
        self.kind().name()
    }

    /// Its reason (`Warning`, `Error`, `Not Implemented`, `Unsupported`).
    #[must_use]
    pub fn reason(&self) -> Option<&Reason> {
        match self {
            Self::Warning(reason)
            | Self::Error(reason)
            | Self::NotImplemented(reason)
            | Self::Unsupported(reason) => Some(reason),
            Self::Available | Self::Initializing | Self::Running | Self::Stopped => None,
        }
    }

    /// Same state and same condition (the `since` of a reason aside).
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        self.kind() == other.kind()
            && match (self.reason(), other.reason()) {
                (Some(a), Some(b)) => a.same_condition(b),
                (None, None) => true,
                _ => false,
            }
    }

    /// The `swr-core` standard state (reason code and translation key as its message).
    #[must_use]
    pub fn to_standard(&self) -> StandardState {
        let reason = |r: &Reason| StateReason::new(r.code(), r.key());
        match self {
            Self::Available => StandardState::Available,
            Self::Initializing => StandardState::Initializing,
            Self::Running => StandardState::Running,
            Self::Warning(r) => StandardState::Warning(reason(r)),
            Self::Stopped => StandardState::Stopped,
            Self::Error(r) => StandardState::Error(reason(r)),
            Self::NotImplemented(_) => StandardState::NotImplemented,
            Self::Unsupported(_) => StandardState::Unsupported,
        }
    }
}

impl fmt::Display for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())?;
        if let Some(reason) = self.reason() {
            write!(f, ": {reason}")?;
        }
        Ok(())
    }
}

/// The pipeline state derived from its own condition (`pipeline`: the run's state and the
/// conditions of the source) and the states of its stages: the most severe of them. On equal
/// severity the pipeline's own condition wins, then the first stage in execution order; the
/// reason of a stage state names the stage.
#[must_use]
pub fn aggregate(pipeline: &State, stages: &[(&str, &State)]) -> State {
    let mut best = pipeline.clone();
    for (id, state) in stages {
        if state.kind().severity() > best.kind().severity() {
            best = match (*state).clone() {
                State::Warning(r) => State::Warning(named(r, id)),
                State::Error(r) => State::Error(named(r, id)),
                State::NotImplemented(r) => State::NotImplemented(named(r, id)),
                State::Unsupported(r) => State::Unsupported(named(r, id)),
                other => other,
            };
        }
    }
    best
}

fn named(reason: Reason, stage: &str) -> Reason {
    if reason.stage().is_some() {
        reason
    } else {
        reason.at_stage(stage)
    }
}

/// A transition the table does not allow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IllegalTransition {
    /// Current state.
    pub from: StateKind,
    /// State refused.
    pub to: StateKind,
}

impl IllegalTransition {
    /// Stable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        "pipeline.illegal_transition"
    }
}

impl fmt::Display for IllegalTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a pipeline cannot go from {} to {}", self.from, self.to)
    }
}

impl std::error::Error for IllegalTransition {}

/// One state change, published on the event bus and kept in the history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transition {
    /// The pipeline instance.
    pub pipeline: Arc<str>,
    /// The stage, for a stage transition; `None` for the pipeline.
    pub stage: Option<Arc<str>>,
    /// Order of the transition within the instance, from 1.
    pub sequence: u64,
    /// State before.
    pub previous: State,
    /// State after (its reason, if any, is the reason of the transition).
    pub next: State,
    /// When it happened.
    pub time: SystemTime,
}

/// The state of one stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StageState {
    /// Stage identifier.
    pub id: Arc<str>,
    /// Its state.
    pub state: State,
    /// Since when.
    pub since: SystemTime,
}

/// A consistent view of an instance's states.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateSnapshot {
    /// The pipeline instance.
    pub pipeline: Arc<str>,
    /// Its state.
    pub state: State,
    /// Since when.
    pub since: SystemTime,
    /// The states of its stages, in execution order.
    pub stages: Vec<StageState>,
}

struct CellInner {
    snapshot: StateSnapshot,
    history: VecDeque<Transition>,
    sequence: u64,
}

/// Owner of the states of one instance: the current snapshot, the bounded history and the
/// publication of transitions. Cloning shares it (readers); only the supervisor writes.
#[derive(Clone)]
pub(crate) struct StateCell {
    inner: Arc<Mutex<CellInner>>,
    events: Option<EventBus<Transition>>,
    refused: Arc<AtomicU64>,
}

impl fmt::Debug for StateCell {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StateCell")
            .field("snapshot", &self.snapshot())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl StateCell {
    /// The states of `pipeline` and its `stages`, all `initial`; transitions published on
    /// `events` when given. Creating a cell is not a transition.
    #[must_use]
    pub fn new(
        pipeline: &str,
        stages: &[String],
        initial: &State,
        events: Option<EventBus<Transition>>,
    ) -> Self {
        let stages: Vec<(String, State)> = stages
            .iter()
            .map(|id| (id.clone(), initial.clone()))
            .collect();
        Self::with_states(pipeline, initial, &stages, events)
    }

    /// A cell created in the given states (an unbuildable definition starts in its terminal
    /// state; creating it is not a transition).
    #[must_use]
    pub fn with_states(
        pipeline: &str,
        state: &State,
        stages: &[(String, State)],
        events: Option<EventBus<Transition>>,
    ) -> Self {
        let now = SystemTime::now();
        Self {
            inner: Arc::new(Mutex::new(CellInner {
                snapshot: StateSnapshot {
                    pipeline: Arc::from(pipeline),
                    state: state.clone(),
                    since: now,
                    stages: stages
                        .iter()
                        .map(|(id, state)| StageState {
                            id: Arc::from(id.as_str()),
                            state: state.clone(),
                            since: now,
                        })
                        .collect(),
                },
                history: VecDeque::with_capacity(TRANSITION_HISTORY),
                sequence: 0,
            })),
            events,
            refused: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Changes the table refused (each one a defect of the caller; never shown as a state).
    #[must_use]
    pub fn refused(&self) -> u64 {
        self.refused.load(Ordering::Relaxed)
    }

    /// The current states.
    #[must_use]
    pub fn snapshot(&self) -> StateSnapshot {
        lock(&self.inner).snapshot.clone()
    }

    /// The pipeline state.
    #[must_use]
    pub fn state(&self) -> State {
        lock(&self.inner).snapshot.state.clone()
    }

    /// The latest transitions, oldest first (at most [`TRANSITION_HISTORY`]).
    #[must_use]
    pub fn transitions(&self) -> Vec<Transition> {
        lock(&self.inner).history.iter().cloned().collect()
    }

    /// Applies new stage states and the pipeline's own condition; the pipeline state is their
    /// aggregate. Every change is checked against the table first: when any is illegal nothing
    /// changes. Returns the transitions made (stages first, in execution order, then the
    /// pipeline), already published.
    ///
    /// # Errors
    ///
    /// The first [`IllegalTransition`].
    pub(crate) fn apply(
        &self,
        own: &State,
        stages: &[State],
    ) -> Result<Vec<Transition>, IllegalTransition> {
        let mut inner = lock(&self.inner);
        let ids: Vec<Arc<str>> = inner
            .snapshot
            .stages
            .iter()
            .map(|s| Arc::clone(&s.id))
            .collect();
        let named: Vec<(&str, &State)> = ids.iter().map(|id| &**id).zip(stages.iter()).collect();
        let next = aggregate(own, &named);
        // Check everything before changing anything.
        let changed = |old: &State, new: &State| !old.same_as(new);
        let check = |old: &State, new: &State| -> Result<(), IllegalTransition> {
            if changed(old, new) && !old.kind().allows(new.kind()) {
                return Err(IllegalTransition {
                    from: old.kind(),
                    to: new.kind(),
                });
            }
            Ok(())
        };
        let checked = check(&inner.snapshot.state, &next).and_then(|()| {
            inner
                .snapshot
                .stages
                .iter()
                .zip(stages)
                .try_for_each(|(old, new)| check(&old.state, new))
        });
        if let Err(illegal) = checked {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(illegal);
        }
        let now = SystemTime::now();
        let pipeline = Arc::clone(&inner.snapshot.pipeline);
        let mut made = Vec::new();
        for (n, new) in stages.iter().enumerate() {
            let Some(old) = inner.snapshot.stages.get(n).map(|s| s.state.clone()) else {
                break;
            };
            if changed(&old, new) {
                inner.sequence += 1;
                made.push(Transition {
                    pipeline: Arc::clone(&pipeline),
                    stage: Some(Arc::clone(&ids[n])),
                    sequence: inner.sequence,
                    previous: old,
                    next: new.clone(),
                    time: now,
                });
                if let Some(stage) = inner.snapshot.stages.get_mut(n) {
                    stage.state = new.clone();
                    stage.since = now;
                }
            }
        }
        if changed(&inner.snapshot.state, &next) {
            inner.sequence += 1;
            made.push(Transition {
                pipeline: Arc::clone(&pipeline),
                stage: None,
                sequence: inner.sequence,
                previous: inner.snapshot.state.clone(),
                next: next.clone(),
                time: now,
            });
            inner.snapshot.state = next;
            inner.snapshot.since = now;
        }
        for transition in &made {
            if inner.history.len() == TRANSITION_HISTORY {
                inner.history.pop_front();
            }
            inner.history.push_back(transition.clone());
        }
        // Published under the lock so that subscribers see the transitions in order.
        if let Some(events) = &self.events {
            for transition in &made {
                events.publish(transition.clone());
            }
        }
        Ok(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warn(code: &str) -> State {
        State::Warning(Reason::new(code.to_owned(), "k"))
    }

    #[test]
    fn names_match_the_standard_states() {
        for kind in StateKind::ALL {
            let standard = match kind {
                StateKind::Available => StandardState::Available,
                StateKind::Initializing => StandardState::Initializing,
                StateKind::Running => StandardState::Running,
                StateKind::Warning => StandardState::Warning(StateReason::new("c", "m")),
                StateKind::Stopped => StandardState::Stopped,
                StateKind::Error => StandardState::Error(StateReason::new("c", "m")),
                StateKind::NotImplemented => StandardState::NotImplemented,
                StateKind::Unsupported => StandardState::Unsupported,
            };
            assert_eq!(kind.name(), standard.name());
        }
    }

    #[test]
    fn a_change_of_warning_reason_is_a_transition_and_a_new_since_is_not() {
        let cell = StateCell::new("p", &[], &State::Running, None);
        assert_eq!(cell.apply(&warn("a"), &[]).unwrap().len(), 1);
        let later = State::Warning(Reason::new("a", "k").since_time(SystemTime::UNIX_EPOCH));
        assert_eq!(cell.apply(&later, &[]).unwrap(), Vec::new());
        assert_eq!(cell.apply(&warn("b"), &[]).unwrap().len(), 1);
    }

    fn state_of(kind: StateKind) -> State {
        let r = || Reason::new("c", "k");
        match kind {
            StateKind::Available => State::Available,
            StateKind::Initializing => State::Initializing,
            StateKind::Running => State::Running,
            StateKind::Warning => State::Warning(r()),
            StateKind::Stopped => State::Stopped,
            StateKind::Error => State::Error(r()),
            StateKind::NotImplemented => State::NotImplemented(r()),
            StateKind::Unsupported => State::Unsupported(r()),
        }
    }

    #[test]
    fn the_cell_applies_the_allowed_transitions_and_refuses_the_others_unchanged() {
        for from in StateKind::ALL {
            for to in StateKind::ALL {
                let cell = StateCell::new("p", &["s".to_owned()], &state_of(from), None);
                let next = if from == to && to == StateKind::Warning {
                    warn("another")
                } else {
                    state_of(to)
                };
                let result = cell.apply(&next, std::slice::from_ref(&next));
                if from == to && to != StateKind::Warning {
                    assert!(result.unwrap().is_empty(), "{from} -> {to}");
                } else if from.allows(to) {
                    let made = result.unwrap();
                    // The stage first, then the pipeline.
                    assert_eq!(made.len(), 2, "{from} -> {to}");
                    assert_eq!(made[0].stage.as_deref(), Some("s"));
                    assert_eq!(made[1].stage, None);
                    assert_eq!((made[1].previous.kind(), made[1].next.kind()), (from, to));
                    assert_eq!((made[0].sequence, made[1].sequence), (1, 2));
                    assert_eq!(cell.state().kind(), to);
                } else {
                    let illegal = result.unwrap_err();
                    assert_eq!((illegal.from, illegal.to), (from, to));
                    assert_eq!(cell.state().kind(), from, "{from} -> {to}");
                    assert_eq!(cell.transitions(), Vec::new());
                    assert_eq!(cell.refused(), 1);
                }
            }
        }
    }

    #[test]
    fn a_refused_stage_change_changes_nothing() {
        let cell = StateCell::new(
            "p",
            &["a".to_owned(), "b".to_owned()],
            &State::Running,
            None,
        );
        // The pipeline may go to Stopped, but a stage may not go to Initializing from Running.
        let refused = cell.apply(&State::Stopped, &[State::Stopped, State::Initializing]);
        assert!(refused.is_err());
        let snapshot = cell.snapshot();
        assert_eq!(snapshot.state, State::Running);
        assert!(snapshot.stages.iter().all(|s| s.state == State::Running));
    }

    #[test]
    fn the_history_is_bounded() {
        let cell = StateCell::new("p", &[], &State::Running, None);
        for n in 0..(TRANSITION_HISTORY * 2) {
            cell.apply(&warn(&format!("c{n}")), &[]).unwrap();
        }
        let history = cell.transitions();
        assert_eq!(history.len(), TRANSITION_HISTORY);
        assert_eq!(
            history.last().map(|t| t.sequence),
            Some((TRANSITION_HISTORY * 2) as u64)
        );
    }
}
