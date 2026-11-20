// SPDX-License-Identifier: GPL-3.0-or-later

//! The router: the endpoints of `/api/v1`, the layers every request goes through, and the
//! fallback that serves the web interface for paths outside `/api/`.

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::Method;
use axum::middleware::from_fn_with_state;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};

use crate::animations;
use crate::assets;
use crate::auth;
use crate::catalog;
use crate::compositions;
use crate::config;
use crate::compose;
use crate::composite;
use crate::enhance;
use crate::processing;
use crate::error::ApiError;
use crate::middleware::{envelope, guard, is_api_path};
use crate::{image_tables, image_tables2d};
use crate::monitor;
use crate::overlay;
use crate::pipelines;
use crate::platform;
use crate::plugins;
use crate::recordings;
use crate::response::ApiFailure;
use crate::satellites;
use crate::sdr;
use crate::export;
use crate::products;
use crate::alignment;
use crate::orbital;
use crate::pointing;
use crate::quality;
use crate::receptions;
use crate::retention;
use crate::enhanced_products;
use crate::storage;
use crate::system::{self, ApiContext};
use crate::ws;

/// Path of the system information endpoint.
pub const SYSTEM_INFO_PATH: &str = "/api/v1/system/info";
/// Path of the platform and performance profile endpoint.
pub const SYSTEM_PLATFORM_PATH: &str = "/api/v1/system/platform";
pub use crate::monitor::{MONITOR_HISTORY_PATH, MONITOR_SNAPSHOT_PATH};

/// The complete router: endpoints, limits, host and origin checks, error format and security
/// headers.
pub fn router(context: ApiContext) -> Router {
    build(context, Router::new())
}

