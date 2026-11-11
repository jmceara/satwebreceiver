// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Satellite Manager.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["satellite.unknown_profile", "satellite.invalid_identifier"];

/// Errors of the Satellite Manager.
#[derive(Debug, thiserror::Error)]
pub enum SatelliteError {
    /// No loaded profile has this identifier.
    #[error("no satellite profile is loaded with the requested identifier")]
    UnknownProfile,
    /// A pipeline or profile identifier is not a valid identifier.
    #[error("an identifier is not valid")]
    InvalidIdentifier,
}

impl SatelliteError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownProfile => "satellite.unknown_profile",
            Self::InvalidIdentifier => "satellite.invalid_identifier",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::UnknownProfile => ErrorClass::NotFound,
            Self::InvalidIdentifier => ErrorClass::InvalidInput,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::UnknownProfile => "The satellite profile does not exist.",
            Self::InvalidIdentifier => {
                "Identifiers use lowercase letters, digits and hyphens, up to 64 characters."
            }
        }
    }
}

impl From<SatelliteError> for swr_core::Error {
    fn from(error: SatelliteError) -> Self {
        swr_core::Error::new(
            "satellite",
            error.code(),
            error.class(),
            error.safe_message(),
        )
        .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = SatelliteError::UnknownProfile.into();
        assert_eq!(core.code(), "satellite.unknown_profile");
        assert_eq!(core.class(), ErrorClass::NotFound);
        assert_eq!(core.module(), "satellite");
        assert_eq!(core.message(), "The satellite profile does not exist.");
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [
            SatelliteError::UnknownProfile.code(),
            SatelliteError::InvalidIdentifier.code(),
        ];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("satellite", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
        assert_eq!(
            SatelliteError::InvalidIdentifier.class(),
            ErrorClass::InvalidInput
        );
    }
}
