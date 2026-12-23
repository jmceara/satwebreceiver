// SPDX-License-Identifier: GPL-3.0-or-later

//! The secrets the application must use in clear (task 318, ADR-015): passwords and tokens of the
//! alert delivery channels, kept in the credential store beside the users. The callers are
//! dedicated or blocking threads, never a worker of the runtime. A value is only handed out by
//! [`SecretStore::get`], redacted in debug output, and no error carries it.

use std::time::SystemTime;

use swr_core::Sensitive;
use swr_storage::db::Database;
use swr_storage::secrets;

use crate::error::AuthError;

/// The secrets of the credential store, by the fixed names the application gives them.
#[derive(Clone)]
pub struct SecretStore {
    database: Database,
}

impl std::fmt::Debug for SecretStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretStore")
    }
}

impl SecretStore {
    /// The secrets of `database`, the credential store.
    #[must_use]
    pub fn new(database: Database) -> Self {
        Self { database }
    }

    /// Stores a secret in place of the previous one.
    ///
    /// # Errors
    ///
    /// [`AuthError::Unavailable`] or [`AuthError::Busy`] when the store cannot be used now,
    /// [`AuthError::Failed`] otherwise.
    pub fn set(&self, name: &str, value: Sensitive<String>) -> Result<(), AuthError> {
        Ok(secrets::set_blocking(
            &self.database,
            name,
            value,
            SystemTime::now(),
        )?)
    }

    /// The secret; `None` when none is stored.
    ///
    /// # Errors
    ///
    /// As [`SecretStore::set`].
    pub fn get(&self, name: &str) -> Result<Option<Sensitive<String>>, AuthError> {
        Ok(secrets::get_blocking(&self.database, name)?)
    }

    /// Whether a secret is stored.
    ///
    /// # Errors
    ///
    /// As [`SecretStore::set`].
    pub fn is_set(&self, name: &str) -> Result<bool, AuthError> {
        Ok(secrets::is_set_blocking(&self.database, name)?)
    }

    /// Removes the secret. Returns whether there was one.
    ///
    /// # Errors
    ///
    /// As [`SecretStore::set`].
    pub fn remove(&self, name: &str) -> Result<bool, AuthError> {
        Ok(secrets::remove_blocking(&self.database, name)?)
    }
}
