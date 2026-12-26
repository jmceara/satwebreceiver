// SPDX-License-Identifier: GPL-3.0-or-later

//! The product resources (task 088): the list of the indexed products with filters, sort and
//! paging, one product, the state of the index, and the re-indexing command with its progress;
//! and the `products.indexed` channel the gallery listens to. Task 089 adds the thumbnail of an
//! image and task 219 its renditions: the preview and the tiles of the zoom pyramid.
//!
//! Products are addressed by their identifier only: no request carries a path and no answer
//! shows one. Every query parameter has an explicit type and limit; an unknown or repeated
//! parameter is refused.

use std::time::SystemTime;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Serialize;
use swr_core::{ChannelEvent, ErrorClass, FieldError, ShutdownSignal};
use swr_image::Coverage;
use swr_image::reindex::ReindexReport;
use swr_image::{
    ContentPlan, DISPLAY_SIDES, ImageIndex, IndexEvent, ReindexRefused, RenditionLookup,
    ThumbnailLookup,
};
use swr_storage::StorageError;
use swr_storage::db::{Database, DbError};
use swr_storage::index::{
    self, GroupKey, IndexEntry, IndexQuery, IndexedProduct, MAX_FILTER_BYTES, MAX_FILTER_VALUES,
    MAX_PAGE, Media, ReceptionStatus, SortKey,
};
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::retention::DeleteProductError;

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use crate::ws::PRODUCTS_CHANNEL;

/// Path of the facets of the product list (task 092).
pub const PRODUCTS_FACETS_PATH: &str = "/api/v1/products/facets";
/// Path of the newest image of every product of one satellite (task 220).
pub const PRODUCTS_LATEST_PATH: &str = "/api/v1/products/latest";
/// Path of the frames and gaps of one product in a time range (task 221).
pub const PRODUCTS_SERIES_PATH: &str = "/api/v1/products/series";
/// Path of the product list.
pub const PRODUCTS_PATH: &str = "/api/v1/products";
/// Path of one product, with its identifier.
pub const PRODUCT_PATH: &str = "/api/v1/products/{id}";
/// Path of the image content of a product (task 090).
pub const PRODUCT_IMAGE_PATH: &str = "/api/v1/products/{id}/image";
/// Path of the thumbnail of a product.
pub const PRODUCT_THUMBNAIL_PATH: &str = "/api/v1/products/{id}/thumbnail";
/// Path of the preview of a product.
pub const PRODUCT_PREVIEW_PATH: &str = "/api/v1/products/{id}/preview";
/// Path of the manifest of the tile pyramid of a product.
pub const PRODUCT_TILES_PATH: &str = "/api/v1/products/{id}/tiles";
/// Path of one tile of the pyramid of a product: level, column and row.
pub const PRODUCT_TILE_PATH: &str = "/api/v1/products/{id}/tiles/{z}/{x}/{y}";
/// Path of the neighbors of a product in a listing (task 091).
pub const PRODUCT_NEIGHBORS_PATH: &str = "/api/v1/products/{id}/neighbors";
/// Path of the metadata of a product (task 093).
pub const PRODUCT_METADATA_PATH: &str = "/api/v1/products/{id}/metadata";
/// Path of the history of a product (task 093).
pub const PRODUCT_HISTORY_PATH: &str = "/api/v1/products/{id}/history";
/// Path of the coverage of a product: which parts of the image were received (task 094).
pub const PRODUCT_COVERAGE_PATH: &str = "/api/v1/products/{id}/coverage";
/// Path of the count of one pixel of the original (task 244).
pub const PRODUCT_PIXEL_PATH: &str = "/api/v1/products/{id}/pixel";
/// Path of the state of the index.
pub const PRODUCTS_STATUS_PATH: &str = "/api/v1/products/status";
/// Path of the re-indexing: `POST` starts it, `GET` reports its progress.
pub const PRODUCTS_REINDEX_PATH: &str = "/api/v1/products/reindex";
/// Path of the cancel of a running re-indexing.
pub const PRODUCTS_REINDEX_CANCEL_PATH: &str = "/api/v1/products/reindex/cancel";

/// Page size when the request names none.
const DEFAULT_LIMIT: u32 = 50;
/// Largest offset a request can ask for.
const MAX_OFFSET: u64 = 10_000_000;
/// Length of a product identifier: the first 32 hexadecimal characters of a SHA-256.
const ID_LENGTH: usize = 32;
/// Most parameters a query string can have (the known ones are fewer).
const MAX_PARAMETERS: usize = 160;
/// The parameters that may be repeated, once per value (a multi-select filter, task 092).
const MULTI_VALUED: [&str; 10] = [
    "satellite",
    "channel",
    "region",
    "type",
    "format",
    "status",
    "pipeline",
    "end",
    "rule",
    // The public gallery (task 274).
    "product",
];

/// The image index and its database, for the product resources.
#[derive(Clone)]
pub(crate) struct ImageServices {
    pub(crate) index: ImageIndex,
    pub(crate) database: Database,
    /// The permits of the downloads that run at once (task 095).
    pub(crate) downloads: std::sync::Arc<tokio::sync::Semaphore>,
}

pub(crate) fn services(context: &ApiContext) -> Result<&ImageServices, ApiFailure> {
    context
        .images()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

pub(crate) fn invalid(problems: Vec<(&str, &'static str, &str)>) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "image",
        "image.invalid_query",
        ErrorClass::InvalidInput,
        "The query is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        });
    }
    ApiFailure::from(error)
}

pub(crate) fn database_failure(error: DbError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(StorageError::Database(error)))
}

// ---- the query ---------------------------------------------------------------------------------

/// The text of one percent-encoded query component, or `None` when it is not valid UTF-8 or the
/// escapes are broken.
pub(crate) fn decode(component: &str) -> Option<String> {
    let bytes = component.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' => {
                let hex = component.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 3;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// The parameters of a query string, each name once.
pub(crate) fn parameters(raw: Option<&str>) -> Result<Vec<(String, String)>, ApiFailure> {
    let mut found: Vec<(String, String)> = Vec::new();
    for pair in raw.unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(name), Some(value)) = (decode(name), decode(value)) else {
            return Err(invalid(vec![(
                "query",
                "image.malformed_query",
                "The query string is not valid.",
            )]));
        };
        let repeats =
            found.iter().any(|(n, _)| *n == name) && !MULTI_VALUED.contains(&name.as_str());
        if found.len() >= MAX_PARAMETERS || repeats {
            return Err(invalid(vec![(
                "query",
                "image.repeated_parameter",
                "A parameter is repeated or there are too many.",
            )]));
        }
        found.push((name, value));
    }
    Ok(found)
}

/// A text filter: not empty, plain, bounded.
pub(crate) fn text(value: &str) -> Option<String> {
    (!value.is_empty() && value.len() <= MAX_FILTER_BYTES && !value.chars().any(char::is_control))
        .then(|| value.to_owned())
}

pub(crate) fn time_of(value: &str) -> Option<SystemTime> {
    // RFC 3339 in UTC, with `Z`, to the second or with a fraction of a second.
    parse_utc_timestamp(value)
}

