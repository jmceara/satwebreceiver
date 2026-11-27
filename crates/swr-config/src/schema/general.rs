// SPDX-License-Identifier: GPL-3.0-or-later

//! `general` section: data directory, log level and the recovery after an unexpected shutdown.

use std::path::PathBuf;

use serde::{Serialize, Serializer};

/// Default data directory, relative to the working directory.
pub const DEFAULT_DATA_DIR: &str = "data";
/// Default of `general.crashLoopLimit`: unexpected shutdowns in the window that stop resuming.
pub const DEFAULT_CRASH_LOOP_LIMIT: u64 = 3;
/// Smallest `general.crashLoopLimit`.
pub const MIN_CRASH_LOOP_LIMIT: u64 = 1;
/// Largest `general.crashLoopLimit` (the history of unclean starts keeps 64).
pub const MAX_CRASH_LOOP_LIMIT: u64 = 20;
/// Default of `general.crashLoopWindowMinutes`.
pub const DEFAULT_CRASH_LOOP_WINDOW_MINUTES: u64 = 30;
/// Smallest `general.crashLoopWindowMinutes`.
pub const MIN_CRASH_LOOP_WINDOW_MINUTES: u64 = 1;
/// Largest `general.crashLoopWindowMinutes` (one day).
pub const MAX_CRASH_LOOP_WINDOW_MINUTES: u64 = 1440;

/// Minimum log level, by its operator-facing name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Warnings and errors.
    Warning,
    /// Normal operation messages and above.
    Information,
    /// Diagnostic messages and above.
    Debug,
    /// Everything.
    Trace,
}

impl LogLevel {
    /// Every level, least verbose first.
    pub const ALL: [Self; 5] = [
        Self::Error,
        Self::Warning,
        Self::Information,
        Self::Debug,
        Self::Trace,
    ];

    /// Every canonical name, least verbose first.
    pub const NAMES: [&'static str; 5] = ["error", "warning", "information", "debug", "trace"];

    /// Canonical name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => Self::NAMES[0],
            Self::Warning => Self::NAMES[1],
            Self::Information => Self::NAMES[2],
            Self::Debug => Self::NAMES[3],
            Self::Trace => Self::NAMES[4],
        }
    }

    /// Level with the given name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(text))
    }
}

impl Serialize for LogLevel {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// `general` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct General {
    /// Data directory. May be relative: the caller makes it absolute.
    pub data_dir: PathBuf,
    /// Minimum log level.
    pub log_level: LogLevel,
    /// Whether the operating state of the previous run is resumed after an unexpected shutdown
    /// (task 158).
    pub resume_after_unexpected_shutdown: bool,
    /// Unexpected shutdowns within the window above which the operating state is no longer
    /// resumed (task 158). A start is a crash loop when the count, this one included, is above it.
    pub crash_loop_limit: u64,
    /// The window of the crash-loop protection, in minutes.
    pub crash_loop_window_minutes: u64,
}

impl Default for General {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from(DEFAULT_DATA_DIR),
            log_level: LogLevel::Information,
            resume_after_unexpected_shutdown: true,
            crash_loop_limit: DEFAULT_CRASH_LOOP_LIMIT,
            crash_loop_window_minutes: DEFAULT_CRASH_LOOP_WINDOW_MINUTES,
        }
    }
}
