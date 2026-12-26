// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only loading of `satwebreceiver.json` with environment and command-line overrides.
//!
//! [`load`] is a pure function of the file content, the environment snapshot and the command
//! line: it touches neither the file system nor the process environment. Precedence: command
//! line, environment, file, default.

use std::fs;
use std::io::Read;
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use swr_core::{Parameter, ParameterKind, ProfileOverrides};

use crate::descriptor::{MAX_HOST_BYTES, MAX_LIST_ENTRIES, MAX_PATH_BYTES};
use crate::error::ConfigError;
use crate::migration::{self, OLDEST_VERSION};
use crate::schema::{
    DEFAULT_DATA_DIR, HttpsMode, InterfaceLanguage, LogLevel, Network, Pipelines, SCHEMA_VERSION,
    SCHEMA_VERSION_KEY, Satellites, Sdr, Section, Settings,
};
use crate::settings::{DEFAULT_CONFIG_FILE, Loaded, Note, Origin, Severity};

/// Largest configuration file accepted, in bytes.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024;
/// Prefix of the environment variables.
pub const ENV_PREFIX: &str = "SATWEBRECEIVER_";
/// Longest value echoed in an error message, in characters.
const MAX_ECHO_CHARS: usize = 64;

/// Environment variable names read by the loader.
pub mod env_names {
    /// Configuration file path.
    pub const CONFIG: &str = "SATWEBRECEIVER_CONFIG";
    /// Data directory (`general.dataDir`).
    pub const DATA_DIR: &str = "SATWEBRECEIVER_DATA_DIR";
    /// Minimum log level (`general.logLevel`).
    pub const LOG_LEVEL: &str = "SATWEBRECEIVER_GENERAL_LOG_LEVEL";
    /// Listening address (`network.listenAddress`).
    pub const LISTEN_ADDRESS: &str = "SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS";
    /// Listening port (`network.port`).
    pub const PORT: &str = "SATWEBRECEIVER_NETWORK_PORT";
    /// Accepted host names, separated by commas (`network.allowedHosts`).
    pub const ALLOWED_HOSTS: &str = "SATWEBRECEIVER_NETWORK_ALLOWED_HOSTS";
    /// Profile overrides, `key=value` pairs separated by commas
    /// (`processing.profileOverrides`).
    pub const PROFILE_OVERRIDES: &str = "SATWEBRECEIVER_PROCESSING_PROFILE_OVERRIDES";
    /// Every variable the loader knows.
    pub const ALL: [&str; 7] = [
        CONFIG,
        DATA_DIR,
        LOG_LEVEL,
        LISTEN_ADDRESS,
        PORT,
        ALLOWED_HOSTS,
        PROFILE_OVERRIDES,
    ];
    /// Variables of removed options, with the option each one set. The loader ignores them with
    /// a warning instead of failing: an operator may still have them set.
    pub const REMOVED: [(&str, &str); 2] = [
        (
            "SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE",
            "network.allowUnauthenticatedRemote",
        ),
        (
            "SATWEBRECEIVER_NETWORK_ALLOWED_CLIENT_NETWORKS",
            "network.allowedClientNetworks",
        ),
    ];
}

/// Snapshot of the `SATWEBRECEIVER_*` environment variables.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Environment {
    pairs: Vec<(String, String)>,
}

impl Environment {
    /// Keeps the pairs whose name has the project prefix.
    pub fn from_pairs<I>(pairs: I) -> Self
    where
        I: IntoIterator<Item = (String, String)>,
    {
        Self {
            pairs: pairs
                .into_iter()
                .filter(|(name, _)| name.starts_with(ENV_PREFIX))
                .collect(),
        }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn unknown_names(&self) -> impl Iterator<Item = &str> {
        self.pairs
            .iter()
            .map(|(n, _)| n.as_str())
            .filter(|n| !env_names::ALL.contains(n))
            .filter(|n| !env_names::REMOVED.iter().any(|(removed, _)| removed == n))
    }

    /// Variables of removed options that are set, with the option each one named.
    fn removed_names(&self) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
        env_names::REMOVED
            .iter()
            .copied()
            .filter(|(name, _)| self.get(name).is_some())
    }
}

/// Settings given on the command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandLine {
    /// `--data-dir`.
    pub data_dir: Option<PathBuf>,
    /// `--config`.
    pub config: Option<PathBuf>,
}

/// Where the configuration file is looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    /// Data directory used to place the file (the file may name another one).
    pub data_dir: PathBuf,
    /// Configuration file path.
    pub config: PathBuf,
}

/// Decides where the configuration file is: `--config`, `SATWEBRECEIVER_CONFIG`, or
/// `<data directory>/satwebreceiver.json`, where the data directory is `--data-dir`,
/// `SATWEBRECEIVER_DATA_DIR` or `data`. Paths may be relative.
#[must_use]
pub fn locate(cli: &CommandLine, env: &Environment) -> Locations {
    let data_dir = cli
        .data_dir
        .clone()
        .or_else(|| env.get(env_names::DATA_DIR).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DATA_DIR));
    let config = cli
        .config
        .clone()
        .or_else(|| env.get(env_names::CONFIG).map(PathBuf::from))
        .unwrap_or_else(|| data_dir.join(DEFAULT_CONFIG_FILE));
    Locations { data_dir, config }
}

/// Reads the file without modifying it. `Ok(None)` when it does not exist.
///
/// # Errors
/// Returns an error when the file is unreadable, too large or not valid UTF-8.
pub fn read_file(path: &Path) -> Result<Option<String>, ConfigError> {
    let read_error = |source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    };
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(read_error(error)),
    };
    let mut bytes = Vec::new();
    // One byte more than the limit tells "too large" apart from "exactly the limit".
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(ConfigError::TooLarge {
            path: path.to_path_buf(),
            limit: MAX_FILE_BYTES,
        });
    }
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| ConfigError::Malformed {
            path: path.to_path_buf(),
            line: 0,
            column: 0,
            reason: "the content is not valid UTF-8".to_owned(),
        })
}

/// Everything [`load`] needs.
#[derive(Debug, Clone, Copy)]
pub struct LoadInput<'a> {
    /// File content, `None` when the file does not exist.
    pub file: Option<&'a str>,
    /// File path, for messages and as the base of a relative `general.dataDir`.
    pub path: &'a Path,
    /// Command line.
    pub cli: &'a CommandLine,
    /// Environment snapshot.
    pub env: &'a Environment,
}