/// A time of day `HH:MM` as minutes from 00:00.
fn minute_of_day(value: &str) -> Option<u32> {
    let (hours, minutes) = value.split_once(':')?;
    let digits = |part: &str| part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit());
    if !digits(hours) || !digits(minutes) {
        return None;
    }
    let (hours, minutes) = (hours.parse::<u32>().ok()?, minutes.parse::<u32>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// The query a request describes.
#[allow(clippy::too_many_lines, reason = "one arm per documented parameter")]
pub(crate) fn parse_query(raw: Option<&str>) -> Result<IndexQuery, ApiFailure> {
    let mut query = IndexQuery {
        limit: DEFAULT_LIMIT,
        ..IndexQuery::default()
    };
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    let mut order = None;
    let mut offset = None;
    let mut cursor = None;
    for (name, value) in parameters(raw)? {
        let value = value.as_str();
        match name.as_str() {
            "satellite" | "channel" | "region" | "type" | "format" | "rule" => {
                let field = match name.as_str() {
                    "satellite" => "satellite",
                    "channel" => "channel",
                    "region" => "region",
                    "type" => "type",
                    "rule" => "rule",
                    _ => "format",
                };
                let Some(filter) = text(value) else {
                    problems.push((
                        field,
                        "image.invalid_filter",
                        "A filter is plain text of 1 to 128 bytes.",
                    ));
                    continue;
                };
                let values = match field {
                    "satellite" => &mut query.satellite,
                    "channel" => &mut query.channel,
                    "region" => &mut query.region,
                    "type" => &mut query.product_type,
                    "rule" => &mut query.rule,
                    _ => &mut query.format,
                };
                if !values.contains(&filter) {
                    values.push(filter);
                }
            }
            "status" => match ReceptionStatus::from_name(value) {
                Some(status) => {
                    if !query.status.contains(&status) {
                        query.status.push(status);
                    }
                }
                None => problems.push((
                    "status",
                    "image.invalid_filter",
                    "Use complete, incomplete, in_progress or unknown.",
                )),
            },
            "media" => match Media::from_name(value) {
                Some(media) => query.media = Some(media),
                None => problems.push(("media", "image.invalid_filter", "Use image or other.")),
            },
            "from" => match time_of(value) {
                Some(time) => query.from = Some(time),
                None => problems.push((
                    "from",
                    "image.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "to" => match time_of(value) {
                Some(time) => query.to = Some(time),
                None => problems.push((
                    "to",
                    "image.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "timeFrom" | "timeTo" => match minute_of_day(value) {
                Some(minute) if name == "timeFrom" => query.time_of_day_from = Some(minute),
                Some(minute) => query.time_of_day_to = Some(minute),
                None => problems.push((
                    if name == "timeFrom" {
                        "timeFrom"
                    } else {
                        "timeTo"
                    },
                    "image.invalid_time",
                    "Use a time of day in UTC as HH:MM, from 00:00 to 23:59.",
                )),
            },
            "group" => match GroupKey::from_name(value) {
                Some(key) => query.group = Some(key),
                None => problems.push((
                    "group",
                    "image.invalid_sort",
                    "Use date, satellite, channel, region, type, format or status.",
                )),
            },
            "sort" => match SortKey::from_name(value) {
                Some(key) => query.sort = key,
                None => problems.push((
                    "sort",
                    "image.invalid_sort",
                    "Use time, satellite, channel, region, type, format or status.",
                )),
            },
            "order" => match value {
                "asc" => order = Some(false),
                "desc" => order = Some(true),
                _ => problems.push(("order", "image.invalid_sort", "Use asc or desc.")),
            },
            "limit" => match value.parse::<u32>() {
                Ok(limit) if (1..=MAX_PAGE).contains(&limit) => query.limit = limit,
                _ => problems.push(("limit", "image.invalid_page", "Use a number from 1 to 200.")),
            },
            "offset" => match value.parse::<u64>() {
                Ok(n) if n <= MAX_OFFSET => offset = Some(n),
                _ => problems.push(("offset", "image.invalid_page", "Use a whole number.")),
            },
            "cursor" => match value
                .strip_prefix('o')
                .and_then(|n| n.parse::<u64>().ok())
                .filter(|n| *n <= MAX_OFFSET)
            {
                Some(n) => cursor = Some(n),
                None => problems.push((
                    "cursor",
                    "image.invalid_page",
                    "Use the nextCursor of a previous answer.",
                )),
            },
            _ => problems.push((
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if offset.is_some() && cursor.is_some() {
        problems.push((
            "cursor",
            "image.invalid_page",
            "Use offset or cursor, not both.",
        ));
    }
    if let (Some(from), Some(to)) = (query.from, query.to)
        && from >= to
    {
        problems.push(("to", "image.invalid_time", "to must be after from."));
    }
    if let (Some(from), Some(to)) = (query.time_of_day_from, query.time_of_day_to)
        && from > to
    {
        problems.push((
            "timeTo",
            "image.invalid_time",
            "timeTo must not be before timeFrom.",
        ));
    }
    for (field, count) in [
        ("satellite", query.satellite.len()),
        ("channel", query.channel.len()),
        ("region", query.region.len()),
        ("type", query.product_type.len()),
        ("format", query.format.len()),
        ("status", query.status.len()),
        ("rule", query.rule.len()),
    ] {
        if count > MAX_FILTER_VALUES {
            problems.push((
                field,
                "image.invalid_filter",
                "A filter takes at most 20 values.",
            ));
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    query.offset = offset.or(cursor).unwrap_or(0);
    // The newest first for the time; the other criteria in their natural order.
    query.descending = order.unwrap_or(query.sort == SortKey::Time);
    Ok(query)
}

// ---- the bodies --------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProductBody {
    id: String,
    satellite: Option<String>,
    channel: Option<String>,
    region: Option<String>,
    product_type: String,
    format: Option<String>,
    status: &'static str,
    media: &'static str,
    /// UTC; the time of the product, or of its reception when it carries none.
    time: String,
    time_from_reception: bool,
    width_px: Option<u32>,
    height_px: Option<u32>,
    bit_depth: Option<u32>,
    reception: Option<String>,
    /// The satellite profile of the reception that relayed the image, when the image is of another
    /// satellite (a GOES-18 image received through a GOES-19 reception, task 243); absent for an
    /// image of the satellite the station points at and when the reception satellite is unknown.
    #[serde(skip_serializing_if = "Option::is_none")]
    relayed_via: Option<String>,
    /// The identifier of the original, for a derived version (an enhanced version made by task 096
    /// is listed beside its original); absent for a received product.
    #[serde(skip_serializing_if = "Option::is_none")]
    derived_from: Option<String>,
    /// For an RGB composition (task 104) in the detail of a product: every parent with its role, red
    /// first; `derivedFrom` is the primary one (the red source). Absent for any other product.
    #[serde(skip_serializing_if = "Option::is_none")]
    derived_from_all: Option<Vec<ParentRef>>,
    /// The rule of automatic enhanced products that made this derived version (task 249); absent for
    /// a received product and a version made by hand.
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<String>,
    /// The name the product is shown under when it has neither a rule nor a channel (task 270);
    /// absent for a product indexed before the title existed and for one nothing names.
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    size_bytes: u64,
    indexed_at: String,
    /// What was received of a product that is not complete (task 094); absent for the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    completeness: Option<CompletenessBody>,
}

/// A parent of an RGB composition and the role it plays, or of a composite (task 247) and the slot it
/// fills: exactly one of `role` and `slot` is present.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ParentRef {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    slot: Option<String>,
    id: String,
}

/// The parents of `product` when it is an RGB composition or a composite, read from the fields stored with it; `None`
/// for any other product and when the database does not answer (the detail does not fail for it).
async fn parents_of(services: &ImageServices, product: &IndexedProduct) -> Option<Vec<ParentRef>> {
    if product.parent_id.is_none() || product.entry.product_type != swr_image::enhance::KIND {
        return None;
    }
    let fields = swr_storage::metadata::list(&services.database, &product.entry.id)
        .await
        .ok()?;
    let parents = swr_image::enhance::compose::parents_of(&fields);
    if !parents.is_empty() {
        return Some(
            parents
                .into_iter()
                .map(|(role, id)| ParentRef {
                    role: Some(role.id()),
                    slot: None,
                    id,
                })
                .collect(),
        );
    }
    let composite = swr_image::enhance::composite::info_from_fields(&fields)?;
    (!composite.parents.is_empty()).then(|| {
        composite
            .parents
            .into_iter()
            .map(|parent| ParentRef {
                role: None,
                slot: Some(parent.slot),
                id: parent.id,
            })
            .collect()
    })
}

/// The counts of an incomplete or in-progress image: the real ones, `null` when unknown.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompletenessBody {
    segments_received: Option<u32>,
    segments_expected: Option<u32>,
}

impl From<&Coverage> for CompletenessBody {
    fn from(coverage: &Coverage) -> Self {
        Self {
            segments_received: coverage.segments_received,
            segments_expected: coverage.segments_expected,
        }
    }
}

/// The completeness of `product` when it is not complete: read from the fields stored with it. A
/// database failure leaves it out (the listing does not fail for a badge).
async fn completeness_of(
    services: &ImageServices,
    product: &IndexedProduct,
) -> Option<CompletenessBody> {
    if !matches!(
        product.entry.status,
        ReceptionStatus::Incomplete | ReceptionStatus::InProgress
    ) {
        return None;
    }
    let fields = swr_storage::metadata::list(&services.database, &product.entry.id)
        .await
        .ok()?;
    Some(CompletenessBody::from(&Coverage::of(
        &product.entry,
        &fields,
    )))
}

/// The reception satellite when the image is of a different one: both must be known, so an image
/// is never called relayed on a guess.
pub(crate) fn relayed_via(own: Option<&str>, reception: Option<&str>) -> Option<String> {
    match (own, reception) {
        (Some(own), Some(reception)) if !own.eq_ignore_ascii_case(reception) => {
            Some(reception.to_owned())
        }
        _ => None,
    }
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
            format: e.format.clone(),
            status: e.status.name(),
            media: e.media.name(),
            time: format_time(e.product_time),
            time_from_reception: e.time_from_reception,
            width_px: e.width,
            height_px: e.height,
            bit_depth: e.bit_depth,
            reception: e.reception.clone(),
            relayed_via: relayed_via(
                e.satellite.as_deref(),
                product.reception_satellite.as_deref(),
            ),
            derived_from: product.parent_id.clone(),
            derived_from_all: None,
            rule: e.rule.clone(),
            title: e.title.clone(),
            size_bytes: product.size,
            indexed_at: format_time(e.indexed_at),
            completeness: None,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DetailBody {
    #[serde(flatten)]
    product: ProductBody,
    checksum: String,
    checksum_algorithm: &'static str,
    plugin: String,
    /// What a reduction (task 224) replaced and how; absent for a product that was never reduced.
    #[serde(skip_serializing_if = "Option::is_none")]
    reduction: Option<ReductionBody>,
}

/// What a reduction replaced (task 224): the parameters, the new dimensions, and what the original
/// was.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReductionBody {
    scale_divisor: u8,
    encoding: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    quality: Option<u8>,
    tone_mapped: bool,
    width_px: u32,
    height_px: u32,
    format: String,
    /// UTC.
    at: String,
    previous: ReductionPreviousBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReductionPreviousBody {
    size_bytes: u64,
    width_px: u32,
    height_px: u32,
    checksum: String,
    status: String,
    format: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    bit_depth: Option<u32>,
}

impl From<swr_storage::compaction::ReductionInfo> for ReductionBody {
    fn from(info: swr_storage::compaction::ReductionInfo) -> Self {
        let at = std::time::UNIX_EPOCH
            + std::time::Duration::from_secs(u64::try_from(info.at_seconds).unwrap_or(0));
        Self {
            scale_divisor: info.scale_divisor,
            encoding: info.encoding,
            quality: info.quality,
            tone_mapped: info.tone_mapped,
            width_px: info.width,
            height_px: info.height,
            format: info.format,
            at: format_time(at),
            previous: ReductionPreviousBody {
                size_bytes: info.previous.bytes,
                width_px: info.previous.width,
                height_px: info.previous.height,
                checksum: info.previous.checksum,
                status: info.previous.status,
                format: info.previous.format,
                bit_depth: info.previous.bit_depth,
            },
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    items: Vec<ProductBody>,
    total: u64,
    offset: u64,
    limit: u32,
    next_cursor: Option<String>,
    /// With `group`: every group of the listing, in order, with its count.
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<GroupsBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupsBody {
    /// The criterion, by its stable name.
    by: &'static str,
    items: Vec<GroupBody>,
    /// More groups than `items` holds.
    truncated: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GroupBody {
    /// The value; `null` for the products where it is unknown. A date is `YYYY-MM-DD` (UTC).
    value: Option<String>,
    count: u64,
}

/// The value of a group as the API sends it: a date is the UTC day, the rest as the index holds it.
fn group_value(key: GroupKey, value: Option<String>) -> Option<String> {
    let value = value?;
    if key != GroupKey::Date {
        return Some(value);
    }
    let micros: i64 = value.parse().ok()?;
    let time = swr_storage::db::value::time_from_micros(micros);
    format_time(time).get(..10).map(str::to_owned)
}

async fn groups_of(
    services: &ImageServices,
    query: &IndexQuery,
) -> Result<Option<GroupsBody>, ApiFailure> {
    let Some(key) = query.group else {
        return Ok(None);
    };
    let found = index::groups(&services.database, query)
        .await
        .map_err(database_failure)?;
    Ok(found.map(|(groups, truncated)| GroupsBody {
        by: key.name(),
        items: groups
            .into_iter()
            .map(|g| GroupBody {
                value: group_value(key, g.value),
                count: g.count,
            })
            .collect(),
        truncated,
    }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FacetValueBody {
    value: String,
    count: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FacetBody {
    values: Vec<FacetValueBody>,
    truncated: bool,
}

impl From<index::Facet> for FacetBody {
    fn from(facet: index::Facet) -> Self {
        Self {
            values: facet
                .values
                .into_iter()
                .map(|v| FacetValueBody {
                    value: v.value,
                    count: v.count,
                })
                .collect(),
            truncated: facet.truncated,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FacetsBody {
    satellite: FacetBody,
    channel: FacetBody,
    region: FacetBody,
    #[serde(rename = "type")]
    product_type: FacetBody,
    format: FacetBody,
    status: FacetBody,
    /// The rules of automatic enhanced products (task 249).
    rule: FacetBody,
    /// UTC; `null` with no product.
    earliest: Option<String>,
    latest: Option<String>,
}

/// Refuses the parameters of `names` (a page, a sort or a grouping) where the resource takes none.
fn refuse_listing_parameters(
    raw: Option<&str>,
    names: &[&str],
    message: &'static str,
) -> Result<(), ApiFailure> {
    if let Some((name, _)) = parameters(raw)?
        .into_iter()
        .find(|(name, _)| names.contains(&name.as_str()))
    {
        let field = match name.as_str() {
            "limit" => "limit",
            "offset" => "offset",
            "cursor" => "cursor",
            "sort" => "sort",
            "order" => "order",
            _ => "group",
        };
        return Err(invalid(vec![(field, "image.unknown_parameter", message)]));
    }
    Ok(())
}

/// `GET /api/v1/products/facets`: for each of satellite, channel, region, type, format and status,
/// the values present in the index with their counts under the other filters, and the earliest and
/// latest times. Takes the filters of the list (not the paging, the sort or the grouping).
pub(crate) async fn facets(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    refuse_listing_parameters(
        raw.as_deref(),
        &["limit", "offset", "cursor", "sort", "order", "group"],
        "The facets take the filters, not a page, a sort or a grouping.",
    )?;
    let query = parse_query(raw.as_deref())?;
    let found = index::facets(&services.database, &query)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &FacetsBody {
            satellite: found.satellite.into(),
            channel: found.channel.into(),
            region: found.region.into(),
            product_type: found.product_type.into(),
            format: found.format.into(),
            status: found.status.into(),
            rule: found.rule.into(),
            earliest: found.earliest.map(format_time),
            latest: found.latest.map(format_time),
        },
    ))
}

/// `GET /api/v1/products`.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let query = parse_query(raw.as_deref())?;
    list_response(&context, &query).await
}

/// The answer of the list for `query` (the products of a reception use it too, task 170).
pub(crate) async fn list_response(
    context: &ApiContext,
    query: &IndexQuery,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    let page = index::list(&services.database, query)
        .await
        .map_err(database_failure)?;
    let next = query.offset + u64::try_from(page.items.len()).unwrap_or(0);
    let groups = groups_of(services, query).await?;
    let mut items: Vec<ProductBody> = page.items.iter().map(ProductBody::from).collect();
    for (item, product) in items.iter_mut().zip(&page.items) {
        item.completeness = completeness_of(services, product).await;
    }
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            items,
            total: page.total,
            offset: query.offset,
            limit: query.limit,
            next_cursor: (next < page.total && !page.items.is_empty()).then(|| format!("o{next}")),
            groups,
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LatestBody {
    id: String,
    satellite: Option<String>,
    product_type: String,
    channel: Option<String>,
    region: Option<String>,
    /// UTC.
    time: String,
    status: &'static str,
    width: Option<u32>,
    height: Option<u32>,
    /// The rule of automatic enhanced products that made it (task 249): each rule is a line of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    rule: Option<String>,
    /// The name the product is shown under when it has neither a rule nor a channel (task 270).
    #[serde(skip_serializing_if = "Option::is_none")]
    title: Option<String>,
}

#[derive(Debug, Serialize)]
struct LatestListBody {
    satellite: String,
    items: Vec<LatestBody>,
}

/// `GET /api/v1/products/latest?satellite=<id>`: the newest indexed image of every product kind,
/// channel and region of one satellite, at most 200. `satellite` is required and must be a loaded
/// profile of the Satellite Manager (`400 image.invalid_query` when missing, `404
/// satellite.unknown_profile` when unknown); no other parameter is accepted.
pub(crate) async fn latest(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let mut wanted: Option<String> = None;
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters(raw.as_deref())? {
        match name.as_str() {
            "satellite" if wanted.is_some() => problems.push((
                "satellite",
                "image.repeated_parameter",
                "Name one satellite.",
            )),
            "satellite" => match text(&value) {
                Some(id) => wanted = Some(id),
                None => problems.push((
                    "satellite",
                    "image.invalid_filter",
                    "A satellite is plain text of 1 to 128 bytes.",
                )),
            },
            _ => problems.push((
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if wanted.is_none() && problems.is_empty() {
        problems.push((
            "satellite",
            "image.invalid_filter",
            "The satellite is required.",
        ));
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let wanted = wanted.unwrap_or_default();
    let profile = satellites
        .catalog()
        .get(&wanted)
        .ok_or_else(|| {
            ApiFailure::from(swr_core::Error::from(
                swr_satellite::SatelliteError::UnknownProfile,
            ))
        })?
        .id
        .clone();
    let rows = index::latest_per_product(&services.database, &profile)
        .await
        .map_err(database_failure)?;
    let items = rows
        .into_iter()
        .map(|e| LatestBody {
            id: e.id,
            satellite: e.satellite,
            product_type: e.product_type,
            channel: e.channel,
            region: e.region,
            time: format_time(e.product_time),
            status: e.status.name(),
            width: e.width,
            height: e.height,
            rule: e.rule,
            title: e.title,
        })
        .collect();
    Ok(json_response(
        StatusCode::OK,
        &LatestListBody {
            satellite: profile,
            items,
        },
    ))
}

#[derive(Debug, Serialize)]
struct FrameBody {
    id: String,
    /// UTC.
    time: String,
    status: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GapBody {
    /// UTC.
    from: String,
    /// UTC.
    to: String,
    missing_frames: u32,
}

#[derive(Debug, Serialize)]
struct SeriesBody {
    frames: Vec<FrameBody>,
    gaps: Vec<GapBody>,
    truncated: bool,
}

/// The parameters of a series request, in the order of [`SERIES_PARAMETERS`].
const SERIES_PARAMETERS: [&str; 7] = [
    "satellite",
    "productType",
    "channel",
    "region",
    "from",
    "to",
    "rule",
];

/// `GET /api/v1/products/series?satellite&productType&channel&region&from&to[&rule]` (task 221): the
/// image products of one satellite, product type, channel and region with the product time in
/// `[from, to)`, oldest first, and the gaps between them (`swr_image::series`). Every parameter is
/// required and `from` must be before `to`, at most seven days later. An empty `channel` or
/// `region` selects the products that have none. At most `images.animationMaxFrames` frames are
/// returned: the newest ones, with `truncated` set, when more match. `rule` (task 249, optional)
/// names the rule of automatic enhanced products whose outputs form the series; without it (or empty)
/// the series holds the products no rule made, so each rule is a product line of its own.
#[allow(clippy::too_many_lines, reason = "one block per documented parameter")]
pub(crate) async fn series(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    use swr_image::series::{MAX_RANGE, gaps, keep_newest};
    let services = services(&context)?;
    let mut given: [Option<String>; 7] = Default::default();
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters(raw.as_deref())? {
        match SERIES_PARAMETERS.iter().position(|known| *known == name) {
            Some(position) if given[position].is_some() => problems.push((
                SERIES_PARAMETERS[position],
                "image.repeated_parameter",
                "A parameter is given once.",
            )),
            Some(position) => given[position] = Some(value),
            None => problems.push((
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    // Text parameters: `plain` ones are required and not empty, `optional` ones (channel and region)
    // are required but may be empty, which selects the products that have no value.
    let mut text_of = |position: usize, may_be_empty: bool| -> Option<Option<String>> {
        let name = SERIES_PARAMETERS[position];
        let Some(value) = given[position].as_deref() else {
            problems.push((name, "image.invalid_filter", "The parameter is required."));
            return None;
        };
        if may_be_empty && value.is_empty() {
            return Some(None);
        }
        let checked = text(value);
        if checked.is_none() {
            problems.push((
                name,
                "image.invalid_filter",
                "A filter is plain text of 1 to 128 bytes.",
            ));
        }
        checked.map(Some)
    };
    let satellite = text_of(0, false).flatten();
    let product_type = text_of(1, false).flatten();
    let channel = text_of(2, true);
    let region = text_of(3, true);
    let mut moment = |position: usize| -> Option<SystemTime> {
        let name = SERIES_PARAMETERS[position];
        let Some(value) = given[position].as_deref() else {
            problems.push((name, "image.invalid_time", "The parameter is required."));
            return None;
        };
        let parsed = time_of(value);
        if parsed.is_none() {
            problems.push((
                name,
                "image.invalid_time",
                "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
            ));
        }
        parsed
    };
    let from = moment(4);
    let to = moment(5);
    let rule = match given[6].as_deref() {
        None | Some("") => None,
        Some(value) => {
            let checked = text(value);
            if checked.is_none() {
                problems.push((
                    "rule",
                    "image.invalid_filter",
                    "A filter is plain text of 1 to 128 bytes.",
                ));
            }
            checked
        }
    };
    if let (Some(from), Some(to)) = (from, to) {
        match to.duration_since(from) {
            Ok(span) if span.is_zero() => {
                problems.push(("to", "image.invalid_time", "to must be after from."));
            }
            Ok(span) if span > MAX_RANGE => {
                problems.push(("to", "image.invalid_time", "The range is at most 7 days."));
            }
            Ok(_) => {}
            Err(_) => problems.push(("to", "image.invalid_time", "to must be after from.")),
        }
    }
    let (Some(satellite), Some(product_type), Some(channel), Some(region), Some(from), Some(to)) =
        (satellite, product_type, channel, region, from, to)
    else {
        return Err(invalid(problems));
    };
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let max_frames = context.config().manager.as_ref().map_or_else(
        || swr_config::Images::default().animation_max_frames,
        |manager| manager.snapshot().settings().images.animation_max_frames,
    );
    let repeat = context
        .catalogs()
        .iter()
        .find_map(|(_, catalog)| catalog.kind(&product_type))
        .and_then(|kind| kind.nominal_repeat_minutes);
    let key = index::SeriesKey {
        satellite,
        product_type,
        channel,
        region,
        rule,
    };
    let rows = index::series(&services.database, &key, from, to, max_frames)
        .await
        .map_err(database_failure)?;
    let (rows, truncated) = keep_newest(rows, max_frames as usize);
    let times: Vec<SystemTime> = rows.iter().map(|e| e.product_time).collect();
    // The frames the limit left out are not missing ones: the gaps start at the first frame kept.
    let start = if truncated {
        times.first().copied().unwrap_or(from)
    } else {
        from
    };
    let found_gaps = gaps(&times, start, to, SystemTime::now(), repeat);
    Ok(json_response(
        StatusCode::OK,
        &SeriesBody {
            frames: rows
                .into_iter()
                .map(|e| FrameBody {
                    id: e.id,
                    time: format_time(e.product_time),
                    status: e.status.name(),
                })
                .collect(),
            gaps: found_gaps
                .into_iter()
                .map(|gap| GapBody {
                    from: format_time(gap.from),
                    to: format_time(gap.to),
                    missing_frames: gap.missing_frames,
                })
                .collect(),
            truncated,
        },
    ))
}

/// Whether `id` has the shape of a product identifier.
pub(crate) fn is_valid_id(id: &str) -> bool {
    id.len() == ID_LENGTH && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The product with this identifier, for a handler.
pub(crate) async fn find(context: &ApiContext, id: &str) -> Result<IndexedProduct, ApiFailure> {
    let services = services(context)?;
    if !is_valid_id(id) {
        return Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.invalid_identifier",
            ErrorClass::InvalidInput,
            "The product identifier is not valid.",
        )));
    }
    index::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(|| {
            ApiFailure::from(swr_core::Error::new(
                "image",
                "image.product_not_found",
                ErrorClass::NotFound,
                "There is no product with this identifier.",
            ))
        })
}

/// `DELETE /api/v1/products/{id}` (task 294): deletes the stored image the operator chose, with the
/// versions made from it, its files, its index rows and its caches. `204`. An image still being
/// received is `409 image.in_progress`; a file that could not be removed is `500
/// image.not_removed` and the image keeps its reference. The deletion is recorded in the retention
/// history as a manual run.
pub(crate) async fn delete_product(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let product = find(&context, &id).await?;
    let retention = context
        .retention()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?
        .clone();
    if product.entry.status == ReceptionStatus::InProgress {
        return Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.in_progress",
            ErrorClass::Conflict,
            "The image is still being received; delete it when the reception ends.",
        )));
    }
    let owned = id.clone();
    let result = tokio::task::spawn_blocking(move || retention.delete_product_blocking(&owned))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    match result {
        Ok(deleted) => {
            swr_logging::image!(
                info,
                product = id,
                files = deleted.files,
                "an image was deleted by the operator"
            );
            let mut response = Response::new(axum::body::Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            Ok(response)
        }
        Err(DeleteProductError::NotFound) => Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.product_not_found",
            ErrorClass::NotFound,
            "There is no product with this identifier.",
        ))),
        Err(DeleteProductError::NotRemoved) => Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.not_removed",
            ErrorClass::Internal,
            "The image could not be removed completely; it is still listed.",
        ))),
        Err(DeleteProductError::Database(error)) => Err(database_failure(error)),
    }
}

/// `GET /api/v1/products/{id}`.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let product = find(&context, &id).await?;
    let mut body = ProductBody::from(&product);
    body.completeness = completeness_of(services(&context)?, &product).await;
    body.derived_from_all = parents_of(services(&context)?, &product).await;
    let reduction = if product.entry.status == ReceptionStatus::Reduced {
        swr_storage::compaction::reduction(&services(&context)?.database, &product.entry.id)
            .await
            .ok()
            .flatten()
            .map(ReductionBody::from)
    } else {
        None
    };
    Ok(json_response(
        StatusCode::OK,
        &DetailBody {
            product: body,
            checksum: product.checksum.clone(),
            checksum_algorithm: swr_storage::files::CHECKSUM_ALGORITHM,
            plugin: product.plugin.clone(),
            reduction,
        },
    ))
}

// ---- the neighbors -----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NeighborsBody {
    previous: Option<String>,
    next: Option<String>,
    position: u64,
    total: u64,
}

/// `GET /api/v1/products/{id}/neighbors`: the products before and after this one in the listing the
/// filters and the sort describe (the parameters of the list, except the paging ones), in the very
/// order of the list. A product that does not exist is `image.product_not_found`; one that exists
/// but is not part of the listing is `image.not_in_listing`.
pub(crate) async fn neighbors(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    if !is_valid_id(&id) {
        return Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.invalid_identifier",
            ErrorClass::InvalidInput,
            "The product identifier is not valid.",
        )));
    }
    let query = parse_query(raw.as_deref())?;
    refuse_listing_parameters(
        raw.as_deref(),
        &["limit", "offset", "cursor"],
        "The neighbors take the filters and the sort, not a page.",
    )?;
    let found = index::neighbors(&services.database, &query, &id)
        .await
        .map_err(database_failure)?;
    if let Some(n) = found {
        return Ok(json_response(
            StatusCode::OK,
            &NeighborsBody {
                previous: n.previous,
                next: n.next,
                position: n.position,
                total: n.total,
            },
        ));
    }
    // Why it is not there: the product is gone, or the listing leaves it out.
    find(&context, &id).await?;
    Err(ApiFailure::from(swr_core::Error::new(
        "image",
        "image.not_in_listing",
        ErrorClass::NotFound,
        "The product is not part of this listing.",
    )))
}

// ---- the metadata and the history (task 093) ---------------------------------------------------

/// Most entries a page of the history can have.
const MAX_HISTORY_PAGE: u32 = 200;
/// Entries of a page of the history when the request names no limit.
const DEFAULT_HISTORY_PAGE: u32 = 50;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataProductBody {
    satellite: Option<String>,
    channel: Option<String>,
    region: Option<String>,
    product_type: String,
    format: Option<String>,
    status: &'static str,
    /// UTC; the time of the product, or of its reception when it carries none.
    time: String,
    /// The time is the reception time because the product carries none: a fallback.
    time_from_reception: bool,
    width_px: Option<u32>,
    height_px: Option<u32>,
    bit_depth: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataFileBody {
    format: Option<String>,
    size_bytes: u64,
    checksum: String,
    checksum_algorithm: &'static str,
    /// Inside the data root: the area and the path of the file. `null` when the stored path is
    /// not a plain relative path (never an absolute path of the server).
    path: Option<String>,
    stored_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataReceptionBody {
    /// The pipeline instance that received the product, when known.
    reception: Option<String>,
    status: &'static str,
    plugin: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HeaderBody {
    name: String,
    value: String,
    /// The value was cut to its limit.
    truncated: bool,
    /// Characters of the value were replaced (invalid encoding or control characters).
    replaced: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DerivedBody {
    id: String,
    kind: String,
    size_bytes: u64,
    created_at: String,
}

/// The physical value of the counts of an image (task 244), from its image data function.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CalibrationBody {
    /// `brightness_temperature`, `reflectance_factor` or `other`.
    quantity: &'static str,
    /// The quantity name the product gives (`_NAME`), `""` when it has none.
    name: String,
    /// The unit the product gives (`_UNIT`): `K`, `mm`, `1` (unitless), `""` when it has none.
    unit: String,
    bits_per_pixel: u8,
    /// `increasing` or `decreasing`: the way the value goes as the count grows.
    direction: &'static str,
    min_value: f64,
    max_value: f64,
    /// The count the producer uses for lines it did not receive, when the record says so. A
    /// measurement can have the same count: it is not a marker of missing data on its own.
    fill_count: Option<u32>,
    /// The value of each count (`2^bitsPerPixel` entries); `null` where none is defined.
    values: Vec<Option<f64>>,
}

/// A source of a derived version (task 292): the product, the role or slot it plays in the recipe
/// and its channel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SourceBody {
    id: String,
    /// The role or slot in the recipe; `""` for a chain.
    role: String,
    channel: Option<String>,
}

impl SourceBody {
    pub(crate) fn of(source: &swr_image::SourceRef) -> Self {
        Self {
            id: source.id.clone(),
            role: source.role.clone(),
            channel: source.channel.clone(),
        }
    }
}

/// The source the values under the cursor of a derived version come from, with the calibration of
/// its counts.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ValuesSourceBody {
    #[serde(flatten)]
    source: SourceBody,
    calibration: CalibrationBody,
}

/// What a derived image inherits from its sources (task 292): the source of its navigation and the
/// source of its values, each with the reason when there is none.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct InheritedBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_from: Option<SourceBody>,
    /// Why the version has no navigation (a stable text).
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    values_from: Option<ValuesSourceBody>,
    /// Why the version has no values (a stable text).
    #[serde(skip_serializing_if = "Option::is_none")]
    values_reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MetadataBody {
    id: String,
    product: MetadataProductBody,
    file: MetadataFileBody,
    reception: MetadataReceptionBody,
    source_headers: Vec<HeaderBody>,
    derived_versions: Vec<DerivedBody>,
    /// `null` when the product has no usable image data function: it has no physical value.
    calibration: Option<CalibrationBody>,
    /// `null` when the product is not georeferenced (no usable navigation): nothing is guessed.
    navigation: Option<NavigationBody>,
    /// For a derived image only: what it inherits from its sources (task 292).
    #[serde(skip_serializing_if = "Option::is_none")]
    inherited: Option<InheritedBody>,
}

/// The native geostationary navigation of an image (task 245), from its navigation record and the
/// GOES-R fixed grid of its ancillary text. Pixel coordinates are 0-based, a whole number is the
/// centre of a pixel; the scan angle of a pixel is `origin + index * step`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct NavigationBody {
    /// The projection name of the navigation record, e.g. `geos(-75.0)`.
    projection: String,
    /// Degrees east.
    sub_satellite_longitude: f64,
    /// `x` (GOES-R) or `y`.
    sweep_axis: &'static str,
    /// `fixed_grid` or `navigation_record`.
    source: &'static str,
    /// Scan angle of the centre of column 0, radians, east positive.
    column_origin_rad: f64,
    /// Scan angle of one column, radians.
    column_step_rad: f64,
    /// Scan angle of the centre of line 0, radians, north positive.
    line_origin_rad: f64,
    /// Scan angle of one line, radians (negative: lines go south).
    line_step_rad: f64,
    semi_major_axis_m: f64,
    semi_minor_axis_m: f64,
    /// Height of the satellite above the equator.
    perspective_point_height_m: f64,
}

impl NavigationBody {
    fn of(n: &swr_image::Navigation) -> Self {
        let (column_origin_rad, column_step_rad) = n.column_angles();
        let (line_origin_rad, line_step_rad) = n.line_angles();
        let (semi_major_axis_m, semi_minor_axis_m, perspective_point_height_m) = n.ellipsoid();
        Self {
            projection: n.projection().to_owned(),
            sub_satellite_longitude: n.sub_longitude(),
            sweep_axis: n.sweep().name(),
            source: n.source().name(),
            column_origin_rad,
            column_step_rad,
            line_origin_rad,
            line_step_rad,
            semi_major_axis_m,
            semi_minor_axis_m,
            perspective_point_height_m,
        }
    }
}

/// The navigation of `product` (task 245), `None` when it is not georeferenced. Reads the record on
/// a thread that may block.
async fn navigation_of(
    services: &ImageServices,
    product: &IndexedProduct,
) -> Option<swr_image::Navigation> {
    if product.entry.media != Media::Image {
        return None;
    }
    let index = services.index.clone();
    let for_index = product.clone();
    match tokio::task::spawn_blocking(move || index.navigation(&for_index))
        .await
        .ok()?
    {
        swr_image::NavigationLookup::Georeferenced(n) => Some(n),
        swr_image::NavigationLookup::NotGeoreferenced(_) => None,
    }
}

/// The calibration of `product` for the metadata: none for what is not an image, has no image data
/// function, or has one that cannot be used (a value is never invented).
async fn calibration_of(
    services: &ImageServices,
    product: &IndexedProduct,
    fields: &[swr_storage::metadata::MetadataField],
) -> Option<CalibrationBody> {
    if product.entry.media != Media::Image {
        return None;
    }
    let index = services.index.clone();
    let for_index = product.clone();
    let found = tokio::task::spawn_blocking(move || index.calibration(&for_index))
        .await
        .ok()?
        .ok()??;
    Some(calibration_body(&found, fields))
}

/// The body of a calibration; the fill count from the metadata `fields` of its product.
fn calibration_body(
    found: &swr_image::Calibration,
    fields: &[swr_storage::metadata::MetadataField],
) -> CalibrationBody {
    let (min_value, max_value) = found.value_range();
    CalibrationBody {
        quantity: found.quantity().name(),
        name: found.name().to_owned(),
        unit: found.unit().to_owned(),
        bits_per_pixel: found.bits(),
        direction: found.direction().name(),
        min_value,
        max_value,
        fill_count: fields
            .iter()
            .find(|f| f.name == "image.fill_value")
            .and_then(|f| f.value.trim().parse().ok()),
        values: found.table(),
    }
}

/// What the derived image `product` inherits from its sources (task 292); `None` for an original or
/// what is not an image. Reads the records on a thread that may block.
async fn inherited_of(services: &ImageServices, product: &IndexedProduct) -> Option<InheritedBody> {
    if product.entry.media != Media::Image || product.parent_id.is_none() {
        return None;
    }
    let index = services.index.clone();
    let for_index = product.clone();
    let found = tokio::task::spawn_blocking(move || index.inherited(&for_index))
        .await
        .ok()?;
    let inherited = match found {
        swr_image::InheritedLookup::Unavailable(reason) => {
            return Some(InheritedBody {
                navigation_from: None,
                navigation_reason: Some(reason),
                values_from: None,
                values_reason: Some(reason),
            });
        }
        swr_image::InheritedLookup::Ready(inherited) => inherited,
    };
    let (navigation_from, navigation_reason) = match &inherited.navigation {
        Ok((source, _)) => (Some(SourceBody::of(source)), None),
        Err(reason) => (None, Some(*reason)),
    };
    let (values_from, values_reason) = match &inherited.values {
        Ok((source, _, calibration)) => {
            // The fill count of the source, as its own metadata gives it; none when unreadable.
            let fields = swr_storage::metadata::list(&services.database, &source.id)
                .await
                .unwrap_or_default();
            (
                Some(ValuesSourceBody {
                    source: SourceBody::of(source),
                    calibration: calibration_body(calibration, &fields),
                }),
                None,
            )
        }
        Err(reason) => (None, Some(*reason)),
    };
    Some(InheritedBody {
        navigation_from,
        navigation_reason,
        values_from,
        values_reason,
    })
}

/// What the public gallery says about the values of an image (task 306): the calibration of its counts
/// (an original) or of the source its values come from (a derived version), and nothing else of the
/// metadata. The source is named by its role and channel only: its identifier is blanked, because it can
/// be a product the gallery does not publish.
pub(crate) async fn public_values(
    services: &ImageServices,
    product: &IndexedProduct,
) -> Result<serde_json::Value, ApiFailure> {
    let fields = swr_storage::metadata::list(&services.database, &product.entry.id)
        .await
        .map_err(database_failure)?;
    let calibration = calibration_of(services, product, &fields).await;
    let inherited = inherited_of(services, product).await;
    let mut body = serde_json::Map::new();
    if let Some(calibration) = calibration {
        body.insert(
            "calibration".to_owned(),
            serde_json::to_value(calibration).map_err(|_| ApiFailure::api(ApiError::Internal))?,
        );
    }
    if let Some(inherited) = inherited {
        let mut value =
            serde_json::to_value(inherited).map_err(|_| ApiFailure::api(ApiError::Internal))?;
        if let Some(object) = value.as_object_mut() {
            object.remove("navigationFrom");
            object.remove("navigationReason");
            if let Some(from) = object.get_mut("valuesFrom").and_then(|v| v.as_object_mut()) {
                from.insert("id".to_owned(), serde_json::Value::String(String::new()));
            }
        }
        body.insert("inherited".to_owned(), value);
    }
    Ok(serde_json::Value::Object(body))
}

/// The path of a stored file inside the data root, or `None` when it is not a plain relative path.
fn data_root_path(area: swr_storage::Area, path: &str) -> Option<String> {
    let plain = !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && !path.contains(':')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    plain.then(|| format!("{}/{path}", area.name()))
}

/// `GET /api/v1/products/{id}/metadata`: everything recorded about a product, in sections: the
/// product (the organization attributes, dimensions, depth), the file (format, size, checksum, path
/// inside the data root, stored-at time), the reception, the source headers as delivered (names as
/// stored, values as text) and the derived versions that reference it. No parameter is accepted.
/// Read-only; no file is opened and no absolute path of the server is sent.
pub(crate) async fn metadata(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "The metadata take no parameter.",
        )]));
    }
    let product = find(&context, &id).await?;
    let services = services(&context)?;
    let fields = swr_storage::metadata::list(&services.database, &id)
        .await
        .map_err(database_failure)?;
    let derived = swr_storage::files::derived_of(&services.database, &id)
        .await
        .map_err(database_failure)?;
    let reference = swr_storage::files::find(&services.database, product.area, &product.path)
        .await
        .map_err(database_failure)?;
    let calibration = calibration_of(services, &product, &fields).await;
    let navigation = navigation_of(services, &product)
        .await
        .as_ref()
        .map(NavigationBody::of);
    let inherited = inherited_of(services, &product).await;
    let e: &IndexEntry = &product.entry;
    Ok(json_response(
        StatusCode::OK,
        &MetadataBody {
            calibration,
            navigation,
            inherited,
            id: e.id.clone(),
            product: MetadataProductBody {
                satellite: e.satellite.clone(),
                channel: e.channel.clone(),
                region: e.region.clone(),
                product_type: e.product_type.clone(),
                format: e.format.clone(),
                status: e.status.name(),
                time: format_time(e.product_time),
                time_from_reception: e.time_from_reception,
                width_px: e.width,
                height_px: e.height,
                bit_depth: e.bit_depth,
            },
            file: MetadataFileBody {
                format: e.format.clone(),
                size_bytes: product.size,
                checksum: product.checksum.clone(),
                checksum_algorithm: swr_storage::files::CHECKSUM_ALGORITHM,
                path: data_root_path(product.area, &product.path),
                stored_at: format_time(reference.map_or(e.indexed_at, |r| r.stored_at)),
            },
            reception: MetadataReceptionBody {
                reception: e.reception.clone(),
                status: e.status.name(),
                plugin: product.plugin.clone(),
            },
            source_headers: fields
                .into_iter()
                .map(|f| HeaderBody {
                    truncated: f.flags & swr_storage::metadata::FLAG_TRUNCATED != 0,
                    replaced: f.flags & swr_storage::metadata::FLAG_REPLACED != 0,
                    name: f.name,
                    value: f.value,
                })
                .collect(),
            derived_versions: derived
                .into_iter()
                .map(|(id, reference)| DerivedBody {
                    id,
                    kind: reference.product_type,
                    size_bytes: reference.size,
                    created_at: format_time(reference.stored_at),
                })
                .collect(),
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PixelBody {
    id: String,
    x: u32,
    y: u32,
    /// The count of the pixel in the original, as transmitted. Absent for a colour image: a colour
    /// is not a measurement.
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u8>,
    /// `false` when the line was not received: the count is the fill value, not a measurement.
    received: bool,
    /// Samples of the pixel in the file (3 or 4); present for a colour image only.
    #[serde(skip_serializing_if = "Option::is_none")]
    channels: Option<u8>,
    /// Red, green, blue (and alpha for 4 channels) of the pixel, each 0 to 255; present for a colour
    /// image only.
    #[serde(skip_serializing_if = "Option::is_none")]
    color: Option<Vec<u8>>,
    /// Where the pixel is on Earth (task 245); absent when the product is not georeferenced. A
    /// derived image gives the location in the navigation it inherits (task 292).
    #[serde(skip_serializing_if = "Option::is_none")]
    location: Option<LocationBody>,
    /// For a derived image (task 292): the source pixel its value comes from; absent when the
    /// version has no source of values, or the pixel is in a legend band or cannot be read.
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<SourcePixelBody>,
}

/// The pixel of the source of the values of a derived image under the pointed pixel.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SourcePixelBody {
    #[serde(flatten)]
    source: SourceBody,
    /// The pixel of the source: the one whose area holds the centre of the pointed pixel.
    x: u32,
    y: u32,
    /// The count of the source pixel, as transmitted.
    count: u8,
    /// `false` when the line of the source was not received.
    received: bool,
}

/// The navigation the location of a pixel is computed in: the product's own, or the one a derived
/// image inherits (only inside the pixels of the scan, not in a legend band).
enum PixelNavigation {
    Own(swr_image::NavigationLookup),
    Inherited(Option<swr_image::Navigation>),
}

/// The ground point of a pixel in the native navigation of its image.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LocationBody {
    /// `false` when the line of sight of the pixel misses the Earth (space around the disk): then
    /// there is no latitude, longitude or sun elevation.
    on_disk: bool,
    /// Degrees, geodetic, north positive.
    #[serde(skip_serializing_if = "Option::is_none")]
    latitude: Option<f64>,
    /// Degrees, east positive, -180 to 180.
    #[serde(skip_serializing_if = "Option::is_none")]
    longitude: Option<f64>,
    /// Geometric elevation of the Sun at the image time, degrees, without refraction; absent when
    /// the product has no time of its own.
    #[serde(skip_serializing_if = "Option::is_none")]
    sun_elevation: Option<f64>,
}

impl LocationBody {
    fn of(n: &swr_image::Navigation, x: u32, y: u32, time: Option<std::time::SystemTime>) -> Self {
        match n.to_geographic(f64::from(x), f64::from(y)) {
            None => Self {
                on_disk: false,
                latitude: None,
                longitude: None,
                sun_elevation: None,
            },
            Some(p) => Self {
                on_disk: true,
                latitude: Some(p.latitude),
                longitude: Some(p.longitude),
                sun_elevation: time.map(|t| swr_image::navigation::sun_elevation(p, t)),
            },
        }
    }
}

/// The pixel (`x`, `y`) of `product`, the navigation its location is computed in and, for a derived
/// image, the source pixel of its value (task 292). Reads files and decodes: on a thread that may block.
fn read_pixel(
    index: &swr_image::ImageIndex,
    product: &IndexedProduct,
    x: u32,
    y: u32,
) -> (
    swr_image::PixelLookup,
    PixelNavigation,
    Option<swr_image::SourcePixel>,
) {
    let found = index.pixel(product, x, y);
    if product.parent_id.is_none() {
        return (found, PixelNavigation::Own(index.navigation(product)), None);
    }
    let swr_image::InheritedLookup::Ready(inherited) = index.inherited(product) else {
        return (found, PixelNavigation::Inherited(None), None);
    };
    let navigation = inherited
        .navigation
        .as_ref()
        .ok()
        .filter(|_| inherited.in_grid(x, y))
        .map(|(_, n)| n.clone());
    let source = matches!(found, swr_image::PixelLookup::Ready(_))
        .then(|| index.inherited_pixel(&inherited, x, y))
        .flatten();
    (found, PixelNavigation::Inherited(navigation), source)
}

/// A pixel coordinate of the query: decimal digits only, at most 8, so a request cannot ask for
/// more than the image bounds could ever hold.
fn pixel_coordinate(value: &str) -> Option<u32> {
    (!value.is_empty() && value.len() <= 8 && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

/// `GET /api/v1/products/{id}/pixel?x=<column>&y=<line>`: the count of one pixel of the **original**
/// (task 244), 0 for the first column and line. For a colour version (task 251) the answer has no
/// `count`: it has `channels` (3 or 4) and `color`, the `[r, g, b]` or `[r, g, b, a]` of the pixel;
/// a colour is not a measurement and has no physical value. A georeferenced image (task 245) adds
/// `location`: `onDisk`, and on the disk the `latitude`, `longitude` and `sunElevation` of the
/// centre of the pixel in the native navigation of the image. The renditions the viewer draws are not the
/// transmitted counts, so the readout of a physical value asks the server, which decodes the
/// original once and keeps it for a short while. Both parameters are required and nothing else is
/// accepted (`400 image.invalid_query`); a pixel outside the image is `400 image.pixel_out_of_range`;
/// a product that is not an image `404 image.not_an_image`; an original that has no pixel readout
/// (not 8 bits, or not decodable) `422 image.pixel_unavailable`.
pub(crate) async fn pixel(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let (mut x, mut y) = (None, None);
    let mut problems = Vec::new();
    for (name, value) in parameters(raw.as_deref())? {
        let slot = match name.as_str() {
            "x" => &mut x,
            "y" => &mut y,
            _ => {
                problems.push((
                    "query",
                    "image.unknown_parameter",
                    "A parameter of the query is not known.",
                ));
                continue;
            }
        };
        match pixel_coordinate(&value) {
            Some(n) if slot.is_none() => *slot = Some(n),
            Some(_) => problems.push((
                "query",
                "image.repeated_parameter",
                "A parameter is given once.",
            )),
            None => problems.push(("query", "image.invalid_coordinate", "Use a whole number.")),
        }
    }
    if x.is_none() || y.is_none() {
        problems.push(("query", "image.invalid_coordinate", "Give x and y."));
    }
    let (Some(x), Some(y)) = (x, y) else {
        return Err(invalid(problems));
    };
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let product = find(&context, &id).await?;
    let services = services(&context)?;
    let index = services.index.clone();
    let for_index = product.clone();
    let (found, navigation, source) =
        tokio::task::spawn_blocking(move || read_pixel(&index, &for_index, x, y))
            .await
            .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    let time = (!product.entry.time_from_reception).then_some(product.entry.product_time);
    let error = match found {
        swr_image::PixelLookup::Ready(p) => {
            let location = match &navigation {
                PixelNavigation::Own(swr_image::NavigationLookup::Georeferenced(n))
                | PixelNavigation::Inherited(Some(n)) => Some(LocationBody::of(n, p.x, p.y, time)),
                PixelNavigation::Own(swr_image::NavigationLookup::NotGeoreferenced(_))
                | PixelNavigation::Inherited(None) => None,
            };
            let source = source.and_then(|found| match found.pixel {
                swr_image::PixelLookup::Ready(sp) => Some(SourcePixelBody {
                    source: SourceBody::of(&found.source),
                    x: sp.x,
                    y: sp.y,
                    count: sp.count?,
                    received: sp.received,
                }),
                _ => None,
            });
            return Ok(json_response(
                StatusCode::OK,
                &PixelBody {
                    id,
                    x: p.x,
                    y: p.y,
                    count: p.count,
                    received: p.received,
                    channels: p.colour.map(|_| p.channels),
                    color: p
                        .colour
                        .map(|colour| colour[..usize::from(p.channels)].to_vec()),
                    location,
                    source,
                },
            ));
        }
        swr_image::PixelLookup::NotAnImage => swr_core::Error::new(
            "image",
            "image.not_an_image",
            ErrorClass::NotFound,
            "This product is not an image.",
        ),
        swr_image::PixelLookup::OutOfRange { width, height } => swr_core::Error::new(
            "image",
            "image.pixel_out_of_range",
            ErrorClass::InvalidInput,
            format!("The pixel is outside the image ({width} x {height})."),
        ),
        swr_image::PixelLookup::Unavailable(_) => swr_core::Error::new(
            "image",
            "image.pixel_unavailable",
            ErrorClass::Unsupported,
            "The pixels of this product cannot be read.",
        ),
    };
    Err(ApiFailure::from(error))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryEntryBody {
    /// The position in the history of the product, from 1.
    seq: u64,
    /// UTC.
    time: String,
    /// The kind, a stable identifier (an open set: a later task adds kinds).
    #[serde(rename = "type")]
    kind: String,
    /// A small object; `{}` when there is nothing to say.
    detail: serde_json::Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryBody {
    items: Vec<HistoryEntryBody>,
    total: u64,
    offset: u64,
    limit: u32,
}

/// `GET /api/v1/products/{id}/history`: a page of what happened to the product, newest first.
/// Query: `limit` (1 to 200, default 50) and `offset`; nothing else is accepted. A product that
/// does not exist is `404 image.product_not_found`, a malformed identifier `400
/// image.invalid_identifier`.
pub(crate) async fn history(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let mut limit = DEFAULT_HISTORY_PAGE;
    let mut offset = 0;
    let mut problems = Vec::new();
    for (name, value) in parameters(raw.as_deref())? {
        match name.as_str() {
            "limit" => match value.parse::<u32>() {
                Ok(n) if (1..=MAX_HISTORY_PAGE).contains(&n) => limit = n,
                _ => problems.push(("limit", "image.invalid_page", "Use a number from 1 to 200.")),
            },
            "offset" => match value.parse::<u64>() {
                Ok(n) if n <= MAX_OFFSET => offset = n,
                _ => problems.push(("offset", "image.invalid_page", "Use a whole number.")),
            },
            _ => problems.push((
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    find(&context, &id).await?;
    let services = services(&context)?;
    let (entries, total) = swr_storage::history::list(&services.database, &id, limit, offset)
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &HistoryBody {
            items: entries
                .into_iter()
                .map(|entry| HistoryEntryBody {
                    seq: entry.seq,
                    time: format_time(entry.at),
                    kind: entry.kind,
                    // A detail that is not an object (a damaged row) is shown as empty.
                    detail: serde_json::from_str(&entry.detail)
                        .ok()
                        .filter(serde_json::Value::is_object)
                        .unwrap_or_else(|| serde_json::json!({})),
                })
                .collect(),
            total,
            offset,
            limit,
        },
    ))
}

// ---- the coverage (task 094) -------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RegionBody {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    /// `missing` (never received) or `recovered-fill` (fill put where packets were lost).
    kind: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CoverageBody {
    id: String,
    status: &'static str,
    /// Whether the product says which parts are missing; `false` is unknown, never complete.
    known: bool,
    segments_expected: Option<u32>,
    segments_received: Option<u32>,
    missing_segments: Vec<u32>,
    /// In image coordinates (pixels from the top left).
    missing_regions: Vec<RegionBody>,
    /// `false` when the producer summarized part of the list: not every region is listed.
    regions_complete: bool,
    missing_lines: Option<u64>,
    filled_lines: Option<u64>,
    width_px: Option<u32>,
    height_px: Option<u32>,
    /// How reception of the image ended (a closing rule of the producer), when it said.
    closed_by: Option<String>,
    /// Why the image is not complete, as the producer wrote it, when it said.
    reason: Option<String>,
}

/// `GET /api/v1/products/{id}/coverage`: which parts of an image were received: the real counts of
/// segments, the missing segments and the missing regions in image coordinates. What the product
/// does not say is `null` (counts) or `known: false`; nothing is estimated. A complete product has
/// no missing region. No parameter is accepted. Read-only; no file is opened.
pub(crate) async fn coverage(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "The coverage takes no parameter.",
        )]));
    }
    let product = find(&context, &id).await?;
    if product.entry.media != Media::Image {
        return Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.not_an_image",
            ErrorClass::NotFound,
            "This product is not an image.",
        )));
    }
    let services = services(&context)?;
    let fields = swr_storage::metadata::list(&services.database, &id)
        .await
        .map_err(database_failure)?;
    let found = Coverage::of(&product.entry, &fields);
    Ok(json_response(
        StatusCode::OK,
        &CoverageBody {
            id,
            status: product.entry.status.name(),
            known: found.known,
            segments_expected: found.segments_expected,
            segments_received: found.segments_received,
            missing_regions: found
                .regions
                .iter()
                .map(|r| RegionBody {
                    x: r.x,
                    y: r.y,
                    width: r.width,
                    height: r.height,
                    kind: r.kind.name(),
                })
                .collect(),
            missing_segments: found.missing_segments,
            regions_complete: found.regions_complete,
            missing_lines: found.missing_lines,
            filled_lines: found.filled_lines,
            width_px: found.width,
            height_px: found.height,
            closed_by: found.closed_by,
            reason: found.reason,
        },
    ))
}

// ---- the thumbnail and the renditions ----------------------------------------------------------

/// The part of an `ETag` that names the original: the start of its checksum.
fn checksum_tag(product: &IndexedProduct) -> &str {
    product.checksum.get(..16).unwrap_or(&product.checksum)
}

/// Whether `If-None-Match` names `etag`.
fn etag_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.trim() == "*"
                || value
                    .split(',')
                    .any(|candidate| candidate.trim().trim_start_matches("W/") == etag)
        })
}

/// The answer of a cached file with its validators: the body with `ETag` and `Cache-Control`, or
/// `304` without a body when `If-None-Match` names the same `ETag`.
fn validated(
    headers: &HeaderMap,
    etag: &str,
    max_age: u32,
    content_type: &'static str,
    body: Vec<u8>,
) -> Response {
    let cache_control = format!("private, max-age={max_age}");
    let mut response = if etag_matches(headers, etag) {
        let mut response = Response::new(axum::body::Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        response
    } else {
        let mut response = Response::new(axum::body::Body::from(body));
        response
            .headers_mut()
            .insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
        response
    };
    if let (Ok(etag), Ok(cache_control)) = (
        HeaderValue::from_str(etag),
        HeaderValue::from_str(&cache_control),
    ) {
        response.headers_mut().insert(header::ETAG, etag);
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, cache_control);
    }
    response
}

/// How long a client may keep a thumbnail without asking again, in seconds.
const THUMBNAIL_MAX_AGE: u32 = 300;
/// What a client that finds the thumbnail not ready is told to wait, in seconds.
const THUMBNAIL_RETRY_SECONDS: u32 = 2;

/// `GET /api/v1/products/{id}/thumbnail`: the PNG thumbnail of an image product. It carries an
/// `ETag` (the checksum of the original and the size setting) and answers `304` to a matching
/// `If-None-Match`. A thumbnail not made yet answers `503 image.thumbnail_not_ready` with
/// `Retry-After` (it is queued); a product that will have none, `422 image.thumbnail_unavailable`.
/// No image is ever invented.
pub(crate) async fn thumbnail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let product = find(&context, &id).await?;
    thumbnail_of(&context, &product, &headers)
}

/// The thumbnail of `product`, which is the product itself or, for the public gallery under a
/// watermark, its marked view (task 397).
pub(crate) fn thumbnail_of(
    context: &ApiContext,
    product: &IndexedProduct,
    headers: &HeaderMap,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    match services.index.thumbnail(product) {
        ThumbnailLookup::Ready { png, size } => {
            let etag = format!("\"{}-{size}\"", checksum_tag(product));
            Ok(validated(
                headers,
                &etag,
                THUMBNAIL_MAX_AGE,
                "image/png",
                png,
            ))
        }
        ThumbnailLookup::Pending => Err(ApiFailure::from(
            swr_core::Error::new(
                "image",
                "image.thumbnail_not_ready",
                ErrorClass::TemporarilyUnavailable,
                "The thumbnail is not ready yet.",
            )
            .with_retry_after_seconds(THUMBNAIL_RETRY_SECONDS),
        )),
        ThumbnailLookup::Unavailable(_) => Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.thumbnail_unavailable",
            ErrorClass::Unsupported,
            "This product has no thumbnail.",
        ))),
    }
}

/// How long a client may keep a rendition without asking again, in seconds: a rendition only
/// changes with its original or the settings, and both are in its `ETag`.
const RENDITION_MAX_AGE: u32 = 86_400;
/// What a client that finds a rendition not ready is told to wait, in seconds.
const RENDITION_RETRY_SECONDS: u32 = 2;

/// The failure of a rendition request that found no rendition: `503 image.rendition_not_ready` with
/// `Retry-After` while it is queued, `404 image.not_an_image`, `422 image.rendition_unavailable`
/// for an image that will have none, `400 image.invalid_tile` for a tile outside the pyramid.
fn no_rendition<T>(lookup: RenditionLookup<T>) -> Result<T, ApiFailure> {
    let error = match lookup {
        RenditionLookup::Ready(found) => return Ok(found),
        RenditionLookup::Pending => swr_core::Error::new(
            "image",
            "image.rendition_not_ready",
            ErrorClass::TemporarilyUnavailable,
            "The rendition is not ready yet.",
        )
        .with_retry_after_seconds(RENDITION_RETRY_SECONDS),
        RenditionLookup::NotAnImage => swr_core::Error::new(
            "image",
            "image.not_an_image",
            ErrorClass::NotFound,
            "This product is not an image.",
        ),
        RenditionLookup::Unavailable(_) => swr_core::Error::new(
            "image",
            "image.rendition_unavailable",
            ErrorClass::Unsupported,
            "This product has no such rendition.",
        ),
        RenditionLookup::OutOfRange => invalid_tile(),
    };
    Err(ApiFailure::from(error))
}

pub(crate) fn invalid_tile() -> swr_core::Error {
    swr_core::Error::new(
        "image",
        "image.invalid_tile",
        ErrorClass::InvalidInput,
        "The tile level, column or row is not valid.",
    )
}

/// A tile number of a path: decimal digits only, within `u32`.
pub(crate) fn tile_number(text: &str) -> Option<u32> {
    (!text.is_empty() && text.len() <= 10 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// `GET /api/v1/products/{id}/preview`: the JPEG preview of an image product, sized for a screen
/// (`images.previewMaxSide`). It carries an `ETag` (the checksum of the original, the kind and the
/// settings) and answers `304` to a matching `If-None-Match`. No image is ever invented.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let card = match query.as_deref() {
        None | Some("") => false,
        Some("size=card") => true,
        Some(_) => {
            return Err(invalid(vec![(
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )]));
        }
    };
    let product = find(&context, &id).await?;
    if card {
        let found = no_rendition(services(&context)?.index.card_preview(&product))?;
        return Ok(preview_response(&product, &headers, found));
    }
    preview_of(&context, &product, &headers)
}

/// The preview of `product` or of its marked view (task 397).
pub(crate) fn preview_of(
    context: &ApiContext,
    product: &IndexedProduct,
    headers: &HeaderMap,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    let preview = no_rendition(services.index.preview(product))?;
    Ok(preview_response(product, headers, preview))
}

fn preview_response(
    product: &IndexedProduct,
    headers: &HeaderMap,
    preview: swr_image::Preview,
) -> Response {
    let etag = format!(
        "\"{}-preview-{}-q{}\"",
        checksum_tag(product),
        preview.max_side,
        preview.quality
    );
    let content_type = preview.content_type();
    validated(
        headers,
        &etag,
        RENDITION_MAX_AGE,
        content_type,
        preview.jpeg,
    )
}

/// The `maxSide` of an image content request: absent, or one of [`DISPLAY_SIDES`]. Nothing else is a
/// parameter of the resource.
pub(crate) fn max_side_of(raw: Option<&str>) -> Result<Option<u32>, ApiFailure> {
    let mut side = None;
    for (name, value) in parameters(raw)? {
        if name != "maxSide" {
            return Err(invalid(vec![(
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )]));
        }
        match value
            .parse::<u32>()
            .ok()
            .filter(|v| DISPLAY_SIDES.contains(v))
        {
            Some(value) => side = Some(value),
            None => {
                return Err(invalid(vec![(
                    "maxSide",
                    "image.invalid_size",
                    "Use 1024, 2048 or 4096.",
                )]));
            }
        }
    }
    Ok(side)
}

/// `GET /api/v1/products/{id}/image[?maxSide=1024|2048|4096]`: the image of a product in a form a
/// browser shows (task 090). A stored PNG of at most 8 bits, GIF or JPEG is sent **as stored**
/// (`X-Image-Variant: original`, the bytes of the file); otherwise a display rendition, an 8-bit
/// grayscale PNG made once into the cache (`X-Image-Variant: display-rendition`). The type is fixed
/// by the server from the content. The `ETag` names the original and the variant, so a matching
/// `If-None-Match` is answered `304` without reading the file. A rendition not made yet answers
/// `503 image.rendition_not_ready` with `Retry-After`; not an image `404 image.not_an_image`; one
/// that cannot be shown `422 image.rendition_unavailable`.
pub(crate) async fn content(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(query): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let side = max_side_of(query.as_deref())?;
    let product = find(&context, &id).await?;
    content_of(&context, &product, side, &headers, false).await
}

/// The content of `product`, or of its marked view when `marked` (task 397: the public gallery under a
/// watermark). A marked view is a complete image whose missing lines are already transparent, so its
/// coverage is never asked for.
pub(crate) async fn content_of(
    context: &ApiContext,
    product: &IndexedProduct,
    side: Option<u32>,
    headers: &HeaderMap,
    marked: bool,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    let fields = if marked {
        Vec::new()
    } else {
        swr_storage::metadata::list(&services.database, &product.entry.id)
            .await
            .map_err(database_failure)?
    };
    let found = Coverage::of(&product.entry, &fields);
    let Some(plan) = ContentPlan::of_covered(&product.entry, side, &found) else {
        return Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.not_an_image",
            ErrorClass::NotFound,
            "This product is not an image.",
        )));
    };
    let planned = format!("\"{}-{}\"", checksum_tag(product), plan.tag());
    if etag_matches(headers, &planned) {
        return Ok(validated(
            headers,
            &planned,
            RENDITION_MAX_AGE,
            "image/png",
            Vec::new(),
        ));
    }
    let index = services.index.clone();
    let for_index = product.clone();
    let lookup = tokio::task::spawn_blocking(move || index.content(&for_index, plan))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    let found = no_rendition(lookup)?;
    let variant = found.variant;
    let etag = format!(
        "\"{}-{}\"",
        checksum_tag(product),
        match variant {
            swr_image::Variant::Original => "original".to_owned(),
            swr_image::Variant::Display | swr_image::Variant::Partial => plan.tag(),
        }
    );
    let mut response = validated(
        headers,
        &etag,
        RENDITION_MAX_AGE,
        found.content_type,
        found.bytes,
    );
    response.headers_mut().insert(
        axum::http::HeaderName::from_static("x-image-variant"),
        HeaderValue::from_static(variant.name()),
    );
    Ok(response)
}

