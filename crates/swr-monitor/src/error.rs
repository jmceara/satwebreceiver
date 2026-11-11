// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Monitoring.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["monitor.not_implemented"];

/// Errors of the Monitoring.
#[derive(Debug, thiserror::Error)]
pub enum MonitorError {
    /// The module does not exist yet in this version.
    #[error("the Monitoring is not implemented")]
    NotImplemented,
}

impl MonitorError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "monitor.not_implemented",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotImplemented => ErrorClass::NotImplemented,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::NotImplemented => "This feature is not implemented in this version.",
        }
    }
}

impl From<MonitorError> for swr_core::Error {
    fn from(error: MonitorError) -> Self {
        swr_core::Error::new("monitor", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = MonitorError::NotImplemented.into();
        assert_eq!(core.code(), "monitor.not_implemented");
        assert_eq!(core.class(), ErrorClass::NotImplemented);
        assert_eq!(core.module(), "monitor");
        assert_eq!(core.causes(), ["the Monitoring is not implemented"]);
        assert_eq!(
            core.message(),
            "This feature is not implemented in this version."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [MonitorError::NotImplemented.code()];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("monitor", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
