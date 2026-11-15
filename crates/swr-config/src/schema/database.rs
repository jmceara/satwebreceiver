// SPDX-License-Identifier: GPL-3.0-or-later

//! `database` section (task 154, ADR-024): which database engine holds the metadata and the other
//! persisted records, and how to reach it. SQLite, the default, needs nothing; the server engines
//! need the connection options. There is no password option: the password lives in an owner-only
//! file of the data directory, written by the interface (ADR-024).

use std::path::{Path, PathBuf};

use serde::Serialize;

/// Default SQLite file, relative to the data directory.
pub const DEFAULT_SQLITE_FILE: &str = "metadata.sqlite";
/// Default database name on a server.
pub const DEFAULT_DATABASE_NAME: &str = "satwebreceiver";
/// Default time limit of one connection attempt, in seconds.
pub const DEFAULT_CONNECT_TIMEOUT_SECONDS: u64 = 10;
/// Shortest connection time limit, in seconds.
pub const MIN_CONNECT_TIMEOUT_SECONDS: u64 = 1;
/// Longest connection time limit, in seconds.
pub const MAX_CONNECT_TIMEOUT_SECONDS: u64 = 120;
/// Longest database name, in bytes: 63 (the shortest engine limit) minus the `_auth` suffix of the
/// credential database.
pub const MAX_DATABASE_NAME_BYTES: usize = 58;
/// Longest user name, in bytes.
pub const MAX_DATABASE_USER_BYTES: usize = 63;

/// The database engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DatabaseBackend {
    /// SQLite file in the data directory (the default).
    Sqlite,
    /// A PostgreSQL server.
    Postgresql,
    /// A MariaDB server.
    Mariadb,
}

impl DatabaseBackend {
    /// Every backend.
    pub const ALL: [Self; 3] = [Self::Sqlite, Self::Postgresql, Self::Mariadb];
    /// Names, in the order of [`Self::ALL`].
    pub const NAMES: [&'static str; 3] = ["sqlite", "postgresql", "mariadb"];

    /// Name in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Sqlite => "sqlite",
            Self::Postgresql => "postgresql",
            Self::Mariadb => "mariadb",
        }
    }

    /// The backend with this name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|backend| backend.name().eq_ignore_ascii_case(text))
    }

    /// Whether the engine is a server reached over the network.
    #[must_use]
    pub fn is_server(self) -> bool {
        !matches!(self, Self::Sqlite)
    }
}

/// How the connection to a server is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TlsMode {
    /// No TLS.
    Disable,
    /// TLS without checking the certificate.
    Require,
    /// TLS with the certificate checked against the CA, not the host name.
    VerifyCa,
    /// TLS with the certificate and the host name checked (the default).
    VerifyFull,
}

impl TlsMode {
    /// Every mode.
    pub const ALL: [Self; 4] = [
        Self::Disable,
        Self::Require,
        Self::VerifyCa,
        Self::VerifyFull,
    ];
    /// Names, in the order of [`Self::ALL`].
    pub const NAMES: [&'static str; 4] = ["disable", "require", "verifyCa", "verifyFull"];

    /// Name in the file.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Disable => "disable",
            Self::Require => "require",
            Self::VerifyCa => "verifyCa",
            Self::VerifyFull => "verifyFull",
        }
    }

    /// The mode with this name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(text))
    }
}

/// `database` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Database {
    /// The engine.
    pub backend: DatabaseBackend,
    /// SQLite file: absolute, or relative to the data directory.
    pub sqlite_file: PathBuf,
    /// Server host name or address.
    pub host: String,
    /// Server port; `0` is the engine's default.
    pub port: u16,
    /// Database name on the server.
    pub name: String,
    /// User on the server.
    pub user: String,
    /// TLS mode.
    pub tls_mode: TlsMode,
    /// CA certificates (PEM) for `verifyCa` and `verifyFull`; empty for the system's.
    pub ca_file: String,
    /// Time limit of one connection attempt, in seconds.
    pub connect_timeout_seconds: u64,
}

impl Default for Database {
    fn default() -> Self {
        Self {
            backend: DatabaseBackend::Sqlite,
            sqlite_file: PathBuf::from(DEFAULT_SQLITE_FILE),
            host: String::new(),
            port: 0,
            name: DEFAULT_DATABASE_NAME.to_owned(),
            user: String::new(),
            tls_mode: TlsMode::VerifyFull,
            ca_file: String::new(),
            connect_timeout_seconds: DEFAULT_CONNECT_TIMEOUT_SECONDS,
        }
    }
}

impl Database {
    /// The SQLite file, absolute when `data_dir` is.
    #[must_use]
    pub fn resolved_sqlite_file(&self, data_dir: &Path) -> PathBuf {
        data_dir.join(&self.sqlite_file)
    }
}

/// Whether `text` is a valid database or user name: ASCII letters, digits and `_`, starting with a
/// letter or `_`, at most `max` bytes. Such a name needs no quoting on any engine.
#[must_use]
pub fn is_database_identifier(text: &str, max: usize) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= max
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || *b == b'_')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_sqlite_in_the_data_directory_with_every_option_written() {
        let value = serde_json::to_value(Database::default()).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "backend": "sqlite",
                "sqliteFile": "metadata.sqlite",
                "host": "",
                "port": 0,
                "name": "satwebreceiver",
                "user": "",
                "tlsMode": "verifyFull",
                "caFile": "",
                "connectTimeoutSeconds": 10
            })
        );
        let data = Path::new("/srv/swr");
        assert_eq!(
            Database::default().resolved_sqlite_file(data),
            data.join("metadata.sqlite")
        );
    }

    #[test]
    fn names_round_trip_and_only_servers_are_servers() {
        for (backend, name) in DatabaseBackend::ALL.iter().zip(DatabaseBackend::NAMES) {
            assert_eq!(backend.name(), name);
            assert_eq!(DatabaseBackend::parse(&name.to_uppercase()), Some(*backend));
        }
        assert_eq!(DatabaseBackend::parse("mysql"), None);
        assert!(!DatabaseBackend::Sqlite.is_server());
        assert!(DatabaseBackend::Postgresql.is_server() && DatabaseBackend::Mariadb.is_server());
        for (mode, name) in TlsMode::ALL.iter().zip(TlsMode::NAMES) {
            assert_eq!(mode.name(), name);
            assert_eq!(TlsMode::parse(name), Some(*mode));
        }
    }

    #[test]
    fn identifiers_need_no_quoting() {
        assert!(is_database_identifier("satwebreceiver", 58));
        assert!(is_database_identifier("_swr_1", 58));
        for bad in ["", "1db", "a-b", "a b", "a;", "é"] {
            assert!(!is_database_identifier(bad, 58), "{bad}");
        }
        assert!(!is_database_identifier(&"a".repeat(59), 58));
    }
}
