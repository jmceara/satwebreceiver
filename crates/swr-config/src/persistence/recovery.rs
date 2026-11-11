// SPDX-License-Identifier: GPL-3.0-or-later

//! The recovery record: what was found when an invalid configuration file was replaced at
//! startup, kept beside the configuration until the operator acknowledges it.
//!
//! It is a small JSON file (`<stem>.recovery.<ext>`), written atomically, not a database row: the
//! database may itself be unavailable when the configuration is being recovered.

use std::path::Path;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::atomic_write;
use super::names::FileNames;
use crate::error::ConfigError;
use crate::loader::read_file;
use crate::settings::{Note, Severity};
use crate::validation::MAX_ISSUES;

/// Most records kept; beyond it the oldest is dropped.
pub const MAX_RECOVERY_RECORDS: usize = 10;

/// What was wrong with the file found on disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Finding {
    /// Empty, or only white space.
    Empty,
    /// Not JSON, truncated, not UTF-8, or not of the document shape.
    Malformed,
    /// Larger than the accepted limit.
    TooLarge,
    /// JSON that breaks one or more validation rules.
    Invalid,
    /// Written by a newer version of the application (schema version above the supported one).
    NewerVersion,
}

impl Finding {
    /// Name used in the record and the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Malformed => "malformed",
            Self::TooLarge => "tooLarge",
            Self::Invalid => "invalid",
            Self::NewerVersion => "newerVersion",
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Malformed => "malformed (not JSON, truncated or not UTF-8)",
            Self::TooLarge => "larger than the accepted limit",
            Self::Invalid => "not valid",
            Self::NewerVersion => "written by a newer version of the application",
        }
    }
}

/// The document used instead of the invalid file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Fallback {
    /// The previous good copy, which validated.
    PreviousGood,
    /// The default document (secure network defaults).
    Defaults,
}

impl Fallback {
    /// Name used in the record and the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::PreviousGood => "previousGood",
            Self::Defaults => "defaults",
        }
    }

    fn describe(self) -> &'static str {
        match self {
            Self::PreviousGood => "the previous good copy",
            Self::Defaults => "the default configuration",
        }
    }
}

/// One problem of the invalid file. The message never contains a path of the station.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordedError {
    /// Stable code: an error code or a validation issue code.
    pub code: String,
    /// Setting path (`section.option`), empty for the whole document.
    pub path: String,
    /// English description.
    pub message: String,
}

/// What happened at one recovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryRecord {
    /// When it happened, RFC 3339 in UTC.
    pub time: String,
    /// What was wrong with the file.
    pub found: Finding,
    /// The problems found (at most 100).
    pub errors: Vec<RecordedError>,
    /// The document used instead.
    pub used: Fallback,
    /// Name of the preserved invalid file in the configuration directory; `None` when it could
    /// not be preserved (then it was left in place, untouched).
    pub preserved_file: Option<String>,
    /// Whether the document in use was written as the main file.
    pub main_rewritten: bool,
}

impl RecoveryRecord {
    /// One-line English summary for the log and the module state.
    #[must_use]
    pub fn summary(&self) -> String {
        let preserved = self.preserved_file.as_ref().map_or_else(
            || "it could not be preserved and was left in place".to_owned(),
            |name| format!("preserved as {name}"),
        );
        format!(
            "the configuration file was {}; {preserved}; {} is in use",
            self.found.describe(),
            self.used.describe()
        )
    }
}

/// The records file.
#[derive(Debug, Default, Serialize, Deserialize)]
struct RecordFile {
    records: Vec<RecoveryRecord>,
}

/// The current UTC time as a file name stamp (`YYYYMMDDTHHMMSSZ`) and as RFC 3339.
pub(crate) struct Now {
    pub stamp: String,
    pub rfc3339: String,
}

pub(crate) fn now() -> Now {
    let time = OffsetDateTime::now_utc();
    let time = time.replace_nanosecond(0).unwrap_or(time);
    let stamp = format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}Z",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second()
    );
    let rfc3339 = time.format(&Rfc3339).unwrap_or_else(|_| stamp.clone());
    Now { stamp, rfc3339 }
}

/// What was found, from the error and the text when it could be read.
pub(crate) fn finding(error: &ConfigError, text: Option<&str>) -> Finding {
    if text.is_some_and(|t| t.trim_start_matches('\u{feff}').trim().is_empty()) {
        return Finding::Empty;
    }
    match error {
        ConfigError::TooLarge { .. } => Finding::TooLarge,
        ConfigError::UnsupportedVersion { .. } => Finding::NewerVersion,
        ConfigError::Malformed { .. } => Finding::Malformed,
        _ => Finding::Invalid,
    }
}

