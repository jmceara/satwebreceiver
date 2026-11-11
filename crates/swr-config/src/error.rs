// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Configuration Manager.

use std::path::PathBuf;

use swr_core::{ErrorClass, FieldError};

use crate::validation::ValidationReport;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "config.read_failed",
    "config.file_too_large",
    "config.malformed",
    "config.unsupported_version",
    "config.invalid_value",
    "config.stale_revision",
    "config.serialization_failed",
    "config.validation_failed",
    "config.write_failed",
    "config.external_change",
];

/// Errors of the Configuration Manager.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file exists but cannot be read.
    #[error("cannot read configuration file {}", path.display())]
    Read {
        /// File path.
        path: PathBuf,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
    /// The file is larger than the accepted limit.
    #[error(
        "configuration file {} is larger than the limit of {limit} bytes",
        path.display()
    )]
    TooLarge {
        /// File path.
        path: PathBuf,
        /// Limit in bytes.
        limit: u64,
    },
    /// The content is not valid JSON of the expected shape.
    #[error("configuration file {} is malformed{}: {reason}", path.display(), position(*line, *column))]
    Malformed {
        /// File path.
        path: PathBuf,
        /// Line, from 1, when known.
        line: usize,
        /// Column, from 1, when known.
        column: usize,
        /// What is wrong.
        reason: String,
    },
    /// The file was written by a newer schema version.
    #[error(
        "configuration file {} has schema version {found}, this version supports up to {supported}",
        path.display()
    )]
    UnsupportedVersion {
        /// File path.
        path: PathBuf,
        /// Version found.
        found: u64,
        /// Highest version supported.
        supported: u64,
    },
    /// A value is not acceptable.
    #[error("invalid value for `{key}` ({source_name}): {found}; accepted: {accepted}")]
    InvalidValue {
        /// Setting key, `section.key`.
        key: &'static str,
        /// Where the value came from, for the operator.
        source_name: String,
        /// The value found, shortened.
        found: String,
        /// Description of the accepted values.
        accepted: String,
    },
    /// The document was changed since the editor read it.
    #[error("configuration revision {expected} is stale, the current revision is {current}")]
    StaleRevision {
        /// Revision the editor read.
        expected: String,
        /// Current revision.
        current: String,
    },
    /// The document cannot be written as JSON.
    #[error("the configuration cannot be serialized: {reason}")]
    Serialize {
        /// What is wrong.
        reason: String,
    },
    /// The document broke one or more validation rules; nothing of it was applied.
    #[error("the configuration is not valid: {}", .0.summary(5))]
    Validation(ValidationReport),
    /// A step of the atomic write failed; the main file is a complete document (the old one,
    /// unless the failure came after the rename).
    #[error("cannot write configuration file {}", path.display())]
    Write {
        /// File being written.
        path: PathBuf,
        /// Cause.
        #[source]
        source: std::io::Error,
    },
    /// The file on disk changed since it was last loaded or written; it was not overwritten.
    #[error(
        "configuration file {} was changed outside the application; reload it first",
        path.display()
    )]
    ExternalChange {
        /// File path.
        path: PathBuf,
    },
}

fn position(line: usize, column: usize) -> String {
    if line == 0 {
        String::new()
    } else {
        format!(" at line {line}, column {column}")
    }
}

impl ConfigError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Read { .. } => "config.read_failed",
            Self::TooLarge { .. } => "config.file_too_large",
            Self::Malformed { .. } => "config.malformed",
            Self::UnsupportedVersion { .. } => "config.unsupported_version",
            Self::InvalidValue { .. } => "config.invalid_value",
            Self::StaleRevision { .. } => "config.stale_revision",
            Self::Serialize { .. } => "config.serialization_failed",
            Self::Validation(_) => "config.validation_failed",
            Self::Write { .. } => "config.write_failed",
            Self::ExternalChange { .. } => "config.external_change",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Read { .. } | Self::Serialize { .. } | Self::Write { .. } => ErrorClass::Internal,
            Self::TooLarge { .. }
            | Self::Malformed { .. }
            | Self::InvalidValue { .. }
            | Self::Validation(_) => ErrorClass::InvalidInput,
            Self::UnsupportedVersion { .. } => ErrorClass::Unsupported,
            Self::StaleRevision { .. } | Self::ExternalChange { .. } => ErrorClass::Conflict,
        }
    }

    /// Message without paths, for the operator through the API.
    fn safe_message(&self) -> String {
        match self {
            Self::Read { .. } => "The configuration file cannot be read.".to_owned(),
            Self::TooLarge { .. } => "The configuration file is too large.".to_owned(),
            Self::Malformed { .. } => "The configuration file is malformed.".to_owned(),
            Self::UnsupportedVersion { .. } => {
                "The configuration file was written by a newer version.".to_owned()
            }
            Self::InvalidValue { key, accepted, .. } => {
                format!("The value of `{key}` is not valid; accepted: {accepted}.")
            }
            Self::StaleRevision { .. } => {
                "The configuration was changed by someone else; reload it and try again.".to_owned()
            }
            Self::Serialize { .. } => "The configuration cannot be written.".to_owned(),
            Self::Validation(_) => "The configuration is not valid.".to_owned(),
            Self::Write { .. } => "The configuration file cannot be written.".to_owned(),
            Self::ExternalChange { .. } => {
                "The configuration file was changed outside the application; reload it and try again."
                    .to_owned()
            }
        }
    }

    /// The validation report, for [`ConfigError::Validation`].
    #[must_use]
    pub fn report(&self) -> Option<&ValidationReport> {
        match self {
            Self::Validation(report) => Some(report),
            _ => None,
        }
    }
}

