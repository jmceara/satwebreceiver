// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery after an unexpected shutdown (task 158): the contracts through which the modules take
//! part in the recovery sequence of the composition root, and the report it produces.
//!
//! Two kinds of participant:
//!
//! - [`IncompleteFiles`]: a module that writes long-lived files says how its incomplete files are
//!   recognised and what is done with them. Received data is never deleted or rewritten: an
//!   incomplete file is kept (or moved to a quarantine area inside the data directory) and listed;
//!   only the temporary files of the application's own atomic writes are removed.
//! - [`OperatingState`]: a module with an operating state the operator sets (started or stopped)
//!   restores the intended state recorded before the stop. It never starts something the current
//!   configuration no longer allows and never weakens a security setting; a participant that
//!   cannot restore says why and the startup goes on.
//!
//! The types carry no absolute path of the station: a file is named relative to the data
//! directory.

use std::time::{Duration, SystemTime};

/// Longest detail text kept in a report entry, in characters.
pub const MAX_DETAIL_CHARS: usize = 300;
/// Most handled files listed in one report; beyond it the report says how many were left out.
pub const MAX_LISTED_FILES: usize = 200;

/// Bounds a detail text to [`MAX_DETAIL_CHARS`].
#[must_use]
pub fn bounded_detail(text: &str) -> String {
    text.chars().take(MAX_DETAIL_CHARS).collect()
}

/// What a verification of the sequence is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckSubject {
    /// The configuration file (load-and-recover routine of task 029).
    Configuration,
    /// The database (integrity check of task 154).
    Database,
    /// The incomplete files of the participants.
    Files,
}

impl CheckSubject {
    /// Stable name used in the report.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Configuration => "configuration",
            Self::Database => "database",
            Self::Files => "files",
        }
    }
}

/// Result of one verification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    /// Nothing wrong was found.
    Passed,
    /// Something was damaged and was recovered (for example an invalid configuration replaced by
    /// the previous good copy, or a damaged store kept aside and replaced).
    Recovered,
    /// Problems were found and remain.
    Problems,
    /// The subject could not be verified (for example a database server not reachable).
    Unavailable,
}

impl CheckOutcome {
    /// Stable name used in the report.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Recovered => "recovered",
            Self::Problems => "problems",
            Self::Unavailable => "unavailable",
        }
    }
}

/// One verification with its result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    /// What was verified.
    pub subject: CheckSubject,
    /// The result.
    pub outcome: CheckOutcome,
    /// A short text for the operator: never a path of the station, a host or a secret.
    pub detail: String,
}

/// What was done with one file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    /// A temporary file of an atomic write of the application, removed.
    Removed,
    /// An incomplete file of received data, kept in place and marked.
    KeptIncomplete,
    /// An incomplete file of received data, moved to the quarantine area of the data directory.
    Quarantined,
    /// An interrupted operation was undone: the original is back in place.
    Restored,
    /// An interrupted operation was completed from its journal.
    Completed,
    /// The state could not be decided; nothing was removed.
    Unresolved,
}

impl FileAction {
    /// Stable name used in the report.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Removed => "removed",
            Self::KeptIncomplete => "keptIncomplete",
            Self::Quarantined => "quarantined",
            Self::Restored => "restored",
            Self::Completed => "completed",
            Self::Unresolved => "unresolved",
        }
    }
}

/// One file a participant handled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandledFile {
    /// The participant.
    pub participant: String,
    /// The file (or the group of files) relative to the data directory, with `/` separators.
    pub path: String,
    /// What was done.
    pub action: FileAction,
    /// A short text, empty when the action says everything.
    pub detail: String,
}

/// A module whose files can be left incomplete by an abrupt stop.
pub trait IncompleteFiles: Send + Sync {
    /// Stable name of the participant (`products`, `compaction`…).
    fn name(&self) -> &'static str;

    /// Recognises the incomplete files and deals with them, following the rules of the module
    /// documentation: received data is kept, only the application's own temporary files are
    /// removed. Runs once, before the module starts.
    ///
    /// # Errors
    ///
    /// A short reason when the participant could not complete the scan; what it handled before
    /// the failure is lost from the report, never from the disk.
    fn recover(&self) -> Result<Vec<HandledFile>, String>;
}

/// The intended state of one subject of a participant, as recorded before the stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntendedState {
    /// The operator started it: it should be running.
    Running,
    /// The operator stopped it.
    Stopped,
}

impl IntendedState {
    /// Stable name, as stored.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Stopped => "stopped",
        }
    }

    /// The state of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "running" => Some(Self::Running),
            "stopped" => Some(Self::Stopped),
            _ => None,
        }
    }
}

/// A module with an operating state the operator sets.
pub trait OperatingState: Send + Sync {
    /// Stable name of the participant; the key of its records in the operating-state repository.
    fn name(&self) -> &'static str;

    /// Brings `subject` (an identifier of the participant, for example a pipeline instance) back
    /// to `intended`. Called after the normal startup. Must refuse what the current configuration
    /// no longer allows, and never weaken a security setting.
    ///
    /// # Errors
    ///
    /// The reason the state was not restored, for the report.
    fn restore(&self, subject: &str, intended: IntendedState) -> Result<(), String>;
}