/// `GET /api/v1/products/{id}/tiles`: the manifest of the tile pyramid of an image product
/// (`swr-tiles/1`). The pyramid is built on the first request: until it is, the answer is
/// `503 image.rendition_not_ready`.
pub(crate) async fn tiles(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let product = find(&context, &id).await?;
    tiles_of(&context, &product, &headers)
}

/// The manifest of the tiles of `product` or of its marked view (task 397).
pub(crate) fn tiles_of(
    context: &ApiContext,
    product: &IndexedProduct,
    headers: &HeaderMap,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    let manifest = no_rendition(services.index.tiles_manifest(product))?;
    let etag = format!(
        "\"{}-tiles-{}-q{}\"",
        checksum_tag(product),
        manifest.tile_size,
        manifest.quality
    );
    Ok(validated(
        headers,
        &etag,
        RENDITION_MAX_AGE,
        "application/json",
        manifest.to_json().into_bytes(),
    ))
}

/// `GET /api/v1/products/{id}/tiles/{z}/{x}/{y}`: one tile, a JPEG (a PNG for a colour image with an
/// alpha channel: the manifest says which in `encoding`). The numbers are integers inside
/// the range of the manifest, else `400 image.invalid_tile`.
pub(crate) async fn tile(
    State(context): State<ApiContext>,
    Path((id, z, x, y)): Path<(String, String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let (Some(z), Some(x), Some(y)) = (tile_number(&z), tile_number(&x), tile_number(&y)) else {
        return Err(ApiFailure::from(invalid_tile()));
    };
    let product = find(&context, &id).await?;
    tile_of(&context, &product, (z, x, y), &headers)
}

/// One tile of `product` or of its marked view (task 397).
pub(crate) fn tile_of(
    context: &ApiContext,
    product: &IndexedProduct,
    (z, x, y): (u32, u32, u32),
    headers: &HeaderMap,
) -> Result<Response, ApiFailure> {
    let services = services(context)?;
    let tile = no_rendition(services.index.tile(product, z, x, y))?;
    let etag = format!(
        "\"{}-tile-{}-q{}-{z}-{x}-{y}\"",
        checksum_tag(product),
        tile.manifest.tile_size,
        tile.manifest.quality
    );
    let content_type = tile.content_type();
    Ok(validated(
        headers,
        &etag,
        RENDITION_MAX_AGE,
        content_type,
        tile.jpeg,
    ))
}

// ---- the state of the index and the re-indexing ------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    code: String,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    state: &'static str,
    reason: Option<ReasonBody>,
    products: Option<u64>,
    indexed: u64,
    updated: u64,
    removed: u64,
    failed: u64,
    dropped: u64,
    thumbnails: ThumbnailsBody,
    /// The marked files of the public gallery (task 397).
    watermark: crate::watermark::MarkingBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ThumbnailsBody {
    size_px: u32,
    made: u64,
    failed: u64,
    dropped: u64,
    queued: usize,
}

/// `GET /api/v1/products/status`.
pub(crate) async fn status(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let state = services.index.state();
    let counted = services.index.status();
    let products = index::count(&services.database).await.ok();
    Ok(json_response(
        StatusCode::OK,
        &StatusBody {
            state: state.name(),
            reason: state.reason().map(|r| ReasonBody {
                code: r.code().to_owned(),
                message: r.message().to_owned(),
            }),
            products,
            indexed: counted.indexed,
            updated: counted.updated,
            removed: counted.removed,
            failed: counted.failed,
            dropped: counted.dropped,
            thumbnails: {
                let made = services.index.thumbnail_status();
                ThumbnailsBody {
                    size_px: services.index.thumbnail_size(),
                    made: made.made,
                    failed: made.failed,
                    dropped: made.dropped,
                    queued: made.queued,
                }
            },
            watermark: crate::watermark::MarkingBody::of(services.index.marking_status()),
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReindexBody {
    state: &'static str,
    phase: &'static str,
    failure: Option<&'static str>,
    files_seen: u64,
    indexed: u64,
    updated: u64,
    unchanged: u64,
    references_added: u64,
    unparsable: Vec<String>,
    unparsable_count: u64,
    missing: Vec<String>,
    missing_count: u64,
    errors: u64,
    started_at: Option<String>,
    finished_at: Option<String>,
}

impl ReindexBody {
    fn idle() -> Self {
        Self {
            state: "idle",
            phase: "done",
            failure: None,
            files_seen: 0,
            indexed: 0,
            updated: 0,
            unchanged: 0,
            references_added: 0,
            unparsable: Vec::new(),
            unparsable_count: 0,
            missing: Vec::new(),
            missing_count: 0,
            errors: 0,
            started_at: None,
            finished_at: None,
        }
    }
}

impl From<ReindexReport> for ReindexBody {
    fn from(report: ReindexReport) -> Self {
        Self {
            state: report.state.name(),
            phase: report.phase.name(),
            failure: report.failure,
            files_seen: report.files_seen,
            indexed: report.indexed,
            updated: report.updated,
            unchanged: report.unchanged,
            references_added: report.references_added,
            unparsable: report.unparsable,
            unparsable_count: report.unparsable_count,
            missing: report.missing,
            missing_count: report.missing_count,
            errors: report.errors,
            started_at: Some(format_time(report.started_at)),
            finished_at: report.finished_at.map(format_time),
        }
    }
}

fn reindex_body(index: &ImageIndex) -> ReindexBody {
    index
        .reindex_report()
        .map_or_else(ReindexBody::idle, ReindexBody::from)
}

/// `GET /api/v1/products/reindex`: the progress or the result of the last re-indexing.
pub(crate) async fn reindex_progress(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    Ok(json_response(
        StatusCode::OK,
        &reindex_body(&services.index),
    ))
}

/// `POST /api/v1/products/reindex`: starts a re-indexing from the files; `202` while it runs.
pub(crate) async fn reindex_start(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    match services.index.reindex() {
        Ok(()) => Ok(json_response(
            StatusCode::ACCEPTED,
            &reindex_body(&services.index),
        )),
        Err(ReindexRefused::Running) => Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.reindex_running",
            ErrorClass::Conflict,
            "A re-indexing is already running.",
        ))),
        Err(ReindexRefused::Unavailable) => Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.index_unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The image index is not available.",
        ))),
    }
}

