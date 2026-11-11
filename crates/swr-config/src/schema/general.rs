// SPDX-License-Identifier: GPL-3.0-or-later

//! `general` section: data directory and log level.

use std::path::PathBuf;

use serde::{Serialize, Serializer};

/// Default data directory, relative to the working directory.
pub const DEFAULT_DATA_DIR: &str = "data";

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
}

impl Default for General {
    fn default() -> Self {
        Self {
            data_dir: PathBuf::from(DEFAULT_DATA_DIR),
            log_level: LogLevel::Information,
        }
    }
}