/// What happened to one recorded state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StateRestore {
    /// The participant.
    pub participant: String,
    /// The subject of the participant.
    pub subject: String,
    /// The intended state recorded before the stop.
    pub intended: IntendedState,
    /// `None` when restored; the reason otherwise.
    pub not_restored: Option<String>,
}

/// Whether the operating state was resumed, and why not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeDecision {
    /// The participants were asked to restore their states.
    Resumed,
    /// The option `general.resumeAfterUnexpectedShutdown` is off.
    Disabled,
    /// Too many unexpected shutdowns in the window: resumption stopped.
    CrashLoop {
        /// Unexpected shutdowns counted in the window, this one included.
        count: u32,
        /// The window.
        window: Duration,
    },
    /// The operating state could not be read (database not usable).
    Unavailable,
}

impl ResumeDecision {
    /// Stable name used in the report.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Resumed => "resumed",
            Self::Disabled => "disabled",
            Self::CrashLoop { .. } => "crashLoop",
            Self::Unavailable => "unavailable",
        }
    }
}

/// What the previous run left in its run marker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviousRun {
    /// When it started; `None` when the marker could not be read (torn by the stop).
    pub started_at: Option<SystemTime>,
    /// Its application version; `None` when unknown.
    pub version: Option<String>,
}

/// The report of a recovery after an unexpected shutdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryReport {
    /// When the unexpected shutdown was detected (this start).
    pub detected_at: SystemTime,
    /// The run that ended unexpectedly.
    pub previous: PreviousRun,
    /// The verifications, in the order they ran.
    pub checks: Vec<Check>,
    /// The files handled, at most [`MAX_LISTED_FILES`].
    pub files: Vec<HandledFile>,
    /// Files handled beyond [`MAX_LISTED_FILES`], not listed.
    pub files_not_listed: u64,
    /// Whether the operating state was resumed.
    pub resume: ResumeDecision,
    /// Each recorded state, restored or not.
    pub states: Vec<StateRestore>,
}

impl RecoveryReport {
    /// An empty report of an unexpected shutdown detected at `detected_at`.
    #[must_use]
    pub fn new(detected_at: SystemTime, previous: PreviousRun) -> Self {
        Self {
            detected_at,
            previous,
            checks: Vec::new(),
            files: Vec::new(),
            files_not_listed: 0,
            resume: ResumeDecision::Disabled,
            states: Vec::new(),
        }
    }

    /// Adds handled files, keeping at most [`MAX_LISTED_FILES`] listed.
    pub fn add_files(&mut self, files: Vec<HandledFile>) {
        for file in files {
            if self.files.len() < MAX_LISTED_FILES {
                self.files.push(file);
            } else {
                self.files_not_listed += 1;
            }
        }
    }

    /// Whether something needs the operator's attention: a verification that did not pass, a
    /// file that could not be decided, or a state not restored.
    #[must_use]
    pub fn has_problems(&self) -> bool {
        self.checks.iter().any(|c| {
            matches!(
                c.outcome,
                CheckOutcome::Problems | CheckOutcome::Unavailable
            )
        }) || self
            .files
            .iter()
            .any(|f| f.action == FileAction::Unresolved)
            || self.states.iter().any(|s| s.not_restored.is_some())
            || matches!(self.resume, ResumeDecision::CrashLoop { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(n: usize) -> HandledFile {
        HandledFile {
            participant: "test".to_owned(),
            path: format!("f{n}"),
            action: FileAction::Removed,
            detail: String::new(),
        }
    }

    #[test]
    fn the_listed_files_are_bounded_and_the_rest_counted() {
        let mut report = RecoveryReport::new(
            SystemTime::UNIX_EPOCH,
            PreviousRun {
                started_at: None,
                version: None,
            },
        );
        report.add_files((0..MAX_LISTED_FILES + 5).map(file).collect());
        assert_eq!(report.files.len(), MAX_LISTED_FILES);
        assert_eq!(report.files_not_listed, 5);
    }

    #[test]
    fn problems_are_what_needs_attention() {
        let mut report = RecoveryReport::new(
            SystemTime::UNIX_EPOCH,
            PreviousRun {
                started_at: None,
                version: None,
            },
        );
        report.checks.push(Check {
            subject: CheckSubject::Configuration,
            outcome: CheckOutcome::Recovered,
            detail: String::new(),
        });
        report.add_files(vec![file(1)]);
        assert!(!report.has_problems());
        report.resume = ResumeDecision::CrashLoop {
            count: 4,
            window: Duration::from_secs(60),
        };
        assert!(report.has_problems());
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(
            IntendedState::from_name("running"),
            Some(IntendedState::Running)
        );
        assert_eq!(
            IntendedState::from_name(IntendedState::Stopped.name()),
            Some(IntendedState::Stopped)
        );
        assert_eq!(IntendedState::from_name("other"), None);
        assert_eq!(FileAction::KeptIncomplete.name(), "keptIncomplete");
        assert_eq!(bounded_detail(&"x".repeat(1000)).len(), MAX_DETAIL_CHARS);
    }
}
