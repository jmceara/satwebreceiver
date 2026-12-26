// SPDX-License-Identifier: GPL-3.0-or-later

//! The complete `satwebreceiver.json` document: the schema version and the 15 sections, each a
//! strongly typed structure with a default for every option
//! (`docs/operations/configuration.md`).

mod alerts;
mod antenna;
mod antenna_unit;
mod database;
mod enhancement;
mod general;
mod images;
mod interface;
mod monitoring;
mod network;
mod orbital;
mod pipelines;
mod plugins;
mod pointing;
mod processing;
mod public_gallery;
mod remote_sources;
mod retention;
mod satellites;
mod sdr;
mod security;
mod storage;
mod watermark;

use serde::Serialize;

use crate::error::ConfigError;

pub use alerts::{
    ALERT_DAYS, AlertChannels, AlertCondition, AlertNoise, AlertQuietPeriod, AlertRule,
    AlertSeverity, AlertSource, AlertSourceSpec, Alerts, DEFAULT_ALERT_GROUPING_SECONDS,
    DEFAULT_ALERT_REPEAT_MINUTES, DEFAULT_ALERT_SECRET_HEADER, DEFAULT_ALERT_SMTP_PORT,
    EmailChannel, MAX_ALERT_ADDRESS_BYTES, MAX_ALERT_CHAT_ID_BYTES, MAX_ALERT_FOR_SECONDS,
    MAX_ALERT_GROUPING_SECONDS, MAX_ALERT_HEADER_BYTES, MAX_ALERT_QUIET_PERIODS,
    MAX_ALERT_RECIPIENTS, MAX_ALERT_REPEAT_MINUTES, MAX_ALERT_RULES, MAX_ALERT_TOPIC_BYTES,
    MAX_ALERT_URL_BYTES, MAX_ALERT_USERNAME_BYTES, NtfyChannel, SmtpSecurity, TelegramChannel,
    WebhookChannel, channel_url_problem, default_alert_rules, is_chat_id, is_email_address,
    is_ntfy_topic, is_secret_header_name, is_time_of_day,
};
pub(crate) use alerts::{
    ALERT_RULE_KEYS, alert_channels_from_value, alert_noise_from_value, alert_rules_from_value,
};
pub(crate) use antenna::station_from_value;
pub use antenna::{
    AltitudeReference, Antenna, MAX_STATION_ALTITUDE_M, MAX_STATION_NAME_CHARS,
    MAX_STATION_NOTES_CHARS, MAX_STATION_TIME_ZONE_BYTES, MIN_STATION_ALTITUDE_M, Station,
    StationLocation, is_time_zone_name,
};
pub(crate) use antenna_unit::antenna_unit_from_value;
pub use antenna_unit::{
    ANTENNA_TYPES, AntennaUnit, FRONT_END_KINDS, FrontEndItem, MAX_ANTENNA_DIMENSION_M,
    MAX_ANTENNA_NOTES_CHARS, MAX_ANTENNA_TEXT_CHARS, MAX_FRONT_END_ITEMS, MIN_ANTENNA_DIMENSION_M,
    MOUNTS, POLARIZATIONS,
};
pub use database::{
    DEFAULT_CONNECT_TIMEOUT_SECONDS, DEFAULT_DATABASE_NAME, DEFAULT_SQLITE_FILE, Database,
    DatabaseBackend, MAX_CONNECT_TIMEOUT_SECONDS, MAX_DATABASE_NAME_BYTES, MAX_DATABASE_USER_BYTES,
    MIN_CONNECT_TIMEOUT_SECONDS, TlsMode, is_database_identifier,
};
pub(crate) use enhancement::rules_from_value;
pub use enhancement::{
    BUILT_IN_RULE_ANIMATION_FRAMES, DEFAULT_REGIONS, DEFAULT_RULE_ANIMATION_FRAME_MS,
    DEFAULT_RULE_ANIMATION_FRAMES, DEFAULT_RULE_WAIT_MINUTES, EnhancementRule,
    MAX_ENHANCEMENT_RULES, MAX_RECIPE_ID_BYTES, MAX_RULE_ANIMATION_FRAME_MS,
    MAX_RULE_ANIMATION_FRAMES, MAX_RULE_NAME_BYTES, MAX_RULE_NEIGHBOUR_MINUTES, MAX_RULE_STEPS,
    MAX_RULE_WAIT_MINUTES, MAX_SELECTOR_BYTES, MAX_SELECTOR_VALUES, MIN_RULE_ANIMATION_FRAME_MS,
    MIN_RULE_ANIMATION_FRAMES, MIN_RULE_WAIT_MINUTES, OVERLAY_COLOURS, OVERLAY_KEYS, RULE_KEYS,
    RuleKind, RuleOverlay, RuleRecipe, animation_upgradable_rules, built_in_animation_keys,
    default_rules, default_rules_following, missing_default_rules,
};
pub use general::{
    DEFAULT_DATA_DIR, General, LogLevel, MAX_CRASH_LOOP_LIMIT, MAX_CRASH_LOOP_WINDOW_MINUTES,
    MIN_CRASH_LOOP_LIMIT, MIN_CRASH_LOOP_WINDOW_MINUTES,
};
pub use images::{
    Images, MAX_ANIMATION_MAX_EXPORT_MIB, MAX_ANIMATION_MAX_FRAMES, MAX_COLOUR_WAIT_MINUTES,
    MAX_FFMPEG_PATH_BYTES, MAX_JPEG_QUALITY, MAX_MINIMUM_COMPLETE_PERCENT, MAX_PREVIEW_MAX_SIDE,
    MAX_THUMBNAIL_SIZE, MAX_TILES_KEEP_DAYS, MIN_ANIMATION_MAX_EXPORT_MIB,
    MIN_ANIMATION_MAX_FRAMES, MIN_COLOUR_WAIT_MINUTES, MIN_JPEG_QUALITY,
    MIN_MINIMUM_COMPLETE_PERCENT, MIN_PREVIEW_MAX_SIDE, MIN_THUMBNAIL_SIZE, MIN_TILES_KEEP_DAYS,
    TILE_SIZES,
};
pub use interface::{
    DASHBOARD_PRESETS, DASHBOARD_STYLES, DENSITIES, Interface, InterfaceLanguage, MENU_VARIANTS,
    THEMES,
};
pub use monitoring::{
    DEFAULT_METRICS_FLUSH_MINUTES, DEFAULT_METRICS_KEEP_DAYS, DEFAULT_QUALITY_KEEP_DAYS,
    DEFAULT_QUALITY_PREFIXES, MAX_METRICS_FLUSH_MINUTES, MAX_METRICS_KEEP_DAYS, MAX_METRICS_SERIES,
    MAX_METRICS_SERIES_BYTES, MAX_QUALITY_KEEP_DAYS, MAX_QUALITY_PREFIX_BYTES,
    MAX_QUALITY_PREFIXES, MIN_METRICS_FLUSH_MINUTES, MIN_METRICS_KEEP_DAYS, MIN_QUALITY_KEEP_DAYS,
    MetricsHistory, Monitoring, QualityHistory, is_metrics_series, is_quality_prefix,
};
pub(crate) use monitoring::{metrics_history_from_value, quality_history_from_value};
pub use network::{DEFAULT_PORT, HttpsMode, MAX_TLS_PATH_BYTES, Network};
pub(crate) use orbital::orbital_data_from_value;
pub use orbital::{
    DEFAULT_REFRESH_HOURS, DEFAULT_SOURCE_ID, DEFAULT_SOURCE_NAME, DEFAULT_SOURCE_URL,
    DEFAULT_WARN_AFTER_DAYS, MAX_ORBITAL_NAME_CHARS, MAX_ORBITAL_SOURCES, MAX_ORBITAL_URL_BYTES,
    MAX_REFRESH_HOURS, MAX_WARN_AFTER_DAYS, MIN_REFRESH_HOURS, MIN_WARN_AFTER_DAYS,
    ORBITAL_FORMATS, ORBITAL_NORAD_PLACEHOLDER, OrbitalData, OrbitalSource, source_url_problem,
};
pub(crate) use pipelines::instances_from_value;
pub use pipelines::{
    DEFAULT_PASS_MARGIN_SECONDS, MAX_INSTANCE_STAGES, MAX_PARAMETER_NAME_BYTES,
    MAX_PARAMETER_TEXT_BYTES, MAX_PASS_MARGIN_SECONDS, MAX_PIPELINE_INSTANCES,
    MAX_STAGE_PARAMETERS, PassGate, PipelineInstance, PipelineParameter, PipelineSource, Pipelines,
};
pub use plugins::Plugins;
pub(crate) use pointing::pointing_from_value;
pub use pointing::{
    DEFAULT_PASS_WINDOW_HOURS, HorizonMaskPoint, MAX_DECLINATION_DEG, MAX_DECLINATION_SOURCE_CHARS,
    MAX_ELEVATION_MASK_DEG, MAX_HORIZON_MASK_ELEVATION_DEG, MAX_HORIZON_MASK_POINTS,
    MAX_PASS_WINDOW_HOURS, MAX_POINTING_NAME_CHARS, MAX_POINTING_NORAD_ID,
    MAX_POINTING_NOTES_CHARS, MAX_POINTING_SATELLITES, MIN_PASS_WINDOW_HOURS, POINTING_ORBITS,
    Pointing, PointingSatellite,
};
pub use processing::Processing;
pub(crate) use public_gallery::public_gallery_from_value;
pub use public_gallery::{
    DEFAULT_PUBLIC_GALLERY_MAX_AGE_DAYS, MAX_PUBLIC_GALLERY_MAX_AGE_DAYS,
    MAX_PUBLIC_GALLERY_PRODUCTS, MAX_PUBLIC_GALLERY_SELECTOR_BYTES, MAX_PUBLIC_GALLERY_TITLE_CHARS,
    MIN_PUBLIC_GALLERY_MAX_AGE_DAYS, PUBLIC_SELECTOR_KINDS, PublicGallery, PublicSelector,
};
pub(crate) use remote_sources::remote_sources_from_value;
pub use remote_sources::{
    DEFAULT_REMOTE_CONNECT_TIMEOUT_MS, DEFAULT_REMOTE_INACTIVITY_TIMEOUT_MS,
    DEFAULT_REMOTE_RECONNECT_INITIAL_MS, DEFAULT_REMOTE_RECONNECT_MAX_MS,
    MAX_REMOTE_CONNECT_TIMEOUT_MS, MAX_REMOTE_HOST_BYTES, MAX_REMOTE_IDENTITY_BYTES,
    MAX_REMOTE_INACTIVITY_TIMEOUT_MS, MAX_REMOTE_RECONNECT_INTERVAL_MS, MAX_REMOTE_SOURCE_ID_BYTES,
    MAX_REMOTE_SOURCE_NAME_CHARS, MAX_REMOTE_SOURCES, MIN_REMOTE_CONNECT_TIMEOUT_MS,
    MIN_REMOTE_INACTIVITY_TIMEOUT_MS, MIN_REMOTE_RECONNECT_INTERVAL_MS, REMOTE_ID_KIND,
    REMOTE_OPTIONS, REMOTE_PROTOCOLS, RemoteOption, RemoteOptionKind, SdrRemoteIdentity,
    SdrRemoteSource, default_remote_reconnect, is_remote_device_id, is_remote_source_id,
    remote_option,
};
pub(crate) use retention::policies_from_value;
pub use retention::{
    COMPOSITE_RETENTION_DAYS, COMPOSITE_RULES, CRITERION_KEYS, DEFAULT_RETENTION_INTERVAL_MINUTES,
    LEGACY_AGE_KEY, MAX_POLICY_NAME_BYTES, MAX_POLICY_SELECTORS, MAX_PRODUCT_TYPE_BYTES,
    MAX_RETENTION_AGE_DAYS, MAX_RETENTION_AGE_MINUTES, MAX_RETENTION_FILES,
    MAX_RETENTION_INTERVAL_MINUTES, MAX_RETENTION_POLICIES, MAX_RETENTION_SCHEDULE_MINUTES,
    MAX_RETENTION_TOTAL_MIB, MIN_REDUCE_AGE_DAYS, MIN_RETENTION_AGE_MINUTES,
    MIN_RETENTION_INTERVAL_MINUTES, MIN_RETENTION_SCHEDULE_MINUTES, Period, PeriodUnit,
    REDUCE_DIVISORS, REDUCE_QUALITY_RANGE, ReduceEncoding, ReduceParams, RetentionAction,
    RetentionArea, RetentionCriterion, RetentionPolicy, RetentionStatus,
    default_composite_policies, is_product_type, normalize_policy_entry,
};
pub use satellites::{
    MAX_FREQUENCY_HZ, MAX_IDENTIFIER_BYTES, MAX_SATELLITE_ENTRIES, MIN_FREQUENCY_HZ, Satellites,
    is_identifier, override_key, split_override_key,
};
pub use sdr::{
    DEFAULT_MAX_CONNECTED_DEVICES, DEFAULT_RECONNECT_INITIAL_MS, DEFAULT_RECONNECT_MAX_MS,
    DEFAULT_SCAN_INTERVAL_SECONDS, MAX_CONNECTED_DEVICES, MAX_DEVICE_ENTRIES, MAX_DEVICE_ID_BYTES,
    MAX_DEVICE_SETTINGS, MAX_PLAYBACK_FILES, MAX_PLAYBACK_FREQUENCY_HZ, MAX_PLAYBACK_NAME_BYTES,
    MAX_PLAYBACK_PATH_BYTES, MAX_PLAYBACK_SAMPLE_RATE, MAX_RECONNECT_INTERVAL_MS,
    MAX_SCAN_INTERVAL_SECONDS, MAX_SETTING_NAME_BYTES, MIN_RECONNECT_INTERVAL_MS,
    MIN_SCAN_INTERVAL_SECONDS, Real, SAMPLE_FORMATS, Sdr, SdrDevice, SdrDeviceSettings, SdrGain,
    SdrPlaybackFile, SdrReconnect, SdrSettingValue, SdrStageGain,
};
pub(crate) use sdr::{devices_from_value, playback_files_from_value};
pub use security::{
    DEFAULT_SESSION_IDLE_MINUTES, DEFAULT_SESSION_LIFETIME_DAYS, DEFAULT_WS_MAX_CONNECTIONS,
    DEFAULT_WS_MAX_CONNECTIONS_PER_ADDRESS, DEFAULT_WS_MAX_CONNECTIONS_PER_USER,
    MAX_HTTP_HEADER_READ_TIMEOUT_SECONDS, MAX_HTTP_MAX_CONNECTIONS, MAX_RATE_LIMIT_BURST_SECONDS,
    MAX_RATE_LIMIT_HEAVY_PER_MINUTE, MAX_RATE_LIMIT_READ_PER_MINUTE,
    MAX_RATE_LIMIT_WRITE_PER_MINUTE, MAX_SESSION_IDLE_MINUTES, MAX_SESSION_LIFETIME_DAYS,
    MAX_WS_CONNECTIONS, MIN_HTTP_HEADER_READ_TIMEOUT_SECONDS, MIN_HTTP_MAX_CONNECTIONS,
    MIN_RATE_LIMIT_BURST_SECONDS, MIN_RATE_LIMIT_HEAVY_PER_MINUTE, MIN_RATE_LIMIT_READ_PER_MINUTE,
    MIN_RATE_LIMIT_WRITE_PER_MINUTE, MIN_SESSION_IDLE_MINUTES, MIN_SESSION_LIFETIME_DAYS, Security,
};
pub use storage::{
    BULLETIN_ALERT_GRACE_DAYS, BULLETIN_BUDGET_MIB, BULLETIN_FOLLOW_DAYS, BULLETIN_MAX_EVENT_DAYS,
    KeptKinds, MAX_BACKUP_INTERVAL_HOURS, MAX_BACKUP_KEEP, MAX_BULLETIN_DROP_ENTRIES,
    MAX_BULLETIN_DROP_TEXT_BYTES, MAX_BULLETIN_ENTRY_CHARS, MAX_BULLETIN_FOLLOW_ENTRIES,
    MAX_BULLETIN_FOLLOW_TEXT_BYTES, MAX_DCS_FILTER_FILE_BYTES, MAX_MIN_FREE_MIB, Storage,
    TEXT_INDEX_BUFFER_MIB, TEXT_INDEX_BUFFER_RECORDS, TEXT_INDEX_BULLETIN_DAYS,
    TEXT_INDEX_DCS_DAYS, TEXT_INDEX_FLUSH_BATCH, TEXT_INDEX_FLUSH_SECONDS, TEXT_INDEX_MAX_MIB,
    bulletin_entries,
};
pub(crate) use watermark::watermark_from_value;
pub use watermark::{
    MAX_WATERMARK_TEXT_CHARS, MAX_WATERMARK_TEXT_LINES, MIN_WATERMARK_OPACITY, MIN_WATERMARK_SIDE,
    MIN_WATERMARK_TEXT_SIZE, WATERMARK_FIELDS, WATERMARK_FONTS, Watermark, WatermarkAlign,
    WatermarkAnchor, WatermarkLogo, WatermarkLogoPosition, WatermarkMode, WatermarkOutline,
    WatermarkPlacement, WatermarkRepeat, WatermarkScope, WatermarkShadow, WatermarkText,
    is_watermark_logo_name, watermark_colour, watermark_text_fields,
};

