// SPDX-License-Identifier: GPL-3.0-or-later

//! A pipeline whose definition cannot be built (task 071): it is listed with its state —
//! `Not Implemented` (a stage kind that does not exist in this version), `Unsupported` (a
//! requirement above this machine, or a shape this contract version does not execute) or `Error`
//! (any other build failure) — and every start is refused with that state's reason. There is no
//! supervisor and no thread: nothing can run.

use std::time::Duration;

use super::{Command, CommandError, CommandOutcome};
use crate::build::BuildFailure;
use crate::error::DefinitionError;
use crate::state::{Reason, State, StateCell, StateSnapshot, Transition, reasons};

/// A definition that cannot run here, with its terminal state.
#[derive(Clone, Debug)]
pub struct Unbuildable {
    states: StateCell,
}

impl Unbuildable {
    /// The pipeline `pipeline` with stages `stages` (execution order) whose build failed: the
    /// failing stage takes the state, the others are `Available`.
    #[must_use]
    pub fn from_build_failure(pipeline: &str, stages: &[String], failure: &BuildFailure) -> Self {
        let reason = Reason::new(failure.code(), "").at_stage(failure.stage());
        let state = match failure {
            BuildFailure::NotImplemented { .. } => {
                State::NotImplemented(rekey(&reason, reasons::NOT_IMPLEMENTED_KEY))
            }
            BuildFailure::Unsupported { .. } | BuildFailure::Contract { .. } => {
                State::Unsupported(rekey(&reason, reasons::UNSUPPORTED_KEY))
            }
            BuildFailure::UnknownStage(_)
            | BuildFailure::Parameters { .. }
            | BuildFailure::Ports { .. }
            | BuildFailure::Factory { .. } => {
                State::Error(rekey(&reason, reasons::BUILD_FAILED_KEY))
            }
        };
        let stage_states: Vec<(String, State)> = stages
            .iter()
            .map(|id| {
                let own = if id == failure.stage() {
                    state.clone()
                } else {
                    State::Available
                };
                (id.clone(), own)
            })
            .collect();
        Self {
            states: StateCell::with_states(pipeline, &state, &stage_states, None),
        }
    }

    /// The pipeline `pipeline` whose definition was refused by the validator: `Unsupported` when
    /// every issue is a shape this contract version does not execute, `Error` otherwise.
    #[must_use]
    pub fn from_definition_error(pipeline: &str, error: &DefinitionError) -> Self {
        let reason = Reason::new(error.code(), "");
        let state = if error.code() == "pipeline.unsupported_definition" {
            State::Unsupported(rekey(&reason, reasons::UNSUPPORTED_KEY))
        } else {
            State::Error(rekey(&reason, reasons::BUILD_FAILED_KEY))
        };
        let states = StateCell::new(pipeline, &[], &state, None);
        Self { states }
    }

    /// Identifier of the pipeline.
    #[must_use]
    pub fn id(&self) -> String {
        self.states.snapshot().pipeline.to_string()
    }

    /// Its states.
    #[must_use]
    pub fn state(&self) -> StateSnapshot {
        self.states.snapshot()
    }

    /// Always empty: the states never change.
    #[must_use]
    pub fn transitions(&self) -> Vec<Transition> {
        self.states.transitions()
    }

    /// Any command: a start is refused with the state's reason; a stop finds nothing running.
    ///
    /// # Errors
    ///
    /// `Unbuildable` for `Start` and `Restart`.
    pub fn execute(
        &self,
        command: Command,
        _timeout: Duration,
    ) -> Result<CommandOutcome, CommandError> {
        match command {
            Command::Start | Command::Restart { .. } => {
                Err(CommandError::Unbuildable(self.states.state()))
            }
            Command::Stop { .. } => Ok(CommandOutcome::AlreadyStopped),
        }
    }
}

fn rekey(reason: &Reason, key: &'static str) -> Reason {
    let mut out = Reason::new(reason.code().to_owned(), key).since_time(reason.since());
    if let Some(stage) = reason.stage() {
        out = out.at_stage(stage.to_owned());
    }
    out
}
