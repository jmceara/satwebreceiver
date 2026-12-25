// SPDX-License-Identifier: GPL-3.0-or-later

//! Machine-readable metadata of every option, for validation (task 028) and the configuration
//! screen (task 034). Maintained beside the typed structures; a test fails when an option of the
//! document has no descriptor or a descriptor names no option.

use serde::Serialize;
use serde_json::Value;

use crate::schema::{
    DatabaseBackend, MAX_CONNECT_TIMEOUT_SECONDS, MAX_DATABASE_NAME_BYTES, MAX_DATABASE_USER_BYTES,
    MIN_CONNECT_TIMEOUT_SECONDS, TlsMode,
};
use crate::schema::{
    HttpsMode, InterfaceLanguage, LogLevel, MAX_DEVICE_ENTRIES, MAX_DEVICE_ID_BYTES,
    MAX_FREQUENCY_HZ, MAX_IDENTIFIER_BYTES, MAX_PLAYBACK_NAME_BYTES, MAX_SATELLITE_ENTRIES,
    MAX_TLS_PATH_BYTES, MIN_FREQUENCY_HZ, Settings,
};

/// Version of the field metadata served by `GET /api/v1/config/schema`. Version 1 (task 034) had
/// no `items`; version 2 (task 203) describes the items of every list and map option. Additive:
/// a consumer of version 1 ignores the new member. Version 4 (task 154) adds the `text` kind.
pub const METADATA_VERSION: u32 = 4;

/// Type of an option's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum FieldKind {
    /// `true` or `false`.
    Boolean,
    /// An integer.
    Integer,
    /// A file system path.
    Path,
    /// Free text up to `maxLength` bytes (task 154); further rules are those of the validation.
    Text,
    /// One of a fixed set of texts.
    Enumeration {
        /// The accepted texts.
        values: &'static [&'static str],
    },
    /// An IPv4 or IPv6 address.
    IpAddress,
    /// A list of networks in CIDR notation.
    NetworkList,
    /// A list of host names.
    HostNameList,
    /// Overrides of performance profile values: an object whose keys are profile parameters and
    /// whose values are numbers (or `true`/`false` for flags) inside each parameter's hard limits.
    /// The parameters, units and limits are those of `swr_core::Parameter`, reported with the
    /// profile by `GET /api/v1/system/platform`.
    ProfileOverrides,
    /// The active satellite profile per pipeline: an object whose keys are pipeline identifiers
    /// and whose values are satellite profile identifiers. Whether a profile exists is decided by
    /// `swr-satellite`.
    SatelliteSelection,
    /// Corrected transmission frequencies of satellite profiles: an object whose keys are
    /// `<profile id>/<transmission id>` and whose values are frequencies in hertz.
    SatelliteFrequencyOverrides,
    /// SDR device entries: an object whose keys are device identifiers and whose values are
    /// objects (`connectAtStartup`, `reconnect`, `settings`, `biasTee`, `recordAtStartup`); shape
    /// and limits in
    /// `docs/operations/configuration.md`. Written by the device manager as settings are applied.
    SdrDevices,
    /// Raw IQ files declared for playback (task 198): an object whose keys are file names and
    /// whose values are objects (`path`, `format`, `sampleRate`, `frequencyHz`); shape and limits
    /// in `docs/operations/configuration.md`.
    SdrPlaybackFiles,
    /// Remote SDR sources (task 280, ADR-034): a list of at most 16 objects (`id`, `name`,
    /// `protocol`, `host`, `port`, `connectTimeoutMs`, `inactivityTimeoutMs`, `reconnect`,
    /// `options`); shape and limits in `docs/operations/configuration.md`.
    SdrRemoteSources,
    /// Pipeline instances (task 074): an object whose keys are instance names and whose values
    /// are objects (`plugin`, `pipeline`, `source`, `satellite`, `parameters`, `autostart`); shape
    /// and limits in `docs/operations/configuration.md`.
    PipelineInstances,
    /// Retention policies (task 171): an object whose keys are policy identifiers and whose
    /// values are objects (`name`, `enabled`, `action`, `area`, `satellites`, `productTypes`,
    /// `statuses`, one criterion of `maxAge`, `maxTotalMib`, `maxFiles`, and an optional
    /// `schedule`; the shape before task 257, with `satellite`, `productType` and `maxAgeDays`,
    /// is still read); shape and limits in
    /// `docs/operations/retention.md`. Edited by the retention panel through its own commands.
    RetentionPolicies,
    /// Rules of automatic enhanced products (task 249): an object whose keys are rule identifiers
    /// and whose values are objects (`name`, `enabled`, `kind`, `satellites`, `regions`,
    /// `channels`, `products`, `recipe`, `overlay`, `legend`, `waitMinutes`, `animationFrames`,
    /// `animationFrameMs`, `neighbourMinutes`, `description`); shape and limits in `docs/modules/swr-config.md`. Edited by the enhanced products panel through
    /// its own commands.
    EnhancementRules,
    /// The reception quality history (task 226): an object with the keys `enabled`, `prefixes`
    /// and `keepDays`; shape and limits in `docs/operations/configuration.md`.
    QualityHistory,
    /// The time series of the metrics (task 406, ADR-044): an object with the keys `enabled`,
    /// `flushMinutes` and `keepDays`; shape and limits in `docs/operations/configuration.md`.
    MetricsHistory,
    /// Alert rules (task 311, ADR-039): an object whose keys are rule identifiers and whose
    /// values are objects (`source`, `condition`, `threshold`, `forSeconds`, `severity`,
    /// `enabled`); shape and limits in `docs/operations/configuration.md`.
    AlertRules,
    /// Noise settings of the alerts (task 311): an object with the keys
    /// `repeatIntervalMinutes`, `groupingSeconds`, `quietPeriods` and `quietMinimumSeverity`.
    AlertNoise,
    /// Delivery channels of the alerts (task 318): an object with the keys `webhook`, an object
    /// with `enabled`, `url`, `allowPrivate`, `minimumSeverity` and `headerName`, and `telegram`
    /// (task 320), an object with `enabled`, `chatId` and `minimumSeverity`, and `ntfy` (task 321),
    /// an object with `enabled`, `url`, `topic`, `allowPrivate` and `minimumSeverity`, and `email` (task
    /// 319), an object with `enabled`, `host`, `port`, `security`, `username`, `from`, `to`,
    /// `allowPrivate` and `minimumSeverity`. Edited by the
    /// Alerts module; the secret of a channel is in the credential store, never here.
    AlertChannels,
    /// The public gallery (task 274, ADR-036): an object with the keys `enabled`, `title`,
    /// `products` (selectors `rule:<id>`, `channel:<id>`, `title:<text>`), `maxAgeDays` and
    /// `showStationLocation`; shape and limits in `docs/operations/configuration.md`. Edited by the
    /// public gallery panel of Configuration, Images.
    PublicGallery,
    /// The watermark (task 394, ADR-043): an object with the keys `scope`, `mode`, `text`, `shadow`,
    /// `logo`, `placement` and `repeat`; shape and limits in `docs/operations/configuration.md`.
    Watermark,
    /// The station record (task 107): an object with the optional keys `name`, `latitude`,
    /// `longitude`, `altitudeM`, `altitudeReference`, `timeZone` and `notes`; a station is
    /// registered when it has both coordinates. Edited by the Antenna Alignment module.
    Station,
    /// The antenna record (task 108): an object with the optional keys `type`, `diameterM`,
    /// `widthM`, `heightM`, `feed`, `polarization`, `mount`, `frontEnd` (a list of objects with a
    /// `kind` and a `description`) and `notes`. Edited by the Antenna Alignment module.
    AntennaUnit,
    /// The pointing record (task 109): an object with an optional `target` (the identifier of the
    /// satellite to point at) and an optional `satellites` list of operator satellites (`id`,
    /// `name`, `orbit`, `longitudeDegrees`, `noradId`, `notes`). Edited by the Antenna Alignment
    /// module.
    Pointing,
    /// The orbital data record (task 110): an object with the optional keys `enabled` (whether the
    /// station may fetch elements from the network, off by default), `sources` (a list of objects
    /// with `id`, `name`, `url` and `format`), `refreshHours` and `warnAfterDays`. Edited by the
    /// Antenna Alignment module.
    OrbitalData,
}

impl FieldKind {
    /// Whether the value is a list of items.
    #[must_use]
    pub const fn is_list(self) -> bool {
        matches!(
            self,
            Self::NetworkList | Self::HostNameList | Self::SdrRemoteSources
        )
    }

