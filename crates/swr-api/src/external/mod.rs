// SPDX-License-Identifier: GPL-3.0-or-later

//! The external API (task 364, [ADR-041](../../../docs/architecture/decisions/ADR-041-public-api.md)):
//! the read resources a program with an API token reaches under `/api/external/v1`.
//!
//! Every body here is a type of its own, built field by field from an allow-list, so that a field
//! added to an internal type never becomes public by itself. The queries are the ones of the
//! internal handlers; nothing is copied from them. Only `GET` routes exist, each declared with its
//! scope by [`Routes::get_external`].

mod alerts;
mod common;
mod deprecation;
mod events;
mod feed;
mod products;
mod quality;
mod receptions;
mod station;
mod stream;

use swr_auth::Scope;

use crate::authorization::{Routes, TokenAccess};
use crate::rate_limit::RateClass;

pub use deprecation::Deprecation;
pub use feed::publish as publish_events;
pub use stream::StreamLimits;
pub(crate) use stream::EventStream;

/// The base of every route of the first version.
pub const EXTERNAL_V1: &str = "/api/external/v1";

/// Path of the token the request used.
pub const TOKEN_PATH: &str = "/api/external/v1/token";
/// Path of the station status.
pub const STATUS_PATH: &str = "/api/external/v1/status";
/// Path of the satellite list.
pub const SATELLITES_PATH: &str = "/api/external/v1/satellites";
/// Path of one satellite.
pub const SATELLITE_PATH: &str = "/api/external/v1/satellites/{id}";
/// Path of the reception list.
pub const RECEPTIONS_PATH: &str = "/api/external/v1/receptions";
/// Path of one reception.
pub const RECEPTION_PATH: &str = "/api/external/v1/receptions/{id}";
/// Path of the product list.
pub const PRODUCTS_PATH: &str = "/api/external/v1/products";
/// Path of the newest product of each kind of a satellite.
pub const PRODUCTS_LATEST_PATH: &str = "/api/external/v1/products/latest";
/// Path of one product.
pub const PRODUCT_PATH: &str = "/api/external/v1/products/{id}";
/// Path of the thumbnail of a product.
pub const PRODUCT_THUMBNAIL_PATH: &str = "/api/external/v1/products/{id}/thumbnail";
/// Path of the preview of a product.
pub const PRODUCT_PREVIEW_PATH: &str = "/api/external/v1/products/{id}/preview";
/// Path of the stored file of a product.
pub const PRODUCT_DOWNLOAD_PATH: &str = "/api/external/v1/products/{id}/download";
/// Path of the names of the quality history.
pub const QUALITY_MEASUREMENTS_PATH: &str = "/api/external/v1/quality/measurements";
/// Path of the series of the quality history.
pub const QUALITY_SERIES_PATH: &str = "/api/external/v1/quality/series";
/// Path of the active alerts.
pub const ALERTS_PATH: &str = "/api/external/v1/alerts";
/// Path of one alert.
pub const ALERT_PATH: &str = "/api/external/v1/alerts/{id}";
/// Path of the event stream.
pub const EVENTS_PATH: &str = "/api/external/v1/events";

/// The routes of the external API, each with the scope it asks of the token. They are not part of
/// [`crate::api_routes`]: those are the routes of the interface, which a session opens, and the
/// suites that walk them (the roles matrix, the REST checks, the leakage and fuzz suites) do not
/// apply to a route that takes a token. [`crate::router`] serves both.
#[must_use]
pub fn external_routes() -> Routes {
    Routes::new()
        .get_external(TOKEN_PATH, TokenAccess::Any, station::token)
        .get_external(STATUS_PATH, Scope::StatusRead, station::status)
        .get_external(SATELLITES_PATH, Scope::SatellitesRead, station::satellites)
        .get_external(SATELLITE_PATH, Scope::SatellitesRead, station::satellite)
        .get_external(RECEPTIONS_PATH, Scope::ReceptionsRead, receptions::list)
        .get_external(RECEPTION_PATH, Scope::ReceptionsRead, receptions::detail)
        .get_external(PRODUCTS_PATH, Scope::ProductsRead, products::list)
        // Declared before `{id}`: the router prefers the literal segment, and the table lists both.
        .get_external(PRODUCTS_LATEST_PATH, Scope::ProductsRead, products::latest)
        .get_external(PRODUCT_PATH, Scope::ProductsRead, products::detail)
        .get_external(
            PRODUCT_THUMBNAIL_PATH,
            Scope::ProductsRead,
            products::thumbnail,
        )
        .get_external(PRODUCT_PREVIEW_PATH, Scope::ProductsRead, products::preview)
        .get_external(
            PRODUCT_DOWNLOAD_PATH,
            Scope::ProductsDownload,
            products::download,
        )
        .class(RateClass::Heavy)
        .get_external(
            QUALITY_MEASUREMENTS_PATH,
            Scope::QualityRead,
            quality::measurements,
        )
        .get_external(QUALITY_SERIES_PATH, Scope::QualityRead, quality::series)
        .get_external(ALERTS_PATH, Scope::AlertsRead, alerts::list)
        .get_external(ALERT_PATH, Scope::AlertsRead, alerts::detail)
        // Any valid token: the scope of each type is checked by the handler, so a client may ask
        // for several types.
        .get_external(EVENTS_PATH, TokenAccess::Any, events::events)
}

#[cfg(test)]
mod tests {
    /// A body that flattens another type, or leaves a field out when it is empty, would let a field
    /// of an internal type through by itself, or change the shape of an answer without notice.
    #[test]
    fn the_bodies_are_built_field_by_field() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/external");
        let mut checked = 0;
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().is_some_and(|name| name == "mod.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let code = text.split("#[cfg(test)]").next().unwrap();
            for banned in [
                "serde(flatten",
                "skip_serializing_if",
                "serde_json::Value",
                "Serialize for",
            ] {
                assert!(!code.contains(banned), "{}: {banned}", path.display());
            }
            checked += 1;
        }
        assert!(checked >= 6);
    }
}
