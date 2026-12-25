// SPDX-License-Identifier: GPL-3.0-or-later

//! Web API (layer 4).
//!
//! Exclusive resource: the HTTP listener (the WebSocket endpoint is served on the same listener).
//!
//! The only crate that knows HTTP. Delivered: the server and its lifecycle, the API conventions
//! (`/api/v1`, error format, request identifiers), request limits, security headers and
//! host/origin checks, the system information endpoint, the web interface embedded in the
//! binary, and the WebSocket endpoint with its channels (`system.status` first).

mod access;
mod alert_channels;
mod alerts;
mod alignment;
mod animations;
mod assets;
mod auth;
mod authorization;
mod backup;
mod catalog;
mod certificate;
mod compose;
mod composite;
mod compositions;
mod config;
mod connections;
mod enhance;
mod enhanced_products;
mod error;
mod export;
mod external;
mod image_tables;
mod image_tables2d;
mod json;
mod limits;
mod logs;
mod magnetic;
mod middleware;
mod metrics;
mod monitor;
mod alignment_phone;
mod offer;
mod orbital;
mod overlay;
mod passes;
mod chain;
mod pipelines;
mod platform;
mod plugins;
mod preferences;
mod pointing;
mod processing;
mod products;
mod public_gallery;
mod quality;
mod rate_limit;
mod reception_export;
mod receptions;
mod recordings;
mod recovery;
mod redirect;
mod response;
mod retention;
mod route;
mod router;
mod satellites;
mod sdr;
mod server;
mod storage;
mod system;
mod text_search;
mod tls;
mod users;
mod validation_report;
mod watermark;
mod ws;

