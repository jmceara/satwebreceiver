// SPDX-License-Identifier: GPL-3.0-or-later

//! The products of the external API: the index, the images and the stored file.
//!
//! The bodies are built field by field from the allow-list of ADR-041. No path, no area, no
//! reception source and no bit depth: `sha256` and `sizeBytes` describe the stored file, which is
//! what `/download` serves. The images and the file are served by the handlers of the internal
//! API (same `ETag`, `304`, ranges and limits); only the checks of the identifier are the
//! external ones, so a malformed or unknown identifier is the same `404`.

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use serde::Serialize;
use swr_storage::index::{self, IndexEntry, IndexQuery, IndexedProduct, Media, ReceptionStatus};

use super::common::{
    Collection, Paging, Problems, UNKNOWN, add_filter, check_filter_counts, check_range, invalid,
    no_parameters, not_found, pairs, plain, time,
};
use crate::error::ApiError;
use crate::products::{database_failure, is_valid_id, relayed_via, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProductBody {
    id: String,
    satellite: Option<String>,
    channel: Option<String>,
    region: Option<String>,
    #[serde(rename = "type")]
    product_type: String,
    title: Option<String>,
    format: Option<String>,
    /// `image` or `other`.
    media: &'static str,
    status: &'static str,
    /// UTC; the time of the product, or of its reception when it carries none.
    time: String,
    time_from_reception: bool,
    indexed_at: String,
    reception_id: Option<String>,
    /// The satellite of the reception that relayed the image, when it is another one.
    relayed_via: Option<String>,
    /// The original of a derived version.
    derived_from: Option<String>,
    /// The rule of automatic products that made it.
    rule: Option<String>,
    width_px: Option<u32>,
    height_px: Option<u32>,
    /// The size of the stored file.
    size_bytes: u64,
    /// The SHA-256 of the stored file, lowercase hexadecimal.
    sha256: String,
}

impl From<&IndexedProduct> for ProductBody {
    fn from(product: &IndexedProduct) -> Self {
        let e: &IndexEntry = &product.entry;
        Self {
            id: e.id.clone(),
            satellite: e.satellite.clone(),
            channel: e.channel.clone(),
            region: e.region.clone(),
            product_type: e.product_type.clone(),
            title: e.title.clone(),
            format: e.format.clone(),
            media: e.media.name(),
            status: e.status.name(),
            time: format_time(e.product_time),
            time_from_reception: e.time_from_reception,
            indexed_at: format_time(e.indexed_at),
            reception_id: e.reception.clone(),
            relayed_via: relayed_via(
                e.satellite.as_deref(),
                product.reception_satellite.as_deref(),
            ),
            derived_from: product.parent_id.clone(),
            rule: e.rule.clone(),
            width_px: e.width,
            height_px: e.height,
            size_bytes: product.size,
            sha256: product.checksum.clone(),
        }
    }
}

/// An item of `/products/latest`: the fields of a product that the index row holds.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestBody {
    id: String,
    satellite: Option<String>,
    channel: Option<String>,
    region: Option<String>,
    #[serde(rename = "type")]
    product_type: String,
    title: Option<String>,
    status: &'static str,
    time: String,
    rule: Option<String>,
    width_px: Option<u32>,
    height_px: Option<u32>,
}

impl From<IndexEntry> for LatestBody {
    fn from(e: IndexEntry) -> Self {
        Self {
            time: format_time(e.product_time),
            status: e.status.name(),
            id: e.id,
            satellite: e.satellite,
            channel: e.channel,
            region: e.region,
            product_type: e.product_type,
            title: e.title,
            rule: e.rule,
            width_px: e.width,
            height_px: e.height,
        }
    }
}

fn is_reception_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

