// SPDX-License-Identifier: GPL-3.0-or-later

//! The backends of the store contract. SQLite only in this version.

pub mod sqlite;

pub use sqlite::SqliteBackend;