/// Computes the effective settings.
///
/// # Errors
/// Returns an error for a malformed file, a newer schema version or an invalid value; the
/// message names the file and position, or the key and the accepted values.
#[allow(clippy::too_many_lines)] // one pass over every section of the document
pub fn load(input: &LoadInput<'_>) -> Result<Loaded, ConfigError> {
    let mut notes = Vec::new();
    let document = if let Some(text) = input.file {
        Some(parse_document(input.path, text)?)
    } else {
        notes.push(note(
            Severity::Info,
            format!(
                "configuration file {} not found, using defaults",
                input.path.display()
            ),
        ));
        None
    };
    let general = section(input.path, document.as_ref(), "general", &mut notes)?;
    let network = section(input.path, document.as_ref(), "network", &mut notes)?;
    let processing = section(input.path, document.as_ref(), "processing", &mut notes)?;
    let interface = section(input.path, document.as_ref(), "interface", &mut notes)?;
    reserved_sections(input.path, document.as_ref(), &mut notes)?;
    // The same rules as for a candidate document: unknown keys, types, limits and formats of
    // every option in the file, all reported at once.
    if let Some(document) = &document {
        let report = crate::validation::check_shape(document);
        if report.has_errors() {
            return Err(ConfigError::Validation(report));
        }
    }
    for (name, option) in input.env.removed_names() {
        notes.push(note(
            Severity::Warning,
            format!(
                "environment variable {name} ignored: the option `{option}` was removed; remote \
                 access now requires authentication (docs/security/network-security.md)"
            ),
        ));
    }
    for name in input.env.unknown_names() {
        notes.push(note(
            Severity::Warning,
            format!("unknown environment variable {name} ignored"),
        ));
    }

    let defaults = Settings::default();
    let mut settings = defaults.clone();
    let mut origins = Vec::new();

    let (value, origin) = pick(
        "general.dataDir",
        input
            .cli
            .data_dir
            .as_ref()
            .map(|p| p.to_string_lossy().into_owned()),
        input.env.get(env_names::DATA_DIR),
        env_names::DATA_DIR,
        general.and_then(|g| g.get("dataDir")),
        |v| v.as_str().map(str::to_owned).ok_or("a text path"),
        parse_path,
    )?;
    settings.general.data_dir =
        data_dir_value(value, origin, input.path, defaults.general.data_dir.clone());
    origins.push(("general.dataDir", origin));

    let (value, origin) = pick(
        "general.logLevel",
        None,
        input.env.get(env_names::LOG_LEVEL),
        env_names::LOG_LEVEL,
        general.and_then(|g| g.get("logLevel")),
        |v| v.as_str().map(str::to_owned).ok_or("a text level"),
        parse_level,
    )?;
    settings.general.log_level = value.unwrap_or(defaults.general.log_level);
    origins.push(("general.logLevel", origin));

    // The recovery after an unexpected shutdown (task 158): only from the file. The shape and
    // the range were checked above.
    let file_origin = |found: bool| if found { Origin::File } else { Origin::Default };
    let resume = general
        .and_then(|g| g.get("resumeAfterUnexpectedShutdown"))
        .and_then(Value::as_bool);
    settings.general.resume_after_unexpected_shutdown =
        resume.unwrap_or(defaults.general.resume_after_unexpected_shutdown);
    origins.push((
        "general.resumeAfterUnexpectedShutdown",
        file_origin(resume.is_some()),
    ));
    let limit = general
        .and_then(|g| g.get("crashLoopLimit"))
        .and_then(Value::as_u64);
    settings.general.crash_loop_limit = limit.unwrap_or(defaults.general.crash_loop_limit);
    origins.push(("general.crashLoopLimit", file_origin(limit.is_some())));
    let window = general
        .and_then(|g| g.get("crashLoopWindowMinutes"))
        .and_then(Value::as_u64);
    settings.general.crash_loop_window_minutes =
        window.unwrap_or(defaults.general.crash_loop_window_minutes);
    origins.push((
        "general.crashLoopWindowMinutes",
        file_origin(window.is_some()),
    ));

    settings.network = load_network(input, network, &defaults.network, &mut origins)?;

    // The language has no environment variable or command-line argument: only the file sets it.
    // The shape of the value was checked above, so an unparsable text cannot reach this point.
    let language = interface
        .and_then(|i| i.get("language"))
        .and_then(Value::as_str)
        .and_then(InterfaceLanguage::parse);
    settings.interface.language = language.unwrap_or(defaults.interface.language);
    origins.push((
        "interface.language",
        if language.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));

    // The administrator default of the dashboard and menu choices (task 407): only the file sets
    // them; the shape and the accepted names were checked above.
    let interface_choice = |key: &str, names: &[&str], default: &str| -> String {
        interface
            .and_then(|i| i.get(key))
            .and_then(Value::as_str)
            .filter(|text| names.contains(text))
            .map_or_else(|| default.to_owned(), str::to_owned)
    };
    settings.interface.dashboard_style = interface_choice(
        "dashboardStyle",
        &crate::schema::DASHBOARD_STYLES,
        &defaults.interface.dashboard_style,
    );
    settings.interface.dashboard_preset = interface_choice(
        "dashboardPreset",
        &crate::schema::DASHBOARD_PRESETS,
        &defaults.interface.dashboard_preset,
    );
    settings.interface.theme =
        interface_choice("theme", &crate::schema::THEMES, &defaults.interface.theme);
    settings.interface.density = interface_choice(
        "density",
        &crate::schema::DENSITIES,
        &defaults.interface.density,
    );
    settings.interface.menu_variant = interface_choice(
        "menuVariant",
        &crate::schema::MENU_VARIANTS,
        &defaults.interface.menu_variant,
    );
    for key in [
        "dashboardStyle",
        "dashboardPreset",
        "theme",
        "density",
        "menuVariant",
    ] {
        let found = interface.is_some_and(|i| i.get(key).is_some());
        let name = match key {
            "dashboardStyle" => "interface.dashboardStyle",
            "dashboardPreset" => "interface.dashboardPreset",
            "theme" => "interface.theme",
            "density" => "interface.density",
            _ => "interface.menuVariant",
        };
        origins.push((name, file_origin(found)));
    }

    settings.satellites = load_satellites(
        section(input.path, document.as_ref(), "satellites", &mut notes)?,
        &mut origins,
    );

    settings.sdr = load_sdr(
        section(input.path, document.as_ref(), "sdr", &mut notes)?,
        &mut origins,
    );

    settings.pipelines = load_pipelines(
        section(input.path, document.as_ref(), "pipelines", &mut notes)?,
        &mut origins,
    );

    // The `plugins` section: only from the file; its type was checked with the whole document.
    let store_lrit = section(input.path, document.as_ref(), "plugins", &mut notes)?
        .and_then(|p| p.get("goesHritStoreLritFiles"))
        .and_then(Value::as_bool);
    settings.plugins.goes_hrit_store_lrit_files =
        store_lrit.unwrap_or(defaults.plugins.goes_hrit_store_lrit_files);
    origins.push((
        "plugins.goesHritStoreLritFiles",
        if store_lrit.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));

    // The `storage` section: only from the file; its type was checked with the whole document.
    // A relative directory stays relative: it is resolved against the data directory by the
    // consumer.
    let storage = section(input.path, document.as_ref(), "storage", &mut notes)?;
    let products_dir = storage
        .and_then(|s| s.get("productsDir"))
        .and_then(Value::as_str);
    settings.storage.products_dir =
        products_dir.map_or_else(|| defaults.storage.products_dir.clone(), PathBuf::from);
    origins.push((
        "storage.productsDir",
        if products_dir.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let min_free = storage
        .and_then(|s| s.get("minFreeMib"))
        .and_then(Value::as_u64);
    settings.storage.min_free_mib = min_free.unwrap_or(defaults.storage.min_free_mib);
    origins.push((
        "storage.minFreeMib",
        if min_free.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));

    // What is stored (task 255): only from the file. Three choices that the file does not give
    // follow `plugins.goesHritStoreLritFiles`, which decided them before the choices existed.
    let value = storage
        .and_then(|s| s.get("keepOnlyImages"))
        .and_then(Value::as_bool);
    settings.storage.keep_only_images = value.unwrap_or(defaults.storage.keep_only_images);
    origins.push((
        "storage.keepOnlyImages",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepOriginalImageFiles"))
        .and_then(Value::as_bool);
    settings.storage.keep_original_image_files =
        value.unwrap_or(defaults.storage.keep_original_image_files);
    origins.push((
        "storage.keepOriginalImageFiles",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepEmwinText"))
        .and_then(Value::as_bool);
    settings.storage.keep_emwin_text = value.unwrap_or(defaults.storage.keep_emwin_text);
    origins.push((
        "storage.keepEmwinText",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepEmwinGraphics"))
        .and_then(Value::as_bool);
    settings.storage.keep_emwin_graphics = value.unwrap_or(defaults.storage.keep_emwin_graphics);
    origins.push((
        "storage.keepEmwinGraphics",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepTextMessages"))
        .and_then(Value::as_bool);
    settings.storage.keep_text_messages = value.unwrap_or(defaults.storage.keep_text_messages);
    origins.push((
        "storage.keepTextMessages",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepDcsFiles"))
        .and_then(Value::as_bool);
    settings.storage.keep_dcs_files = value.unwrap_or(defaults.storage.keep_dcs_files);
    origins.push((
        "storage.keepDcsFiles",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("keepOtherFiles"))
        .and_then(Value::as_bool);
    settings.storage.keep_other_files = value.unwrap_or(defaults.storage.keep_other_files);
    origins.push((
        "storage.keepOtherFiles",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    settings
        .storage
        .follow_store_lrit_files(settings.plugins.goes_hrit_store_lrit_files, |name| {
            storage
                .and_then(|s| s.get(name))
                .is_some_and(Value::is_boolean)
        });

    // The retention policies and their interval (task 171): only from the file; their shape was
    // checked with the whole document. Without the key only the short retention of the USRG
    // composites applies (task 431); a key, even `{}`, replaces it.
    let policies = storage
        .and_then(|s| s.get("retentionPolicies"))
        .and_then(crate::schema::policies_from_value);
    if let Some(policies) = &policies {
        settings.storage.retention_policies = policies.clone();
    }
    origins.push((
        "storage.retentionPolicies",
        if policies.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let interval = storage
        .and_then(|s| s.get("retentionIntervalMinutes"))
        .and_then(Value::as_u64);
    settings.storage.retention_interval_minutes =
        interval.unwrap_or(defaults.storage.retention_interval_minutes);
    origins.push((
        "storage.retentionIntervalMinutes",
        if interval.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));

    // The automatic backup (task 030): only from the file.
    for (key, name, target) in [
        (
            "storage.backupIntervalHours",
            "backupIntervalHours",
            &mut settings.storage.backup_interval_hours,
        ),
        (
            "storage.backupKeep",
            "backupKeep",
            &mut settings.storage.backup_keep,
        ),
    ] {
        let value = storage.and_then(|s| s.get(name)).and_then(Value::as_u64);
        if let Some(value) = value {
            *target = value;
        }
        origins.push((
            key,
            if value.is_some() {
                Origin::File
            } else {
                Origin::Default
            },
        ));
    }

    // The weather bulletin retention (task 212): only from the file.
    for (key, name, target) in [
        (
            "storage.bulletinBudgetMib",
            "bulletinBudgetMib",
            &mut settings.storage.bulletin_budget_mib,
        ),
        (
            "storage.bulletinAlertGraceDays",
            "bulletinAlertGraceDays",
            &mut settings.storage.bulletin_alert_grace_days,
        ),
        (
            "storage.bulletinFollowDays",
            "bulletinFollowDays",
            &mut settings.storage.bulletin_follow_days,
        ),
        (
            "storage.bulletinMaxEventDays",
            "bulletinMaxEventDays",
            &mut settings.storage.bulletin_max_event_days,
        ),
    ] {
        let value = storage.and_then(|s| s.get(name)).and_then(Value::as_u64);
        if let Some(value) = value {
            *target = value;
        }
        origins.push((
            key,
            if value.is_some() {
                Origin::File
            } else {
                Origin::Default
            },
        ));
    }
    // The text index (task 376): only from the file.
    let value = storage
        .and_then(|s| s.get("textIndexEnabled"))
        .and_then(Value::as_bool);
    settings.storage.text_index_enabled = value.unwrap_or(defaults.storage.text_index_enabled);
    origins.push((
        "storage.textIndexEnabled",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    let value = storage
        .and_then(|s| s.get("textIndexDcsAllPlatforms"))
        .and_then(Value::as_bool);
    settings.storage.text_index_dcs_all_platforms =
        value.unwrap_or(defaults.storage.text_index_dcs_all_platforms);
    origins.push((
        "storage.textIndexDcsAllPlatforms",
        if value.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    for (key, name, target) in [
        (
            "storage.textIndexFlushSeconds",
            "textIndexFlushSeconds",
            &mut settings.storage.text_index_flush_seconds,
        ),
        (
            "storage.textIndexFlushBatch",
            "textIndexFlushBatch",
            &mut settings.storage.text_index_flush_batch,
        ),
        (
            "storage.textIndexBufferRecords",
            "textIndexBufferRecords",
            &mut settings.storage.text_index_buffer_records,
        ),
        (
            "storage.textIndexBufferMib",
            "textIndexBufferMib",
            &mut settings.storage.text_index_buffer_mib,
        ),
        (
            "storage.textIndexBulletinDays",
            "textIndexBulletinDays",
            &mut settings.storage.text_index_bulletin_days,
        ),
        (
            "storage.textIndexDcsDays",
            "textIndexDcsDays",
            &mut settings.storage.text_index_dcs_days,
        ),
        (
            "storage.textIndexMaxMib",
            "textIndexMaxMib",
            &mut settings.storage.text_index_max_mib,
        ),
    ] {
        let value = storage.and_then(|s| s.get(name)).and_then(Value::as_u64);
        if let Some(value) = value {
            *target = value;
        }
        origins.push((
            key,
            if value.is_some() {
                Origin::File
            } else {
                Origin::Default
            },
        ));
    }
    for (key, name, target) in [
        (
            "storage.textIndexDcsFilterFile",
            "textIndexDcsFilterFile",
            &mut settings.storage.text_index_dcs_filter_file,
        ),
        (
            "storage.bulletinFollow",
            "bulletinFollow",
            &mut settings.storage.bulletin_follow,
        ),
        (
            "storage.bulletinDropClasses",
            "bulletinDropClasses",
            &mut settings.storage.bulletin_drop_classes,
        ),
    ] {
        let value = storage.and_then(|s| s.get(name)).and_then(Value::as_str);
        if let Some(value) = value {
            value.clone_into(target);
        }
        origins.push((
            key,
            if value.is_some() {
                Origin::File
            } else {
                Origin::Default
            },
        ));
    }

    // The `images` section: only from the file.
    let images = section(input.path, document.as_ref(), "images", &mut notes)?;
    let thumbnail = images
        .and_then(|s| s.get("thumbnailSize"))
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok());
    settings.images.thumbnail_size = thumbnail.unwrap_or(defaults.images.thumbnail_size);
    origins.push((
        "images.thumbnailSize",
        if thumbnail.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    // The rendition options (task 219). The field rules bounded them above; a tile size between
    // the accepted ones is refused here, as the cross-field rule refuses it in a candidate.
    let image_number = |name: &str| {
        images
            .and_then(|s| s.get(name))
            .and_then(Value::as_u64)
            .and_then(|n| u32::try_from(n).ok())
    };
    let origin = |found: bool| if found { Origin::File } else { Origin::Default };
    let preview = image_number("previewMaxSide");
    settings.images.preview_max_side = preview.unwrap_or(defaults.images.preview_max_side);
    origins.push(("images.previewMaxSide", origin(preview.is_some())));
    let tile = image_number("tileSize");
    if let Some(size) = tile.filter(|size| !crate::schema::TILE_SIZES.contains(size)) {
        return Err(invalid(
            "images.tileSize",
            "configuration file".to_owned(),
            &size.to_string(),
            "256 or 512",
        ));
    }
    settings.images.tile_size = tile.unwrap_or(defaults.images.tile_size);
    origins.push(("images.tileSize", origin(tile.is_some())));
    let quality = image_number("jpegQuality").and_then(|n| u8::try_from(n).ok());
    settings.images.jpeg_quality = quality.unwrap_or(defaults.images.jpeg_quality);
    origins.push(("images.jpegQuality", origin(quality.is_some())));
    let keep = image_number("tilesKeepDays");
    settings.images.tiles_keep_days = keep.unwrap_or(defaults.images.tiles_keep_days);
    origins.push(("images.tilesKeepDays", origin(keep.is_some())));
    let frames = image_number("animationMaxFrames");
    settings.images.animation_max_frames = frames.unwrap_or(defaults.images.animation_max_frames);
    origins.push(("images.animationMaxFrames", origin(frames.is_some())));
    // The animation export (task 222): an older file has neither key and loads with the defaults
    // (no ffmpeg program, 200 MiB).
    let ffmpeg = images
        .and_then(|s| s.get("animationFfmpegPath"))
        .and_then(Value::as_str);
    settings.images.animation_ffmpeg_path = ffmpeg.map_or_else(
        || defaults.images.animation_ffmpeg_path.clone(),
        str::to_owned,
    );
    origins.push(("images.animationFfmpegPath", origin(ffmpeg.is_some())));
    let export = image_number("animationMaxExportMib");
    settings.images.animation_max_export_mib =
        export.unwrap_or(defaults.images.animation_max_export_mib);
    origins.push(("images.animationMaxExportMib", origin(export.is_some())));
    // The easy mode of the colour images (task 252): an older file has none of these keys and
    // loads with the defaults (everything off).
    let image_flag = |name: &str| images.and_then(|s| s.get(name)).and_then(Value::as_bool);
    let flag = image_flag("colourFalseColour");
    settings.images.colour_false_colour = flag.unwrap_or(defaults.images.colour_false_colour);
    origins.push(("images.colourFalseColour", origin(flag.is_some())));
    let flag = image_flag("colourInfrared");
    settings.images.colour_infrared = flag.unwrap_or(defaults.images.colour_infrared);
    origins.push(("images.colourInfrared", origin(flag.is_some())));
    let flag = image_flag("colourRegionFd");
    settings.images.colour_region_fd = flag.unwrap_or(defaults.images.colour_region_fd);
    origins.push(("images.colourRegionFd", origin(flag.is_some())));
    let flag = image_flag("colourRegionM1");
    settings.images.colour_region_m1 = flag.unwrap_or(defaults.images.colour_region_m1);
    origins.push(("images.colourRegionM1", origin(flag.is_some())));
    let flag = image_flag("colourRegionM2");
    settings.images.colour_region_m2 = flag.unwrap_or(defaults.images.colour_region_m2);
    origins.push(("images.colourRegionM2", origin(flag.is_some())));
    let wait = image_number("colourWaitMinutes");
    settings.images.colour_wait_minutes = wait.unwrap_or(defaults.images.colour_wait_minutes);
    origins.push(("images.colourWaitMinutes", origin(wait.is_some())));
    // Discarding incomplete images (task 256): an older file has neither key and loads with the
    // defaults (off, floor 100).
    let flag = image_flag("discardIncomplete");
    settings.images.discard_incomplete = flag.unwrap_or(defaults.images.discard_incomplete);
    origins.push(("images.discardIncomplete", origin(flag.is_some())));
    let floor = image_number("minimumCompletePercent").and_then(|n| u8::try_from(n).ok());
    settings.images.minimum_complete_percent =
        floor.unwrap_or(defaults.images.minimum_complete_percent);
    origins.push(("images.minimumCompletePercent", origin(floor.is_some())));
    let flag = image_flag("simpleTypeColour");
    settings.images.simple_type_colour = flag.unwrap_or(defaults.images.simple_type_colour);
    origins.push(("images.simpleTypeColour", origin(flag.is_some())));
    let flag = image_flag("simpleTypeClouds");
    settings.images.simple_type_clouds = flag.unwrap_or(defaults.images.simple_type_clouds);
    origins.push(("images.simpleTypeClouds", origin(flag.is_some())));
    let flag = image_flag("simpleTypeMoisture");
    settings.images.simple_type_moisture = flag.unwrap_or(defaults.images.simple_type_moisture);
    origins.push(("images.simpleTypeMoisture", origin(flag.is_some())));
    let flag = image_flag("simpleTypeStorms");
    settings.images.simple_type_storms = flag.unwrap_or(defaults.images.simple_type_storms);
    origins.push(("images.simpleTypeStorms", origin(flag.is_some())));
    let flag = image_flag("simpleTypeSeaTemperature");
    settings.images.simple_type_sea_temperature =
        flag.unwrap_or(defaults.images.simple_type_sea_temperature);
    origins.push(("images.simpleTypeSeaTemperature", origin(flag.is_some())));
    let flag = image_flag("simpleTypeGroundTemperature");
    settings.images.simple_type_ground_temperature =
        flag.unwrap_or(defaults.images.simple_type_ground_temperature);
    origins.push(("images.simpleTypeGroundTemperature", origin(flag.is_some())));
    let flag = image_flag("simpleTypeCloudHeight");
    settings.images.simple_type_cloud_height =
        flag.unwrap_or(defaults.images.simple_type_cloud_height);
    origins.push(("images.simpleTypeCloudHeight", origin(flag.is_some())));
    // The public gallery (task 274): an older file has no key and loads with it off. Its shape was
    // checked with the whole document.
    let gallery = images
        .and_then(|s| s.get("publicGallery"))
        .and_then(crate::schema::public_gallery_from_value);
    settings.images.public_gallery = gallery.clone().unwrap_or_default();
    origins.push(("images.publicGallery", origin(gallery.is_some())));
    // The watermark (task 394): an older file has no key and loads with it off.
    let watermark = images
        .and_then(|s| s.get("watermark"))
        .and_then(crate::schema::watermark_from_value);
    settings.images.watermark = watermark.clone().unwrap_or_default();
    origins.push(("images.watermark", origin(watermark.is_some())));
    // The automatic enhanced products (task 249): without the keys, the master switch and the
    // default rules follow the switches of the easy mode of task 252, so an upgraded station keeps
    // making what it made. Their shape was checked with the whole document.
    let flag = image_flag("enhancedProducts");
    settings.images.enhanced_products = flag.unwrap_or_else(|| settings.images.easy_mode_on());
    origins.push(("images.enhancedProducts", origin(flag.is_some())));
    let rules = images
        .and_then(|s| s.get("enhancementRules"))
        .and_then(crate::schema::rules_from_value);
    settings.images.enhancement_rules = match rules.clone() {
        Some(rules) => rules,
        None => settings.images.following_rules(),
    };
    origins.push(("images.enhancementRules", origin(rules.is_some())));

    // The `security` section (task 118): only from the file; its values were checked with the
    // whole document.
    let security = section(input.path, document.as_ref(), "security", &mut notes)?;
    let idle = security
        .and_then(|s| s.get("sessionIdleMinutes"))
        .and_then(Value::as_u64);
    settings.security.session_idle_minutes = idle.unwrap_or(defaults.security.session_idle_minutes);
    origins.push(("security.sessionIdleMinutes", origin(idle.is_some())));
    let lifetime = security
        .and_then(|s| s.get("sessionLifetimeDays"))
        .and_then(Value::as_u64);
    settings.security.session_lifetime_days =
        lifetime.unwrap_or(defaults.security.session_lifetime_days);
    origins.push(("security.sessionLifetimeDays", origin(lifetime.is_some())));
    for (name, key, target) in [
        (
            "wsMaxConnections",
            "security.wsMaxConnections",
            &mut settings.security.ws_max_connections,
        ),
        (
            "wsMaxConnectionsPerUser",
            "security.wsMaxConnectionsPerUser",
            &mut settings.security.ws_max_connections_per_user,
        ),
        (
            "wsMaxConnectionsPerAddress",
            "security.wsMaxConnectionsPerAddress",
            &mut settings.security.ws_max_connections_per_address,
        ),
        (
            "rateLimitReadPerMinute",
            "security.rateLimitReadPerMinute",
            &mut settings.security.rate_limit_read_per_minute,
        ),
        (
            "rateLimitWritePerMinute",
            "security.rateLimitWritePerMinute",
            &mut settings.security.rate_limit_write_per_minute,
        ),
        (
            "rateLimitHeavyPerMinute",
            "security.rateLimitHeavyPerMinute",
            &mut settings.security.rate_limit_heavy_per_minute,
        ),
        (
            "rateLimitBurstSeconds",
            "security.rateLimitBurstSeconds",
            &mut settings.security.rate_limit_burst_seconds,
        ),
        (
            "httpHeaderReadTimeoutSeconds",
            "security.httpHeaderReadTimeoutSeconds",
            &mut settings.security.http_header_read_timeout_seconds,
        ),
        (
            "httpMaxConnections",
            "security.httpMaxConnections",
            &mut settings.security.http_max_connections,
        ),
    ] {
        let value = security.and_then(|s| s.get(name)).and_then(Value::as_u64);
        if let Some(value) = value {
            *target = value;
        }
        origins.push((key, origin(value.is_some())));
    }
    let rate_limit = security
        .and_then(|s| s.get("rateLimitEnabled"))
        .and_then(Value::as_bool);
    if let Some(value) = rate_limit {
        settings.security.rate_limit_enabled = value;
    }
    origins.push(("security.rateLimitEnabled", origin(rate_limit.is_some())));

    // The `monitoring` section (task 226): only from the file; its shape was checked with the
    // whole document.
    let quality = section(input.path, document.as_ref(), "monitoring", &mut notes)?
        .and_then(|s| s.get("qualityHistory"))
        .and_then(crate::schema::quality_history_from_value);
    settings.monitoring.quality_history = quality.clone().unwrap_or_default();
    origins.push(("monitoring.qualityHistory", origin(quality.is_some())));
    let metrics = section(input.path, document.as_ref(), "monitoring", &mut notes)?
        .and_then(|s| s.get("metricsHistory"))
        .and_then(crate::schema::metrics_history_from_value);
    settings.monitoring.metrics_history = metrics.clone().unwrap_or_default();
    origins.push(("monitoring.metricsHistory", origin(metrics.is_some())));

    // The `alerts` section (task 311): only from the file; its shape was checked with the whole
    // document. Without `rules` the disabled default rules apply.
    let alerts = section(input.path, document.as_ref(), "alerts", &mut notes)?;
    let rules = alerts
        .and_then(|s| s.get("rules"))
        .and_then(crate::schema::alert_rules_from_value);
    origins.push(("alerts.rules", origin(rules.is_some())));
    let noise = alerts
        .and_then(|s| s.get("noise"))
        .and_then(crate::schema::alert_noise_from_value);
    origins.push(("alerts.noise", origin(noise.is_some())));
    if let Some(rules) = rules {
        settings.alerts.rules = rules;
    }
    settings.alerts.noise = noise.unwrap_or_default();
    let channels = alerts
        .and_then(|s| s.get("channels"))
        .and_then(crate::schema::alert_channels_from_value);
    origins.push(("alerts.channels", origin(channels.is_some())));
    settings.alerts.channels = channels.unwrap_or_default();

    // The `antenna` section (task 107): only from the file; its shape was checked with the whole
    // document.
    let station = section(input.path, document.as_ref(), "antenna", &mut notes)?
        .and_then(|s| s.get("station"))
        .and_then(crate::schema::station_from_value);
    settings.antenna.station = station.clone().unwrap_or_default();
    origins.push(("antenna.station", origin(station.is_some())));
    let unit = section(input.path, document.as_ref(), "antenna", &mut notes)?
        .and_then(|s| s.get("antenna"))
        .and_then(crate::schema::antenna_unit_from_value);
    settings.antenna.unit = unit.clone().unwrap_or_default();
    origins.push(("antenna.antenna", origin(unit.is_some())));
    let pointing = section(input.path, document.as_ref(), "antenna", &mut notes)?
        .and_then(|s| s.get("pointing"))
        .and_then(crate::schema::pointing_from_value);
    settings.antenna.pointing = pointing.clone().unwrap_or_default();
    origins.push(("antenna.pointing", origin(pointing.is_some())));
    let orbital = section(input.path, document.as_ref(), "antenna", &mut notes)?
        .and_then(|s| s.get("orbitalData"))
        .and_then(crate::schema::orbital_data_from_value);
    settings.antenna.orbital_data = orbital.clone().unwrap_or_default();
    origins.push(("antenna.orbitalData", origin(orbital.is_some())));

    settings.database = load_database(
        section(input.path, document.as_ref(), "database", &mut notes)?,
        &mut origins,
    );

    let (value, origin) = pick(
        "processing.profileOverrides",
        None,
        input.env.get(env_names::PROFILE_OVERRIDES),
        env_names::PROFILE_OVERRIDES,
        processing.and_then(|p| p.get("profileOverrides")),
        overrides_text,
        parse_overrides,
    )?;
    settings.processing.profile_overrides = value.unwrap_or_default();
    origins.push(("processing.profileOverrides", origin));

    Ok(Loaded {
        settings,
        origins,
        notes,
    })
}

/// The `satellites` section. Like the language, its options come only from the file (no
/// environment variable or argument); their shape was checked with the whole document.
fn load_satellites(
    section: Option<&Map<String, Value>>,
    origins: &mut Vec<(&'static str, Origin)>,
) -> Satellites {
    let selection = section
        .and_then(|s| s.get("selection"))
        .and_then(Value::as_object);
    let frequencies = section
        .and_then(|s| s.get("frequencyOverrides"))
        .and_then(Value::as_object);
    let origin = |present: bool| {
        if present {
            Origin::File
        } else {
            Origin::Default
        }
    };
    origins.push(("satellites.selection", origin(selection.is_some())));
    origins.push((
        "satellites.frequencyOverrides",
        origin(frequencies.is_some()),
    ));
    Satellites {
        selection: selection
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| Some((key.clone(), value.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default(),
        frequency_overrides: frequencies
            .map(|map| {
                map.iter()
                    .filter_map(|(key, value)| Some((key.clone(), value.as_u64()?)))
                    .collect()
            })
            .unwrap_or_default(),
    }
}

/// The `pipelines` section: only from the file; its shape was checked with the whole document.
fn load_pipelines(
    section: Option<&Map<String, Value>>,
    origins: &mut Vec<(&'static str, Origin)>,
) -> Pipelines {
    let instances = section
        .and_then(|s| s.get("instances"))
        .and_then(crate::schema::instances_from_value);
    origins.push((
        "pipelines.instances",
        if instances.is_some() {
            Origin::File
        } else {
            Origin::Default
        },
    ));
    Pipelines {
        instances: instances.unwrap_or_default(),
    }
}

/// The `database` section (task 154). Its options come only from the file; their type and limits
/// were checked with the whole document. There is no password option (ADR-024).
fn load_database(
    section: Option<&Map<String, Value>>,
    origins: &mut Vec<(&'static str, Origin)>,
) -> crate::schema::Database {
    let mut database = crate::schema::Database::default();
    let get = |key: &str| section.and_then(|s| s.get(key));
    let text = |key: &str| get(key).and_then(Value::as_str).map(str::to_owned);
    let mut mark = |key: &'static str, found: bool| {
        origins.push((key, if found { Origin::File } else { Origin::Default }));
    };
    let backend = text("backend").and_then(|t| crate::schema::DatabaseBackend::parse(&t));
    mark("database.backend", backend.is_some());
    database.backend = backend.unwrap_or(database.backend);
    let file = text("sqliteFile");
    mark("database.sqliteFile", file.is_some());
    if let Some(file) = file {
        database.sqlite_file = PathBuf::from(file);
    }
    let host = text("host");
    mark("database.host", host.is_some());
    database.host = host.unwrap_or(database.host);
    let port = get("port")
        .and_then(Value::as_u64)
        .and_then(|p| u16::try_from(p).ok());
    mark("database.port", port.is_some());
    database.port = port.unwrap_or(database.port);
    let name = text("name");
    mark("database.name", name.is_some());
    database.name = name.unwrap_or(database.name);
    let user = text("user");
    mark("database.user", user.is_some());
    database.user = user.unwrap_or(database.user);
    let tls = text("tlsMode").and_then(|t| crate::schema::TlsMode::parse(&t));
    mark("database.tlsMode", tls.is_some());
    database.tls_mode = tls.unwrap_or(database.tls_mode);
    let ca = text("caFile");
    mark("database.caFile", ca.is_some());
    database.ca_file = ca.unwrap_or(database.ca_file);
    let timeout = get("connectTimeoutSeconds").and_then(Value::as_u64);
    mark("database.connectTimeoutSeconds", timeout.is_some());
    database.connect_timeout_seconds = timeout.unwrap_or(database.connect_timeout_seconds);
    database
}

/// The `sdr` section. Its options come only from the file (no environment variable or argument);
/// their type and limits were checked with the whole document.
fn load_sdr(
    section: Option<&Map<String, Value>>,
    origins: &mut Vec<(&'static str, Origin)>,
) -> Sdr {
    let defaults = Sdr::default();
    let interval = section
        .and_then(|s| s.get("scanIntervalSeconds"))
        .and_then(Value::as_u64);
    let simulated = section
        .and_then(|s| s.get("simulatedDevicesEnabled"))
        .and_then(Value::as_bool);
    let max_connected = section
        .and_then(|s| s.get("maxConnectedDevices"))
        .and_then(Value::as_u64);
    let devices = section
        .and_then(|s| s.get("devices"))
        .and_then(crate::schema::devices_from_value);
    let playback_files = section
        .and_then(|s| s.get("playbackFiles"))
        .and_then(crate::schema::playback_files_from_value);
    let remote_sources = section
        .and_then(|s| s.get("remoteSources"))
        .and_then(crate::schema::remote_sources_from_value);
    let origin = |present: bool| {
        if present {
            Origin::File
        } else {
            Origin::Default
        }
    };
    origins.push(("sdr.remoteSources", origin(remote_sources.is_some())));
    origins.push(("sdr.scanIntervalSeconds", origin(interval.is_some())));
    origins.push(("sdr.simulatedDevicesEnabled", origin(simulated.is_some())));
    origins.push(("sdr.maxConnectedDevices", origin(max_connected.is_some())));
    origins.push(("sdr.devices", origin(devices.is_some())));
    origins.push(("sdr.playbackFiles", origin(playback_files.is_some())));
    Sdr {
        playback_files: playback_files.unwrap_or_default(),
        scan_interval_seconds: interval.unwrap_or(defaults.scan_interval_seconds),
        simulated_devices_enabled: simulated.unwrap_or(defaults.simulated_devices_enabled),
        max_connected_devices: max_connected.unwrap_or(defaults.max_connected_devices),
        devices: devices.unwrap_or_default(),
        remote_sources: remote_sources.unwrap_or_default(),
    }
}

/// The `network` section: every key with its precedence and validation.
fn load_network(
    input: &LoadInput<'_>,
    section: Option<&Map<String, Value>>,
    defaults: &Network,
    origins: &mut Vec<(&'static str, Origin)>,
) -> Result<Network, ConfigError> {
    let mut network = defaults.clone();
    let (value, origin) = pick(
        "network.listenAddress",
        None,
        input.env.get(env_names::LISTEN_ADDRESS),
        env_names::LISTEN_ADDRESS,
        section.and_then(|n| n.get("listenAddress")),
        |v| v.as_str().map(str::to_owned).ok_or("a text IP address"),
        parse_address,
    )?;
    network.listen_address = value.unwrap_or(defaults.listen_address);
    origins.push(("network.listenAddress", origin));

    let (value, origin) = pick(
        "network.port",
        None,
        input.env.get(env_names::PORT),
        env_names::PORT,
        section.and_then(|n| n.get("port")),
        |v| v.as_u64().map(|n| n.to_string()).ok_or("an integer"),
        parse_port,
    )?;
    network.port = value.unwrap_or(defaults.port);
    origins.push(("network.port", origin));

    let (value, origin) = pick(
        "network.allowedHosts",
        None,
        input.env.get(env_names::ALLOWED_HOSTS),
        env_names::ALLOWED_HOSTS,
        section.and_then(|n| n.get("allowedHosts")),
        list_text,
        parse_hosts,
    )?;
    network.allowed_hosts = value.unwrap_or_else(|| defaults.allowed_hosts.clone());
    origins.push(("network.allowedHosts", origin));

    // HTTPS and the trusted proxies (task 124): only from the file; their type and limits were
    // checked with the whole document, and `cross_field` checks them together.
    let get = |key: &str| section.and_then(|n| n.get(key));
    let text = |key: &str| get(key).and_then(Value::as_str).map(str::to_owned);
    let mut mark = |key: &'static str, found: bool| {
        origins.push((key, if found { Origin::File } else { Origin::Default }));
    };
    let https = text("https").and_then(|t| HttpsMode::parse(&t));
    mark("network.https", https.is_some());
    network.https = https.unwrap_or(defaults.https);
    let certificate = text("certificateFile");
    mark("network.certificateFile", certificate.is_some());
    network.certificate_file = certificate.unwrap_or_else(|| defaults.certificate_file.clone());
    let key_file = text("privateKeyFile");
    mark("network.privateKeyFile", key_file.is_some());
    network.private_key_file = key_file.unwrap_or_else(|| defaults.private_key_file.clone());
    let redirect = get("httpRedirectPort")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok());
    mark("network.httpRedirectPort", redirect.is_some());
    network.http_redirect_port = redirect.unwrap_or(defaults.http_redirect_port);
    let phone = get("phoneHttpsPort")
        .and_then(Value::as_u64)
        .and_then(|port| u16::try_from(port).ok());
    mark("network.phoneHttpsPort", phone.is_some());
    network.phone_https_port = phone.unwrap_or(defaults.phone_https_port);
    let proxies = get("trustedProxies")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    mark("network.trustedProxies", proxies.is_some());
    network.trusted_proxies = proxies.unwrap_or_else(|| defaults.trusted_proxies.clone());
    Ok(network)
}

/// Data directory from the winning value; a relative path from the file is relative to the file.
fn data_dir_value(value: Option<String>, origin: Origin, file: &Path, default: PathBuf) -> PathBuf {
    match (value, origin) {
        (Some(text), Origin::File) => {
            let path = PathBuf::from(text);
            if path.is_absolute() {
                path
            } else {
                file.parent().unwrap_or(Path::new("")).join(path)
            }
        }
        (Some(text), _) => PathBuf::from(text),
        (None, _) => default,
    }
}

fn note(severity: Severity, message: String) -> Note {
    Note { severity, message }
}

fn parse_document(path: &Path, text: &str) -> Result<Map<String, Value>, ConfigError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let malformed = |line, column, reason: String| ConfigError::Malformed {
        path: path.to_path_buf(),
        line,
        column,
        reason,
    };
    let value: Value =
        serde_json::from_str(text).map_err(|e| malformed(e.line(), e.column(), e.to_string()))?;
    let Value::Object(map) = value else {
        return Err(malformed(
            1,
            1,
            "the top level must be an object".to_owned(),
        ));
    };
    let found = match map.get(SCHEMA_VERSION_KEY) {
        None => OLDEST_VERSION,
        Some(version) => match version.as_u64() {
            Some(found) if found > SCHEMA_VERSION => {
                return Err(ConfigError::UnsupportedVersion {
                    path: path.to_path_buf(),
                    found,
                    supported: SCHEMA_VERSION,
                });
            }
            Some(found) if found >= OLDEST_VERSION => found,
            _ => {
                return Err(malformed(
                    0,
                    0,
                    "`schemaVersion` must be a positive integer".to_owned(),
                ));
            }
        },
    };
    let map = migration::migrate(map, found).map_err(|e| malformed(0, 0, e.to_string()))?;
    Ok(map)
}

/// Returns the object of a section; a section that is present must be an object. Unknown keys
/// are rejected by the validation of the whole document.
fn section<'a>(
    path: &Path,
    document: Option<&'a Map<String, Value>>,
    name: &str,
    notes: &mut Vec<Note>,
) -> Result<Option<&'a Map<String, Value>>, ConfigError> {
    let Some(value) = document.and_then(|d| d.get(name)) else {
        if document.is_some() {
            notes.push(note(
                Severity::Info,
                format!("section `{name}` missing, using defaults"),
            ));
        }
        return Ok(None);
    };
    let Value::Object(map) = value else {
        return Err(ConfigError::Malformed {
            path: path.to_path_buf(),
            line: 0,
            column: 0,
            reason: format!("section `{name}` must be an object"),
        });
    };
    Ok(Some(map))
}

/// Checks that the sections without options yet are objects (any key in them is unknown, which
/// the validation of the document rejects).
fn reserved_sections(
    path: &Path,
    document: Option<&Map<String, Value>>,
    notes: &mut Vec<Note>,
) -> Result<(), ConfigError> {
    let Some(document) = document else {
        return Ok(());
    };
    // `general`, `network`, `interface`, `sdr`, `satellites`, `pipelines`, `processing`,
    // `plugins`, `storage` and `database` are read by `load` with their options.
    for reserved in Section::ALL.into_iter().filter(|s| {
        !matches!(
            s,
            Section::General
                | Section::Network
                | Section::Interface
                | Section::Sdr
                | Section::Satellites
                | Section::Processing
                | Section::Pipelines
                | Section::Plugins
                | Section::Storage
                | Section::Database
                | Section::Monitoring
                | Section::Alerts
                | Section::Security
        )
    }) {
        if document.contains_key(reserved.key()) {
            section(path, Some(document), reserved.key(), notes)?;
        }
    }
    Ok(())
}

fn shorten(text: &str) -> String {
    let mut cut: String = text.chars().take(MAX_ECHO_CHARS).collect();
    if text.chars().count() > MAX_ECHO_CHARS {
        cut.push_str("...");
    }
    cut
}

fn invalid(key: &'static str, source_name: String, found: &str, accepted: &str) -> ConfigError {
    ConfigError::InvalidValue {
        key,
        source_name,
        found: shorten(found),
        accepted: accepted.to_owned(),
    }
}

/// Resolves one setting by precedence and validates the winning value.
fn pick<T>(
    key: &'static str,
    cli: Option<String>,
    env: Option<&str>,
    env_name: &str,
    file: Option<&Value>,
    file_text: impl Fn(&Value) -> Result<String, &'static str>,
    parse: impl Fn(&str) -> Result<T, &'static str>,
) -> Result<(Option<T>, Origin), ConfigError> {
    if let Some(text) = cli {
        let value = parse(&text).map_err(|a| invalid(key, "command line".to_owned(), &text, a))?;
        return Ok((Some(value), Origin::CommandLine));
    }
    if let Some(text) = env {
        let value = parse(text)
            .map_err(|a| invalid(key, format!("environment variable {env_name}"), text, a))?;
        return Ok((Some(value), Origin::Environment));
    }
    if let Some(json) = file {
        let text = file_text(json)
            .map_err(|a| invalid(key, "configuration file".to_owned(), &json.to_string(), a))?;
        let value =
            parse(&text).map_err(|a| invalid(key, "configuration file".to_owned(), &text, a))?;
        return Ok((Some(value), Origin::File));
    }
    Ok((None, Origin::Default))
}

fn parse_path(text: &str) -> Result<String, &'static str> {
    if text.is_empty() || text.len() > MAX_PATH_BYTES || text.contains('\0') {
        return Err("a non-empty path of at most 4096 bytes without NUL");
    }
    Ok(text.to_owned())
}

fn parse_level(text: &str) -> Result<LogLevel, &'static str> {
    LogLevel::parse(text).ok_or("error, warning, information, debug or trace")
}

fn parse_address(text: &str) -> Result<IpAddr, &'static str> {
    text.parse()
        .map_err(|_| "an IPv4 or IPv6 address, for example 127.0.0.1")
}

fn parse_port(text: &str) -> Result<u16, &'static str> {
    match text.parse::<u16>() {
        Ok(port) if port >= 1 => Ok(port),
        _ => Err("an integer from 1 to 65535"),
    }
}

fn parse_bool(text: &str) -> Result<bool, &'static str> {
    if text.eq_ignore_ascii_case("true") {
        Ok(true)
    } else if text.eq_ignore_ascii_case("false") {
        Ok(false)
    } else {
        Err("true or false")
    }
}

/// A JSON list of texts as the comma-separated form the parsers read.
fn list_text(value: &Value) -> Result<String, &'static str> {
    let Value::Array(items) = value else {
        return Err("a list of texts");
    };
    let texts: Option<Vec<&str>> = items.iter().map(Value::as_str).collect();
    texts.map(|t| t.join(",")).ok_or("a list of texts")
}

/// Splits a comma-separated list. The empty text is the empty list; an empty entry is an error.
fn split_list(text: &str) -> Result<Vec<&str>, &'static str> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    let items: Vec<&str> = text.split(',').map(str::trim).collect();
    if items.iter().any(|item| item.is_empty()) {
        return Err("a list without empty entries");
    }
    if items.len() > MAX_LIST_ENTRIES {
        return Err("a list of at most 64 entries");
    }
    Ok(items)
}

/// Whether the text is an acceptable host name: at most 253 bytes of letters, digits, hyphens and
/// dots, not starting with a dot or a hyphen.
pub(crate) fn valid_host(item: &str) -> bool {
    item.len() <= MAX_HOST_BYTES
        && !item.starts_with(['.', '-'])
        && item
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

fn parse_hosts(text: &str) -> Result<Vec<String>, &'static str> {
    const ACCEPTED: &str = "host names made of letters, digits, hyphens and dots";
    split_list(text)?
        .into_iter()
        .map(|item| {
            if valid_host(item) {
                Ok(item.to_ascii_lowercase())
            } else {
                Err(ACCEPTED)
            }
        })
        .collect()
}

const OVERRIDES_ACCEPTED: &str = "parameter=value pairs separated by commas, each a profile parameter      (docs/requirements/platforms.md) with a value inside its limits";

/// The JSON object of the overrides as the `key=value` list the parser reads.
fn overrides_text(value: &Value) -> Result<String, &'static str> {
    let Value::Object(map) = value else {
        return Err("an object of profile parameters");
    };
    let pairs: Option<Vec<String>> = map
        .iter()
        .map(|(key, value)| match value {
            Value::Bool(flag) => Some(format!("{key}={flag}")),
            Value::Number(number) => Some(format!("{key}={number}")),
            _ => None,
        })
        .collect();
    pairs
        .map(|pairs| pairs.join(","))
        .ok_or("an object of profile parameters with numbers or flags")
}

/// Parses `key=value,key=value`: each key a profile parameter, each value inside its hard limits
/// (`true` or `false` for flags), no key twice.
fn parse_overrides(text: &str) -> Result<ProfileOverrides, &'static str> {
    let mut overrides = ProfileOverrides::new();
    for item in split_list(text)? {
        let (key, value) = item.split_once('=').ok_or(OVERRIDES_ACCEPTED)?;
        let parameter = Parameter::from_key(key.trim()).ok_or(OVERRIDES_ACCEPTED)?;
        if overrides.get(parameter).is_some() {
            return Err("a list without a parameter twice");
        }
        let value = match parameter.kind() {
            ParameterKind::Flag => u32::from(parse_bool(value.trim())?),
            ParameterKind::Number => value.trim().parse().map_err(|_| OVERRIDES_ACCEPTED)?,
        };
        overrides
            .set(parameter, value)
            .map_err(|_| OVERRIDES_ACCEPTED)?;
    }
    Ok(overrides)
}
