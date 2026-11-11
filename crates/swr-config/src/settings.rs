// SPDX-License-Identifier: GPL-3.0-or-later

//! Typed settings of the General and Network sections, their defaults and the origin tracking.

use std::net::{IpAddr, Ipv4Addr};
use std::path::PathBuf;

use swr_core::Cidr;

/// Default data directory, relative to the working directory.
pub const DEFAULT_DATA_DIR: &str = "data";
/// Default configuration file name, inside the data directory.
pub const DEFAULT_CONFIG_FILE: &str = "satwebreceiver.json";
/// Default listening port.
pub const DEFAULT_PORT: u16 = 8787;

/// Minimum log level, by its operator-facing name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// Errors only.
    Error,
    /// Warnings and errors.
    Warning,
    /// Normal operation messages and above.
    Information,
    /// Diagnostic messages and above.
    Debug,
    /// Everything.
    Trace,
}

impl LogLevel {
    /// Every level, least verbose first.
    pub const ALL: [Self; 5] = [
        Self::Error,
        Self::Warning,
        Self::Information,
        Self::Debug,
        Self::Trace,
    ];

    /// Canonical name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Information => "information",
            Self::Debug => "debug",
            Self::Trace => "trace",
        }
    }

    /// Level with the given name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|level| level.name().eq_ignore_ascii_case(text))
    }
}

/// General section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct General {
    /// Data directory. May be relative: the caller makes it absolute.
    pub data_dir: PathBuf,
    /// Minimum log level.
    pub log_level: LogLevel,
}

/// Network section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Network {
    /// Listening address (an IP address, not a host name).
    pub listen_address: IpAddr,
    /// Listening port, 1 to 65535.
    pub port: u16,
    /// Allows listening on an address that is not a loopback address while authentication does
    /// not exist (`docs/security/network-security.md`, control NET-8).
    pub allow_unauthenticated_remote: bool,
    /// Networks whose clients are served while `allow_unauthenticated_remote` is on.
    pub allowed_client_networks: Vec<Cidr>,
    /// Host names, besides the loopback names, accepted in the `Host` header.
    pub allowed_hosts: Vec<String>,
}

/// The settings read by this version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// General section.
    pub general: General,
    /// Network section.
    pub network: Network,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            general: General {
                data_dir: PathBuf::from(DEFAULT_DATA_DIR),
                log_level: LogLevel::Information,
            },
            network: Network {
                listen_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
                port: DEFAULT_PORT,
                allow_unauthenticated_remote: false,
                allowed_client_networks: swr_core::default_client_networks(),
                allowed_hosts: Vec::new(),
            },
        }
    }
}

/// Where a value came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Built-in default.
    Default,
    /// `satwebreceiver.json`.
    File,
    /// `SATWEBRECEIVER_*` environment variable.
    Environment,
    /// Command-line argument.
    CommandLine,
}

impl Origin {
    /// Name used in the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::File => "file",
            Self::Environment => "environment",
            Self::CommandLine => "command line",
        }
    }
}

/// Severity of a [`Note`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    /// Worth recording, nothing to fix.
    Info,
    /// Something the operator may want to fix; startup continues.
    Warning,
}

/// A message produced while loading, logged by the caller once logging exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// Severity.
    pub severity: Severity,
    /// English text.
    pub message: String,
}

/// Result of loading: the effective settings, where each value came from, and the notes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    /// Effective settings.
    pub settings: Settings,
    /// Origin of each setting, in a fixed order, keyed `section.key`.
    pub origins: Vec<(&'static str, Origin)>,
    /// Notes for the log.
    pub notes: Vec<Note>,
}

impl Loaded {
    /// Origin of the setting with the given key.
    #[must_use]
    pub fn origin(&self, key: &str) -> Option<Origin> {
        self.origins
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, o)| *o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_listen_on_loopback() {
        let settings = Settings::default();
        assert_eq!(settings.network.listen_address.to_string(), "127.0.0.1");
        assert!(settings.network.listen_address.is_loopback());
        assert_eq!(settings.network.port, 8787);
        assert!(!settings.network.allow_unauthenticated_remote);
        assert_eq!(settings.network.allowed_hosts.len(), 0);
        assert_eq!(settings.network.allowed_client_networks.len(), 8);
        assert_eq!(settings.general.log_level, LogLevel::Information);
    }

    #[test]
    fn level_names_parse_case_insensitively() {
        for level in LogLevel::ALL {
            assert_eq!(LogLevel::parse(level.name()), Some(level));
            assert_eq!(LogLevel::parse(&level.name().to_uppercase()), Some(level));
        }
        assert_eq!(LogLevel::parse("info"), None);
    }
}