/// Current schema version. A rename, removal or change of type or meaning of an option increments
/// it and adds a migration step; an additive option with a default does not.
pub const SCHEMA_VERSION: u64 = 2;

/// Key of the top-level schema version.
pub const SCHEMA_VERSION_KEY: &str = "schemaVersion";

/// The whole configuration document, without the schema version (always [`SCHEMA_VERSION`] once
/// loaded). Immutable once applied: the manager replaces it as a whole.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Settings {
    /// General section.
    pub general: General,
    /// Network section.
    pub network: Network,
    /// Interface section.
    pub interface: Interface,
    /// Security section.
    pub security: Security,
    /// SDR section.
    pub sdr: Sdr,
    /// Satellites section.
    pub satellites: Satellites,
    /// Antenna section.
    pub antenna: Antenna,
    /// Pipelines section.
    pub pipelines: Pipelines,
    /// Processing section.
    pub processing: Processing,
    /// Storage section.
    pub storage: Storage,
    /// Database section.
    pub database: Database,
    /// Images section.
    pub images: Images,
    /// Monitoring section.
    pub monitoring: Monitoring,
    /// Alerts section.
    pub alerts: Alerts,
    /// Plugins section.
    pub plugins: Plugins,
}

/// The document as written: the schema version first, then the sections.
#[derive(Serialize)]
struct Document<'a> {
    #[serde(rename = "schemaVersion")]
    schema_version: u64,
    #[serde(flatten)]
    settings: &'a Settings,
}

