// SPDX-License-Identifier: GPL-3.0-or-later

//! The database of the station (task 154, ADR-024): metadata, histories, statistics and indexes —
//! never the configuration — behind a backend-neutral store contract. SQLite is the default and the
//! only backend of this version; PostgreSQL (task 235) and MariaDB (task 236) implement the same
//! [`Backend`] and [`Session`] traits and pass the same conformance suite.
//!
//! Only this crate links a database driver, holds SQL or names an engine (besides the `database`
//! section of `swr-config`). Other crates call the repository operations of this module; every
//! consumer task adds its migration for every implemented backend and its repository here
//! (`docs/modules/swr-storage.md#database`).

pub mod backends;
pub mod contract;
mod error;
pub mod export;
pub mod migrations;
pub mod secret;
mod store;
pub mod value;

#[cfg(test)]
pub(crate) mod conformance;
#[cfg(test)]
mod tests;

pub use contract::{Backend, BackendKind, IntegrityReport, Purpose, Session};
pub use error::{DB_ERROR_CODES, DbError};
pub use export::{EXPORT_FORMAT, EXPORT_FORMAT_VERSION, ExportSummary};
pub use store::{
    CREDENTIAL_FILE, ConnectionState, DEFAULT_QUEUE_CAPACITY, DEFAULT_READ_CONNECTIONS, Database,
    DatabaseEvent, DatabaseInfo, DatabaseOptions, NewerStore, SnapshotForm, TEXT_INDEX_FILE,
    credential_file, database_files, newer_stores, text_index_file,
};
pub use value::{DbValue, Rows};
