// SPDX-License-Identifier: GPL-3.0-or-later

//! Errors of the database store. Every text is safe to log and to return: it never holds a path of
//! a server, a connection string, a password, SQL text or a value of a row.

use swr_core::ErrorClass;

/// Error codes of the database store, part of [`crate::ERROR_CODES`].
pub const DB_ERROR_CODES: &[&str] = &[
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
];

/// Why a database operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DbError {
    /// The request queue is full; nothing was done. Try again later.
    #[error("the database is busy")]
    Busy,
    /// The store is not open, is closed, or its server cannot be reached.
    #[error("the database is not available")]
    Unavailable,
    /// The engine is not implemented in this version.
    #[error("the database engine is not implemented in this version")]
    NotImplemented,
    /// The database was written by a newer version of the application.
    #[error(
        "the database schema version {found} is newer than {supported}, the newest this version knows"
    )]
    Newer {
        /// Version found.
        found: u32,
        /// Newest version this application knows.
        supported: u32,
    },
    /// The database is damaged.
    #[error("the database is damaged")]
    Corrupt,
    /// A migration could not be applied; the previous version is intact.
    #[error("migration {number} could not be applied")]
    MigrationFailed {
        /// The migration that failed.
        number: u32,
    },
    /// An applied migration differs from the one this version carries (it was edited).
    #[error("applied migration {number} differs from the one this version carries")]
    MigrationAltered {
        /// The migration that differs.
        number: u32,
    },
    /// A uniqueness, key or check rule refused the change.
    #[error("the change breaks a rule of the database")]
    Constraint,
    /// The request is malformed (an identifier, a value the portable model refuses).
    #[error("the database request is not valid: {0}")]
    InvalidRequest(&'static str),
    /// The statement ran past its deadline and was cancelled (a query with a time limit).
    #[error("the database operation took too long and was cancelled")]
    Timeout,
    /// The engine reported another failure.
    #[error("the database operation failed")]
    Failed,
    /// A file of the store could not be read or written; the text is the system's error kind.
    #[error("a database file cannot be used ({0})")]
    Io(String),
    /// A server backend has no password stored.
    #[error("no database password is stored")]
    PasswordMissing,
    /// The password file can be read by others than its owner.
    #[error("the database password file is readable by others")]
    PasswordUnsafe,
    /// An export file is not a valid export, or does not match the store.
    #[error("the export is not valid: {0}")]
    ExportInvalid(&'static str),
    /// An import needs an empty store.
    #[error("the store already holds records")]
    NotEmpty,
}

impl DbError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Busy => "storage.database_busy",
            Self::Unavailable => "storage.database_unavailable",
            Self::NotImplemented => "storage.database_not_implemented",
            Self::Newer { .. } => "storage.database_newer",
            Self::Corrupt => "storage.database_corrupt",
            Self::MigrationFailed { .. } => "storage.database_migration_failed",
            Self::MigrationAltered { .. } => "storage.database_migration_altered",
            Self::Constraint => "storage.database_constraint",
            Self::InvalidRequest(_) => "storage.database_invalid_request",
            Self::Timeout => "storage.database_timeout",
            Self::Failed => "storage.database_failed",
            Self::Io(_) => "storage.database_io",
            Self::PasswordMissing => "storage.database_password_missing",
            Self::PasswordUnsafe => "storage.database_password_unsafe",
            Self::ExportInvalid(_) => "storage.database_export_invalid",
            Self::NotEmpty => "storage.database_not_empty",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::Busy | Self::Unavailable | Self::Timeout => ErrorClass::TemporarilyUnavailable,
            Self::NotImplemented => ErrorClass::NotImplemented,
            Self::Newer { .. } | Self::Constraint | Self::NotEmpty => ErrorClass::Conflict,
            Self::InvalidRequest(_) | Self::ExportInvalid(_) => ErrorClass::InvalidInput,
            Self::Corrupt
            | Self::MigrationFailed { .. }
            | Self::MigrationAltered { .. }
            | Self::Failed
            | Self::Io(_)
            | Self::PasswordMissing
            | Self::PasswordUnsafe => ErrorClass::Internal,
        }
    }

    /// The message for an operator, without any detail of the cause.
    #[must_use]
    pub fn safe_message(&self) -> &'static str {
        match self {
            Self::Busy => "The database is busy. Try again later.",
            Self::Unavailable => "The database is not available.",
            Self::NotImplemented => "This database engine is not available in this version.",
            Self::Newer { .. } => "The database was written by a newer version of the application.",
            Self::Corrupt => "The database is damaged.",
            Self::MigrationFailed { .. } => "The database could not be upgraded.",
            Self::MigrationAltered { .. } => "The database schema differs from this version's.",
            Self::Constraint => "The change breaks a rule of the database.",
            Self::InvalidRequest(_) => "The database request is not valid.",
            Self::Timeout => "The database operation took too long and was cancelled.",
            Self::Failed => "The database operation failed.",
            Self::Io(_) => "A database file cannot be used.",
            Self::PasswordMissing => "No database password is stored.",
            Self::PasswordUnsafe => "The database password file is readable by others.",
            Self::ExportInvalid(_) => "The export file is not valid for this store.",
            Self::NotEmpty => "The store already holds records.",
        }
    }
}

impl From<std::io::Error> for DbError {
    fn from(error: std::io::Error) -> Self {
        // The kind only: an I/O error text may carry a path.
        Self::Io(format!("{:?}", error.kind()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_code_is_listed_valid_and_has_a_safe_message() {
        let all = [
            DbError::Busy,
            DbError::Unavailable,
            DbError::NotImplemented,
            DbError::Newer {
                found: 2,
                supported: 1,
            },
            DbError::Corrupt,
            DbError::MigrationFailed { number: 1 },
            DbError::MigrationAltered { number: 1 },
            DbError::Constraint,
            DbError::InvalidRequest("x"),
            DbError::Timeout,
            DbError::Failed,
            DbError::Io("NotFound".into()),
            DbError::PasswordMissing,
            DbError::PasswordUnsafe,
            DbError::ExportInvalid("x"),
            DbError::NotEmpty,
        ];
        assert_eq!(all.len(), DB_ERROR_CODES.len());
        for error in &all {
            assert!(DB_ERROR_CODES.contains(&error.code()));
            assert!(swr_core::is_valid_code("storage", error.code()));
            assert_ne!(error.safe_message(), "");
        }
    }

    #[test]
    fn an_io_error_keeps_only_its_kind() {
        let error = DbError::from(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "/srv/secret/path",
        ));
        assert_eq!(error, DbError::Io("PermissionDenied".into()));
        assert!(!error.to_string().contains("secret"));
    }
}