    /// Whether the value is an object edited as a whole (its keys are data, not options).
    #[must_use]
    pub const fn is_map(self) -> bool {
        matches!(
            self,
            Self::ProfileOverrides
                | Self::SatelliteSelection
                | Self::SatelliteFrequencyOverrides
                | Self::SdrDevices
                | Self::SdrPlaybackFiles
                | Self::PipelineInstances
                | Self::RetentionPolicies
                | Self::EnhancementRules
                | Self::QualityHistory
                | Self::MetricsHistory
                | Self::AlertRules
                | Self::AlertNoise
                | Self::AlertChannels
                | Self::PublicGallery
                | Self::Watermark
                | Self::Station
                | Self::AntennaUnit
                | Self::Pointing
                | Self::OrbitalData
        )
    }
}

/// What one key or value of a list or map option is (task 203). The interface picks the control
/// from it; the rules stay those of the validation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    /// Free text up to `maxLength` bytes.
    Text,
    /// An identifier: lowercase letters, digits and hyphens, not starting with a hyphen, up to
    /// `maxLength` bytes.
    Identifier,
    /// A network in CIDR notation.
    Cidr,
    /// A host name.
    HostName,
    /// A frequency, a whole number of `unit` (hertz) between `minimum` and `maximum`.
    Frequency,
    /// The value of the profile parameter named by the key: a whole number or a flag, with the
    /// kind, unit, limits and profile default reported by the choice source.
    ParameterValue,
    /// A transmission of a satellite profile, written `<profile id>/<transmission id>`.
    TransmissionReference,
    /// An object entry with its own options (SDR device, playback file, pipeline instance),
    /// documented in `docs/operations/configuration.md`. When the entry's options are simple
    /// enough to be described, `options` lists them (metadata version 3).
    Entry,
    /// One of a fixed set of texts, listed in `values` (metadata version 3).
    Choice,
    /// A whole number between `minimum` and `maximum`, in `unit` when it has one (metadata
    /// version 3).
    Integer,
}

/// Where the interface reads the accepted choices of a key or value. Each source is an existing
/// endpoint; an entry stored in the file and absent from the source is still shown, as unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChoiceSource {
    /// The parameters of the performance profile: `profile.parameters` of
    /// `GET /api/v1/system/platform`.
    ProfileParameters,
    /// The pipelines that have a satellite selection: `selections[].pipelineId` of
    /// `GET /api/v1/satellites`.
    SatellitePipelines,
    /// The loaded satellite profiles: `profiles[].profile.id` of `GET /api/v1/satellites`.
    SatelliteProfiles,
    /// The transmissions of the loaded satellite profiles: `profiles[].profile.transmissions` of
    /// `GET /api/v1/satellites`, with their verified frequency.
    SatelliteTransmissions,
}

/// Metadata of the keys or the values of a list or map option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemDescriptor {
    /// What the item is.
    pub kind: ItemKind,
    /// Where the accepted choices are read, when they come from the system.
    pub choices: Option<ChoiceSource>,
    /// Smallest accepted number, for numbers.
    pub minimum: Option<i64>,
    /// Largest accepted number, for numbers.
    pub maximum: Option<i64>,
    /// Longest accepted text, in bytes.
    pub max_length: Option<usize>,
    /// Unit of a number, when it has one.
    pub unit: Option<&'static str>,
    /// The accepted texts, for a [`ItemKind::Choice`] (metadata version 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<&'static [&'static str]>,
    /// The options of an [`ItemKind::Entry`] that can be described, in the order a form shows
    /// them (metadata version 3).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<&'static [EntryOption]>,
}

impl ItemDescriptor {
    const fn new(kind: ItemKind) -> Self {
        Self {
            kind,
            choices: None,
            minimum: None,
            maximum: None,
            max_length: None,
            unit: None,
            values: None,
            options: None,
        }
    }
}

/// One option of an object entry (metadata version 3): its name and what its value is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryOption {
    /// The name of the option in the entry.
    pub name: &'static str,
    /// What its value is, with the limits the validation applies.
    pub item: ItemDescriptor,
}

/// Metadata of the items of a list or map option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemsDescriptor {
    /// The key of each entry, for a map; `None` for a list.
    pub key: Option<ItemDescriptor>,
    /// The value of each entry (the item itself, for a list).
    pub value: ItemDescriptor,
}

/// Metadata of one option.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldDescriptor {
    /// Key, `section.option`.
    pub key: &'static str,
    /// Value type.
    pub kind: FieldKind,
    /// Default value, as written in the file.
    pub default: Value,
    /// Smallest accepted number, for numbers.
    pub minimum: Option<i64>,
    /// Largest accepted number, for numbers.
    pub maximum: Option<i64>,
    /// Longest accepted text (or list item), in bytes.
    pub max_length: Option<usize>,
    /// Most entries accepted, for lists.
    pub max_items: Option<usize>,
    /// Unit of a number, when it has one.
    pub unit: Option<&'static str>,
    /// The keys and values of a list or map option (metadata version 2); `None` for the others.
    pub items: Option<ItemsDescriptor>,
    /// A change is stored at once but takes effect only after a restart.
    pub restart_required: bool,
    /// A change can interrupt or alter an ongoing reception.
    pub affects_reception: bool,
    /// Environment variable that overrides the option, if any.
    pub environment: Option<&'static str>,
    /// Translation key of the operator-facing description.
    pub description_key: &'static str,
    /// The value is a secret: it is never sent to the interface, which only learns whether it is
    /// set. No option is secret yet; the flag is the mechanism the first one (task 116) uses.
    pub secret: bool,
}

/// The static part of a descriptor; the default is read from [`Settings::default`].
struct Spec {
    key: &'static str,
    kind: FieldKind,
    minimum: Option<i64>,
    maximum: Option<i64>,
    max_length: Option<usize>,
    max_items: Option<usize>,
    unit: Option<&'static str>,
    items: Option<ItemsDescriptor>,
    restart_required: bool,
    affects_reception: bool,
    environment: Option<&'static str>,
    description_key: &'static str,
    secret: bool,
}

impl Spec {
    const fn new(key: &'static str, kind: FieldKind, description_key: &'static str) -> Self {
        Self {
            key,
            kind,
            minimum: None,
            maximum: None,
            max_length: None,
            max_items: None,
            unit: None,
            items: None,
            // Every option consumed so far is read once at startup.
            restart_required: true,
            affects_reception: false,
            environment: None,
            description_key,
            secret: false,
        }
    }
}

/// Longest path accepted, in bytes.
pub(crate) const MAX_PATH_BYTES: usize = 4096;
/// Most entries accepted in a list option.
pub(crate) const MAX_LIST_ENTRIES: usize = 64;
/// Longest network in CIDR notation accepted, in bytes (an IPv6 address, `/` and a prefix).
pub(crate) const MAX_CIDR_BYTES: usize = 49;
/// Longest host name accepted, in bytes.
pub(crate) const MAX_HOST_BYTES: usize = 253;

/// Longest frequency override key: two identifiers and the `/`.
const MAX_TRANSMISSION_REFERENCE_BYTES: usize = 2 * MAX_IDENTIFIER_BYTES + 1;

/// A frequency limit as a descriptor number; every limit is far below `i64::MAX`.
#[allow(clippy::cast_possible_wrap)]
const fn hertz(value: u64) -> i64 {
    value as i64
}

const fn list(value: ItemDescriptor) -> ItemsDescriptor {
    ItemsDescriptor { key: None, value }
}

const fn map(key: ItemDescriptor, value: ItemDescriptor) -> ItemsDescriptor {
    ItemsDescriptor {
        key: Some(key),
        value,
    }
}

/// An identifier, optionally chosen from a source.
const fn identifier(choices: Option<ChoiceSource>) -> ItemDescriptor {
    ItemDescriptor {
        choices,
        max_length: Some(MAX_IDENTIFIER_BYTES),
        ..ItemDescriptor::new(ItemKind::Identifier)
    }
}

/// Free text up to `max_length` bytes.
const fn text(max_length: usize) -> ItemDescriptor {
    ItemDescriptor {
        max_length: Some(max_length),
        ..ItemDescriptor::new(ItemKind::Text)
    }
}

const ENTRY: ItemDescriptor = ItemDescriptor::new(ItemKind::Entry);

/// The options of a raw playback file: the limits are those the validation applies
/// (`MAX_PLAYBACK_*` and `SAMPLE_FORMATS`, checked by a test).
const PLAYBACK_OPTIONS: &[EntryOption] = &[
    EntryOption {
        name: "path",
        item: text(crate::MAX_PLAYBACK_PATH_BYTES),
    },
    EntryOption {
        name: "format",
        item: ItemDescriptor {
            values: Some(crate::SAMPLE_FORMATS),
            ..ItemDescriptor::new(ItemKind::Choice)
        },
    },
    EntryOption {
        name: "sampleRate",
        item: ItemDescriptor {
            minimum: Some(1),
            maximum: Some(hertz(crate::MAX_PLAYBACK_SAMPLE_RATE)),
            unit: Some("sps"),
            ..ItemDescriptor::new(ItemKind::Integer)
        },
    },
    EntryOption {
        name: "frequencyHz",
        item: ItemDescriptor {
            minimum: Some(0),
            maximum: Some(hertz(crate::MAX_PLAYBACK_FREQUENCY_HZ)),
            unit: Some("Hz"),
            ..ItemDescriptor::new(ItemKind::Frequency)
        },
    },
];

