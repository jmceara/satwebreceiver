// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Authentication and Authorization.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["auth.not_implemented"];

/// Errors of the Authentication and Authorization.
#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    /// The module does not exist yet in this version.
    #[error("the Authentication and Authorization is not implemented")]
    NotImplemented,
}

impl AuthError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "auth.not_implemented",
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

impl From<AuthError> for swr_core::Error {
    fn from(error: AuthError) -> Self {
        swr_core::Error::new("auth", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = AuthError::NotImplemented.into();
        assert_eq!(core.code(), "auth.not_implemented");
        assert_eq!(core.class(), ErrorClass::NotImplemented);
        assert_eq!(core.module(), "auth");
        assert_eq!(
            core.causes(),
            ["the Authentication and Authorization is not implemented"]
        );
        assert_eq!(
            core.message(),
            "This feature is not implemented in this version."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [AuthError::NotImplemented.code()];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("auth", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