/// The problems of the error, without paths of the station and without the offending values.
pub(crate) fn errors_of(error: &ConfigError) -> Vec<RecordedError> {
    let one = |path: &str, message: String| {
        vec![RecordedError {
            code: error.code().to_owned(),
            path: path.to_owned(),
            message,
        }]
    };
    match error {
        ConfigError::Validation(report) => report
            .errors()
            .take(MAX_ISSUES)
            .map(|issue| RecordedError {
                code: issue.code.to_owned(),
                path: issue.path.clone(),
                message: issue.message().to_owned(),
            })
            .collect(),
        ConfigError::Malformed {
            line,
            column,
            reason,
            ..
        } => one(
            "",
            if *line == 0 {
                reason.clone()
            } else {
                format!("line {line}, column {column}: {reason}")
            },
        ),
        ConfigError::TooLarge { limit, .. } => {
            one("", format!("the file is larger than {limit} bytes"))
        }
        ConfigError::UnsupportedVersion {
            found, supported, ..
        } => one(
            "schemaVersion",
            format!(
                "schema version {found} belongs to a newer version of the application; this version supports up to {supported}"
            ),
        ),
        ConfigError::InvalidValue { key, accepted, .. } => {
            one(key, format!("the value is not valid; accepted: {accepted}"))
        }
        other => one("", other.to_string()),
    }
}

/// Reads the records left unacknowledged. A records file that cannot be read is reported and
/// treated as empty (it is replaced at the next recovery or removed by the acknowledgement).
pub(crate) fn read_records(path: &Path, notes: &mut Vec<Note>) -> Vec<RecoveryRecord> {
    let warn = |notes: &mut Vec<Note>, reason: String| {
        notes.push(Note {
            severity: Severity::Warning,
            message: format!(
                "configuration recovery record {} cannot be read ({reason}); earlier unacknowledged recoveries are not shown",
                path.display()
            ),
        });
    };
    match read_file(path) {
        Ok(None) => Vec::new(),
        Ok(Some(text)) => match serde_json::from_str::<RecordFile>(&text) {
            Ok(file) => file.records,
            Err(error) => {
                warn(notes, error.to_string());
                Vec::new()
            }
        },
        Err(error) => {
            warn(notes, error.to_string());
            Vec::new()
        }
    }
}

/// Writes the records atomically, or removes the file when there is none.
pub(crate) fn write_records(
    names: &FileNames,
    records: &[RecoveryRecord],
) -> Result<(), ConfigError> {
    let path = names.recovery();
    if records.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(ConfigError::Write { path, source }),
        };
    }
    let file = RecordFile {
        records: records.to_vec(),
    };
    let mut text = serde_json::to_string_pretty(&file).map_err(|e| ConfigError::Serialize {
        reason: e.to_string(),
    })?;
    text.push('\n');
    atomic_write::replace(names, &path, text.as_bytes(), &[], &mut |_| Ok(())).map_err(|f| {
        ConfigError::Write {
            path: f.path,
            source: f.source,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn record() -> RecoveryRecord {
        RecoveryRecord {
            time: "2026-11-11T12:00:00Z".to_owned(),
            found: Finding::Malformed,
            errors: vec![RecordedError {
                code: "config.malformed".to_owned(),
                path: String::new(),
                message: "line 1, column 2: EOF".to_owned(),
            }],
            used: Fallback::PreviousGood,
            preserved_file: Some("satwebreceiver.invalid-20261111T120000Z.json".to_owned()),
            main_rewritten: true,
        }
    }

    #[test]
    fn records_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let names = FileNames::new(&dir.path().join("satwebreceiver.json"));
        let mut notes = Vec::new();
        assert_eq!(read_records(&names.recovery(), &mut notes), []);
        write_records(&names, &[record()]).unwrap();
        let text = std::fs::read_to_string(names.recovery()).unwrap();
        assert!(text.contains("\"found\": \"malformed\""), "{text}");
        assert!(text.contains("\"used\": \"previousGood\""), "{text}");
        assert!(text.contains("\"preservedFile\""), "{text}");
        assert_eq!(read_records(&names.recovery(), &mut notes), [record()]);
        write_records(&names, &[]).unwrap();
        assert!(!names.recovery().exists());
        assert_eq!(notes, []);
    }

    #[test]
    fn an_unreadable_records_file_is_reported_and_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("satwebreceiver.recovery.json");
        std::fs::write(&path, b"{").unwrap();
        let mut notes = Vec::new();
        assert_eq!(read_records(&path, &mut notes), []);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].severity, Severity::Warning);
    }

    #[test]
    fn findings_and_errors_carry_no_station_path() {
        let path = PathBuf::from("/secret/satwebreceiver.json");
        let malformed = ConfigError::Malformed {
            path: path.clone(),
            line: 3,
            column: 4,
            reason: "EOF while parsing".to_owned(),
        };
        assert_eq!(finding(&malformed, Some("  \n")), Finding::Empty);
        assert_eq!(finding(&malformed, Some("{")), Finding::Malformed);
        let newer = ConfigError::UnsupportedVersion {
            path: path.clone(),
            found: 9,
            supported: 1,
        };
        assert_eq!(finding(&newer, Some("{}")), Finding::NewerVersion);
        for error in [malformed, newer, ConfigError::TooLarge { path, limit: 1 }] {
            for recorded in errors_of(&error) {
                assert!(!recorded.message.contains("/secret"), "{recorded:?}");
                assert_eq!(recorded.code, error.code());
            }
        }
    }

    #[test]
    fn the_stamp_has_the_documented_shape() {
        let now = now();
        assert_eq!(now.stamp.len(), 16);
        assert!(now.stamp.ends_with('Z'));
        assert_eq!(&now.stamp[8..9], "T");
        assert!(now.rfc3339.ends_with('Z'), "{}", now.rfc3339);
        assert!(record().summary().contains("previous good copy"));
    }
}