impl Settings {
    /// The document as formatted JSON text, with the schema version.
    ///
    /// # Errors
    /// Returns an error when a value cannot be represented, such as a data directory that is not
    /// valid Unicode.
    pub fn to_json(&self) -> Result<String, ConfigError> {
        serde_json::to_string_pretty(&Document {
            schema_version: SCHEMA_VERSION,
            settings: self,
        })
        .map_err(|e| ConfigError::Serialize {
            reason: e.to_string(),
        })
    }

    /// The document as a JSON value, with the schema version.
    ///
    /// # Errors
    /// Same as [`Settings::to_json`].
    pub fn to_value(&self) -> Result<serde_json::Value, ConfigError> {
        serde_json::to_value(Document {
            schema_version: SCHEMA_VERSION,
            settings: self,
        })
        .map_err(|e| ConfigError::Serialize {
            reason: e.to_string(),
        })
    }

    /// Sections whose content differs from `other`, in schema order.
    #[must_use]
    pub fn changed_sections(&self, other: &Self) -> Vec<Section> {
        Section::ALL
            .into_iter()
            .filter(|section| !section.same_in(self, other))
            .collect()
    }
}

/// A top-level section of the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Section {
    /// `general`.
    General,
    /// `network`.
    Network,
    /// `interface`.
    Interface,
    /// `security`.
    Security,
    /// `sdr`.
    Sdr,
    /// `satellites`.
    Satellites,
    /// `antenna`.
    Antenna,
    /// `pipelines`.
    Pipelines,
    /// `processing`.
    Processing,
    /// `storage`.
    Storage,
    /// `database`.
    Database,
    /// `images`.
    Images,
    /// `monitoring`.
    Monitoring,
    /// `alerts`.
    Alerts,
    /// `plugins`.
    Plugins,
}