/// `POST /api/v1/products/reindex/cancel`.
pub(crate) async fn reindex_cancel(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    if services.index.cancel_reindex() {
        Ok(json_response(
            StatusCode::OK,
            &reindex_body(&services.index),
        ))
    } else {
        Err(ApiFailure::from(swr_core::Error::new(
            "image",
            "image.reindex_not_running",
            ErrorClass::Conflict,
            "No re-indexing is running.",
        )))
    }
}

// ---- the channel -------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct EventBody<'a> {
    event: &'static str,
    id: Option<&'a str>,
}

/// Publishes `products.indexed` until `shutdown` triggers: `indexed`, `updated` and `removed` with
/// the product identifier, and `reindexed` when a re-indexing ends. The channel is lossy and
/// bounded per client (`DropOldest`): the gallery only needs to know that something changed.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.images().cloned() else {
        return;
    };
    let events = services.index.events().subscribe(64);
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = events.recv() => {
                let Some(delivery) = delivery else { return };
                let body = match &delivery.event {
                    IndexEvent::Indexed { id } => EventBody { event: "indexed", id: Some(id) },
                    IndexEvent::Updated { id } => EventBody { event: "updated", id: Some(id) },
                    IndexEvent::Removed { id } => EventBody { event: "removed", id: Some(id) },
                    IndexEvent::ReindexFinished { .. } => EventBody { event: "reindexed", id: None },
                    _ => continue,
                };
                if let Ok(data) = serde_json::to_string(&body) {
                    context.event_bus().publish(ChannelEvent::new(
                        PRODUCTS_CHANNEL,
                        SystemTime::now(),
                        data,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use swr_core::{
        BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
        ProfileOverrides, ShutdownSignal, StandardState, ThreadManager,
    };
    use swr_storage::ProductRemoved;
    use swr_storage::db::DatabaseOptions;

    use super::*;
    use crate::access::AccessPolicy;
    use crate::assets::{Asset, AssetSource};
    use crate::system::SystemStatus;

    struct NoAssets;

    impl AssetSource for NoAssets {
        fn get(&self, _name: &str) -> Option<Asset> {
            None
        }
    }

    #[test]
    fn a_query_without_parameters_is_the_newest_first_page_of_fifty() {
        let query = parse_query(None).unwrap_or_else(|_| panic!("valid"));
        assert_eq!(
            query,
            IndexQuery {
                limit: 50,
                ..IndexQuery::default()
            }
        );
        assert!(query.descending && query.sort == SortKey::Time);
        let by_channel = parse_query(Some("sort=channel")).unwrap_or_else(|_| panic!("valid"));
        assert!(
            !by_channel.descending,
            "the other criteria start from the smallest"
        );
    }

    #[test]
    fn identifiers_are_32_lowercase_hexadecimal_characters() {
        assert!(is_valid_id(&"0a".repeat(16)));
        assert!(!is_valid_id(&"0A".repeat(16)));
        assert!(!is_valid_id(&"0".repeat(31)));
        assert!(!is_valid_id("../../etc/passwd"));
    }

    /// The channel carries a notice for each change of the index, and none for the failures.
    #[tokio::test]
    async fn the_channel_publishes_a_notice_for_each_change_of_the_index() {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let root = dir.path().to_path_buf();
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |_| root.clone()),
            &EventBus::new(),
            &EventBus::<ProductRemoved>::new(),
            8,
            swr_image::WorkerOptions::fixed(16),
            &threads,
        )
        .unwrap();
        let bus = EventBus::new();
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            Platform::from_description(
                PlatformDescription::from_identification(
                    PlatformInfo::new(None, None, "x86_64", None),
                    OsFamily::Linux,
                ),
                &ProfileOverrides::new(),
            ),
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            bus.clone(),
        )
        .with_images(index.clone(), database.clone());
        let notices = bus.subscribe(16);
        let shutdown = ShutdownSignal::new();
        let task = tokio::spawn(publish(context, shutdown.clone()));
        let events = index.events();
        // The task subscribes when it first runs.
        tokio::time::sleep(Duration::from_millis(50)).await;
        let id = "ab".repeat(16);
        events.publish(IndexEvent::Indexed { id: id.clone() });
        events.publish(IndexEvent::Failed {
            id: None,
            code: "storage.database_busy",
        });
        events.publish(IndexEvent::Removed { id: id.clone() });
        events.publish(IndexEvent::ReindexFinished { cancelled: false });
        let mut seen = Vec::new();
        while seen.len() < 3 {
            let delivery = tokio::time::timeout(Duration::from_secs(5), notices.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(delivery.event.channel(), PRODUCTS_CHANNEL);
            seen.push(delivery.event.data().to_owned());
        }
        assert_eq!(seen[0], format!(r#"{{"event":"indexed","id":"{id}"}}"#));
        assert_eq!(seen[1], format!(r#"{{"event":"removed","id":"{id}"}}"#));
        assert_eq!(seen[2], r#"{"event":"reindexed","id":null}"#);
        shutdown.trigger();
        task.await.unwrap();
        assert!(index.shutdown());
        let _ = database.shutdown(Duration::from_secs(5));
        let _ = threads.shutdown(Duration::from_secs(5));
    }
}