pub use access::{AccessPolicy, ListenPlan, plan};
pub use alert_channels::{
    ALERT_CHANNEL_SECRET_PATH, ALERT_CHANNEL_TEST_PATH, ALERT_CHANNELS_PATH, AlertDelivery,
    TestRefused,
};
pub use alerts::{
    ALERT_ACKNOWLEDGE_PATH, ALERT_COUNT_PATH, ALERT_PATH, ALERT_RULES_PATH, ALERTS_PATH,
};
pub use alignment::{
    ALIGNMENT_ASSISTANT_PATH, ALIGNMENT_LOG_ENTRY_PATH, ALIGNMENT_LOG_PATH, ALIGNMENT_SIGNAL_PATH,
};
pub use animations::{ANIMATION_CAPABILITIES_PATH, ANIMATION_EXPORT_PATH, ANIMATION_EXPORTS_PATH};
pub use assets::{Asset, AssetSource, EmbeddedAssets};
pub use auth::{
    AUTH_PASSWORD_PATH, AUTH_SESSION_PATH, AUTH_SETUP_PATH, AUTH_SIGN_IN_PATH,
    AUTH_SIGN_OUT_EVERYWHERE_PATH, AUTH_SIGN_OUT_PATH, SECURE_SESSION_COOKIE, SESSION_COOKIE,
    SecureTransport,
};
pub use authorization::{
    Access, DENIAL_LOG_LIMIT, DENIAL_LOG_WINDOW, RouteDecl, RouteTable, Routes, TokenAccess,
};
pub use catalog::CATALOG_PATH;
pub use certificate::{CERTIFICATE_AUTHORITY_PATH, CERTIFICATE_PATH};
pub use compositions::ANIMATION_COMPOSITIONS_PATH;
pub use config::{
    CONFIG_PATH, CONFIG_SCHEMA_PATH, CONFIG_SECTION_PATH, CONFIG_VALIDATE_PATH, ConfigServices,
    RestartControl, SYSTEM_RESTART_PATH, SaveCheck, mask_secrets,
};
pub use error::{ApiError, ERROR_CODES, status_for_class};
pub use export::{PRODUCT_DOWNLOAD_PATH, PRODUCT_EXPORTS_PATH, PRODUCT_VERSION_DOWNLOAD_PATH};
pub use external::{
    Deprecation, EVENTS_PATH, EXTERNAL_V1, StreamLimits, external_routes, publish_events,
};
pub use json::JsonBody;
pub use limits::{
    ApiLimits, DEFAULT_MAX_BODY_BYTES, DEFAULT_MAX_HEADER_BYTES, DEFAULT_MAX_QUERY_BYTES,
    DEFAULT_REQUEST_TIMEOUT, DEFAULT_WS_BUS_CAPACITY, DEFAULT_WS_CLOSE_TIMEOUT,
    DEFAULT_WS_MAX_CONNECTIONS, DEFAULT_WS_MAX_MESSAGE_BYTES, DEFAULT_WS_MAX_SUBSCRIPTIONS,
    DEFAULT_WS_MAX_VIOLATIONS, DEFAULT_WS_PING_INTERVAL, DEFAULT_WS_PONG_TIMEOUT,
    DEFAULT_WS_QUEUE_CAPACITY, DEFAULT_WS_SHUTDOWN_TIMEOUT, DEFAULT_WS_STATUS_INTERVAL,
    DEFAULT_WS_VIOLATION_WINDOW, DEFAULT_WS_WRITE_TIMEOUT, WsLimits,
};
pub use logs::{
    BUNDLE_ENTRIES as LOGS_BUNDLE_ENTRIES, EXPORT_MAX_BYTES as LOGS_EXPORT_MAX_BYTES,
    INTAKE_LIMIT as LOGS_INTAKE_LIMIT, INTAKE_WINDOW as LOGS_INTAKE_WINDOW, LOGS_BUNDLE_PATH,
    LOGS_EXPORT_PATH, LOGS_FRONTEND_PATH, LOGS_PATH,
};
pub use magnetic::{
    MAGNETIC_MODEL_FILE, MAGNETIC_MODEL_PATH, MAGNETIC_MODEL_UPDATE_PATH, MagneticServices,
};
pub use metrics::{METRICS_HISTORY_PATH, METRICS_SERIES_PATH};
pub use chain::{
    CHAIN_INTERVAL, ChainSource, InstanceChain, PIPELINE_CHAIN_PATH, encode_chains,
};
pub use monitor::SnapshotBody;
pub use preferences::{PREFERENCES_UI_PATH, PREFERENCES_UI_PUBLIC};
pub use orbital::{
    MAX_REQUESTS as ORBITAL_MAX_REQUESTS, ORBITAL_ELEMENTS_PATH, ORBITAL_PATH,
    ORBITAL_POSITION_PATH, ORBITAL_REFRESH_PATH, ORBITAL_UPLOAD_PATH,
};
pub use passes::{MAX_PASSES, PASSES_PATH};
pub use pipelines::{
    OPERATING_STATE_PARTICIPANT, PIPELINE_PARAMETERS_PATH, PIPELINE_PATH, PIPELINE_RESTART_PATH,
    PIPELINE_START_PATH, PIPELINE_STOP_PATH, PIPELINES_PATH,
};
pub use platform::PlatformBody;
pub use plugins::{PLUGIN_PATH, PLUGINS_PATH};
pub use alignment_phone::ALIGNMENT_PHONE_PATH;
pub use offer::SATELLITE_OFFER_PATH;
pub use pointing::POINTING_PATH;
pub use products::{
    PRODUCT_PATH, PRODUCT_THUMBNAIL_PATH, PRODUCTS_FACETS_PATH, PRODUCTS_LATEST_PATH,
    PRODUCTS_PATH, PRODUCTS_REINDEX_CANCEL_PATH, PRODUCTS_REINDEX_PATH, PRODUCTS_SERIES_PATH,
    PRODUCTS_STATUS_PATH,
};
pub use public_gallery::{
    PUBLIC_GALLERY_ANIMATION_PATH, PUBLIC_GALLERY_DOWNLOAD_PATH, PUBLIC_GALLERY_IMAGE_PATH,
    PUBLIC_GALLERY_LATEST_PATH, PUBLIC_GALLERY_PATH, PUBLIC_GALLERY_PREVIEW_PATH,
    PUBLIC_GALLERY_PRODUCT_PATH, PUBLIC_GALLERY_PRODUCTS_PATH, PUBLIC_GALLERY_SEARCH_PATH,
    PUBLIC_GALLERY_THUMBNAIL_PATH,
    PUBLIC_GALLERY_TILE_PATH, PUBLIC_GALLERY_TILES_PATH, marking_source,
};
pub use quality::{
    DEFAULT_POINTS as QUALITY_DEFAULT_POINTS, MAX_NAMES as QUALITY_MAX_NAMES,
    MAX_POINTS as QUALITY_MAX_POINTS, MIN_POINTS as QUALITY_MIN_POINTS, QUALITY_MEASUREMENTS_PATH,
    QUALITY_SERIES_PATH,
};
pub use rate_limit::throttle::{
    BASE_DELAY as SIGN_IN_BASE_DELAY, FORGET_AFTER as SIGN_IN_FORGET_AFTER,
    FREE_FAILURES as SIGN_IN_FREE_FAILURES, MAX_DELAY as SIGN_IN_MAX_DELAY,
};
pub use rate_limit::token::{
    PI3_TOKEN_HEAVY_PER_MINUTE, PI3_TOKEN_READ_PER_MINUTE,
    REFUSED_PER_MINUTE as TOKEN_REFUSED_PER_MINUTE, TOKEN_HEAVY_PER_MINUTE, TOKEN_READ_PER_MINUTE,
    TokenLimits,
};
pub use rate_limit::{
    AUTH_PER_MINUTE, ClassLimit, DEFAULT_BURST_SECONDS, DEFAULT_HEAVY_PER_MINUTE, DEFAULT_MAX_KEYS,
    DEFAULT_READ_PER_MINUTE, DEFAULT_WRITE_PER_MINUTE, LOG_LIMIT,
    MEASUREMENTS as RATE_LIMIT_MEASUREMENTS, PI3_HEAVY_PER_MINUTE, PI3_MAX_KEYS,
    PI3_READ_PER_MINUTE, PI3_WRITE_PER_MINUTE, RateClass, RateCounters, RateLimitSource,
    RateLimiter, RateLimits, SHARDS, WEBSOCKET_PER_MINUTE,
};
pub use receptions::{
    RECEPTION_PATH, RECEPTION_PRODUCTS_PATH, RECEPTION_SETTING_CHANGES_PATH,
    RECEPTIONS_EXPORT_PATH, RECEPTIONS_FACETS_PATH, RECEPTIONS_PATH,
};
pub use recordings::{RECORDING_STOP_PATH, RECORDINGS_PATH};
pub use recovery::{
    RECOVERY_ACKNOWLEDGE_PATH, RECOVERY_PATH, REPORT_NOT_FOUND, RecoveryServices,
    UNEXPECTED_SHUTDOWN, warning_reason,
};
pub use response::{ApiFailure, RequestId};
pub use route::{RequestRoute, TrustedProxies};
pub use router::{
    MONITOR_HISTORY_PATH, MONITOR_SNAPSHOT_PATH, SYSTEM_INFO_PATH, SYSTEM_PLATFORM_PATH,
    api_routes, router,
};
pub use satellites::{SATELLITE_PATH, SATELLITE_SELECTION_PATH, SATELLITES_PATH};
pub use sdr::{
    DEFAULT_MIN_RESCAN_INTERVAL, SDR_CAPABILITIES_PATH, SDR_CONNECT_PATH, SDR_DEVICE_PATH,
    SDR_DEVICES_PATH, SDR_DISCONNECT_PATH, SDR_PROBE_PATH, SDR_REMOTE_TEST_PATH, SDR_RESCAN_PATH,
    SDR_SETTINGS_PATH, SDR_SIGNAL_QUALITY_PATH, SDR_SPECTRUM_PATH, SDR_STATUS_PATH, SdrServices,
    live_setting_values,
};
pub use server::ApiServer;
pub use storage::STORAGE_STATUS_PATH;
pub use watermark::{
    WATERMARK_CANCEL_PATH, WATERMARK_LOGO_PATH, WATERMARK_LOGO_UPLOAD_PATH, WATERMARK_PREVIEW_PATH,
    WATERMARK_REGENERATE_PATH, WATERMARK_STATUS_PATH,
};
pub use system::{
    ApiContext, Clock, ProductTypeInfo, SystemClock, SystemInfo, SystemStatus, SystemStatusData,
    format_time,
};
pub use text_search::{
    TEXT_SEARCH_CATALOG_PATH, TEXT_SEARCH_EXPORT_PATH, TEXT_SEARCH_FILTER_PATH,
    TEXT_SEARCH_FILTERS_PATH, TEXT_SEARCH_QUERY_PATH, TEXT_SEARCH_RECORD_PATH, TextSearchLimits,
};
pub use tls::{
    CertificateInfo, CertificateSource, Tls, TlsError, TlsRequest, default_names, fingerprint,
};
pub use users::{
    SESSION_PATH, SESSIONS_PATH, USER_ENABLED_PATH, USER_PASSWORD_PATH, USER_PATH, USER_ROLE_PATH,
    USER_SESSIONS_REVOKE_PATH, USERS_PATH,
};
pub use validation_report::{
    RECEPTION_VALIDATION_REPORT_PATH, REPORT_VERSION as VALIDATION_REPORT_VERSION,
};
pub use ws::{
    ALERTS_CHANNEL, ANIMATION_EXPORT_CHANNEL, BINARY_FORMAT_VERSION, BINARY_FORMAT_VERSION_1,
    BINARY_FORMAT_VERSION_2, BINARY_HEADER_LEN, BinaryHeader, CLOSE_SESSION_ENDED,
    CHAIN_CHANNEL, CLOSE_SESSION_RENEWED, CONSTELLATION_CHANNEL, CONSTELLATION_FULL_SCALE, CONSTELLATION_INTERVAL,
    CONSTELLATION_MAX_MESSAGE_BYTES, CONSTELLATION_MAX_POINTS, ChannelRegistry, ChannelSpec,
    ClientMessage, ConstellationFrame, ConstellationSource, DEFAULT_WIDTH, DecodedSpectrum,
    DropPolicy, FLAG_DISCONTINUITY, FLAG_QUALITY, FieldProblem, FrameError, Hub, LOGS_CHANNEL,
    MAX_ID_CHARS, MAX_WIDTH, MIN_WIDTH, MONITOR_CHANNEL, PIPELINES_CHANNEL, PRODUCTS_CHANNEL,
    RECEPTIONS_CHANNEL, Rejected, SDR_DEVICES_CHANNEL, SDR_STATUS_CHANNEL, SPECTRUM_CHANNEL,
    SPECTRUM_FRAME_KIND, SPECTRUM_HEADER_LEN, SPECTRUM_HEADER_LEN_1, SPECTRUM_HEADER_LEN_2,
    SYSTEM_STATUS_CHANNEL, SpectrumParams, SpectrumStats, WS_ERROR_CODES, WS_PATH, WsError,
    WsStats, decode_message, encode_constellation, encode_payload, is_valid_channel_name,
    parse_client_message, parse_params, stride_for,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-api", "Web API", 4, StandardState::Available)
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod token_tests;