/// Like [`router`], with more routes under the same layers (tests).
pub(crate) fn build(context: ApiContext, extra: Router<ApiContext>) -> Router {
    let max_body = context.limits().max_body_bytes;
    Router::new()
        .route(SYSTEM_INFO_PATH, get(system::system_info))
        .route(auth::AUTH_SESSION_PATH, get(auth::session))
        .route(auth::AUTH_SIGN_IN_PATH, post(auth::sign_in))
        .route(auth::AUTH_SIGN_OUT_PATH, post(auth::sign_out))
        .route(auth::AUTH_PASSWORD_PATH, put(auth::change_password))
        .route(SYSTEM_PLATFORM_PATH, get(platform::system_platform))
        .route(monitor::MONITOR_SNAPSHOT_PATH, get(monitor::snapshot))
        .route(monitor::MONITOR_HISTORY_PATH, get(monitor::history))
        .route(config::CONFIG_PATH, get(config::get_config))
        .route(config::CONFIG_SCHEMA_PATH, get(config::get_schema))
        .route(config::CONFIG_VALIDATE_PATH, post(config::validate))
        .route(config::CONFIG_SECTION_PATH, put(config::put_section))
        .route(
            config::SYSTEM_RESTART_PATH,
            get(config::restart_capability).post(config::restart),
        )
        .route(satellites::SATELLITES_PATH, get(satellites::list))
        .route(satellites::SATELLITE_PATH, get(satellites::detail))
        .route(
            satellites::SATELLITE_SELECTION_PATH,
            put(satellites::select),
        )
        .route(pipelines::PIPELINES_PATH, get(pipelines::list))
        .route(pipelines::PIPELINE_PATH, get(pipelines::detail))
        .route(pipelines::PIPELINE_START_PATH, post(pipelines::start))
        .route(pipelines::PIPELINE_STOP_PATH, post(pipelines::stop))
        .route(pipelines::PIPELINE_RESTART_PATH, post(pipelines::restart))
        .route(
            pipelines::PIPELINE_PARAMETERS_PATH,
            put(pipelines::set_parameters),
        )
        .route(sdr::SDR_DEVICES_PATH, get(sdr::list))
        .route(sdr::SDR_RESCAN_PATH, post(sdr::rescan))
        .route(sdr::SDR_CAPABILITIES_PATH, get(sdr::capabilities))
        .route(sdr::SDR_PROBE_PATH, post(sdr::probe))
        .route(sdr::SDR_DEVICE_PATH, get(sdr::detail))
        .route(sdr::SDR_STATUS_PATH, get(sdr::status_get))
        .route(sdr::SDR_CONNECT_PATH, post(sdr::connect))
        .route(sdr::SDR_DISCONNECT_PATH, post(sdr::disconnect))
        .route(sdr::SDR_SETTINGS_PATH, put(sdr::settings))
        .route(
            sdr::SDR_SPECTRUM_PATH,
            get(sdr::spectrum_get).put(sdr::spectrum_put),
        )
        .route(
            sdr::SDR_SIGNAL_QUALITY_PATH,
            get(sdr::quality_get)
                .put(sdr::quality_put)
                .delete(sdr::quality_delete),
        )
        .route(
            animations::ANIMATION_EXPORTS_PATH,
            post(animations::create),
        )
        .route(
            compositions::ANIMATION_COMPOSITIONS_PATH,
            post(compositions::create),
        )
        .route(
            animations::ANIMATION_EXPORT_PATH,
            get(animations::status).delete(animations::cancel),
        )
        .route(
            animations::ANIMATION_CAPABILITIES_PATH,
            get(animations::capabilities),
        )
        .route(plugins::PLUGINS_PATH, get(plugins::list))
        .route(plugins::PLUGIN_PATH, get(plugins::detail))
        .route(
            recordings::RECORDINGS_PATH,
            get(recordings::list).post(recordings::start),
        )
        .route(recordings::RECORDING_STOP_PATH, post(recordings::stop))
        .route(storage::STORAGE_STATUS_PATH, get(storage::status))
        .route(retention::RETENTION_PATH, get(retention::status))
        .route(
            retention::RETENTION_POLICY_PATH,
            put(retention::save).delete(retention::remove),
        )
        .route(retention::RETENTION_PREVIEW_PATH, get(retention::preview))
        .route(retention::RETENTION_ENABLE_PATH, post(retention::enable))
        .route(retention::RETENTION_DISABLE_PATH, post(retention::disable))
        .route(retention::RETENTION_RUN_PATH, post(retention::run))
        .route(retention::RETENTION_RUNS_PATH, get(retention::runs))
        .route(
            enhanced_products::ENHANCED_PRODUCTS_PATH,
            get(enhanced_products::state),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_ENABLED_PATH,
            put(enhanced_products::set_enabled),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_RULE_PATH,
            put(enhanced_products::save_rule).delete(enhanced_products::remove_rule),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_RESET_PATH,
            post(enhanced_products::reset),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_PREVIEW_PATH,
            post(enhanced_products::preview),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_BACKFILL_PATH,
            get(enhanced_products::backfill_count).post(enhanced_products::start_backfill),
        )
        .route(
            enhanced_products::ENHANCED_PRODUCTS_BACKFILL_CANCEL_PATH,
            delete(enhanced_products::cancel_backfill),
        )
        .route(catalog::CATALOG_PATH, get(catalog::list))
        .route(alignment::ALIGNMENT_SIGNAL_PATH, get(alignment::signal))
        .route(
            alignment::ALIGNMENT_LOG_PATH,
            get(alignment::log).post(alignment::record),
        )
        .route(alignment::ALIGNMENT_LOG_ENTRY_PATH, delete(alignment::remove))
        .route(pointing::POINTING_PATH, get(pointing::current))
        .route(orbital::ORBITAL_PATH, get(orbital::overview))
        .route(orbital::ORBITAL_REFRESH_PATH, post(orbital::refresh))
        .route(orbital::ORBITAL_UPLOAD_PATH, post(orbital::upload))
        .route(
            orbital::ORBITAL_ELEMENTS_PATH,
            get(orbital::elements).delete(orbital::remove),
        )
        .route(orbital::ORBITAL_POSITION_PATH, get(orbital::position))
        .route(quality::QUALITY_MEASUREMENTS_PATH, get(quality::measurements))
        .route(quality::QUALITY_SERIES_PATH, get(quality::series))
        .route(receptions::RECEPTIONS_PATH, get(receptions::list))
        .route(receptions::RECEPTIONS_FACETS_PATH, get(receptions::facets))
        .route(
            receptions::RECEPTION_SETTING_CHANGES_PATH,
            get(receptions::setting_changes),
        )
        .route(receptions::RECEPTION_PATH, get(receptions::detail))
        .route(receptions::RECEPTION_PRODUCTS_PATH, get(receptions::products))
        .route(products::PRODUCTS_PATH, get(products::list))
        .route(products::PRODUCTS_STATUS_PATH, get(products::status))
        .route(products::PRODUCTS_LATEST_PATH, get(products::latest))
        .route(products::PRODUCTS_SERIES_PATH, get(products::series))
        .route(products::PRODUCTS_FACETS_PATH, get(products::facets))
        .route(
            products::PRODUCTS_REINDEX_PATH,
            get(products::reindex_progress).post(products::reindex_start),
        )
        .route(
            products::PRODUCTS_REINDEX_CANCEL_PATH,
            post(products::reindex_cancel),
        )
        .route(products::PRODUCT_PATH, get(products::detail))
        .route(products::PRODUCT_NEIGHBORS_PATH, get(products::neighbors))
        .route(products::PRODUCT_METADATA_PATH, get(products::metadata))
        .route(products::PRODUCT_COVERAGE_PATH, get(products::coverage))
        .route(products::PRODUCT_PIXEL_PATH, get(products::pixel))
        .route(enhance::IMAGE_OPERATIONS_PATH, get(enhance::operations))
        .route(
            image_tables::IMAGE_TABLES_PATH,
            get(image_tables::list).post(image_tables::import),
        )
        .route(
            image_tables::IMAGE_TABLE_PATH,
            axum::routing::delete(image_tables::remove),
        )
        .route(
            image_tables2d::IMAGE_TABLES_2D_PATH,
            get(image_tables2d::list).post(image_tables2d::import),
        )
        .route(
            image_tables2d::IMAGE_TABLE_2D_PATH,
            axum::routing::delete(image_tables2d::remove),
        )
        .route(
            enhance::PRODUCT_ENHANCEMENTS_PATH,
            get(enhance::list).post(enhance::save),
        )
        .route(
            processing::PRODUCT_DERIVED_PATH,
            axum::routing::delete(processing::delete_derived),
        )
        .route(processing::PRODUCT_PROCESSING_PATH, get(processing::history))
        .route(
            processing::PRODUCT_PROCESSING_VERSION_PATH,
            get(processing::version),
        )
        .route(
            processing::PRODUCT_PROCESSING_REAPPLY_PATH,
            post(processing::reapply),
        )
        .route(
            enhance::PRODUCT_ENHANCEMENT_PREVIEW_PATH,
            post(enhance::preview),
        )
        .route(
            enhance::PRODUCT_ENHANCEMENT_HISTOGRAM_PATH,
            post(enhance::histogram),
        )
        .route(
            enhance::PRODUCT_ENHANCEMENT_LEGEND_PATH,
            post(enhance::legend),
        )
        .route(
            enhance::PRODUCT_ENHANCEMENT_IMAGE_PATH,
            get(enhance::picture),
        )
        .route(compose::IMAGE_COMPOSITIONS_PATH, get(compose::compositions))
        .route(compose::PRODUCT_SCAN_SIBLINGS_PATH, get(compose::scan_siblings))
        .route(compose::COMPOSITIONS_RESOLVE_PATH, post(compose::resolve))
        .route(compose::COMPOSITIONS_PREVIEW_PATH, post(compose::preview))
        .route(compose::COMPOSITIONS_PATH, post(compose::save))
        .route(compose::COMPOSITION_RECIPES_PATH, get(compose::recipes))
        .route(
            compose::COMPOSITION_RECIPE_PATH,
            get(compose::recipe)
                .put(compose::put_recipe)
                .delete(compose::delete_recipe),
        )
        .route(composite::IMAGE_COMPOSITES_PATH, get(composite::composites))
        .route(composite::COMPOSITES_RESOLVE_PATH, post(composite::resolve))
        .route(composite::COMPOSITES_PREVIEW_PATH, post(composite::preview))
        .route(composite::COMPOSITES_PATH, post(composite::save))
        .route(overlay::PRODUCT_OVERLAY_PATH, get(overlay::overlay))
        .route(export::PRODUCT_EXPORTS_PATH, get(export::list))
        .route(export::PRODUCT_DOWNLOAD_PATH, get(export::download_original))
        .route(export::PRODUCT_VERSION_DOWNLOAD_PATH, get(export::download_version))
        .route(products::PRODUCT_HISTORY_PATH, get(products::history))
        .route(products::PRODUCT_IMAGE_PATH, get(products::content))
        .route(products::PRODUCT_THUMBNAIL_PATH, get(products::thumbnail))
        .route(products::PRODUCT_PREVIEW_PATH, get(products::preview))
        .route(products::PRODUCT_TILES_PATH, get(products::tiles))
        .route(products::PRODUCT_TILE_PATH, get(products::tile))
        .route(ws::WS_PATH, get(ws::upgrade))
        .merge(extra)
        .fallback(fallback)
        .layer(DefaultBodyLimit::max(max_body))
        .layer(from_fn_with_state(context.clone(), auth::check_session))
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
