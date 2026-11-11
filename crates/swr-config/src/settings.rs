// SPDX-License-Identifier: GPL-3.0-or-later

//! Result of loading: the effective settings, the origin of each value and the notes.

use crate::schema::Settings;

/// Default configuration file name, inside the data directory.
pub const DEFAULT_CONFIG_FILE: &str = "satwebreceiver.json";

/// Where a value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Built-in default.
    Default,
    /// `satwebreceiver.json`.
    File,
    /// `SATWEBRECEIVER_*` environment variable.
    Environment,
    /// Command-line argument.
    CommandLine,
}

impl Origin {
    /// Name used in the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::File => "file",
            Self::Environment => "environment",
            Self::CommandLine => "command line",
        }
    }
}

/// Severity of a [`Note`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Worth recording, nothing to fix.
    Info,
    /// Something the operator may want to fix; startup continues.
    Warning,
}

/// A message produced while loading, logged by the caller once logging exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Severity.
    pub severity: Severity,
    /// English text.
    pub message: String,
}

/// Result of loading: the effective settings, where each value came from, and the notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Effective settings.
    pub settings: Settings,
    /// Origin of each setting, in a fixed order, keyed `section.key`.
    pub origins: Vec<(&'static str, Origin)>,
    /// Notes for the log.
    pub notes: Vec<Note>,
}

impl Loaded {
    /// Origin of the setting with the given key.
    #[must_use]
    pub fn origin(&self, key: &str) -> Option<Origin> {
        self.origins
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, o)| *o)
    }
}
