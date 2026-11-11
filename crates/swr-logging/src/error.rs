// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Logging module.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["logging.already_initialized", "logging.writer_start_failed"];

/// Errors of the Logging module.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    /// A global subscriber is already installed.
    #[error("logging is already initialized")]
    AlreadyInitialized,
    /// The writer thread could not be started.
    #[error("cannot start the log writer thread")]
    WriterStart(#[source] std::io::Error),
}

impl LoggingError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::AlreadyInitialized => "logging.already_initialized",
            Self::WriterStart(_) => "logging.writer_start_failed",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::AlreadyInitialized => ErrorClass::Conflict,
            Self::WriterStart(_) => ErrorClass::Internal,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::AlreadyInitialized => "Logging is already initialized.",
            Self::WriterStart(_) => "The log writer could not be started.",
        }
    }
}

impl From<LoggingError> for swr_core::Error {
    fn from(error: LoggingError) -> Self {
        swr_core::Error::new("logging", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = LoggingError::AlreadyInitialized.into();
        assert_eq!(core.code(), "logging.already_initialized");
        assert_eq!(core.class(), ErrorClass::Conflict);
        assert_eq!(core.module(), "logging");
        assert_eq!(core.causes(), ["logging is already initialized"]);
        assert_eq!(core.message(), "Logging is already initialized.");

        let core: swr_core::Error =
            LoggingError::WriterStart(std::io::Error::other("no threads")).into();
        assert_eq!(core.class(), ErrorClass::Internal);
        assert_eq!(core.causes()[0], "cannot start the log writer thread");
        assert_eq!(core.causes()[1], "no threads");
        assert!(!core.message().contains("no threads"));
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [
            LoggingError::AlreadyInitialized.code(),
            LoggingError::WriterStart(std::io::Error::other("x")).code(),
        ];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("logging", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