const SPECS: &[Spec] = &[
    Spec {
        max_length: Some(MAX_PATH_BYTES),
        environment: Some(crate::env_names::DATA_DIR),
        ..Spec::new("general.dataDir", FieldKind::Path, "config.general.dataDir")
    },
    Spec {
        environment: Some(crate::env_names::LOG_LEVEL),
        ..Spec::new(
            "general.logLevel",
            FieldKind::Enumeration {
                values: &LogLevel::NAMES,
            },
            "config.general.logLevel",
        )
    },
    Spec {
        // Read at startup by the recovery after an unexpected shutdown (task 158).
        ..Spec::new(
            "general.resumeAfterUnexpectedShutdown",
            FieldKind::Boolean,
            "config.general.resumeAfterUnexpectedShutdown",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_CRASH_LOOP_LIMIT.cast_signed()),
        maximum: Some(crate::schema::MAX_CRASH_LOOP_LIMIT.cast_signed()),
        ..Spec::new(
            "general.crashLoopLimit",
            FieldKind::Integer,
            "config.general.crashLoopLimit",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_CRASH_LOOP_WINDOW_MINUTES.cast_signed()),
        maximum: Some(crate::schema::MAX_CRASH_LOOP_WINDOW_MINUTES.cast_signed()),
        unit: Some("min"),
        ..Spec::new(
            "general.crashLoopWindowMinutes",
            FieldKind::Integer,
            "config.general.crashLoopWindowMinutes",
        )
    },
    Spec {
        // Applied at once: the interface reads it from the server and switches language.
        restart_required: false,
        ..Spec::new(
            "interface.language",
            FieldKind::Enumeration {
                values: &InterfaceLanguage::NAMES,
            },
            "config.interface.language",
        )
    },
    // The administrator default of the dashboard and menu choices (ADR-044, task 407): applied at
    // once, only the file sets them; each person's own choice wins.
    Spec {
        restart_required: false,
        ..Spec::new(
            "interface.dashboardStyle",
            FieldKind::Enumeration {
                values: &crate::schema::DASHBOARD_STYLES,
            },
            "config.interface.dashboardStyle",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "interface.dashboardPreset",
            FieldKind::Enumeration {
                values: &crate::schema::DASHBOARD_PRESETS,
            },
            "config.interface.dashboardPreset",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "interface.theme",
            FieldKind::Enumeration {
                values: &crate::schema::THEMES,
            },
            "config.interface.theme",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "interface.density",
            FieldKind::Enumeration {
                values: &crate::schema::DENSITIES,
            },
            "config.interface.density",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "interface.menuVariant",
            FieldKind::Enumeration {
                values: &crate::schema::MENU_VARIANTS,
            },
            "config.interface.menuVariant",
        )
    },
    Spec {
        environment: Some(crate::env_names::LISTEN_ADDRESS),
        ..Spec::new(
            "network.listenAddress",
            FieldKind::IpAddress,
            "config.network.listenAddress",
        )
    },
    Spec {
        minimum: Some(1),
        maximum: Some(65535),
        environment: Some(crate::env_names::PORT),
        ..Spec::new("network.port", FieldKind::Integer, "config.network.port")
    },
    Spec {
        // Read when the authentication service starts (task 118).
        minimum: Some(crate::schema::MIN_SESSION_IDLE_MINUTES.cast_signed()),
        maximum: Some(crate::schema::MAX_SESSION_IDLE_MINUTES.cast_signed()),
        unit: Some("min"),
        ..Spec::new(
            "security.sessionIdleMinutes",
            FieldKind::Integer,
            "config.security.sessionIdleMinutes",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_SESSION_LIFETIME_DAYS.cast_signed()),
        maximum: Some(crate::schema::MAX_SESSION_LIFETIME_DAYS.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "security.sessionLifetimeDays",
            FieldKind::Integer,
            "config.security.sessionLifetimeDays",
        )
    },
    Spec {
        // Read when the server starts (task 120); 0 is the value of the performance profile.
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_WS_CONNECTIONS.cast_signed()),
        ..Spec::new(
            "security.wsMaxConnections",
            FieldKind::Integer,
            "config.security.wsMaxConnections",
        )
    },
    Spec {
        minimum: Some(1),
        maximum: Some(crate::schema::MAX_WS_CONNECTIONS.cast_signed()),
        ..Spec::new(
            "security.wsMaxConnectionsPerUser",
            FieldKind::Integer,
            "config.security.wsMaxConnectionsPerUser",
        )
    },
    Spec {
        minimum: Some(1),
        maximum: Some(crate::schema::MAX_WS_CONNECTIONS.cast_signed()),
        ..Spec::new(
            "security.wsMaxConnectionsPerAddress",
            FieldKind::Integer,
            "config.security.wsMaxConnectionsPerAddress",
        )
    },
    Spec {
        // Read when the server starts (task 121). Off only with a loopback listening address
        // (cross-field rule).
        ..Spec::new(
            "security.rateLimitEnabled",
            FieldKind::Boolean,
            "config.security.rateLimitEnabled",
        )
    },
    Spec {
        // 0 is the value of the performance profile; another value below the floor is refused by
        // a cross-field rule.
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_RATE_LIMIT_READ_PER_MINUTE.cast_signed()),
        ..Spec::new(
            "security.rateLimitReadPerMinute",
            FieldKind::Integer,
            "config.security.rateLimitReadPerMinute",
        )
    },
    Spec {
        // 0 is the value of the performance profile; another value below the floor is refused by
        // a cross-field rule.
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_RATE_LIMIT_WRITE_PER_MINUTE.cast_signed()),
        ..Spec::new(
            "security.rateLimitWritePerMinute",
            FieldKind::Integer,
            "config.security.rateLimitWritePerMinute",
        )
    },
    Spec {
        // 0 is the value of the performance profile; another value below the floor is refused by
        // a cross-field rule.
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_RATE_LIMIT_HEAVY_PER_MINUTE.cast_signed()),
        ..Spec::new(
            "security.rateLimitHeavyPerMinute",
            FieldKind::Integer,
            "config.security.rateLimitHeavyPerMinute",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_RATE_LIMIT_BURST_SECONDS.cast_signed()),
        maximum: Some(crate::schema::MAX_RATE_LIMIT_BURST_SECONDS.cast_signed()),
        unit: Some("s"),
        ..Spec::new(
            "security.rateLimitBurstSeconds",
            FieldKind::Integer,
            "config.security.rateLimitBurstSeconds",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_HTTP_HEADER_READ_TIMEOUT_SECONDS.cast_signed()),
        maximum: Some(crate::schema::MAX_HTTP_HEADER_READ_TIMEOUT_SECONDS.cast_signed()),
        unit: Some("s"),
        ..Spec::new(
            "security.httpHeaderReadTimeoutSeconds",
            FieldKind::Integer,
            "config.security.httpHeaderReadTimeoutSeconds",
        )
    },
    Spec {
        minimum: Some(crate::schema::MIN_HTTP_MAX_CONNECTIONS.cast_signed()),
        maximum: Some(crate::schema::MAX_HTTP_MAX_CONNECTIONS.cast_signed()),
        ..Spec::new(
            "security.httpMaxConnections",
            FieldKind::Integer,
            "config.security.httpMaxConnections",
        )
    },
    Spec {
        max_items: Some(MAX_LIST_ENTRIES),
        max_length: Some(MAX_HOST_BYTES),
        items: Some(list(ItemDescriptor {
            max_length: Some(MAX_HOST_BYTES),
            ..ItemDescriptor::new(ItemKind::HostName)
        })),
        environment: Some(crate::env_names::ALLOWED_HOSTS),
        ..Spec::new(
            "network.allowedHosts",
            FieldKind::HostNameList,
            "config.network.allowedHosts",
        )
    },
    Spec {
        // Read once, when the server binds (task 124).
        ..Spec::new(
            "network.https",
            FieldKind::Enumeration {
                values: &HttpsMode::NAMES,
            },
            "config.network.https",
        )
    },
    Spec {
        max_length: Some(MAX_TLS_PATH_BYTES),
        ..Spec::new(
            "network.certificateFile",
            FieldKind::Text,
            "config.network.certificateFile",
        )
    },
    Spec {
        max_length: Some(MAX_TLS_PATH_BYTES),
        ..Spec::new(
            "network.privateKeyFile",
            FieldKind::Text,
            "config.network.privateKeyFile",
        )
    },
    Spec {
        minimum: Some(0),
        maximum: Some(65535),
        ..Spec::new(
            "network.httpRedirectPort",
            FieldKind::Integer,
            "config.network.httpRedirectPort",
        )
    },
    Spec {
        minimum: Some(0),
        maximum: Some(65535),
        ..Spec::new(
            "network.phoneHttpsPort",
            FieldKind::Integer,
            "config.network.phoneHttpsPort",
        )
    },
    Spec {
        max_items: Some(MAX_LIST_ENTRIES),
        items: Some(list(ItemDescriptor {
            max_length: Some(MAX_CIDR_BYTES),
            ..ItemDescriptor::new(ItemKind::Cidr)
        })),
        ..Spec::new(
            "network.trustedProxies",
            FieldKind::NetworkList,
            "config.network.trustedProxies",
        )
    },
    Spec {
        items: Some(map(
            ItemDescriptor {
                choices: Some(ChoiceSource::ProfileParameters),
                ..ItemDescriptor::new(ItemKind::Text)
            },
            ItemDescriptor {
                choices: Some(ChoiceSource::ProfileParameters),
                ..ItemDescriptor::new(ItemKind::ParameterValue)
            },
        )),
        environment: Some(crate::env_names::PROFILE_OVERRIDES),
        // Buffer, queue and thread sizing of the acquisition and processing path.
        affects_reception: true,
        ..Spec::new(
            "processing.profileOverrides",
            FieldKind::ProfileOverrides,
            "config.processing.profileOverrides",
        )
    },
    Spec {
        // Read by the device manager when it starts. The limits are those of
        // `MIN_SCAN_INTERVAL_SECONDS` and `MAX_SCAN_INTERVAL_SECONDS` (checked by a test).
        minimum: Some(1),
        maximum: Some(60),
        unit: Some("s"),
        ..Spec::new(
            "sdr.scanIntervalSeconds",
            FieldKind::Integer,
            "config.sdr.scanIntervalSeconds",
        )
    },
    Spec {
        // Read by the device manager when it starts.
        ..Spec::new(
            "sdr.simulatedDevicesEnabled",
            FieldKind::Boolean,
            "config.sdr.simulatedDevicesEnabled",
        )
    },
    Spec {
        // Read by the device manager when it starts. The limits are those of
        // `MAX_CONNECTED_DEVICES` (checked by a test).
        minimum: Some(1),
        maximum: Some(8),
        ..Spec::new(
            "sdr.maxConnectedDevices",
            FieldKind::Integer,
            "config.sdr.maxConnectedDevices",
        )
    },
    Spec {
        // Read when a device connects; the device manager writes the applied settings here.
        restart_required: false,
        max_items: Some(MAX_DEVICE_ENTRIES),
        max_length: Some(MAX_DEVICE_ID_BYTES),
        items: Some(map(text(MAX_DEVICE_ID_BYTES), ENTRY)),
        // Settings and reconnection policy of the receivers.
        affects_reception: true,
        ..Spec::new("sdr.devices", FieldKind::SdrDevices, "config.sdr.devices")
    },
    Spec {
        // Applied without a restart (ADR-034 decision 1): the device manager reads the list at
        // each scan and at each connection; the API refuses a change that reaches an owned source.
        restart_required: false,
        max_items: Some(crate::MAX_REMOTE_SOURCES),
        items: Some(list(ENTRY)),
        // A source a reception reads from is a receiver.
        affects_reception: true,
        ..Spec::new(
            "sdr.remoteSources",
            FieldKind::SdrRemoteSources,
            "config.sdr.remoteSources",
        )
    },
    Spec {
        // Applied when saved (task 232, ADR-023): the instance manager registers the added
        // instances and those that changed or were removed while not running; a running one is
        // marked "restart needed". The instance manager writes the parameter values changed from
        // the interface.
        restart_required: false,
        max_items: Some(crate::MAX_PIPELINE_INSTANCES),
        max_length: Some(crate::MAX_IDENTIFIER_BYTES),
        items: Some(map(identifier(None), ENTRY)),
        // Instances decide what is received.
        affects_reception: true,
        ..Spec::new(
            "pipelines.instances",
            FieldKind::PipelineInstances,
            "config.pipelines.instances",
        )
    },
    Spec {
        // Read when a pipeline instance is built: the product store switches directory at the
        // start of an instance, when no other is running.
        restart_required: false,
        max_length: Some(MAX_PATH_BYTES),
        ..Spec::new(
            "storage.productsDir",
            FieldKind::Path,
            "config.storage.productsDir",
        )
    },
    Spec {
        // Read by the product store when a pipeline instance is built (task 087): the guard
        // takes the new value when a reception starts. 0 turns the guard off.
        restart_required: false,
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_MIN_FREE_MIB.cast_signed()),
        unit: Some("MiB"),
        ..Spec::new(
            "storage.minFreeMib",
            FieldKind::Integer,
            "config.storage.minFreeMib",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepOnlyImages",
            FieldKind::Boolean,
            "config.storage.keepOnlyImages",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepOriginalImageFiles",
            FieldKind::Boolean,
            "config.storage.keepOriginalImageFiles",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepEmwinText",
            FieldKind::Boolean,
            "config.storage.keepEmwinText",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepEmwinGraphics",
            FieldKind::Boolean,
            "config.storage.keepEmwinGraphics",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepTextMessages",
            FieldKind::Boolean,
            "config.storage.keepTextMessages",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepDcsFiles",
            FieldKind::Boolean,
            "config.storage.keepDcsFiles",
        )
    },
    Spec {
        // Read when a pipeline instance is built (task 255): a change applies at its next start;
        // a running reception keeps what it stores.
        restart_required: false,
        ..Spec::new(
            "storage.keepOtherFiles",
            FieldKind::Boolean,
            "config.storage.keepOtherFiles",
        )
    },
    Spec {
        // Read by the retention at each evaluation (task 171): a change applies to the next run.
        // Edited through the retention commands, which create a policy disabled and enable it
        // only after its preview.
        restart_required: false,
        max_items: Some(crate::schema::MAX_RETENTION_POLICIES),
        max_length: Some(crate::MAX_IDENTIFIER_BYTES),
        items: Some(map(identifier(None), ENTRY)),
        ..Spec::new(
            "storage.retentionPolicies",
            FieldKind::RetentionPolicies,
            "config.storage.retentionPolicies",
        )
    },
    Spec {
        // Read by the retention scheduler before each wait (task 171).
        restart_required: false,
        minimum: Some(crate::schema::MIN_RETENTION_INTERVAL_MINUTES.cast_signed()),
        maximum: Some(crate::schema::MAX_RETENTION_INTERVAL_MINUTES.cast_signed()),
        unit: Some("min"),
        ..Spec::new(
            "storage.retentionIntervalMinutes",
            FieldKind::Integer,
            "config.storage.retentionIntervalMinutes",
        )
    },
    Spec {
        // Read by the backup scheduler at each check (task 030): a change applies to the next
        // automatic backup. 0 turns the automatic backup off.
        restart_required: false,
        minimum: Some(0),
        maximum: Some(crate::schema::MAX_BACKUP_INTERVAL_HOURS.cast_signed()),
        unit: Some("h"),
        ..Spec::new(
            "storage.backupIntervalHours",
            FieldKind::Integer,
            "config.storage.backupIntervalHours",
        )
    },
    Spec {
        // Read after each automatic backup (task 030).
        restart_required: false,
        minimum: Some(1),
        maximum: Some(crate::schema::MAX_BACKUP_KEEP.cast_signed()),
        ..Spec::new(
            "storage.backupKeep",
            FieldKind::Integer,
            "config.storage.backupKeep",
        )
    },
    Spec {
        // Read by the bulletin worker at each cycle (task 212): a change applies to the next one.
        restart_required: false,
        minimum: Some(crate::schema::BULLETIN_BUDGET_MIB.0.cast_signed()),
        maximum: Some(crate::schema::BULLETIN_BUDGET_MIB.1.cast_signed()),
        unit: Some("MiB"),
        ..Spec::new(
            "storage.bulletinBudgetMib",
            FieldKind::Integer,
            "config.storage.bulletinBudgetMib",
        )
    },
    Spec {
        // Read by the bulletin worker at each cycle (task 212).
        restart_required: false,
        minimum: Some(crate::schema::BULLETIN_ALERT_GRACE_DAYS.0.cast_signed()),
        maximum: Some(crate::schema::BULLETIN_ALERT_GRACE_DAYS.1.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "storage.bulletinAlertGraceDays",
            FieldKind::Integer,
            "config.storage.bulletinAlertGraceDays",
        )
    },
    Spec {
        // Read by the bulletin worker at each cycle (task 212); applies to bulletins stored afterwards.
        restart_required: false,
        minimum: Some(crate::schema::BULLETIN_FOLLOW_DAYS.0.cast_signed()),
        maximum: Some(crate::schema::BULLETIN_FOLLOW_DAYS.1.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "storage.bulletinFollowDays",
            FieldKind::Integer,
            "config.storage.bulletinFollowDays",
        )
    },
    Spec {
        // Read by the bulletin worker at each cycle (task 212).
        restart_required: false,
        minimum: Some(crate::schema::BULLETIN_MAX_EVENT_DAYS.0.cast_signed()),
        maximum: Some(crate::schema::BULLETIN_MAX_EVENT_DAYS.1.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "storage.bulletinMaxEventDays",
            FieldKind::Integer,
            "config.storage.bulletinMaxEventDays",
        )
    },
    Spec {
        // Comma-separated retention keys (task 212); read by the bulletin worker at each cycle.
        restart_required: false,
        max_length: Some(crate::schema::MAX_BULLETIN_FOLLOW_TEXT_BYTES),
        ..Spec::new(
            "storage.bulletinFollow",
            FieldKind::Text,
            "config.storage.bulletinFollow",
        )
    },
    Spec {
        // Comma-separated class names (task 212); read by the bulletin worker at each cycle.
        restart_required: false,
        max_length: Some(crate::schema::MAX_BULLETIN_DROP_TEXT_BYTES),
        ..Spec::new(
            "storage.bulletinDropClasses",
            FieldKind::Text,
            "config.storage.bulletinDropClasses",
        )
    },
    Spec {
        // Read by the text index at each push (task 376): off, new records are not taken.
        restart_required: false,
        ..Spec::new(
            "storage.textIndexEnabled",
            FieldKind::Boolean,
            "config.storage.textIndexEnabled",
        )
    },
    Spec {
        // Read by the text index writer at each step (task 376); 0 is refused.
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_FLUSH_SECONDS.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_FLUSH_SECONDS.1.cast_signed()),
        unit: Some("s"),
        ..Spec::new(
            "storage.textIndexFlushSeconds",
            FieldKind::Integer,
            "config.storage.textIndexFlushSeconds",
        )
    },
    Spec {
        // Read by the text index writer at each step (task 376).
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_FLUSH_BATCH.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_FLUSH_BATCH.1.cast_signed()),
        unit: Some("records"),
        ..Spec::new(
            "storage.textIndexFlushBatch",
            FieldKind::Integer,
            "config.storage.textIndexFlushBatch",
        )
    },
    Spec {
        // Read by the text index at each push (task 376).
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_BUFFER_RECORDS.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_BUFFER_RECORDS.1.cast_signed()),
        unit: Some("records"),
        ..Spec::new(
            "storage.textIndexBufferRecords",
            FieldKind::Integer,
            "config.storage.textIndexBufferRecords",
        )
    },
    Spec {
        // Read by the text index at each push (task 376).
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_BUFFER_MIB.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_BUFFER_MIB.1.cast_signed()),
        unit: Some("MiB"),
        ..Spec::new(
            "storage.textIndexBufferMib",
            FieldKind::Integer,
            "config.storage.textIndexBufferMib",
        )
    },
    Spec {
        // Read by the text index retention (task 376); 0 follows the bulletin tiers.
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_BULLETIN_DAYS.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_BULLETIN_DAYS.1.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "storage.textIndexBulletinDays",
            FieldKind::Integer,
            "config.storage.textIndexBulletinDays",
        )
    },
    Spec {
        // Read by the text index retention (task 376).
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_DCS_DAYS.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_DCS_DAYS.1.cast_signed()),
        unit: Some("d"),
        ..Spec::new(
            "storage.textIndexDcsDays",
            FieldKind::Integer,
            "config.storage.textIndexDcsDays",
        )
    },
    Spec {
        // Read by the DCS handler at each file (task 377); off, only the platforms of the filter file.
        restart_required: false,
        ..Spec::new(
            "storage.textIndexDcsAllPlatforms",
            FieldKind::Boolean,
            "config.storage.textIndexDcsAllPlatforms",
        )
    },
    Spec {
        // Read by the DCS handler at each file (task 377); reloaded when its modification time changes.
        restart_required: false,
        max_length: Some(crate::schema::MAX_DCS_FILTER_FILE_BYTES),
        ..Spec::new(
            "storage.textIndexDcsFilterFile",
            FieldKind::Text,
            "config.storage.textIndexDcsFilterFile",
        )
    },
    Spec {
        // Read by the text index retention (task 376): the oldest rows go first.
        restart_required: false,
        minimum: Some(crate::schema::TEXT_INDEX_MAX_MIB.0.cast_signed()),
        maximum: Some(crate::schema::TEXT_INDEX_MAX_MIB.1.cast_signed()),
        unit: Some("MiB"),
        ..Spec::new(
            "storage.textIndexMaxMib",
            FieldKind::Integer,
            "config.storage.textIndexMaxMib",
        )
    },
    Spec {
        // Read when a thumbnail is made (task 089); thumbnails already made keep their size until
        // they are regenerated.
        restart_required: false,
        minimum: Some(crate::schema::MIN_THUMBNAIL_SIZE.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_THUMBNAIL_SIZE.cast_signed() as i64),
        unit: Some("px"),
        ..Spec::new(
            "images.thumbnailSize",
            FieldKind::Integer,
            "config.images.thumbnailSize",
        )
    },
    // The rendition options (task 219) are read each time a preview or a tile pyramid is made or
    // asked for: a change applies to the next one, and files made with other settings are not
    // served any more (the preview carries its settings in its name, the pyramid in its manifest).
    Spec {
        restart_required: false,
        minimum: Some(crate::schema::MIN_PREVIEW_MAX_SIDE.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_PREVIEW_MAX_SIDE.cast_signed() as i64),
        unit: Some("px"),
        ..Spec::new(
            "images.previewMaxSide",
            FieldKind::Integer,
            "config.images.previewMaxSide",
        )
    },
    Spec {
        // One of `TILE_SIZES`; the range is the smallest and the largest of them and the
        // cross-field rule refuses what lies between.
        restart_required: false,
        minimum: Some(crate::schema::TILE_SIZES[0].cast_signed() as i64),
        maximum: Some(crate::schema::TILE_SIZES[1].cast_signed() as i64),
        unit: Some("px"),
        ..Spec::new(
            "images.tileSize",
            FieldKind::Integer,
            "config.images.tileSize",
        )
    },
    Spec {
        restart_required: false,
        minimum: Some(crate::schema::MIN_JPEG_QUALITY as i64),
        maximum: Some(crate::schema::MAX_JPEG_QUALITY as i64),
        ..Spec::new(
            "images.jpegQuality",
            FieldKind::Integer,
            "config.images.jpegQuality",
        )
    },
    Spec {
        // Read by the daily tile sweep.
        restart_required: false,
        minimum: Some(crate::schema::MIN_TILES_KEEP_DAYS.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_TILES_KEEP_DAYS.cast_signed() as i64),
        unit: Some("days"),
        ..Spec::new(
            "images.tilesKeepDays",
            FieldKind::Integer,
            "config.images.tilesKeepDays",
        )
    },
    Spec {
        // Read by the series resource of the image animation (task 221) at each request.
        restart_required: false,
        minimum: Some(crate::schema::MIN_ANIMATION_MAX_FRAMES.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_ANIMATION_MAX_FRAMES.cast_signed() as i64),
        ..Spec::new(
            "images.animationMaxFrames",
            FieldKind::Integer,
            "config.images.animationMaxFrames",
        )
    },
    Spec {
        // Read when an export is asked for and when the Configuration page asks what MP4 needs
        // (task 222): the program is probed again when the path changes.
        restart_required: false,
        max_length: Some(crate::schema::MAX_FFMPEG_PATH_BYTES),
        ..Spec::new(
            "images.animationFfmpegPath",
            FieldKind::Text,
            "config.images.animationFfmpegPath",
        )
    },
    Spec {
        // Read by the export job at each file it writes (task 222).
        restart_required: false,
        minimum: Some(crate::schema::MIN_ANIMATION_MAX_EXPORT_MIB.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_ANIMATION_MAX_EXPORT_MIB.cast_signed() as i64),
        unit: Some("MiB"),
        ..Spec::new(
            "images.animationMaxExportMib",
            FieldKind::Integer,
            "config.images.animationMaxExportMib",
        )
    },
    // The easy mode of the colour images (task 252) is read by the runner at each event: a
    // change applies to the next image that arrives.
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.colourFalseColour",
            FieldKind::Boolean,
            "config.images.colourFalseColour",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.colourInfrared",
            FieldKind::Boolean,
            "config.images.colourInfrared",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.colourRegionFd",
            FieldKind::Boolean,
            "config.images.colourRegionFd",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.colourRegionM1",
            FieldKind::Boolean,
            "config.images.colourRegionM1",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.colourRegionM2",
            FieldKind::Boolean,
            "config.images.colourRegionM2",
        )
    },
    Spec {
        restart_required: false,
        minimum: Some(crate::schema::MIN_COLOUR_WAIT_MINUTES.cast_signed() as i64),
        maximum: Some(crate::schema::MAX_COLOUR_WAIT_MINUTES.cast_signed() as i64),
        unit: Some("min"),
        ..Spec::new(
            "images.colourWaitMinutes",
            FieldKind::Integer,
            "config.images.colourWaitMinutes",
        )
    },
    // The automatic enhanced products (task 249) are read by the runner at each event: a change
    // applies to the next image that arrives. The rules are edited through their own commands.
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.enhancedProducts",
            FieldKind::Boolean,
            "config.images.enhancedProducts",
        )
    },
    Spec {
        restart_required: false,
        max_items: Some(crate::schema::MAX_ENHANCEMENT_RULES),
        max_length: Some(crate::MAX_IDENTIFIER_BYTES),
        items: Some(map(identifier(None), ENTRY)),
        ..Spec::new(
            "images.enhancementRules",
            FieldKind::EnhancementRules,
            "config.images.enhancementRules",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeColour",
            FieldKind::Boolean,
            "config.images.simpleTypeColour",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeClouds",
            FieldKind::Boolean,
            "config.images.simpleTypeClouds",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeMoisture",
            FieldKind::Boolean,
            "config.images.simpleTypeMoisture",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeStorms",
            FieldKind::Boolean,
            "config.images.simpleTypeStorms",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeSeaTemperature",
            FieldKind::Boolean,
            "config.images.simpleTypeSeaTemperature",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeGroundTemperature",
            FieldKind::Boolean,
            "config.images.simpleTypeGroundTemperature",
        )
    },
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.simpleTypeCloudHeight",
            FieldKind::Boolean,
            "config.images.simpleTypeCloudHeight",
        )
    },
    // Read when a pipeline instance is built (task 256), like the kinds stored: a change applies
    // at its next start; a running reception keeps what it does.
    Spec {
        restart_required: false,
        ..Spec::new(
            "images.discardIncomplete",
            FieldKind::Boolean,
            "config.images.discardIncomplete",
        )
    },
    Spec {
        restart_required: false,
        minimum: Some(crate::schema::MIN_MINIMUM_COMPLETE_PERCENT as i64),
        maximum: Some(crate::schema::MAX_MINIMUM_COMPLETE_PERCENT as i64),
        unit: Some("%"),
        ..Spec::new(
            "images.minimumCompletePercent",
            FieldKind::Integer,
            "config.images.minimumCompletePercent",
        )
    },
    Spec {
        // Read by the public gallery routes at each request (task 274): a change applies at once.
        // The object is edited as a whole by its panel.
        restart_required: false,
        max_items: Some(5),
        max_length: Some(crate::schema::MAX_PUBLIC_GALLERY_SELECTOR_BYTES),
        items: Some(map(text(32), ENTRY)),
        ..Spec::new(
            "images.publicGallery",
            FieldKind::PublicGallery,
            "config.images.publicGallery",
        )
    },
    Spec {
        // Read when an image is marked and when a marked file is asked for (task 394, ADR-043): a
        // change applies at once. The object is edited as a whole by its panel.
        restart_required: false,
        max_items: Some(7),
        max_length: Some(crate::schema::MAX_WATERMARK_TEXT_CHARS),
        items: Some(map(text(32), ENTRY)),
        ..Spec::new(
            "images.watermark",
            FieldKind::Watermark,
            "config.images.watermark",
        )
    },
    Spec {
        // Read by the quality history recorder at each monitoring period (task 226): a change
        // applies at once. The object is edited as a whole.
        restart_required: false,
        max_items: Some(3),
        max_length: Some(crate::schema::MAX_QUALITY_PREFIX_BYTES),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "monitoring.qualityHistory",
            FieldKind::QualityHistory,
            "config.monitoring.qualityHistory",
        )
    },
    Spec {
        // Read by the metrics history at every sampling moment (task 406): a change applies at
        // once. The object is edited as a whole.
        restart_required: false,
        max_items: Some(3),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "monitoring.metricsHistory",
            FieldKind::MetricsHistory,
            "config.monitoring.metricsHistory",
        )
    },
    Spec {
        // Read by the alert evaluation when the configuration changes (task 311, ADR-039): a
        // change applies at once. Both objects are edited as a whole.
        restart_required: false,
        max_items: Some(crate::schema::MAX_ALERT_RULES),
        items: Some(map(identifier(None), ENTRY)),
        ..Spec::new("alerts.rules", FieldKind::AlertRules, "config.alerts.rules")
    },
    Spec {
        restart_required: false,
        max_items: Some(4),
        items: Some(map(text(32), ENTRY)),
        ..Spec::new("alerts.noise", FieldKind::AlertNoise, "config.alerts.noise")
    },
    Spec {
        // Read at each delivery (task 318): a change applies at once. Edited as a whole.
        restart_required: false,
        max_items: Some(1),
        items: Some(map(text(32), ENTRY)),
        ..Spec::new(
            "alerts.channels",
            FieldKind::AlertChannels,
            "config.alerts.channels",
        )
    },
    Spec {
        // Read when a calculation needs the location: a change applies at once. The object is
        // edited as a whole, by the Antenna Alignment module.
        restart_required: false,
        max_items: Some(7),
        max_length: Some(crate::schema::MAX_STATION_NOTES_CHARS),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "antenna.station",
            FieldKind::Station,
            "config.antenna.station",
        )
    },
    Spec {
        // Equipment data for the alignment page: a change applies at once. The object is edited
        // as a whole, by the Antenna Alignment module.
        restart_required: false,
        max_items: Some(9),
        max_length: Some(crate::schema::MAX_ANTENNA_NOTES_CHARS),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "antenna.antenna",
            FieldKind::AntennaUnit,
            "config.antenna.antenna",
        )
    },
    Spec {
        // The satellite to point at and the operator's own satellites: a change applies at once.
        // The object is edited as a whole, by the Antenna Alignment module.
        restart_required: false,
        max_items: Some(6),
        max_length: Some(crate::schema::MAX_POINTING_NOTES_CHARS),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "antenna.pointing",
            FieldKind::Pointing,
            "config.antenna.pointing",
        )
    },
    Spec {
        // Sources and refresh of the orbital elements: a change applies at once. The object is
        // edited as a whole, by the Antenna Alignment module.
        restart_required: false,
        max_items: Some(4),
        max_length: Some(crate::schema::MAX_ORBITAL_URL_BYTES),
        items: Some(map(text(16), ENTRY)),
        ..Spec::new(
            "antenna.orbitalData",
            FieldKind::OrbitalData,
            "config.antenna.orbitalData",
        )
    },
    // The database options (task 154, ADR-024) are read once, when the store opens at startup: a
    // change applies at the next start and never moves data.
    Spec::new(
        "database.backend",
        FieldKind::Enumeration {
            values: &DatabaseBackend::NAMES,
        },
        "config.database.backend",
    ),
    Spec {
        max_length: Some(MAX_PATH_BYTES),
        ..Spec::new(
            "database.sqliteFile",
            FieldKind::Path,
            "config.database.sqliteFile",
        )
    },
    Spec {
        max_length: Some(MAX_HOST_BYTES),
        ..Spec::new("database.host", FieldKind::Text, "config.database.host")
    },
    Spec {
        minimum: Some(0),
        maximum: Some(65_535),
        ..Spec::new("database.port", FieldKind::Integer, "config.database.port")
    },
    Spec {
        max_length: Some(MAX_DATABASE_NAME_BYTES),
        ..Spec::new("database.name", FieldKind::Text, "config.database.name")
    },
    Spec {
        max_length: Some(MAX_DATABASE_USER_BYTES),
        ..Spec::new("database.user", FieldKind::Text, "config.database.user")
    },
    Spec::new(
        "database.tlsMode",
        FieldKind::Enumeration {
            values: &TlsMode::NAMES,
        },
        "config.database.tlsMode",
    ),
    Spec {
        max_length: Some(MAX_PATH_BYTES),
        ..Spec::new("database.caFile", FieldKind::Text, "config.database.caFile")
    },
    Spec {
        minimum: Some(MIN_CONNECT_TIMEOUT_SECONDS.cast_signed()),
        maximum: Some(MAX_CONNECT_TIMEOUT_SECONDS.cast_signed()),
        unit: Some("s"),
        ..Spec::new(
            "database.connectTimeoutSeconds",
            FieldKind::Integer,
            "config.database.connectTimeoutSeconds",
        )
    },
    Spec {
        // Read when a pipeline instance is built: a change applies at its next start.
        restart_required: false,
        ..Spec::new(
            "plugins.goesHritStoreLritFiles",
            FieldKind::Boolean,
            "config.plugins.goesHritStoreLritFiles",
        )
    },
    Spec {
        // Read by the composition root when it starts (the file source is configured once).
        max_items: Some(crate::MAX_PLAYBACK_FILES),
        max_length: Some(crate::MAX_PLAYBACK_PATH_BYTES),
        items: Some(map(
            text(MAX_PLAYBACK_NAME_BYTES),
            ItemDescriptor {
                options: Some(PLAYBACK_OPTIONS),
                ..ENTRY
            },
        )),
        ..Spec::new(
            "sdr.playbackFiles",
            FieldKind::SdrPlaybackFiles,
            "config.sdr.playbackFiles",
        )
    },
    Spec {
        // Read when a pipeline is assembled; the selection screen applies it at once.
        restart_required: false,
        max_items: Some(MAX_SATELLITE_ENTRIES),
        max_length: Some(MAX_IDENTIFIER_BYTES),
        items: Some(map(
            identifier(Some(ChoiceSource::SatellitePipelines)),
            identifier(Some(ChoiceSource::SatelliteProfiles)),
        )),
        // Changing the satellite of a running pipeline changes what is received.
        affects_reception: true,
        ..Spec::new(
            "satellites.selection",
            FieldKind::SatelliteSelection,
            "config.satellites.selection",
        )
    },
    Spec {
        restart_required: false,
        max_items: Some(MAX_SATELLITE_ENTRIES),
        minimum: Some(hertz(MIN_FREQUENCY_HZ)),
        maximum: Some(hertz(MAX_FREQUENCY_HZ)),
        unit: Some("Hz"),
        items: Some(map(
            ItemDescriptor {
                choices: Some(ChoiceSource::SatelliteTransmissions),
                max_length: Some(MAX_TRANSMISSION_REFERENCE_BYTES),
                ..ItemDescriptor::new(ItemKind::TransmissionReference)
            },
            ItemDescriptor {
                minimum: Some(hertz(MIN_FREQUENCY_HZ)),
                maximum: Some(hertz(MAX_FREQUENCY_HZ)),
                unit: Some("Hz"),
                ..ItemDescriptor::new(ItemKind::Frequency)
            },
        )),
        affects_reception: true,
        ..Spec::new(
            "satellites.frequencyOverrides",
            FieldKind::SatelliteFrequencyOverrides,
            "config.satellites.frequencyOverrides",
        )
    },
];

