// SPDX-License-Identifier: GPL-3.0-or-later

//! The router: the endpoints of `/api/v1`, the layers every request goes through, and the
//! fallback that serves the web interface for paths outside `/api/`.

use std::sync::Arc;

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::Method;
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use swr_auth::Permission;

use crate::alignment;
use crate::alignment_phone;
use crate::animations;
use crate::assets;
use crate::auth;
use crate::authorization::{Access, Enforcer, Routes, enforce};
use crate::backup;
use crate::catalog;
use crate::certificate;
use crate::chain;
use crate::compose;
use crate::composite;
use crate::compositions;
use crate::config;
use crate::enhance;
use crate::enhanced_products;
use crate::error::ApiError;
use crate::export;
use crate::logs;
use crate::magnetic;
use crate::metrics;
use crate::middleware::{envelope, guard, is_api_path};
use crate::monitor;
use crate::offer;
use crate::orbital;
use crate::overlay;
use crate::passes;
use crate::pipelines;
use crate::platform;
use crate::plugins;
use crate::pointing;
use crate::preferences;
use crate::processing;
use crate::products;
use crate::public_gallery;
use crate::quality;
use crate::rate_limit::{Gate, RateClass, limit_client, limit_user};
use crate::reception_export;
use crate::receptions;
use crate::recordings;
use crate::recovery;
use crate::response::ApiFailure;
use crate::retention;
use crate::satellites;
use crate::sdr;
use crate::storage;
use crate::system::{self, ApiContext};
use crate::text_search;
use crate::users;
use crate::validation_report;
use crate::watermark;
use crate::ws;
use crate::{alert_channels, alerts};
use crate::{image_tables, image_tables2d};

/// Path of the system information endpoint.
pub const SYSTEM_INFO_PATH: &str = "/api/v1/system/info";
/// Path of the platform and performance profile endpoint.
pub const SYSTEM_PLATFORM_PATH: &str = "/api/v1/system/platform";
pub use crate::monitor::{MONITOR_HISTORY_PATH, MONITOR_SNAPSHOT_PATH};

/// Reason of the public system information route.
pub const SYSTEM_INFO_PUBLIC: &str =
    "name, version and state for the sign-in and first-access screens; nothing sensitive";

/// The complete router: endpoints, limits, host and origin checks, authorization, error format
/// and security headers.
pub fn router(context: ApiContext) -> Router {
    build(context, Routes::new())
}

