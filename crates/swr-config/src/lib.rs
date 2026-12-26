// SPDX-License-Identifier: GPL-3.0-or-later

//! Configuration Manager (layer 1).
//!
//! Exclusive resource: the `satwebreceiver.json` file (the only reader and writer).
//!
//! Delivered so far: the complete versioned schema (15 sections, a default for every option),
//! loading with environment and command-line overrides and origin tracking, the schema migration
//! chain, the field descriptors, the validation gate, the manager of the current document
//! (immutable snapshots, revision token, change notification, pending restart) and the
//! persistence of the file (task 029: atomic write, previous good copy, recovery of an invalid
//! file, see [`open`]). Backup belongs to a later task. Validation (task 028) is the single gate
//! every document passes before it is applied: see [`Validator`].

pub mod backup;
mod descriptor;
mod error;
mod loader;
mod manager;
pub mod migration;
mod persistence;
mod schema;
mod settings;
mod validation;

pub use descriptor::{
    ChoiceSource, FieldDescriptor, FieldKind, ItemDescriptor, ItemKind, ItemsDescriptor,
    METADATA_VERSION, field, fields,
};
pub use error::{ConfigError, ERROR_CODES};
pub use loader::{
    CommandLine, ENV_PREFIX, Environment, LoadInput, Locations, MAX_FILE_BYTES, env_names, load,
    locate, read_file,
};
pub use manager::{Applied, ConfigManager, Revision, RevisionParseError, Snapshot};
pub use persistence::{
    ConfigStore, Fallback, FileNames, Finding, MAX_PRESERVED_INVALID, MAX_RECOVERY_RECORDS, Opened,
    Outcome, RECOVERED_STATE_CODE, RecordedError, RecoveryRecord, WriteStep, open,
};
pub use schema::{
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
pub use schema::{
    ANTENNA_TYPES, AltitudeReference, Antenna, AntennaUnit, DASHBOARD_PRESETS, DASHBOARD_STYLES,
    DEFAULT_DATA_DIR, DEFAULT_MAX_CONNECTED_DEVICES, DEFAULT_PASS_MARGIN_SECONDS,
    DEFAULT_PASS_WINDOW_HOURS, DEFAULT_PORT, DEFAULT_RECONNECT_INITIAL_MS,
    DEFAULT_RECONNECT_MAX_MS, DEFAULT_REFRESH_HOURS, DEFAULT_SCAN_INTERVAL_SECONDS,
    DEFAULT_SOURCE_ID, DEFAULT_SOURCE_NAME, DEFAULT_SOURCE_URL, DEFAULT_WARN_AFTER_DAYS, DENSITIES,
    FRONT_END_KINDS, FrontEndItem, General, HorizonMaskPoint, HttpsMode, Images, Interface,
    InterfaceLanguage, KeptKinds, LogLevel, MAX_CONNECTED_DEVICES, MAX_DECLINATION_DEG,
    MAX_DECLINATION_SOURCE_CHARS, MAX_DEVICE_ENTRIES, MAX_DEVICE_ID_BYTES, MAX_DEVICE_SETTINGS,
    MAX_ELEVATION_MASK_DEG, MAX_FREQUENCY_HZ, MAX_HORIZON_MASK_ELEVATION_DEG,
    MAX_HORIZON_MASK_POINTS, MAX_IDENTIFIER_BYTES, MAX_INSTANCE_STAGES, MAX_ORBITAL_NAME_CHARS,
    MAX_ORBITAL_SOURCES, MAX_ORBITAL_URL_BYTES, MAX_PARAMETER_NAME_BYTES, MAX_PARAMETER_TEXT_BYTES,
    MAX_PASS_MARGIN_SECONDS, MAX_PASS_WINDOW_HOURS, MAX_PIPELINE_INSTANCES, MAX_PLAYBACK_FILES,
    MAX_PLAYBACK_FREQUENCY_HZ, MAX_PLAYBACK_NAME_BYTES, MAX_PLAYBACK_PATH_BYTES,
    MAX_PLAYBACK_SAMPLE_RATE, MAX_POINTING_NAME_CHARS, MAX_POINTING_NORAD_ID,
    MAX_POINTING_NOTES_CHARS, MAX_POINTING_SATELLITES, MAX_RECONNECT_INTERVAL_MS,
    MAX_REFRESH_HOURS, MAX_SATELLITE_ENTRIES, MAX_SCAN_INTERVAL_SECONDS, MAX_SETTING_NAME_BYTES,
    MAX_STAGE_PARAMETERS, MAX_STATION_ALTITUDE_M, MAX_STATION_NAME_CHARS, MAX_STATION_NOTES_CHARS,
    MAX_STATION_TIME_ZONE_BYTES, MAX_TLS_PATH_BYTES, MAX_WARN_AFTER_DAYS, MENU_VARIANTS,
    MIN_FREQUENCY_HZ, MIN_PASS_WINDOW_HOURS, MIN_RECONNECT_INTERVAL_MS, MIN_REFRESH_HOURS,
    MIN_SCAN_INTERVAL_SECONDS, MIN_STATION_ALTITUDE_M, MIN_WARN_AFTER_DAYS, MOUNTS, Monitoring,
    Network, ORBITAL_FORMATS, ORBITAL_NORAD_PLACEHOLDER, OrbitalData, OrbitalSource,
    POINTING_ORBITS, POLARIZATIONS, PassGate, PipelineInstance, PipelineParameter, PipelineSource,
    Pipelines, Plugins, Pointing, PointingSatellite, Processing, Real, SAMPLE_FORMATS,
    SCHEMA_VERSION, SCHEMA_VERSION_KEY, Satellites, Sdr, SdrDevice, SdrDeviceSettings, SdrGain,
    SdrPlaybackFile, SdrReconnect, SdrSettingValue, SdrStageGain, Section, Security, Settings,
    Station, StationLocation, Storage, THEMES, is_identifier, is_time_zone_name, override_key,
    source_url_problem, split_override_key,
};
pub use schema::{
    BUILT_IN_RULE_ANIMATION_FRAMES, DEFAULT_REGIONS, DEFAULT_RULE_ANIMATION_FRAME_MS,
    DEFAULT_RULE_ANIMATION_FRAMES, DEFAULT_RULE_WAIT_MINUTES, EnhancementRule,
    MAX_ENHANCEMENT_RULES, MAX_RECIPE_ID_BYTES, MAX_RULE_ANIMATION_FRAME_MS,
    MAX_RULE_ANIMATION_FRAMES, MAX_RULE_NAME_BYTES, MAX_RULE_NEIGHBOUR_MINUTES, MAX_RULE_STEPS,
    MAX_RULE_WAIT_MINUTES, MAX_SELECTOR_BYTES, MAX_SELECTOR_VALUES, MIN_RULE_ANIMATION_FRAME_MS,
    MIN_RULE_ANIMATION_FRAMES, MIN_RULE_WAIT_MINUTES, OVERLAY_COLOURS, OVERLAY_KEYS, RULE_KEYS,
    RuleKind, RuleOverlay, RuleRecipe, animation_upgradable_rules, built_in_animation_keys,
    default_rules, default_rules_following, missing_default_rules,
};
pub use schema::{
    BULLETIN_ALERT_GRACE_DAYS, BULLETIN_BUDGET_MIB, BULLETIN_FOLLOW_DAYS, BULLETIN_MAX_EVENT_DAYS,
    DEFAULT_REMOTE_CONNECT_TIMEOUT_MS, DEFAULT_REMOTE_INACTIVITY_TIMEOUT_MS,
    DEFAULT_REMOTE_RECONNECT_INITIAL_MS, DEFAULT_REMOTE_RECONNECT_MAX_MS,
    MAX_BULLETIN_DROP_ENTRIES, MAX_BULLETIN_ENTRY_CHARS, MAX_BULLETIN_FOLLOW_ENTRIES,
    MAX_REMOTE_CONNECT_TIMEOUT_MS, MAX_REMOTE_HOST_BYTES, MAX_REMOTE_IDENTITY_BYTES,
    MAX_REMOTE_INACTIVITY_TIMEOUT_MS, MAX_REMOTE_RECONNECT_INTERVAL_MS, MAX_REMOTE_SOURCE_ID_BYTES,
    MAX_REMOTE_SOURCE_NAME_CHARS, MAX_REMOTE_SOURCES, MIN_REMOTE_CONNECT_TIMEOUT_MS,
    MIN_REMOTE_INACTIVITY_TIMEOUT_MS, MIN_REMOTE_RECONNECT_INTERVAL_MS, REMOTE_ID_KIND,
    REMOTE_OPTIONS, REMOTE_PROTOCOLS, RemoteOption, RemoteOptionKind, SdrRemoteIdentity,
    SdrRemoteSource, default_remote_reconnect, is_remote_device_id, is_remote_source_id,
    remote_option,
};
pub use schema::{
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
pub use schema::{
    DEFAULT_CONNECT_TIMEOUT_SECONDS, DEFAULT_DATABASE_NAME, DEFAULT_SQLITE_FILE, Database,
    DatabaseBackend, MAX_CONNECT_TIMEOUT_SECONDS, MAX_DATABASE_NAME_BYTES, MAX_DATABASE_USER_BYTES,
    MIN_CONNECT_TIMEOUT_SECONDS, TlsMode, is_database_identifier,
};
pub use schema::{
    DEFAULT_METRICS_FLUSH_MINUTES, DEFAULT_METRICS_KEEP_DAYS, DEFAULT_QUALITY_KEEP_DAYS,
    DEFAULT_QUALITY_PREFIXES, MAX_METRICS_FLUSH_MINUTES, MAX_METRICS_KEEP_DAYS,
    MAX_QUALITY_KEEP_DAYS, MAX_QUALITY_PREFIX_BYTES, MAX_QUALITY_PREFIXES,
    MIN_METRICS_FLUSH_MINUTES, MIN_METRICS_KEEP_DAYS, MIN_QUALITY_KEEP_DAYS, MetricsHistory,
    QualityHistory, is_quality_prefix,
};
pub use schema::{
    DEFAULT_PUBLIC_GALLERY_MAX_AGE_DAYS, MAX_PUBLIC_GALLERY_MAX_AGE_DAYS,
    MAX_PUBLIC_GALLERY_PRODUCTS, MAX_PUBLIC_GALLERY_SELECTOR_BYTES, MAX_PUBLIC_GALLERY_TITLE_CHARS,
    MIN_PUBLIC_GALLERY_MAX_AGE_DAYS, PUBLIC_SELECTOR_KINDS, PublicGallery, PublicSelector,
};
pub use schema::{
    DEFAULT_SESSION_IDLE_MINUTES, DEFAULT_SESSION_LIFETIME_DAYS, MAX_SESSION_IDLE_MINUTES,
    MAX_SESSION_LIFETIME_DAYS, MIN_SESSION_IDLE_MINUTES, MIN_SESSION_LIFETIME_DAYS,
};
pub use schema::{
    DEFAULT_WS_MAX_CONNECTIONS, DEFAULT_WS_MAX_CONNECTIONS_PER_ADDRESS,
    DEFAULT_WS_MAX_CONNECTIONS_PER_USER, MAX_WS_CONNECTIONS,
};
pub use schema::{
    MAX_WATERMARK_TEXT_CHARS, MAX_WATERMARK_TEXT_LINES, MIN_WATERMARK_OPACITY, MIN_WATERMARK_SIDE,
    MIN_WATERMARK_TEXT_SIZE, WATERMARK_FIELDS, WATERMARK_FONTS, Watermark, WatermarkAlign,
    WatermarkAnchor, WatermarkLogo, WatermarkLogoPosition, WatermarkMode, WatermarkOutline,
    WatermarkPlacement, WatermarkRepeat, WatermarkScope, WatermarkShadow, WatermarkText,
    is_watermark_logo_name, watermark_colour, watermark_text_fields,
};
pub use settings::{DEFAULT_CONFIG_FILE, Loaded, Note, Origin, Severity};
pub use validation::{
    ISSUE_CODES, IssueSeverity, MAX_ISSUES, SectionValidator, Validated, ValidationContext,
    ValidationIssue, ValidationReport, Validator, code as issue_code, retention_enabling_issues,
    rules,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-config",
        "Configuration Manager",
        1,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-config");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
