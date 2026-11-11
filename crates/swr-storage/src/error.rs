// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Storage Manager.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &["storage.not_implemented"];

/// Errors of the Storage Manager.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The module does not exist yet in this version.
    #[error("the Storage Manager is not implemented")]
    NotImplemented,
}

impl StorageError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "storage.not_implemented",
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

impl From<StorageError> for swr_core::Error {
    fn from(error: StorageError) -> Self {
        swr_core::Error::new("storage", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = StorageError::NotImplemented.into();
        assert_eq!(core.code(), "storage.not_implemented");
        assert_eq!(core.class(), ErrorClass::NotImplemented);
        assert_eq!(core.module(), "storage");
        assert_eq!(core.causes(), ["the Storage Manager is not implemented"]);
        assert_eq!(
            core.message(),
            "This feature is not implemented in this version."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes = [StorageError::NotImplemented.code()];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("storage", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
    }
}