/// Every endpoint of `/api/v1` with its access (`docs/security/authorization.md#routes`).
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn api_routes() -> Routes {
    use Permission as P;
    Routes::new()
        .get(
            SYSTEM_INFO_PATH,
            Access::Public(SYSTEM_INFO_PUBLIC),
            system::system_info,
        )
        .get(
            certificate::CERTIFICATE_PATH,
            Access::Public(certificate::CERTIFICATE_PUBLIC),
            certificate::info,
        )
        .get(
            certificate::CERTIFICATE_AUTHORITY_PATH,
            Access::Public(certificate::CERTIFICATE_AUTHORITY_PUBLIC),
            certificate::authority,
        )
        .get(
            auth::AUTH_SESSION_PATH,
            Access::Public(auth::SESSION_PUBLIC),
            auth::session,
        )
        .post(
            auth::AUTH_SIGN_IN_PATH,
            Access::Public(auth::SIGN_IN_PUBLIC),
            auth::sign_in,
        )
        .class(RateClass::Auth)
        .post(
            auth::AUTH_SIGN_OUT_PATH,
            Access::Public(auth::SIGN_OUT_PUBLIC),
            auth::sign_out,
        )
        .class(RateClass::Auth)
        .post(
            auth::AUTH_SETUP_PATH,
            Access::Public(auth::SETUP_PUBLIC),
            auth::setup,
        )
        .class(RateClass::Auth)
        .put(
            auth::AUTH_PASSWORD_PATH,
            Access::Authenticated,
            auth::change_password,
        )
        .class(RateClass::Auth)
        .post(
            auth::AUTH_SIGN_OUT_EVERYWHERE_PATH,
            Access::Authenticated,
            auth::sign_out_everywhere,
        )
        .class(RateClass::Auth)
        .get(users::USERS_PATH, P::AdministrationView, users::list)
        .post(users::USERS_PATH, P::UsersManage, users::create)
        .put(users::USER_ROLE_PATH, P::UsersManage, users::set_role)
        .put(users::USER_ENABLED_PATH, P::UsersManage, users::set_enabled)
        .put(
            users::USER_PASSWORD_PATH,
            P::UsersManage,
            users::reset_password,
        )
        .class(RateClass::Auth)
        .delete(users::USER_PATH, P::UsersManage, users::remove)
        .delete(
            users::USER_SESSIONS_REVOKE_PATH,
            P::UsersManage,
            users::revoke_user_sessions,
        )
        .get(
            users::SESSIONS_PATH,
            P::AdministrationView,
            users::list_sessions,
        )
        .delete(
            users::SESSIONS_PATH,
            P::UsersManage,
            users::revoke_other_sessions,
        )
        .delete(users::SESSION_PATH, P::UsersManage, users::revoke_session)
        .get(
            SYSTEM_PLATFORM_PATH,
            P::MonitorView,
            platform::system_platform,
        )
        .get(recovery::RECOVERY_PATH, P::DashboardView, recovery::list)
        .post(
            recovery::RECOVERY_ACKNOWLEDGE_PATH,
            P::PipelinesControl,
            recovery::acknowledge,
        )
        .get(
            monitor::MONITOR_SNAPSHOT_PATH,
            P::MonitorView,
            monitor::snapshot,
        )
        .get(
            monitor::MONITOR_HISTORY_PATH,
            P::MonitorView,
            monitor::history,
        )
        .get(
            metrics::METRICS_SERIES_PATH,
            P::MonitorView,
            metrics::series,
        )
        .get(
            metrics::METRICS_HISTORY_PATH,
            P::MonitorView,
            metrics::history_of,
        )
        .get(
            storage::STORAGE_STATUS_PATH,
            P::MonitorView,
            storage::status,
        )
        .get(logs::LOGS_PATH, P::LogsView, logs::list)
        .get(logs::LOGS_EXPORT_PATH, P::LogsView, logs::export)
        .class(RateClass::Heavy)
        .get(logs::LOGS_BUNDLE_PATH, P::LogsView, logs::bundle)
        .class(RateClass::Heavy)
        .post(
            logs::LOGS_FRONTEND_PATH,
            Access::Authenticated,
            logs::frontend,
        )
        .get(config::CONFIG_PATH, P::ConfigView, config::get_config)
        .get(
            config::CONFIG_SCHEMA_PATH,
            P::ConfigView,
            config::get_schema,
        )
        .post(
            config::CONFIG_VALIDATE_PATH,
            P::ConfigView,
            config::validate,
        )
        .put(
            config::CONFIG_SECTION_PATH,
            P::ConfigChange,
            config::put_section,
        )
        .get(
            config::SYSTEM_RESTART_PATH,
            P::ConfigView,
            config::restart_capability,
        )
        .post(
            config::SYSTEM_RESTART_PATH,
            P::SystemRestart,
            config::restart,
        )
        .get(
            satellites::SATELLITES_PATH,
            P::SatellitesView,
            satellites::list,
        )
        .get(
            satellites::SATELLITE_PATH,
            P::SatellitesView,
            satellites::detail,
        )
        .put(
            satellites::SATELLITE_SELECTION_PATH,
            P::SatellitesManage,
            satellites::select,
        )
        .get(orbital::ORBITAL_PATH, P::SatellitesView, orbital::overview)
        .post(
            orbital::ORBITAL_REFRESH_PATH,
            P::SatellitesManage,
            orbital::refresh,
        )
        .get(
            magnetic::MAGNETIC_MODEL_PATH,
            P::SatellitesView,
            magnetic::get,
        )
        .post(
            magnetic::MAGNETIC_MODEL_UPDATE_PATH,
            P::SatellitesManage,
            magnetic::update,
        )
        .post(
            orbital::ORBITAL_UPLOAD_PATH,
            P::SatellitesManage,
            orbital::upload,
        )
        .get(
            orbital::ORBITAL_ELEMENTS_PATH,
            P::SatellitesView,
            orbital::elements,
        )
        .delete(
            orbital::ORBITAL_ELEMENTS_PATH,
            P::SatellitesManage,
            orbital::remove,
        )
        .get(
            orbital::ORBITAL_POSITION_PATH,
            P::SatellitesView,
            orbital::position,
        )
        .get(pipelines::PIPELINES_PATH, P::PipelinesView, pipelines::list)
        .get(
            pipelines::PIPELINE_PATH,
            P::PipelinesView,
            pipelines::detail,
        )
        .get(chain::PIPELINE_CHAIN_PATH, P::PipelinesView, chain::get)
        .post(
            pipelines::PIPELINE_START_PATH,
            P::PipelinesControl,
            pipelines::start,
        )
        .post(
            pipelines::PIPELINE_STOP_PATH,
            P::PipelinesControl,
            pipelines::stop,
        )
        .post(
            pipelines::PIPELINE_RESTART_PATH,
            P::PipelinesControl,
            pipelines::restart,
        )
        .put(
            pipelines::PIPELINE_PARAMETERS_PATH,
            P::PipelinesControl,
            pipelines::set_parameters,
        )
        .get(plugins::PLUGINS_PATH, P::PluginsView, plugins::list)
        .get(plugins::PLUGIN_PATH, P::PluginsView, plugins::detail)
        .get(sdr::SDR_DEVICES_PATH, P::SdrView, sdr::list)
        .post(sdr::SDR_RESCAN_PATH, P::SdrControl, sdr::rescan)
        .get(sdr::SDR_CAPABILITIES_PATH, P::SdrView, sdr::capabilities)
        .post(sdr::SDR_PROBE_PATH, P::SdrControl, sdr::probe)
        .post(sdr::SDR_REMOTE_TEST_PATH, P::ConfigChange, sdr::remote_test)
        .class(RateClass::Heavy)
        .get(sdr::SDR_DEVICE_PATH, P::SdrView, sdr::detail)
        .get(sdr::SDR_STATUS_PATH, P::SdrView, sdr::status_get)
        .post(sdr::SDR_CONNECT_PATH, P::SdrControl, sdr::connect)
        .post(sdr::SDR_DISCONNECT_PATH, P::SdrControl, sdr::disconnect)
        .put(sdr::SDR_SETTINGS_PATH, P::SdrControl, sdr::settings)
        .get(sdr::SDR_SPECTRUM_PATH, P::SpectrumView, sdr::spectrum_get)
        .put(
            sdr::SDR_SPECTRUM_PATH,
            P::SpectrumControl,
            sdr::spectrum_put,
        )
        .get(
            sdr::SDR_SIGNAL_QUALITY_PATH,
            P::SpectrumView,
            sdr::quality_get,
        )
        .put(
            sdr::SDR_SIGNAL_QUALITY_PATH,
            P::SpectrumControl,
            sdr::quality_put,
        )
        .delete(
            sdr::SDR_SIGNAL_QUALITY_PATH,
            P::SpectrumControl,
            sdr::quality_delete,
        )
        .get(
            recordings::RECORDINGS_PATH,
            P::ReceptionsView,
            recordings::list,
        )
        .post(
            recordings::RECORDINGS_PATH,
            P::SdrControl,
            recordings::start,
        )
        .post(
            recordings::RECORDING_STOP_PATH,
            P::SdrControl,
            recordings::stop,
        )
        .get(
            alignment::ALIGNMENT_SIGNAL_PATH,
            P::AntennaView,
            alignment::signal,
        )
        .get(
            alignment::ALIGNMENT_LOG_PATH,
            P::AntennaView,
            alignment::log,
        )
        .post(
            alignment::ALIGNMENT_LOG_PATH,
            P::AntennaManage,
            alignment::record,
        )
        .delete(
            alignment::ALIGNMENT_LOG_ENTRY_PATH,
            P::AntennaManage,
            alignment::remove,
        )
        .get(
            alignment::ALIGNMENT_ASSISTANT_PATH,
            P::AntennaView,
            alignment::assistant_get,
        )
        .put(
            alignment::ALIGNMENT_ASSISTANT_PATH,
            P::AntennaManage,
            alignment::assistant_put,
        )
        .delete(
            alignment::ALIGNMENT_ASSISTANT_PATH,
            P::AntennaManage,
            alignment::assistant_clear,
        )
        .get(
            preferences::PREFERENCES_UI_PATH,
            Access::Public(preferences::PREFERENCES_UI_PUBLIC),
            preferences::get,
        )
        .put(
            preferences::PREFERENCES_UI_PATH,
            Access::Authenticated,
            preferences::put,
        )
        .get(pointing::POINTING_PATH, P::AntennaView, pointing::current)
        .get(offer::SATELLITE_OFFER_PATH, P::AntennaView, offer::list)
        .get(
            alignment_phone::ALIGNMENT_PHONE_PATH,
            P::AntennaView,
            alignment_phone::get,
        )
        .post(
            alignment_phone::ALIGNMENT_PHONE_PATH,
            P::AntennaView,
            alignment_phone::post,
        )
        .get(passes::PASSES_PATH, P::AntennaView, passes::list)
        .get(
            quality::QUALITY_MEASUREMENTS_PATH,
            P::ReceptionsView,
            quality::measurements,
        )
        .get(
            quality::QUALITY_SERIES_PATH,
            P::ReceptionsView,
            quality::series,
        )
        .get(alerts::ALERTS_PATH, P::AlertsView, alerts::list)
        .get(alerts::ALERT_RULES_PATH, P::AlertsView, alerts::rules)
        .get(alerts::ALERT_COUNT_PATH, P::AlertsView, alerts::count)
        .get(alerts::ALERT_PATH, P::AlertsView, alerts::detail)
        .post(
            alerts::ALERT_ACKNOWLEDGE_PATH,
            P::AlertsAcknowledge,
            alerts::acknowledge,
        )
        .get(
            alert_channels::ALERT_CHANNELS_PATH,
            P::AlertsManage,
            alert_channels::list,
        )
        .post(
            alert_channels::ALERT_CHANNEL_TEST_PATH,
            P::AlertsManage,
            alert_channels::test,
        )
        .put(
            alert_channels::ALERT_CHANNEL_SECRET_PATH,
            P::AlertsManage,
            alert_channels::put_secret,
        )
        .delete(
            alert_channels::ALERT_CHANNEL_SECRET_PATH,
            P::AlertsManage,
            alert_channels::delete_secret,
        )
        .get(
            receptions::RECEPTIONS_PATH,
            P::ReceptionsView,
            receptions::list,
        )
        .get(
            receptions::RECEPTIONS_EXPORT_PATH,
            P::ReceptionsView,
            reception_export::export,
        )
        .class(RateClass::Heavy)
        .get(
            receptions::RECEPTIONS_FACETS_PATH,
            P::ReceptionsView,
            receptions::facets,
        )
        .get(
            receptions::RECEPTION_SETTING_CHANGES_PATH,
            P::ReceptionsView,
            receptions::setting_changes,
        )
        .get(
            receptions::RECEPTION_PATH,
            P::ReceptionsView,
            receptions::detail,
        )
        .get(
            receptions::RECEPTION_PRODUCTS_PATH,
            P::ReceptionsView,
            receptions::products,
        )
        .get(
            validation_report::RECEPTION_VALIDATION_REPORT_PATH,
            P::ReceptionsView,
            validation_report::report,
        )
        .class(RateClass::Heavy)
        .get(
            text_search::TEXT_SEARCH_CATALOG_PATH,
            P::ReceptionsView,
            text_search::catalog_route,
        )
        // A search is a read written as a POST (it has a body): it takes the class of its method,
        // and has its own limits on time and concurrency.
        .post(
            text_search::TEXT_SEARCH_QUERY_PATH,
            P::ReceptionsView,
            text_search::query,
        )
        .post(
            text_search::TEXT_SEARCH_EXPORT_PATH,
            P::ImagesExport,
            text_search::export,
        )
        .class(RateClass::Heavy)
        .get(
            text_search::TEXT_SEARCH_FILTERS_PATH,
            P::ReceptionsView,
            text_search::list_filters,
        )
        .post(
            text_search::TEXT_SEARCH_FILTERS_PATH,
            P::ReceptionsView,
            text_search::create_filter,
        )
        .get(
            text_search::TEXT_SEARCH_FILTER_PATH,
            P::ReceptionsView,
            text_search::get_filter,
        )
        .put(
            text_search::TEXT_SEARCH_FILTER_PATH,
            P::ReceptionsView,
            text_search::replace_filter,
        )
        .delete(
            text_search::TEXT_SEARCH_FILTER_PATH,
            P::ReceptionsView,
            text_search::delete_filter,
        )
        .get(
            text_search::TEXT_SEARCH_RECORD_PATH,
            P::ReceptionsView,
            text_search::record,
        )
        .get(backup::BACKUPS_PATH, P::ConfigView, backup::list)
        .post(backup::BACKUPS_PATH, P::BackupManage, backup::create)
        .delete(backup::BACKUP_PATH, P::BackupManage, backup::delete)
        .get(
            backup::BACKUP_DOWNLOAD_PATH,
            P::BackupManage,
            backup::download,
        )
        .class(RateClass::Heavy)
        .post(backup::BACKUP_VERIFY_PATH, P::BackupManage, backup::verify)
        .post(
            backup::BACKUP_RESTORE_PATH,
            P::BackupManage,
            backup::restore,
        )
        .post(
            backup::BACKUP_UPLOAD_VERIFY_PATH,
            P::BackupManage,
            backup::upload_verify,
        )
        .class(RateClass::Heavy)
        .post(
            backup::BACKUP_UPLOAD_RESTORE_PATH,
            P::BackupManage,
            backup::upload_restore,
        )
        .class(RateClass::Heavy)
        .get(retention::RETENTION_PATH, P::ConfigView, retention::status)
        .put(
            retention::RETENTION_POLICY_PATH,
            P::StorageManage,
            retention::save,
        )
        .delete(
            retention::RETENTION_POLICY_PATH,
            P::StorageManage,
            retention::remove,
        )
        .get(
            retention::RETENTION_PREVIEW_PATH,
            P::ConfigView,
            retention::preview,
        )
        .class(RateClass::Heavy)
        .post(
            retention::RETENTION_ENABLE_PATH,
            P::StorageManage,
            retention::enable,
        )
        .post(
            retention::RETENTION_DISABLE_PATH,
            P::StorageManage,
            retention::disable,
        )
        .post(
            retention::RETENTION_RUN_PATH,
            P::RetentionRun,
            retention::run,
        )
        .class(RateClass::Heavy)
        .get(
            retention::RETENTION_RUNS_PATH,
            P::ConfigView,
            retention::runs,
        )
        .get(
            retention::RETENTION_PRODUCT_TYPES_PATH,
            P::ConfigView,
            retention::product_types,
        )
        .merge(image_routes())
        .merge(public_gallery_routes())
        .get(ws::WS_PATH, Access::Authenticated, ws::upgrade)
        .class(RateClass::WebSocket)
}