/// The query a request describes: the filters of ADR-041, `limit` and `cursor`.
fn parse_query(raw: Option<&str>) -> Result<(IndexQuery, Paging), ApiFailure> {
    let mut query = IndexQuery::default();
    let mut paging = Paging::default();
    let mut problems: Problems = Vec::new();
    for (name, value) in pairs(raw, &["satellite", "channel", "region", "type", "status"])? {
        let value = value.as_str();
        match name.as_str() {
            "satellite" => add_filter(&mut query.satellite, "satellite", value, &mut problems),
            "channel" => add_filter(&mut query.channel, "channel", value, &mut problems),
            "region" => add_filter(&mut query.region, "region", value, &mut problems),
            "type" => add_filter(&mut query.product_type, "type", value, &mut problems),
            "status" => match ReceptionStatus::from_name(value) {
                Some(status) => {
                    if !query.status.contains(&status) {
                        query.status.push(status);
                    }
                }
                None => problems.push((
                    "status",
                    "external.invalid_parameter",
                    "Use complete, incomplete, in_progress, unknown or reduced.",
                )),
            },
            "media" => match Media::from_name(value) {
                Some(media) => query.media = Some(media),
                None => {
                    problems.push(("media", "external.invalid_parameter", "Use image or other."));
                }
            },
            "receptionId" => {
                if is_reception_id(value) {
                    query.reception = Some(value.to_owned());
                } else {
                    problems.push((
                        "receptionId",
                        "external.invalid_parameter",
                        "Use the identifier of a reception.",
                    ));
                }
            }
            "from" => query.from = time("from", value, &mut problems),
            "to" => query.to = time("to", value, &mut problems),
            _ if paging.read(&name, value, &mut problems) => {}
            _ => problems.push(UNKNOWN),
        }
    }
    check_range(query.from, query.to, &mut problems);
    check_filter_counts(
        &[
            ("satellite", query.satellite.len()),
            ("channel", query.channel.len()),
            ("region", query.region.len()),
            ("type", query.product_type.len()),
            ("status", query.status.len()),
        ],
        &mut problems,
    );
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    query.limit = paging.limit;
    query.offset = paging.offset;
    Ok((query, paging))
}

/// `GET /products`: newest first.
pub(super) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let (query, paging) = parse_query(raw.as_deref())?;
    let page = index::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    let next_cursor = paging.next(page.items.len(), page.total);
    Ok(json_response(
        StatusCode::OK,
        &Collection {
            items: page.items.iter().map(ProductBody::from).collect(),
            next_cursor,
        },
    ))
}

/// The product with this identifier: a malformed one and an unknown one are the same `404`.
async fn find(context: &ApiContext, id: &str) -> Result<IndexedProduct, ApiFailure> {
    let services = services(context)?;
    if !is_valid_id(id) {
        return Err(not_found());
    }
    index::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)
}

/// `GET /products/{id}`.
pub(super) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let product = find(&context, &id).await?;
    Ok(json_response(StatusCode::OK, &ProductBody::from(&product)))
}

#[derive(Debug, Serialize)]
struct LatestList {
    items: Vec<LatestBody>,
}

/// `GET /products/latest?satellite=<id>`: the newest product of each kind, channel and region of
/// one satellite (at most 200), as the internal resource gives it. `satellite` is required.
pub(super) async fn latest(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let mut wanted: Option<String> = None;
    let mut problems: Problems = Vec::new();
    for (name, value) in pairs(raw.as_deref(), &[])? {
        match name.as_str() {
            "satellite" => match plain(&value, 128) {
                Some(id) => wanted = Some(id),
                None => problems.push((
                    "satellite",
                    "external.invalid_parameter",
                    "A satellite is plain text of 1 to 128 bytes.",
                )),
            },
            _ => problems.push(UNKNOWN),
        }
    }
    if wanted.is_none() && problems.is_empty() {
        problems.push((
            "satellite",
            "external.invalid_parameter",
            "The satellite is required.",
        ));
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let profile = satellites
        .catalog()
        .get(&wanted.unwrap_or_default())
        .ok_or_else(not_found)?
        .id
        .clone();
    let rows = index::latest_per_product(&services.database, &profile)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &LatestList {
            items: rows.into_iter().map(LatestBody::from).collect(),
        },
    ))
}

/// `GET /products/{id}/thumbnail`: the PNG, with `ETag` and `304`.
pub(super) async fn thumbnail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    find(&context, &id).await?;
    crate::products::thumbnail(State(context), Path(id), headers).await
}

/// `GET /products/{id}/preview`: the JPEG, with `ETag` and `304`.
pub(super) async fn preview(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    find(&context, &id).await?;
    crate::products::preview(State(context), Path(id), RawQuery(None), headers).await
}

/// `GET /products/{id}/download`: the stored file, with `ETag`, `304` and one `Range`. Heavy.
pub(super) async fn download(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    find(&context, &id).await?;
    crate::export::download_original(State(context), Path(id), RawQuery(None), method, headers)
        .await
}
