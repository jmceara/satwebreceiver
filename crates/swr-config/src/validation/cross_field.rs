// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules that need more than one field or the resolved value of a field: the data and products
//! directory locations, the database, the images options, and the reusable building blocks
//! ([`rules`]) for thresholds, unique identifiers and references that sections with such
//! options use from their registered validators.

use std::path::Path;

use super::ValidationContext;
use super::errors::{ValidationIssue, ValidationReport, code};
use crate::loader::valid_host;
use crate::schema::{
    DEFAULT_DATA_DIR, Database, HttpsMode, MAX_DATABASE_NAME_BYTES, MAX_DATABASE_USER_BYTES,
    MAX_RATE_LIMIT_HEAVY_PER_MINUTE, MAX_RATE_LIMIT_READ_PER_MINUTE,
    MAX_RATE_LIMIT_WRITE_PER_MINUTE, MIN_RATE_LIMIT_HEAVY_PER_MINUTE,
    MIN_RATE_LIMIT_READ_PER_MINUTE, MIN_RATE_LIMIT_WRITE_PER_MINUTE, Network, Security, Settings,
    TILE_SIZES, is_database_identifier,
};

/// Applies the cross-field rules to a document whose fields are individually valid.
pub(crate) fn check(
    settings: &Settings,
    context: &ValidationContext,
    report: &mut ValidationReport,
) {
    check_data_dir(&settings.general.data_dir, context, report);
    check_products_dir(&settings.storage.products_dir, context, report);
    check_database(&settings.database, report);
    check_network(&settings.network, report);
    check_rate_limits(&settings.security, &settings.network, report);
    check_tile_size(settings.images.tile_size, report);
    check_ffmpeg_path(&settings.images.animation_ffmpeg_path, report);
    super::retention::check_contradictions(&settings.storage.retention_policies, report);
}

/// The request rate limits (task 121): a rate other than `0` (the profile's) is not below the
/// floor that keeps the interface usable, and the limiter is off only while the server listens on a
/// loopback address (`docs/security/rate-limiting.md#configuration`).
fn check_rate_limits(security: &Security, network: &Network, report: &mut ValidationReport) {
    for (key, value, minimum, maximum) in [
        (
            "security.rateLimitReadPerMinute",
            security.rate_limit_read_per_minute,
            MIN_RATE_LIMIT_READ_PER_MINUTE,
            MAX_RATE_LIMIT_READ_PER_MINUTE,
        ),
        (
            "security.rateLimitWritePerMinute",
            security.rate_limit_write_per_minute,
            MIN_RATE_LIMIT_WRITE_PER_MINUTE,
            MAX_RATE_LIMIT_WRITE_PER_MINUTE,
        ),
        (
            "security.rateLimitHeavyPerMinute",
            security.rate_limit_heavy_per_minute,
            MIN_RATE_LIMIT_HEAVY_PER_MINUTE,
            MAX_RATE_LIMIT_HEAVY_PER_MINUTE,
        ),
    ] {
        if value != 0 && value < minimum {
            report.push(
                ValidationIssue::error(key, code::OUT_OF_RANGE)
                    .with("minimum", minimum)
                    .with("maximum", maximum),
            );
        }
    }
    if !security.rate_limit_enabled && !network.listen_address.is_loopback() {
        report.push(
            ValidationIssue::error("security.rateLimitEnabled", code::NOT_ALLOWED_VALUE)
                .with("reason", "requires_loopback_listen_address"),
        );
    }
}

/// The `network` options that depend on one another (task 124): the certificate files of the
/// `files` mode are absolute paths, the redirect listener needs HTTPS and a port of its own, and
/// no trusted proxy entry covers every address (it would make every client a proxy).
fn check_network(network: &Network, report: &mut ValidationReport) {
    if network.https == HttpsMode::Files {
        for (key, value) in [
            ("network.certificateFile", &network.certificate_file),
            ("network.privateKeyFile", &network.private_key_file),
        ] {
            let text = value.trim();
            if text.is_empty() {
                report.push(
                    ValidationIssue::error(key, code::REQUIRED).with("requires", "https=files"),
                );
            } else if !Path::new(text).is_absolute() {
                report.push(ValidationIssue::error(key, code::PATH_NOT_ABSOLUTE));
            } else if text.split(['/', '\\']).any(|part| part == "..") {
                report.push(ValidationIssue::error(key, code::PATH_TRAVERSAL));
            }
        }
    }
    if network.http_redirect_port != 0 {
        let reason = if network.https == HttpsMode::Off {
            Some("requires_https")
        } else if network.http_redirect_port == network.port {
            Some("same_as_port")
        } else {
            None
        };
        if let Some(reason) = reason {
            report.push(
                ValidationIssue::error("network.httpRedirectPort", code::NOT_ALLOWED_VALUE)
                    .with("reason", reason),
            );
        }
    }
    for (index, entry) in network.trusted_proxies.iter().enumerate() {
        if entry
            .parse::<swr_core::Cidr>()
            .is_ok_and(|cidr| cidr.prefix() == 0)
        {
            report.push(
                ValidationIssue::error(
                    format!("network.trustedProxies[{index}]"),
                    code::NOT_ALLOWED_VALUE,
                )
                .with("reason", "trusts_every_address"),
            );
        }
    }
}