/// The public gallery (task 274, ADR-036): read-only, answered without a session, each route
/// checks that the gallery is enabled and the product published.
fn public_gallery_routes() -> Routes {
    use public_gallery as pg;
    let public = Access::Public(pg::PUBLIC_GALLERY_PUBLIC);
    Routes::new()
        .get(pg::PUBLIC_GALLERY_PATH, public, pg::describe)
        .get(pg::PUBLIC_GALLERY_LATEST_PATH, public, pg::latest)
        .get(pg::PUBLIC_GALLERY_PRODUCTS_PATH, public, pg::list)
        .get(pg::PUBLIC_GALLERY_PRODUCT_PATH, public, pg::detail)
        .get(pg::PUBLIC_GALLERY_THUMBNAIL_PATH, public, pg::thumbnail)
        .get(pg::PUBLIC_GALLERY_PREVIEW_PATH, public, pg::preview)
        .get(pg::PUBLIC_GALLERY_IMAGE_PATH, public, pg::image)
        .get(pg::PUBLIC_GALLERY_TILES_PATH, public, pg::tiles)
        .get(pg::PUBLIC_GALLERY_TILE_PATH, public, pg::tile)
        .get(pg::PUBLIC_GALLERY_OVERLAY_PATH, public, pg::overlay)
        .get(pg::PUBLIC_GALLERY_PIXEL_PATH, public, pg::pixel)
        .get(pg::PUBLIC_GALLERY_VALUES_PATH, public, pg::values)
        .get(pg::PUBLIC_GALLERY_DOWNLOAD_PATH, public, pg::download)
        .get(pg::PUBLIC_GALLERY_ANIMATION_PATH, public, pg::animation)
        .post(pg::PUBLIC_GALLERY_SEARCH_PATH, public, pg::search)
        .class(RateClass::Heavy)
}

