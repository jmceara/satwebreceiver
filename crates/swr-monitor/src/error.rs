// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Monitoring.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "monitor.not_implemented",
    "monitor.unknown_measurement",
    "monitor.invalid_source",
];

/// Errors of the Monitoring.
#[derive(Debug, thiserror::Error)]
pub enum MonitorError {
    /// The feature does not exist yet in this version.
    #[error("the Monitoring feature is not implemented")]
    NotImplemented,
    /// No source provides a measurement with this name.
    #[error("no measurement has this name")]
    UnknownMeasurement,
    /// A source was refused at registration (bad or repeated name, no measurements, limit).
    #[error("the measurement source `{0}` was refused")]
    InvalidSource(&'static str),
}

impl MonitorError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "monitor.not_implemented",
            Self::UnknownMeasurement => "monitor.unknown_measurement",
            Self::InvalidSource(_) => "monitor.invalid_source",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotImplemented => ErrorClass::NotImplemented,
            Self::UnknownMeasurement => ErrorClass::NotFound,
            Self::InvalidSource(_) => ErrorClass::Internal,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::NotImplemented => "This feature is not implemented in this version.",
            Self::UnknownMeasurement => "No measurement has this name.",
            Self::InvalidSource(_) => "A measurement source could not be registered.",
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
    }

    #[test]
    fn unknown_measurement_is_not_found() {
        let core: swr_core::Error = MonitorError::UnknownMeasurement.into();
        assert_eq!(core.code(), "monitor.unknown_measurement");
        assert_eq!(core.class(), ErrorClass::NotFound);
    }

    #[test]
    fn every_code_is_listed_and_well_formed() {
        for error in [
            MonitorError::NotImplemented,
            MonitorError::UnknownMeasurement,
            MonitorError::InvalidSource("x"),
        ] {
            assert!(ERROR_CODES.contains(&error.code()));
            assert!(swr_core::is_valid_code("monitor", error.code()));
        }
    }
}