impl Section {
    /// Every section, in schema order.
    pub const ALL: [Self; 15] = [
        Self::General,
        Self::Network,
        Self::Interface,
        Self::Security,
        Self::Sdr,
        Self::Satellites,
        Self::Antenna,
        Self::Pipelines,
        Self::Processing,
        Self::Storage,
        Self::Database,
        Self::Images,
        Self::Monitoring,
        Self::Alerts,
        Self::Plugins,
    ];

    /// Key of the section in the file.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Network => "network",
            Self::Interface => "interface",
            Self::Security => "security",
            Self::Sdr => "sdr",
            Self::Satellites => "satellites",
            Self::Antenna => "antenna",
            Self::Pipelines => "pipelines",
            Self::Processing => "processing",
            Self::Storage => "storage",
            Self::Database => "database",
            Self::Images => "images",
            Self::Monitoring => "monitoring",
            Self::Alerts => "alerts",
            Self::Plugins => "plugins",
        }
    }

    /// Section with the given key.
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|section| section.key() == key)
    }

    fn same_in(self, a: &Settings, b: &Settings) -> bool {
        match self {
            Self::General => a.general == b.general,
            Self::Network => a.network == b.network,
            Self::Interface => a.interface == b.interface,
            Self::Security => a.security == b.security,
            Self::Sdr => a.sdr == b.sdr,
            Self::Satellites => a.satellites == b.satellites,
            Self::Antenna => a.antenna == b.antenna,
            Self::Pipelines => a.pipelines == b.pipelines,
            Self::Processing => a.processing == b.processing,
            Self::Storage => a.storage == b.storage,
            Self::Database => a.database == b.database,
            Self::Images => a.images == b.images,
            Self::Monitoring => a.monitoring == b.monitoring,
            Self::Alerts => a.alerts == b.alerts,
            Self::Plugins => a.plugins == b.plugins,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_listen_on_every_interface() {
        let settings = Settings::default();
        assert_eq!(settings.network.listen_address.to_string(), "0.0.0.0");
        assert!(settings.network.listen_address.is_unspecified());
        assert_eq!(settings.network.port, DEFAULT_PORT);
        assert_eq!(settings.network.allowed_hosts.len(), 0);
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

    #[test]
    fn the_document_has_the_version_and_the_fifteen_sections_in_order() {
        let value = Settings::default().to_value().unwrap();
        let keys: Vec<&str> = value
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        let mut expected = vec![SCHEMA_VERSION_KEY];
        expected.extend(Section::ALL.map(Section::key));
        let mut sorted_keys = keys.clone();
        sorted_keys.sort_unstable();
        expected.sort_unstable();
        assert_eq!(sorted_keys, expected);
        assert_eq!(value[SCHEMA_VERSION_KEY], SCHEMA_VERSION);
        for section in &Section::ALL[2..] {
            let expected = if *section == Section::Processing {
                serde_json::json!({ "profileOverrides": {} })
            } else if *section == Section::Interface {
                serde_json::to_value(Interface::default()).unwrap()
            } else if *section == Section::Satellites {
                serde_json::json!({ "selection": {}, "frequencyOverrides": {} })
            } else if *section == Section::Pipelines {
                serde_json::json!({ "instances": {} })
            } else if *section == Section::Storage {
                serde_json::to_value(Storage::default()).unwrap()
            } else if *section == Section::Database {
                serde_json::to_value(Database::default()).unwrap()
            } else if *section == Section::Plugins {
                serde_json::json!({ "goesHritStoreLritFiles": true })
            } else if *section == Section::Images {
                serde_json::to_value(Images::default()).unwrap()
            } else if *section == Section::Antenna {
                serde_json::to_value(Antenna::default()).unwrap()
            } else if *section == Section::Monitoring {
                serde_json::to_value(Monitoring::default()).unwrap()
            } else if *section == Section::Alerts {
                serde_json::to_value(Alerts::default()).unwrap()
            } else if *section == Section::Security {
                serde_json::json!({
                    "sessionIdleMinutes": 480,
                    "sessionLifetimeDays": 7,
                    "wsMaxConnections": 0,
                    "wsMaxConnectionsPerUser": 8,
                    "wsMaxConnectionsPerAddress": 8,
                    "rateLimitEnabled": true,
                    "rateLimitReadPerMinute": 0,
                    "rateLimitWritePerMinute": 0,
                    "rateLimitHeavyPerMinute": 0,
                    "rateLimitBurstSeconds": 20,
                    "httpHeaderReadTimeoutSeconds": 10,
                    "httpMaxConnections": 512
                })
            } else if *section == Section::Sdr {
                serde_json::json!({
                    "scanIntervalSeconds": 3,
                    "simulatedDevicesEnabled": false,
                    "maxConnectedDevices": 1,
                    "devices": {},
                    "playbackFiles": {},
                    "remoteSources": []
                })
            } else {
                serde_json::json!({})
            };
            assert_eq!(value[section.key()], expected);
        }
    }

    #[test]
    fn section_keys_round_trip_and_changes_are_listed_in_order() {
        for section in Section::ALL {
            assert_eq!(Section::from_key(section.key()), Some(section));
        }
        let a = Settings::default();
        assert_eq!(a.changed_sections(&a), []);
        let mut b = a.clone();
        b.network.port = 1;
        b.general.log_level = LogLevel::Trace;
        assert_eq!(a.changed_sections(&b), [Section::General, Section::Network]);
    }
}