/// The image, product and animation endpoints.
#[allow(clippy::too_many_lines)]
fn image_routes() -> Routes {
    use Permission as P;
    use enhanced_products as ep;
    Routes::new()
        .post(
            animations::ANIMATION_EXPORTS_PATH,
            P::ImagesExport,
            animations::create,
        )
        .class(RateClass::Heavy)
        .post(
            compositions::ANIMATION_COMPOSITIONS_PATH,
            P::ImagesExport,
            compositions::create,
        )
        .class(RateClass::Heavy)
        .get(
            animations::ANIMATION_EXPORT_PATH,
            P::ImagesExport,
            animations::status,
        )
        .delete(
            animations::ANIMATION_EXPORT_PATH,
            P::ImagesExport,
            animations::cancel,
        )
        .get(
            animations::ANIMATION_CAPABILITIES_PATH,
            P::ImagesView,
            animations::capabilities,
        )
        .post(
            watermark::WATERMARK_PREVIEW_PATH,
            P::ConfigChange,
            watermark::preview,
        )
        .post(
            watermark::WATERMARK_LOGO_UPLOAD_PATH,
            P::ConfigChange,
            watermark::upload_logo,
        )
        .class(RateClass::Heavy)
        .get(
            watermark::WATERMARK_LOGO_PATH,
            P::ConfigView,
            watermark::logo,
        )
        .get(
            watermark::WATERMARK_STATUS_PATH,
            P::ConfigView,
            watermark::status,
        )
        .post(
            watermark::WATERMARK_REGENERATE_PATH,
            P::ConfigChange,
            watermark::regenerate,
        )
        .post(
            watermark::WATERMARK_CANCEL_PATH,
            P::ConfigChange,
            watermark::cancel,
        )
        .get(ep::ENHANCED_PRODUCTS_PATH, P::ImagesView, ep::state)
        .put(
            ep::ENHANCED_PRODUCTS_ENABLED_PATH,
            P::ImagesProcess,
            ep::set_enabled,
        )
        .put(
            ep::ENHANCED_PRODUCTS_RULE_PATH,
            P::ImagesProcess,
            ep::save_rule,
        )
        .delete(
            ep::ENHANCED_PRODUCTS_RULE_PATH,
            P::ImagesProcess,
            ep::remove_rule,
        )
        .post(
            ep::ENHANCED_PRODUCTS_RESET_PATH,
            P::ImagesProcess,
            ep::reset,
        )
        .post(
            ep::ENHANCED_PRODUCTS_ADD_MISSING_PATH,
            P::ImagesProcess,
            ep::add_missing,
        )
        .post(
            ep::ENHANCED_PRODUCTS_PREVIEW_PATH,
            P::ImagesProcess,
            ep::preview,
        )
        .get(
            ep::ENHANCED_PRODUCTS_BACKFILL_PATH,
            P::ImagesView,
            ep::backfill_count,
        )
        .post(
            ep::ENHANCED_PRODUCTS_BACKFILL_PATH,
            P::ImagesProcess,
            ep::start_backfill,
        )
        .class(RateClass::Heavy)
        .delete(
            ep::ENHANCED_PRODUCTS_BACKFILL_CANCEL_PATH,
            P::ImagesProcess,
            ep::cancel_backfill,
        )
        .get(catalog::CATALOG_PATH, P::ImagesView, catalog::list)
        .get(products::PRODUCTS_PATH, P::ImagesView, products::list)
        .get(
            products::PRODUCTS_STATUS_PATH,
            P::ImagesView,
            products::status,
        )
        .get(
            products::PRODUCTS_LATEST_PATH,
            P::ImagesView,
            products::latest,
        )
        .get(
            products::PRODUCTS_SERIES_PATH,
            P::ImagesView,
            products::series,
        )
        .get(
            products::PRODUCTS_FACETS_PATH,
            P::ImagesView,
            products::facets,
        )
        .get(
            products::PRODUCTS_REINDEX_PATH,
            P::ImagesView,
            products::reindex_progress,
        )
        .post(
            products::PRODUCTS_REINDEX_PATH,
            P::StorageManage,
            products::reindex_start,
        )
        .class(RateClass::Heavy)
        .post(
            products::PRODUCTS_REINDEX_CANCEL_PATH,
            P::StorageManage,
            products::reindex_cancel,
        )
        .get(products::PRODUCT_PATH, P::ImagesView, products::detail)
        .delete(
            products::PRODUCT_PATH,
            P::StorageManage,
            products::delete_product,
        )
        .get(
            products::PRODUCT_NEIGHBORS_PATH,
            P::ImagesView,
            products::neighbors,
        )
        .get(
            products::PRODUCT_METADATA_PATH,
            P::ImagesView,
            products::metadata,
        )
        .get(
            products::PRODUCT_COVERAGE_PATH,
            P::ImagesView,
            products::coverage,
        )
        .get(products::PRODUCT_PIXEL_PATH, P::ImagesView, products::pixel)
        .get(
            enhance::IMAGE_OPERATIONS_PATH,
            P::ImagesView,
            enhance::operations,
        )
        .get(
            image_tables::IMAGE_TABLES_PATH,
            P::ImagesView,
            image_tables::list,
        )
        .post(
            image_tables::IMAGE_TABLES_PATH,
            P::ImagesProcess,
            image_tables::import,
        )
        .delete(
            image_tables::IMAGE_TABLE_PATH,
            P::ImagesProcess,
            image_tables::remove,
        )
        .get(
            image_tables2d::IMAGE_TABLES_2D_PATH,
            P::ImagesView,
            image_tables2d::list,
        )
        .post(
            image_tables2d::IMAGE_TABLES_2D_PATH,
            P::ImagesProcess,
            image_tables2d::import,
        )
        .delete(
            image_tables2d::IMAGE_TABLE_2D_PATH,
            P::ImagesProcess,
            image_tables2d::remove,
        )
        .get(
            enhance::PRODUCT_ENHANCEMENTS_PATH,
            P::ImagesView,
            enhance::list,
        )
        .post(
            enhance::PRODUCT_ENHANCEMENTS_PATH,
            P::ImagesProcess,
            enhance::save,
        )
        .delete(
            processing::PRODUCT_DERIVED_PATH,
            P::ImagesProcess,
            processing::delete_derived,
        )
        .get(
            processing::PRODUCT_PROCESSING_PATH,
            P::ImagesView,
            processing::history,
        )
        .get(
            processing::PRODUCT_PROCESSING_VERSION_PATH,
            P::ImagesView,
            processing::version,
        )
        .post(
            processing::PRODUCT_PROCESSING_REAPPLY_PATH,
            P::ImagesProcess,
            processing::reapply,
        )
        .post(
            enhance::PRODUCT_ENHANCEMENT_PREVIEW_PATH,
            P::ImagesProcess,
            enhance::preview,
        )
        .post(
            enhance::PRODUCT_ENHANCEMENT_HISTOGRAM_PATH,
            P::ImagesProcess,
            enhance::histogram,
        )
        .post(
            enhance::PRODUCT_ENHANCEMENT_LEGEND_PATH,
            P::ImagesProcess,
            enhance::legend,
        )
        .get(
            enhance::PRODUCT_ENHANCEMENT_IMAGE_PATH,
            P::ImagesView,
            enhance::picture,
        )
        .get(
            compose::IMAGE_COMPOSITIONS_PATH,
            P::ImagesView,
            compose::compositions,
        )
        .get(
            compose::PRODUCT_SCAN_SIBLINGS_PATH,
            P::ImagesView,
            compose::scan_siblings,
        )
        .post(
            compose::COMPOSITIONS_RESOLVE_PATH,
            P::ImagesProcess,
            compose::resolve,
        )
        .post(
            compose::COMPOSITIONS_PREVIEW_PATH,
            P::ImagesProcess,
            compose::preview,
        )
        .post(compose::COMPOSITIONS_PATH, P::ImagesProcess, compose::save)
        .get(
            compose::COMPOSITION_RECIPES_PATH,
            P::ImagesView,
            compose::recipes,
        )
        .get(
            compose::COMPOSITION_RECIPE_PATH,
            P::ImagesView,
            compose::recipe,
        )
        .put(
            compose::COMPOSITION_RECIPE_PATH,
            P::ImagesProcess,
            compose::put_recipe,
        )
        .delete(
            compose::COMPOSITION_RECIPE_PATH,
            P::ImagesProcess,
            compose::delete_recipe,
        )
        .get(
            composite::IMAGE_COMPOSITES_PATH,
            P::ImagesView,
            composite::composites,
        )
        .post(
            composite::COMPOSITES_RESOLVE_PATH,
            P::ImagesProcess,
            composite::resolve,
        )
        .post(
            composite::COMPOSITES_PREVIEW_PATH,
            P::ImagesProcess,
            composite::preview,
        )
        .post(
            composite::COMPOSITES_PATH,
            P::ImagesProcess,
            composite::save,
        )
        .get(
            overlay::PRODUCT_OVERLAY_PATH,
            P::ImagesView,
            overlay::overlay,
        )
        .get(export::PRODUCT_EXPORTS_PATH, P::ImagesExport, export::list)
        .get(
            export::PRODUCT_DOWNLOAD_PATH,
            P::ImagesExport,
            export::download_original,
        )
        .class(RateClass::Heavy)
        .get(
            export::PRODUCT_VERSION_DOWNLOAD_PATH,
            P::ImagesExport,
            export::download_version,
        )
        .class(RateClass::Heavy)
        .get(
            products::PRODUCT_HISTORY_PATH,
            P::ImagesView,
            products::history,
        )
        .get(
            products::PRODUCT_IMAGE_PATH,
            P::ImagesView,
            products::content,
        )
        .get(
            products::PRODUCT_THUMBNAIL_PATH,
            P::ImagesView,
            products::thumbnail,
        )
        .get(
            products::PRODUCT_PREVIEW_PATH,
            P::ImagesView,
            products::preview,
        )
        .get(products::PRODUCT_TILES_PATH, P::ImagesView, products::tiles)
        .get(products::PRODUCT_TILE_PATH, P::ImagesView, products::tile)
}