/// Descriptors of every option of the document, in schema order.
#[must_use]
pub fn fields() -> Vec<FieldDescriptor> {
    let defaults = Settings::default().to_value().unwrap_or(Value::Null);
    SPECS
        .iter()
        .map(|spec| FieldDescriptor {
            key: spec.key,
            kind: spec.kind,
            default: value_at(&defaults, spec.key)
                .cloned()
                .unwrap_or(Value::Null),
            minimum: spec.minimum,
            maximum: spec.maximum,
            max_length: spec.max_length,
            max_items: spec.max_items,
            unit: spec.unit,
            items: spec.items,
            restart_required: spec.restart_required,
            affects_reception: spec.affects_reception,
            environment: spec.environment,
            description_key: spec.description_key,
            secret: spec.secret,
        })
        .collect()
}

/// Descriptor of the option with the given key.
#[must_use]
pub fn field(key: &str) -> Option<FieldDescriptor> {
    fields().into_iter().find(|field| field.key == key)
}

/// Value at a dotted key (`section.option`) of a document.
pub(crate) fn value_at<'a>(document: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(document, |value, part| value.get(part))
}

/// Restart-required options whose value differs between two documents, in schema order.
pub(crate) fn restart_keys(effective: &Settings, stored: &Settings) -> Vec<&'static str> {
    let (Ok(effective), Ok(stored)) = (effective.to_value(), stored.to_value()) else {
        return Vec::new();
    };
    SPECS
        .iter()
        .filter(|spec| spec.restart_required)
        .filter(|spec| value_at(&effective, spec.key) != value_at(&stored, spec.key))
        .map(|spec| spec.key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SCHEMA_VERSION_KEY;

    /// Every option key of a document: the dotted path of each value that is not an object, and
    /// of the options whose value is an object.
    fn leaf_keys(prefix: &str, value: &Value, keys: &mut Vec<String>) {
        let object_option = fields().iter().any(|f| f.key == prefix && f.kind.is_map());
        match value {
            Value::Object(_) if object_option => keys.push(prefix.to_owned()),
            Value::Object(map) => {
                for (name, child) in map {
                    let key = if prefix.is_empty() {
                        name.clone()
                    } else {
                        format!("{prefix}.{name}")
                    };
                    leaf_keys(&key, child, keys);
                }
            }
            _ => keys.push(prefix.to_owned()),
        }
    }

    #[test]
    fn playback_entry_options_carry_the_limits_of_the_validation() {
        let items = field("sdr.playbackFiles").unwrap().items.unwrap();
        let options = items.value.options.unwrap();
        let names: Vec<&str> = options.iter().map(|option| option.name).collect();
        assert_eq!(names, ["path", "format", "sampleRate", "frequencyHz"]);
        let by = |name: &str| options.iter().find(|o| o.name == name).unwrap().item;
        assert_eq!(by("path").max_length, Some(crate::MAX_PLAYBACK_PATH_BYTES));
        assert_eq!(by("format").kind, ItemKind::Choice);
        assert_eq!(by("format").values, Some(crate::SAMPLE_FORMATS));
        assert_eq!(
            by("sampleRate").maximum,
            Some(hertz(crate::MAX_PLAYBACK_SAMPLE_RATE))
        );
        assert_eq!(
            by("frequencyHz").maximum,
            Some(hertz(crate::MAX_PLAYBACK_FREQUENCY_HZ))
        );
        assert_eq!(
            items.key.unwrap().max_length,
            Some(crate::MAX_PLAYBACK_NAME_BYTES)
        );
    }

    #[test]
    fn every_option_has_exactly_one_descriptor_and_every_descriptor_an_option() {
        let document = Settings::default().to_value().unwrap();
        let mut options = Vec::new();
        leaf_keys("", &document, &mut options);
        options.retain(|key| key != SCHEMA_VERSION_KEY);
        let described: Vec<&str> = fields().iter().map(|f| f.key).collect();
        for option in &options {
            assert_eq!(
                described.iter().filter(|k| *k == option).count(),
                1,
                "option `{option}` needs exactly one descriptor"
            );
        }
        for key in &described {
            assert!(
                options.iter().any(|o| o == key),
                "descriptor `{key}` names no option"
            );
        }
    }

    #[test]
    #[allow(clippy::too_many_lines)] // one assertion per rule, with the list of file-only options
    fn descriptors_carry_defaults_limits_flags_and_description_keys() {
        for field in fields() {
            assert_ne!(field.default, Value::Null, "{}", field.key);
            assert_eq!(field.description_key, format!("config.{}", field.key));
            // Only the file sets the language, the recovery, the satellite, pipeline, SDR, plugin, storage and security options: no
            // environment variable.
            assert!(
                field
                    .environment
                    .is_some_and(|e| e.starts_with(crate::ENV_PREFIX))
                    || field.key.starts_with("interface.")
                    || field.key.starts_with("satellites.")
                    || field.key.starts_with("sdr.")
                    || field.key.starts_with("pipelines.")
                    || field.key.starts_with("plugins.")
                    || field.key.starts_with("images.")
                    || field.key.starts_with("monitoring.")
                    || field.key.starts_with("alerts.")
                    || field.key.starts_with("antenna.")
                    || field.key.starts_with("storage.")
                    || field.key.starts_with("database.")
                    || field.key.starts_with("security.")
                    // The recovery after an unexpected shutdown (task 158): only the file.
                    || matches!(
                        field.key,
                        "general.resumeAfterUnexpectedShutdown"
                            | "general.crashLoopLimit"
                            | "general.crashLoopWindowMinutes"
                    )
                    // Certificates, redirect and proxies (task 124): only the file.
                    || matches!(
                        field.key,
                        "network.https"
                            | "network.certificateFile"
                            | "network.privateKeyFile"
                            | "network.httpRedirectPort"
                            | "network.phoneHttpsPort"
                            | "network.trustedProxies"
                    )
            );
            assert!(!field.secret, "{}", field.key);
        }
        // The database options apply at the next start; there is no password option (ADR-024).
        for field in fields().iter().filter(|f| f.key.starts_with("database.")) {
            assert!(field.restart_required, "{}", field.key);
            assert!(!field.affects_reception, "{}", field.key);
            assert!(!field.key.to_ascii_lowercase().contains("password"));
        }
        assert_eq!(
            field("database.backend").unwrap().kind,
            FieldKind::Enumeration {
                values: &crate::DatabaseBackend::NAMES
            }
        );
        assert_eq!(field("database.host").unwrap().kind, FieldKind::Text);
        // HTTPS is off and no proxy is trusted until the operator says so (task 124).
        assert_eq!(field("network.https").unwrap().default, Value::from("off"));
        assert_eq!(
            field("network.https").unwrap().kind,
            FieldKind::Enumeration {
                values: &HttpsMode::NAMES
            }
        );
        assert_eq!(
            field("network.trustedProxies").unwrap().default,
            serde_json::json!([])
        );
        assert_eq!(
            field("network.trustedProxies").unwrap().kind,
            FieldKind::NetworkList
        );
        assert_eq!(
            field("network.httpRedirectPort").unwrap().default,
            Value::from(0)
        );
        assert_eq!(
            field("network.phoneHttpsPort").unwrap().default,
            Value::from(8791)
        );
        assert_eq!(
            field("network.certificateFile").unwrap().default,
            Value::from("")
        );
        let port = field("network.port").unwrap();
        assert_eq!(port.default, Value::from(crate::DEFAULT_PORT));
        assert_eq!((port.minimum, port.maximum), (Some(1), Some(65535)));
        assert!(port.restart_required);
        assert!(!port.affects_reception);
        let overrides = field("processing.profileOverrides").unwrap();
        assert_eq!(overrides.default, serde_json::json!({}));
        assert!(overrides.restart_required);
        assert!(overrides.affects_reception);
        assert_eq!(field("network.listenAddress").unwrap().default, "0.0.0.0");
        // Removed by schema version 2 (task 116).
        assert!(field("network.allowUnauthenticatedRemote").is_none());
        assert!(field("network.allowedClientNetworks").is_none());
        let interval = field("sdr.scanIntervalSeconds").unwrap();
        assert_eq!(interval.default, Value::from(3));
        assert_eq!(
            (interval.minimum, interval.maximum),
            (
                i64::try_from(crate::MIN_SCAN_INTERVAL_SECONDS).ok(),
                i64::try_from(crate::MAX_SCAN_INTERVAL_SECONDS).ok()
            )
        );
        assert_eq!(interval.unit, Some("s"));
        assert_eq!(field("sdr.simulatedDevicesEnabled").unwrap().default, false);
        let limit = field("sdr.maxConnectedDevices").unwrap();
        assert_eq!(
            limit.default,
            Value::from(crate::DEFAULT_MAX_CONNECTED_DEVICES)
        );
        assert_eq!(
            limit.maximum,
            i64::try_from(crate::MAX_CONNECTED_DEVICES).ok()
        );
        let devices = field("sdr.devices").unwrap();
        assert_eq!(devices.default, serde_json::json!({}));
        assert!(!devices.restart_required);
        assert_eq!(devices.max_items, Some(crate::MAX_DEVICE_ENTRIES));
        let files = field("sdr.playbackFiles").unwrap();
        assert_eq!(files.default, serde_json::json!({}));
        assert!(files.restart_required);
        assert_eq!(files.max_items, Some(crate::MAX_PLAYBACK_FILES));
        assert!(files.kind.is_map());
        // Applied when saved, without a restart (task 232).
        assert!(!field("pipelines.instances").unwrap().restart_required);
        assert!(field("nonexistent.key").is_none());
    }

    #[test]
    fn descriptors_serialize_for_the_interface() {
        let text = serde_json::to_string(&field("general.logLevel").unwrap()).unwrap();
        assert!(text.contains(r#""kind":{"type":"enumeration","values":["error","warning","information","debug","trace"]}"#), "{text}");
        assert!(text.contains(r#""restartRequired":true"#));
        assert!(text.contains(r#""affectsReception":false"#));
    }

    #[test]
    fn every_list_and_map_option_describes_its_items_and_no_other_does() {
        for field in fields() {
            let structured = field.kind.is_list() || field.kind.is_map();
            assert_eq!(field.items.is_some(), structured, "{}", field.key);
            if let Some(items) = field.items {
                assert_eq!(items.key.is_some(), field.kind.is_map(), "{}", field.key);
            }
        }
    }

    #[test]
    fn item_metadata_carries_the_kinds_sources_and_limits_of_the_validation() {
        let items = |key: &str| field(key).unwrap().items.unwrap();
        let hosts = items("network.allowedHosts");
        assert_eq!(hosts.value.kind, ItemKind::HostName);
        assert_eq!(hosts.value.max_length, Some(MAX_HOST_BYTES));

        let overrides = items("processing.profileOverrides");
        let key = overrides.key.unwrap();
        assert_eq!(key.choices, Some(ChoiceSource::ProfileParameters));
        assert_eq!(overrides.value.kind, ItemKind::ParameterValue);
        assert_eq!(
            overrides.value.choices,
            Some(ChoiceSource::ProfileParameters)
        );

        let selection = items("satellites.selection");
        let key = selection.key.unwrap();
        assert_eq!(key.kind, ItemKind::Identifier);
        assert_eq!(key.choices, Some(ChoiceSource::SatellitePipelines));
        assert_eq!(key.max_length, Some(MAX_IDENTIFIER_BYTES));
        assert_eq!(
            selection.value.choices,
            Some(ChoiceSource::SatelliteProfiles)
        );
        assert_eq!(selection.value.max_length, Some(MAX_IDENTIFIER_BYTES));

        let frequencies = field("satellites.frequencyOverrides").unwrap();
        let items = frequencies.items.unwrap();
        let key = items.key.unwrap();
        assert_eq!(key.kind, ItemKind::TransmissionReference);
        assert_eq!(key.choices, Some(ChoiceSource::SatelliteTransmissions));
        // The longest key the validation accepts: two identifiers and the separator.
        let longest = format!("{}/{}", "a".repeat(64), "b".repeat(64));
        assert!(crate::split_override_key(&longest).is_some());
        assert_eq!(key.max_length, Some(longest.len()));
        assert_eq!(items.value.kind, ItemKind::Frequency);
        assert_eq!(
            (items.value.minimum, items.value.maximum, items.value.unit),
            (frequencies.minimum, frequencies.maximum, frequencies.unit)
        );
        assert_eq!(items.value.minimum, i64::try_from(MIN_FREQUENCY_HZ).ok());
        assert_eq!(items.value.maximum, i64::try_from(MAX_FREQUENCY_HZ).ok());

        for key in [
            "sdr.devices",
            "sdr.playbackFiles",
            "pipelines.instances",
            "storage.retentionPolicies",
            "images.enhancementRules",
        ] {
            assert_eq!(
                super::field(key).unwrap().items.unwrap().value.kind,
                ItemKind::Entry,
                "{key}"
            );
        }
        assert_eq!(
            super::field("sdr.devices")
                .unwrap()
                .items
                .unwrap()
                .key
                .unwrap()
                .max_length,
            Some(MAX_DEVICE_ID_BYTES)
        );
        assert_eq!(
            super::field("sdr.playbackFiles")
                .unwrap()
                .items
                .unwrap()
                .key
                .unwrap()
                .max_length,
            Some(MAX_PLAYBACK_NAME_BYTES)
        );
        assert_eq!(
            super::field("pipelines.instances")
                .unwrap()
                .items
                .unwrap()
                .key
                .unwrap()
                .kind,
            ItemKind::Identifier
        );
    }

    #[test]
    fn item_metadata_serializes_for_the_interface() {
        let text = serde_json::to_string(&field("satellites.selection").unwrap()).unwrap();
        assert!(
            text.contains(r#""items":{"key":{"kind":"identifier","choices":"satellitePipelines","minimum":null,"maximum":null,"maxLength":64,"unit":null},"value":{"kind":"identifier","choices":"satelliteProfiles""#),
            "{text}"
        );
        let text = serde_json::to_string(&field("network.port").unwrap()).unwrap();
        assert!(text.contains(r#""items":null"#), "{text}");
    }

    #[test]
    fn restart_keys_list_the_changed_restart_options() {
        let startup = Settings::default();
        let mut stored = startup.clone();
        assert_eq!(restart_keys(&startup, &stored), Vec::<&str>::new());
        stored.network.port = 1;
        stored.general.log_level = LogLevel::Debug;
        assert_eq!(
            restart_keys(&startup, &stored),
            ["general.logLevel", "network.port"]
        );
    }
}
