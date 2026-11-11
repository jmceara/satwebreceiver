// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules that need more than one field or the resolved value of a field: the data directory
//! location, remote listening versus authentication, and the reusable building blocks
//! ([`rules`]) for thresholds, unique identifiers and references that sections with such
//! options use from their registered validators.

use std::path::Path;

use super::ValidationContext;
use super::errors::{ValidationIssue, ValidationReport, code};
use crate::schema::{DEFAULT_DATA_DIR, Settings};

/// Applies the cross-field rules to a document whose fields are individually valid.
pub(crate) fn check(
    settings: &Settings,
    context: &ValidationContext,
    report: &mut ValidationReport,
) {
    check_data_dir(&settings.general.data_dir, context, report);
    check_remote_access(settings, report);
}

/// The data directory is absolute (the built-in relative default is resolved by the
/// application against the working directory), is not the file system root and is not the
/// directory that holds the executable.
fn check_data_dir(path: &Path, context: &ValidationContext, report: &mut ValidationReport) {
    const KEY: &str = "general.dataDir";
    if !path.is_absolute() && path != Path::new(DEFAULT_DATA_DIR) {
        report.push(ValidationIssue::error(KEY, code::PATH_NOT_ABSOLUTE));
    } else if path.has_root() && path.parent().is_none() {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN).with("reason", "file_system_root"),
        );
    } else if context.executable_dir.as_deref() == Some(path) {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN)
                .with("reason", "executable_directory"),
        );
    }
}

/// A listening address that is not a loopback address exposes the interface to the network. While
/// authentication does not exist (task 116) that needs the explicit opt-in of ADR-016
/// (`network.allowUnauthenticatedRemote`); the networks allowed to connect are then the list
/// `network.allowedClientNetworks`.
fn check_remote_access(settings: &Settings, report: &mut ValidationReport) {
    let network = &settings.network;
    if network.listen_address.is_loopback() {
        return;
    }
    if !network.allow_unauthenticated_remote {
        report.push(
            ValidationIssue::error("network.listenAddress", code::REMOTE_REQUIRES_OPT_IN)
                .with("address", network.listen_address.to_string())
                .with("requires", "network.allowUnauthenticatedRemote"),
        );
    } else if network.allowed_client_networks.is_empty() {
        report.push(ValidationIssue::warning(
            "network.allowedClientNetworks",
            code::NO_CLIENT_NETWORKS,
        ));
    }
}

/// Building blocks for the cross-field rules of sections that have the kind of option involved.
/// Registered validators ([`super::SectionValidator`]) call them with the paths of their fields.
pub mod rules {
    use super::{ValidationIssue, ValidationReport, code};

    /// Which way a value gets worse.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Direction {
        /// The higher the value, the worse (temperature, CPU load).
        HigherIsWorse,
        /// The lower the value, the worse (free space).
        LowerIsWorse,
    }

    /// The warning threshold must be reached before the critical one: strictly below it when a
    /// higher value is worse, strictly above it when a lower value is worse. The error is
    /// reported at the critical field.
    pub fn thresholds_ordered(
        report: &mut ValidationReport,
        warning_path: &str,
        warning: f64,
        critical_path: &str,
        critical: f64,
        direction: Direction,
    ) {
        let ordered = match direction {
            Direction::HigherIsWorse => warning < critical,
            Direction::LowerIsWorse => warning > critical,
        };
        if !ordered {
            report.push(
                ValidationIssue::error(critical_path, code::THRESHOLD_ORDER)
                    .with("warningPath", warning_path)
                    .with(
                        "direction",
                        match direction {
                            Direction::HigherIsWorse => "higher_is_worse",
                            Direction::LowerIsWorse => "lower_is_worse",
                        },
                    ),
            );
        }
    }

    /// Identifiers inside a list are unique. Each repeated identifier is an error at its
    /// position, `list_path[index]`, naming the index of its first use.
    pub fn unique_identifiers<'a>(
        report: &mut ValidationReport,
        list_path: &str,
        identifiers: impl IntoIterator<Item = &'a str>,
    ) {
        let mut seen: Vec<&str> = Vec::new();
        for (index, identifier) in identifiers.into_iter().enumerate() {
            if let Some(first) = seen.iter().position(|s| *s == identifier) {
                report.push(
                    ValidationIssue::error(format!("{list_path}[{index}]"), code::DUPLICATE_ENTRY)
                        .with("firstIndex", first),
                );
            } else {
                seen.push(identifier);
            }
        }
    }

    /// A reference points to an entry of the same document.
    pub fn reference_exists<'a>(
        report: &mut ValidationReport,
        path: &str,
        reference: &str,
        existing: impl IntoIterator<Item = &'a str>,
    ) {
        if !existing.into_iter().any(|id| id == reference) {
            report.push(ValidationIssue::error(path, code::UNKNOWN_REFERENCE));
        }
    }
}