/// Like [`router`], with more declared routes under the same layers (tests).
pub(crate) fn build(context: ApiContext, extra: Routes) -> Router {
    let max_body = context.limits().max_body_bytes;
    let (routes, table) = api_routes()
        .merge(crate::external::external_routes())
        .merge(extra)
        .into_parts();
    let table = Arc::new(table);
    let enforcer = Enforcer::new(context.clone(), Arc::clone(&table));
    let gate = Gate {
        context: context.clone(),
        table,
    };
    // Outermost last: the envelope, the guard, the limiter by client address (task 121), the
    // authorization, then the limiter by user.
    routes
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(max_body))
        .layer(from_fn_with_state(gate.clone(), limit_user))
        .layer(from_fn_with_state(enforcer, enforce))
        .layer(from_fn_with_state(gate, limit_client))
        .layer(from_fn_with_state(context.clone(), guard))
        .layer(from_fn_with_state(context.clone(), envelope))
        .with_state(context)
}

/// Unknown API paths answer in the error format and never reach the interface; every other path
/// is a file of the interface or a client route.
async fn fallback(State(context): State<ApiContext>, request: Request) -> Response {
    let path = request.uri().path();
    if is_api_path(path) {
        return ApiFailure::api(ApiError::NotFound).into_response();
    }
    assets::serve(context.assets(), &request_method(&request), path)
}

fn request_method(request: &Request) -> Method {
    request.method().clone()
}
