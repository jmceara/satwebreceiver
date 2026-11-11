// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the SDR-HAL.
//!
//! Registry errors only. The error kinds of device operations are defined by task 036.

use std::fmt;

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "sdr.unknown_driver",
    "sdr.driver_not_compiled",
    "sdr.driver_not_implemented",
];

/// Errors of the SDR-HAL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SdrHalError {
    /// No known driver has the requested identifier.
    UnknownDriver,
    /// The driver is known but its build feature was not enabled for this binary.
    DriverNotCompiled,
    /// The driver is compiled in but does not provide an entry point yet.
    DriverNotImplemented,
}

impl SdrHalError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownDriver => "sdr.unknown_driver",
            Self::DriverNotCompiled => "sdr.driver_not_compiled",
            Self::DriverNotImplemented => "sdr.driver_not_implemented",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::UnknownDriver => ErrorClass::NotFound,
            Self::DriverNotCompiled => ErrorClass::Unsupported,
            Self::DriverNotImplemented => ErrorClass::NotImplemented,
        }
    }

    fn safe_message(self) -> &'static str {
        match self {
            Self::UnknownDriver => "The SDR driver does not exist.",
            Self::DriverNotCompiled => "This build does not include the SDR driver.",
            Self::DriverNotImplemented => "The SDR driver is not implemented in this version.",
        }
    }
}

impl fmt::Display for SdrHalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.safe_message())
    }
}

impl std::error::Error for SdrHalError {}

impl From<SdrHalError> for swr_core::Error {
    fn from(error: SdrHalError) -> Self {
        swr_core::Error::new("sdr", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [SdrHalError; 3] = [
        SdrHalError::UnknownDriver,
        SdrHalError::DriverNotCompiled,
        SdrHalError::DriverNotImplemented,
    ];

    #[test]
    fn conversion_preserves_code_class_and_message() {
        let core: swr_core::Error = SdrHalError::DriverNotCompiled.into();
        assert_eq!(core.code(), "sdr.driver_not_compiled");
        assert_eq!(core.class(), ErrorClass::Unsupported);
        assert_eq!(core.module(), "sdr");
        assert_eq!(
            core.message(),
            "This build does not include the SDR driver."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes: Vec<_> = ALL.iter().map(SdrHalError::code).collect();
        assert_eq!(codes, ERROR_CODES);
        for code in ERROR_CODES {
            assert!(swr_core::is_valid_code("sdr", code), "{code}");
        }
    }
}
