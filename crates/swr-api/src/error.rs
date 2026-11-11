// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Web API.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["api.not_implemented"];

/// Errors of the Web API.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The module does not exist yet in this version.
    #[error("the Web API is not implemented")]
    NotImplemented,
}

impl ApiError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "api.not_implemented",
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

impl From<ApiError> for swr_core::Error {
    fn from(error: ApiError) -> Self {
        swr_core::Error::new("api", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = ApiError::NotImplemented.into();
        assert_eq!(core.code(), "api.not_implemented");
        assert_eq!(core.class(), ErrorClass::NotImplemented);
        assert_eq!(core.module(), "api");
        assert_eq!(core.causes(), ["the Web API is not implemented"]);
        assert_eq!(
            core.message(),
            "This feature is not implemented in this version."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [ApiError::NotImplemented.code()];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("api", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