impl From<ConfigError> for swr_core::Error {
    fn from(error: ConfigError) -> Self {
        // One field problem per validation error, with the stable code and a safe message.
        let fields: Vec<FieldError> = error
            .report()
            .map(|report| {
                report
                    .errors()
                    .map(|issue| FieldError {
                        field: issue.path.clone(),
                        code: issue.code,
                        message: issue.message().to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut common =
            swr_core::Error::new("config", error.code(), error.class(), error.safe_message())
                .with_source(error);
        for field in fields {
            common = common.with_field(field);
        }
        common
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validation::{ValidationIssue, code};

    fn samples() -> Vec<ConfigError> {
        let path = PathBuf::from("/secret/dir/satwebreceiver.json");
        vec![
            ConfigError::Read {
                path: path.clone(),
                source: std::io::Error::other("denied"),
            },
            ConfigError::TooLarge {
                path: path.clone(),
                limit: 10,
            },
            ConfigError::Malformed {
                path: path.clone(),
                line: 3,
                column: 7,
                reason: "expected value".to_owned(),
            },
            ConfigError::UnsupportedVersion {
                path,
                found: 9,
                supported: 1,
            },
            ConfigError::InvalidValue {
                key: "network.port",
                source_name: "file".to_owned(),
                found: "0".to_owned(),
                accepted: "1 to 65535".to_owned(),
            },
            ConfigError::StaleRevision {
                expected: "a-1".to_owned(),
                current: "a-2".to_owned(),
            },
            ConfigError::Serialize {
                reason: "path is not valid Unicode".to_owned(),
            },
            ConfigError::Write {
                path: PathBuf::from("/secret/dir/satwebreceiver.json"),
                source: std::io::Error::other("disk full"),
            },
            ConfigError::ExternalChange {
                path: PathBuf::from("/secret/dir/satwebreceiver.json"),
            },
            {
                let mut report = ValidationReport::new();
                report.push(
                    ValidationIssue::error("network.port", code::OUT_OF_RANGE)
                        .with("minimum", 1)
                        .with("maximum", 65535),
                );
                ConfigError::Validation(report)
            },
        ]
    }

    #[test]
    fn conversion_preserves_code_and_class_and_hides_paths() {
        for error in samples() {
            let code = error.code();
            let class = error.class();
            let common: swr_core::Error = error.into();
            assert_eq!(common.code(), code);
            assert_eq!(common.class(), class);
            assert_eq!(common.module(), "config");
            assert!(
                !common.message().contains("/secret"),
                "{}",
                common.message()
            );
            assert_ne!(common.causes().len(), 0);
        }
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes: Vec<_> = samples().iter().map(ConfigError::code).collect();
        for code in &codes {
            assert!(ERROR_CODES.contains(code));
            assert!(swr_core::is_valid_code("config", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }

    #[test]
    fn validation_error_carries_one_field_problem_per_error() {
        let error = samples().pop().unwrap();
        assert!(error.to_string().contains("network.port"));
        assert!(error.to_string().contains("65535"));
        let common: swr_core::Error = error.into();
        assert_eq!(common.code(), "config.validation_failed");
        assert_eq!(common.fields().len(), 1);
        assert_eq!(common.fields()[0].field, "network.port");
        assert_eq!(common.fields()[0].code, "config.out_of_range");
    }

    #[test]
    fn display_names_file_position_and_key() {
        let texts: Vec<_> = samples().iter().map(ToString::to_string).collect();
        assert!(texts[2].contains("satwebreceiver.json"));
        assert!(texts[2].contains("line 3, column 7"));
        assert!(texts[4].contains("network.port"));
        assert!(texts[4].contains("1 to 65535"));
    }
}