/// The program of the MP4 export (task 222) is named by an absolute path, so what runs never
/// depends on the search path or on the directory the station was started from. Empty means none;
/// whether the file exists and works is told by the probe of the export, not by the validation.
fn check_ffmpeg_path(path: &str, report: &mut ValidationReport) {
    let text = path.trim();
    if text.is_empty() {
        return;
    }
    let absolute = std::path::Path::new(text).is_absolute();
    let traversal = text.split(['/', '\\']).any(|part| part == "..");
    if !absolute || traversal {
        report.push(
            ValidationIssue::error("images.animationFfmpegPath", code::PATH_FORBIDDEN).with(
                "reason",
                if traversal {
                    "traversal"
                } else {
                    "not_absolute"
                },
            ),
        );
    }
}

/// The tile size is one of the accepted sizes (the field rule only bounds it).
fn check_tile_size(tile_size: u32, report: &mut ValidationReport) {
    if !TILE_SIZES.contains(&tile_size) {
        report.push(
            ValidationIssue::error("images.tileSize", code::NOT_ALLOWED_VALUE)
                .with("allowed", TILE_SIZES.as_slice()),
        );
    }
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

/// System directories no product may be written to (compared on the normalized text of an
/// absolute path, in lower case, with `/` as the separator and without a drive letter).
const SYSTEM_DIRECTORIES: &[&str] = &[
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/lib",
    "/lib32",
    "/lib64",
    "/proc",
    "/sbin",
    "/sys",
    "/usr",
    "/windows",
    "/program files",
    "/program files (x86)",
];

/// Whether `path` is, or is inside, a system directory.
fn is_system_directory(path: &Path) -> bool {
    let text = path.to_string_lossy().replace('\\', "/").to_lowercase();
    let mut rest = text.as_str();
    let bytes = rest.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        rest = &rest[2..];
    }
    SYSTEM_DIRECTORIES.iter().any(|dir| {
        rest.strip_prefix(dir)
            .is_some_and(|tail| tail.is_empty() || tail.starts_with('/'))
    })
}

/// The `database` section (task 154, ADR-024): a server backend is refused while it does not exist
/// in this version (tasks 235 and 236 lift it); it needs a host, a database name and a user, all
/// valid; the SQLite file is not the credential database; a CA file has the shape of a path.
fn check_database(database: &Database, report: &mut ValidationReport) {
    if database.backend.is_server() {
        report.push(ValidationIssue::error(
            "database.backend",
            code::NOT_IMPLEMENTED,
        ));
        let required = |key: &'static str, value: &str, report: &mut ValidationReport| {
            if value.is_empty() {
                report.push(
                    ValidationIssue::error(key, code::REQUIRED).with("when", "server_backend"),
                );
                false
            } else {
                true
            }
        };
        if required("database.host", &database.host, report) && !valid_host(&database.host) {
            report.push(
                ValidationIssue::error("database.host", code::INVALID_FORMAT)
                    .with("format", "host_name"),
            );
        }
        for (key, value, max) in [
            ("database.name", &database.name, MAX_DATABASE_NAME_BYTES),
            ("database.user", &database.user, MAX_DATABASE_USER_BYTES),
        ] {
            if required(key, value, report) && !is_database_identifier(value, max) {
                report.push(
                    ValidationIssue::error(key, code::INVALID_FORMAT).with("format", "identifier"),
                );
            }
        }
    }
    let file = database.sqlite_file.as_os_str();
    if file.eq_ignore_ascii_case(AUTH_DATABASE_FILE)
        || database
            .sqlite_file
            .file_name()
            .is_some_and(|name| name.eq_ignore_ascii_case(AUTH_DATABASE_FILE))
    {
        report.push(
            ValidationIssue::error("database.sqliteFile", code::PATH_FORBIDDEN)
                .with("reason", "credential_database"),
        );
    }
    let ca = database.ca_file.as_str();
    if !ca.is_empty() {
        if ca.contains('\0') {
            report.push(
                ValidationIssue::error("database.caFile", code::INVALID_FORMAT)
                    .with("format", "path"),
            );
        } else if ca.split(['/', '\\']).any(|part| part == "..") {
            report.push(ValidationIssue::error(
                "database.caFile",
                code::PATH_TRAVERSAL,
            ));
        }
    }
}

/// File name of the credential database (ADR-015), which the metadata file may not take.
const AUTH_DATABASE_FILE: &str = "auth.sqlite";

/// The products directory is relative to the data directory (it then cannot leave it: the shape
/// rules refuse `..`) or absolute; it is not the file system root, the directory that holds the
/// executable or a system directory. A path that is neither absolute nor plainly relative (a
/// drive-relative or rooted path of Windows) is refused: joined to the data directory it would
/// escape it.
fn check_products_dir(path: &Path, context: &ValidationContext, report: &mut ValidationReport) {
    const KEY: &str = "storage.productsDir";
    let plainly_relative = path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)));
    if !path.is_absolute() && !plainly_relative {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN).with("reason", "not_plain_relative"),
        );
    } else if path.has_root() && path.parent().is_none() {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN).with("reason", "file_system_root"),
        );
    } else if context.executable_dir.as_deref() == Some(path) {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN)
                .with("reason", "executable_directory"),
        );
    } else if path.is_absolute() && is_system_directory(path) {
        report.push(
            ValidationIssue::error(KEY, code::PATH_FORBIDDEN).with("reason", "system_directory"),
        );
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
