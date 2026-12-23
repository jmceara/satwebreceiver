// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Storage Manager.

use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "storage.not_implemented",
    "storage.invalid_capacity",
    "storage.thread_unavailable",
    "storage.too_many_duplicates",
    "storage.insufficient_space",
    // State reasons of the product store (`ProductStore::state`).
    "storage.low_space",
    "storage.write_failing",
    "storage.reference_failing",
    // The database store (task 154): `crate::db::DB_ERROR_CODES`, in the same order.
    "storage.database_busy",
    "storage.database_unavailable",
    "storage.database_not_implemented",
    "storage.database_newer",
    "storage.database_corrupt",
    "storage.database_migration_failed",
    "storage.database_migration_altered",
    "storage.database_constraint",
    "storage.database_invalid_request",
    "storage.database_timeout",
    "storage.database_failed",
    "storage.database_io",
    "storage.database_password_missing",
    "storage.database_password_unsafe",
    "storage.database_export_invalid",
    "storage.database_not_empty",
    // The retention (task 171): requests refused (`retention::RetentionError`) and the state
    // reason of a failed run.
    "storage.retention_policy_unknown",
    "storage.retention_policy_disabled",
    "storage.retention_preview_outdated",
    "storage.retention_busy",
    "storage.retention_stopped",
    "storage.retention_invalid_request",
    "storage.retention_failed",
    // The backups (task 030): `backup::BackupError`.
    "storage.backup_not_found",
    "storage.backup_busy",
    "storage.backup_confirmation_required",
    "storage.backup_stopped",
    "storage.backup_invalid",
    "storage.backup_newer",
    "storage.backup_configuration_invalid",
    "storage.backup_database_invalid",
    "storage.backup_restore_failed",
    "storage.backup_rollback_failed",
    "storage.backup_io",
];

/// Errors of the Storage Manager.
#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    /// The module does not exist yet in this version.
    #[error("the Storage Manager is not implemented")]
    NotImplemented,
    /// A product store was asked for with a queue of no capacity.
    #[error("the product queue needs a capacity of at least one")]
    InvalidCapacity,
    /// The system refused the writer thread.
    #[error("the product writer thread cannot be created: {0}")]
    Thread(String),
    /// A product was refused for good (`docs/modules/swr-storage.md#product-store`).
    #[error("the product cannot be stored ({})", .0.code())]
    Rejected(crate::products::Rejection),
    /// A database operation failed (`docs/modules/swr-storage.md#database`).
    #[error(transparent)]
    Database(#[from] crate::db::DbError),
}

impl StorageError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "storage.not_implemented",
            Self::InvalidCapacity => "storage.invalid_capacity",
            Self::Thread(_) => "storage.thread_unavailable",
            Self::Rejected(rejection) => rejection.code(),
            Self::Database(error) => error.code(),
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotImplemented => ErrorClass::NotImplemented,
            Self::InvalidCapacity | Self::Rejected(_) => ErrorClass::InvalidInput,
            Self::Thread(_) => ErrorClass::Internal,
            Self::Database(error) => error.class(),
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::NotImplemented => "This feature is not implemented in this version.",
            Self::InvalidCapacity => "The product queue needs a capacity of at least one.",
            Self::Thread(_) => "The product writer could not be started.",
            Self::Rejected(_) => "The product cannot be stored under its name.",
            Self::Database(error) => error.safe_message(),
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
        use crate::backup::BackupError as B;
        use crate::products::Rejection;
        let codes = [
            StorageError::NotImplemented.code(),
            StorageError::InvalidCapacity.code(),
            StorageError::Thread(String::new()).code(),
            StorageError::Rejected(Rejection::TooManyDuplicates).code(),
            StorageError::Rejected(Rejection::InsufficientSpace).code(),
            crate::products::CODE_LOW_SPACE,
            crate::products::CODE_WRITE_FAILING,
            crate::products::CODE_REFERENCE_FAILING,
        ];
        for code in codes {
            assert!(ERROR_CODES.contains(&code));
            assert!(swr_core::is_valid_code("storage", code));
        }
        let database = codes.len() + crate::db::DB_ERROR_CODES.len();
        assert_eq!(
            &ERROR_CODES[codes.len()..database],
            crate::db::DB_ERROR_CODES
        );
        let retention = [
            crate::retention::RetentionError::UnknownPolicy.code(),
            crate::retention::RetentionError::PolicyDisabled.code(),
            crate::retention::RetentionError::PreviewOutdated.code(),
            crate::retention::RetentionError::Busy.code(),
            crate::retention::RetentionError::Stopped.code(),
            crate::retention::RetentionError::InvalidRequest.code(),
            crate::retention::RETENTION_FAILED,
        ];
        let backups = database + retention.len();
        assert_eq!(&ERROR_CODES[database..backups], retention);
        let backup = [
            B::NotFound.code(),
            B::Busy.code(),
            B::ConfirmationRequired.code(),
            B::Stopped.code(),
            B::Invalid(String::new()).code(),
            B::Newer(String::new()).code(),
            B::ConfigurationInvalid(String::new()).code(),
            B::DatabaseInvalid(String::new()).code(),
            B::RestoreFailed(String::new()).code(),
            B::RollbackFailed(String::new()).code(),
            B::Io(String::new()).code(),
        ];
        assert_eq!(&ERROR_CODES[backups..], backup);
        assert_eq!(
            StorageError::from(crate::db::DbError::Busy).code(),
            "storage.database_busy"
        );
    }
}
