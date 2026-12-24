// SPDX-License-Identifier: GPL-3.0-or-later

//! The public gallery (task 274, ADR-036): read-only routes, answered without a session, that list
//! and serve only the products the administrator selected in `images.publicGallery`.
//!
//! Every route first reads the setting: off, it answers `404 public.not_found`. A product is
//! served only when it is an image or, since task 392, an animation an automatic rule made (never
//! one a person exported), matches a published selector, is not still being received and
//! is inside the age window; anything else answers the same `404`, so a hidden product cannot be
//! told from a missing one. The bodies carry no reception, plugin, checksum, path or metadata, and
//! the station position only rounded and when the administrator allows it. Images answer
//! `Cache-Control: public, max-age=300`; the listings keep the default `no-store`.

mod search;

pub use search::PUBLIC_GALLERY_SEARCH_PATH;
pub(crate) use search::search;

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::Response;
use serde::Serialize;
use swr_config::{PublicGallery, PublicSelector};
use swr_core::ErrorClass;
use swr_storage::index::{
    self, IndexEntry, IndexQuery, IndexedProduct, Media, ReceptionStatus, Selector, SortKey,
};

use crate::products::{
    self, database_failure, invalid, is_valid_id, parameters, services, text, time_of,
};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// The description of the gallery: title, age window, products, station position when allowed.
pub const PUBLIC_GALLERY_PATH: &str = "/api/v1/public/gallery";
/// The newest product of each published selector.
pub const PUBLIC_GALLERY_LATEST_PATH: &str = "/api/v1/public/gallery/latest";
/// The published products, newest first, with filters and paging.
pub const PUBLIC_GALLERY_PRODUCTS_PATH: &str = "/api/v1/public/gallery/products";
/// One published product.
pub const PUBLIC_GALLERY_PRODUCT_PATH: &str = "/api/v1/public/gallery/products/{id}";
/// Its thumbnail.
pub const PUBLIC_GALLERY_THUMBNAIL_PATH: &str = "/api/v1/public/gallery/products/{id}/thumbnail";
/// Its preview.
pub const PUBLIC_GALLERY_PREVIEW_PATH: &str = "/api/v1/public/gallery/products/{id}/preview";
/// Its image in a form a browser shows.
pub const PUBLIC_GALLERY_IMAGE_PATH: &str = "/api/v1/public/gallery/products/{id}/image";
/// The manifest of its zoom tiles.
pub const PUBLIC_GALLERY_TILES_PATH: &str = "/api/v1/public/gallery/products/{id}/tiles";
/// One zoom tile.
pub const PUBLIC_GALLERY_TILE_PATH: &str = "/api/v1/public/gallery/products/{id}/tiles/{z}/{x}/{y}";
/// The map layers of its image.
pub const PUBLIC_GALLERY_OVERLAY_PATH: &str = "/api/v1/public/gallery/products/{id}/overlay";
/// The value and position under one pixel of its image.
pub const PUBLIC_GALLERY_PIXEL_PATH: &str = "/api/v1/public/gallery/products/{id}/pixel";
/// The calibration of its values (counts to kelvin, millimetres, ...).
pub const PUBLIC_GALLERY_VALUES_PATH: &str = "/api/v1/public/gallery/products/{id}/values";
/// Its image (or, for an animation, its file) as a file to save.
pub const PUBLIC_GALLERY_DOWNLOAD_PATH: &str = "/api/v1/public/gallery/products/{id}/download";
/// The file of an animation, to play in the page (task 392).
pub const PUBLIC_GALLERY_ANIMATION_PATH: &str = "/api/v1/public/gallery/products/{id}/animation";

/// Reason of the public gallery routes (`docs/security/authorization.md#public-allow-list`).
pub const PUBLIC_GALLERY_PUBLIC: &str = "the public gallery (ADR-036): read-only, answered only while it is enabled and only for the products the administrator selected";

/// How long a client or a shared cache may keep a published image, in seconds: a product
/// unpublished is gone from every cache after this.
const PUBLIC_MAX_AGE: u32 = 300;
/// Page size when the request names none.
const DEFAULT_LIMIT: u32 = 48;
/// Largest page.
const MAX_LIMIT: u32 = 100;
/// Largest offset a request can ask for.
const MAX_OFFSET: u64 = 100_000;
/// Most values of a repeated filter.
const MAX_VALUES: usize = 32;

// ---- the setting -------------------------------------------------------------------------------

/// What the configuration publishes, read at each request.
struct Published {
    gallery: PublicGallery,
    selectors: Vec<PublicSelector>,
    /// The names of the rules of automatic enhanced products, by identifier.
    rule_names: BTreeMap<String, String>,
    /// The station coordinates, when registered.
    station: Option<(f64, f64)>,
}

impl Published {
    /// The earliest product time published.
    fn window_start(&self, now: SystemTime) -> SystemTime {
        let days = u64::from(self.gallery.max_age_days);
        now.checked_sub(Duration::from_secs(days * 86_400))
            .unwrap_or(SystemTime::UNIX_EPOCH)
    }
}

/// The answer to anything the gallery does not publish, and to every route while it is off.
fn not_found() -> ApiFailure {
    ApiFailure::from(swr_core::Error::new(
        "public",
        "public.not_found",
        ErrorClass::NotFound,
        "There is no such image in the public gallery.",
    ))
}

/// The published gallery, or `404` when it is off or there is no configuration.
fn published(context: &ApiContext) -> Result<Published, ApiFailure> {
    let manager = context.config().manager.as_ref().ok_or_else(not_found)?;
    let snapshot = manager.snapshot();
    let settings = snapshot.settings();
    let gallery = settings.images.public_gallery.clone();
    if !gallery.enabled {
        return Err(not_found());
    }
    let rule_names = settings
        .images
        .enhancement_rules
        .iter()
        .map(|(id, rule)| (id.clone(), rule.name.clone()))
        .collect();
    let station = settings
        .antenna
        .station
        .location()
        .map(|l| (l.latitude_deg, l.longitude_deg));
    Ok(Published {
        selectors: gallery.selectors(),
        gallery,
        rule_names,
        station,
    })
}

/// The product type of the versions the operator made by hand: never published as a channel.
fn enhanced_type() -> String {
    swr_image::enhance::KIND.to_owned()
}

/// The product type of an animation (task 392): published only under an `animation:` selector.
fn animation_type() -> String {
    swr_image::animation::KIND.to_owned()
}

/// Whether the entry is an animation.
fn is_animation(entry: &IndexEntry) -> bool {
    entry.product_type == swr_image::animation::KIND
}

/// The index selector of a published selector.
fn index_selector(selector: &PublicSelector) -> Selector {
    match selector {
        PublicSelector::Rule(rule) => Selector {
            rule: Some(rule.clone()),
            not_types: vec![animation_type()],
            ..Selector::default()
        },
        PublicSelector::Channel(channel) => Selector {
            channel: Some(channel.clone()),
            not_types: vec![enhanced_type(), animation_type()],
            ..Selector::default()
        },
        PublicSelector::Title(title) => Selector {
            title: Some(title.clone()),
            not_types: vec![enhanced_type(), animation_type()],
            ..Selector::default()
        },
        PublicSelector::Animation(rule) => Selector {
            rule: Some(rule.clone()),
            only_type: Some(animation_type()),
            ..Selector::default()
        },
    }
}

/// Whether `entry` is a product of `selector`: the very rule of [`index_selector`].
fn matches(selector: &PublicSelector, entry: &IndexEntry) -> bool {
    let received = entry.rule.is_none()
        && entry.product_type != swr_image::enhance::KIND
        && !is_animation(entry);
    match selector {
        PublicSelector::Rule(rule) => {
            entry.rule.as_deref() == Some(rule.as_str()) && !is_animation(entry)
        }
        PublicSelector::Animation(rule) => {
            is_animation(entry) && entry.rule.as_deref() == Some(rule.as_str())
        }
        PublicSelector::Channel(channel) => {
            received && entry.channel.as_deref() == Some(channel.as_str())
        }
        PublicSelector::Title(title) => received && entry.title.as_deref() == Some(title.as_str()),
    }
}

/// The statuses published: everything but a product still being received.
fn statuses() -> Vec<ReceptionStatus> {
    vec![
        ReceptionStatus::Complete,
        ReceptionStatus::Incomplete,
        ReceptionStatus::Unknown,
        ReceptionStatus::Reduced,
    ]
}

/// The selector a published product matches, when it is published at `now`.
fn published_as<'a>(
    published: &'a Published,
    entry: &IndexEntry,
    now: SystemTime,
) -> Option<&'a PublicSelector> {
    if entry.media != Media::Image
        || entry.status == ReceptionStatus::InProgress
        || entry.product_time < published.window_start(now)
    {
        return None;
    }
    published.selectors.iter().find(|s| matches(s, entry))
}

/// The published product `id`, or `404`.
async fn find_published(
    context: &ApiContext,
    id: &str,
) -> Result<(IndexedProduct, PublicSelector), ApiFailure> {
    let published = published(context)?;
    if !is_valid_id(id) {
        return Err(not_found());
    }
    let services = services(context)?;
    let product = index::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(not_found)?;
    let selector = published_as(&published, &product.entry, SystemTime::now())
        .cloned()
        .ok_or_else(not_found)?;
    Ok((product, selector))
}

/// The published image `id`, or `404`: an animation is not an image, so the routes of the pixels, the
/// tiles and the map layers answer for it as for a missing product.
async fn find_published_image(
    context: &ApiContext,
    id: &str,
) -> Result<(IndexedProduct, PublicSelector), ApiFailure> {
    let found = find_published(context, id).await?;
    if is_animation(&found.0.entry) {
        return Err(not_found());
    }
    Ok(found)
}

// ---- the bodies --------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PublicProductBody {
    id: String,
    /// The selector the product is published under.
    product: String,
    satellite: Option<String>,
    channel: Option<String>,
    region: Option<String>,
    rule: Option<String>,
    title: Option<String>,
    status: &'static str,
    /// UTC.
    time: String,
    width_px: Option<u32>,
    height_px: Option<u32>,
    /// `image`, or `animation` (task 392).
    kind: &'static str,
    /// An animation: its file format, `gif` or `mp4`.
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<String>,
    /// An animation: how long it runs, in milliseconds.
    #[serde(skip_serializing_if = "Option::is_none")]
    duration_ms: Option<u64>,
    /// An animation: how many frames it has.
    #[serde(skip_serializing_if = "Option::is_none")]
    frame_count: Option<u32>,
    /// An animation: the size of its file, in octets.
    #[serde(skip_serializing_if = "Option::is_none")]
    size_bytes: Option<u64>,
}

impl PublicProductBody {
    fn of(entry: &IndexEntry, selector: &PublicSelector) -> Self {
        Self {
            kind: if is_animation(entry) {
                "animation"
            } else {
                "image"
            },
            format: None,
            duration_ms: None,
            frame_count: None,
            size_bytes: None,
            id: entry.id.clone(),
            product: selector.key(),
            satellite: entry.satellite.clone(),
            channel: entry.channel.clone(),
            region: entry.region.clone(),
            rule: entry.rule.clone(),
            title: entry.title.clone(),
            status: entry.status.name(),
            time: format_time(entry.product_time),
            width_px: entry.width,
            height_px: entry.height,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectorBody {
    /// As the configuration writes it: `rule:…`, `channel:…`, `title:…`.
    selector: String,
    kind: &'static str,
    value: String,
    /// The name of a rule of automatic enhanced products; absent for the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StationBody {
    latitude: f64,
    longitude: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GalleryBody {
    /// `null` for the default title.
    title: Option<String>,
    max_age_days: u32,
    products: Vec<SelectorBody>,
    /// Rounded to 0.1°; `null` unless the administrator allows it and the station is registered.
    station: Option<StationBody>,
    /// What a search can ask (task 393): the allow-list of fields and the bounds.
    search: serde_json::Value,
}

/// What an animation tells of itself: its frames, its length and its file, read from the metadata
/// its export wrote. Nothing else of the metadata is published.
async fn with_animation_facts(
    mut body: PublicProductBody,
    database: &swr_storage::db::Database,
    product: &IndexedProduct,
) -> PublicProductBody {
    if body.kind != "animation" {
        return body;
    }
    let fields = swr_storage::metadata::list(database, &product.entry.id)
        .await
        .unwrap_or_default();
    let number = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == format!("animation.{name}"))
            .and_then(|f| f.value.parse::<u64>().ok())
    };
    let frames = number("frame_count");
    body.frame_count = frames.and_then(|n| u32::try_from(n).ok());
    body.duration_ms = frames.zip(number("fps")).map(|(frames, fps)| {
        frames.saturating_mul(1000) / fps.max(1) + number("dwell_last_ms").unwrap_or(0)
    });
    body.format.clone_from(&product.entry.format);
    body.size_bytes = Some(product.size);
    body
}

/// A coordinate rounded to 0.1° (about 11 km).
fn rounded(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    items: Vec<PublicProductBody>,
    total: u64,
    next_cursor: Option<String>,
}

#[derive(Debug, Serialize)]
struct LatestBody {
    items: Vec<PublicProductBody>,
}

// ---- the routes --------------------------------------------------------------------------------

/// Refuses every query parameter: the resource takes none.
fn no_parameters(raw: Option<&str>) -> Result<(), ApiFailure> {
    if parameters(raw)?.is_empty() {
        Ok(())
    } else {
        Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "A parameter of the query is not known.",
        )]))
    }
}

/// `GET /api/v1/public/gallery`.
pub(crate) async fn describe(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let published = published(&context)?;
    no_parameters(raw.as_deref())?;
    let products = published
        .selectors
        .iter()
        .map(|selector| {
            let (kind, value) = match selector {
                PublicSelector::Rule(v) => ("rule", v),
                PublicSelector::Channel(v) => ("channel", v),
                PublicSelector::Title(v) => ("title", v),
                PublicSelector::Animation(v) => ("animation", v),
            };
            SelectorBody {
                selector: selector.key(),
                kind,
                value: value.clone(),
                name: match selector {
                    PublicSelector::Rule(rule) | PublicSelector::Animation(rule) => {
                        published.rule_names.get(rule).cloned()
                    }
                    _ => None,
                },
            }
        })
        .collect();
    let station = published
        .gallery
        .show_station_location
        .then_some(published.station)
        .flatten()
        .map(|(latitude, longitude)| StationBody {
            latitude: rounded(latitude),
            longitude: rounded(longitude),
        });
    let title = published.gallery.title.trim();
    Ok(json_response(
        StatusCode::OK,
        &GalleryBody {
            title: (!title.is_empty()).then(|| title.to_owned()),
            max_age_days: published.gallery.max_age_days,
            products,
            station,
            search: search::catalog(),
        },
    ))
}

/// The query of the published products: images, not being received, inside the window, of the
/// selectors given (all of them when `None`). `None` when nothing can match: the caller answers an
/// empty list without asking the index, so an empty selection never means "everything".
fn published_query(
    published: &Published,
    only: Option<&[PublicSelector]>,
    now: SystemTime,
) -> Option<IndexQuery> {
    let selection: Vec<Selector> = published
        .selectors
        .iter()
        .filter(|s| only.is_none_or(|only| only.contains(s)))
        .map(index_selector)
        .collect();
    if selection.is_empty() {
        return None;
    }
    Some(IndexQuery {
        selection,
        media: Some(Media::Image),
        status: statuses(),
        from: Some(published.window_start(now)),
        sort: SortKey::Time,
        descending: true,
        limit: DEFAULT_LIMIT,
        ..IndexQuery::default()
    })
}

/// The bodies of a page, each with the selector it matches.
async fn bodies(
    published: &Published,
    database: &swr_storage::db::Database,
    items: &[IndexedProduct],
    now: SystemTime,
) -> Vec<PublicProductBody> {
    let mut out = Vec::with_capacity(items.len());
    for p in items {
        if let Some(selector) = published_as(published, &p.entry, now) {
            out.push(
                with_animation_facts(PublicProductBody::of(&p.entry, selector), database, p).await,
            );
        }
    }
    out
}

/// `GET /api/v1/public/gallery/products`: `product` (repeated, a published selector), `region`
/// (repeated), `from`, `to` (RFC 3339 UTC), `limit` (1 to 100, default 48) and `cursor`.
#[allow(clippy::too_many_lines, reason = "one arm per documented parameter")]
pub(crate) async fn list(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let published = published(&context)?;
    let mut wanted: Vec<PublicSelector> = Vec::new();
    let mut regions: Vec<String> = Vec::new();
    let (mut from, mut to, mut limit, mut offset) = (None, None, DEFAULT_LIMIT, 0_u64);
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    for (name, value) in parameters(raw.as_deref())? {
        match name.as_str() {
            "product" => match PublicSelector::parse(&value) {
                Some(selector) if wanted.len() < MAX_VALUES => {
                    if !wanted.contains(&selector) {
                        wanted.push(selector);
                    }
                }
                _ => problems.push((
                    "product",
                    "image.invalid_filter",
                    "Use a product of the gallery.",
                )),
            },
            "region" => match text(&value) {
                Some(region) if regions.len() < MAX_VALUES => {
                    if !regions.contains(&region) {
                        regions.push(region);
                    }
                }
                _ => problems.push((
                    "region",
                    "image.invalid_filter",
                    "A region is plain text of 1 to 128 bytes.",
                )),
            },
            "from" | "to" => match time_of(&value) {
                Some(time) if name == "from" => from = Some(time),
                Some(time) => to = Some(time),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "image.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "limit" => match value.parse::<u32>() {
                Ok(n) if (1..=MAX_LIMIT).contains(&n) => limit = n,
                _ => problems.push(("limit", "image.invalid_page", "Use a number from 1 to 100.")),
            },
            "cursor" => match value
                .strip_prefix('o')
                .and_then(|n| n.parse::<u64>().ok())
                .filter(|n| *n <= MAX_OFFSET)
            {
                Some(n) => offset = n,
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
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let now = SystemTime::now();
    let only = (!wanted.is_empty()).then_some(wanted.as_slice());
    let Some(mut query) = published_query(&published, only, now) else {
        return Ok(json_response(
            StatusCode::OK,
            &ListBody {
                items: Vec::new(),
                total: 0,
                next_cursor: None,
            },
        ));
    };
    query.region = regions;
    // The window is a floor: a visitor may narrow it, never widen it.
    if let Some(from) = from
        && Some(from) > query.from
    {
        query.from = Some(from);
    }
    query.to = to;
    query.limit = limit;
    query.offset = offset;
    let services = services(&context)?;
    let page = index::list(&services.database, &query)
        .await
        .map_err(database_failure)?;
    let next = offset + u64::try_from(page.items.len()).unwrap_or(0);
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            items: bodies(&published, &services.database, &page.items, now).await,
            total: page.total,
            next_cursor: (next < page.total && !page.items.is_empty()).then(|| format!("o{next}")),
        },
    ))
}

/// `GET /api/v1/public/gallery/latest`: the newest product of each published selector, in the
/// order of the configuration; a selector with nothing in the window is left out.
pub(crate) async fn latest(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let published = published(&context)?;
    no_parameters(raw.as_deref())?;
    let services = services(&context)?;
    let now = SystemTime::now();
    let mut items = Vec::new();
    for selector in &published.selectors {
        let Some(mut query) =
            published_query(&published, Some(std::slice::from_ref(selector)), now)
        else {
            continue;
        };
        query.limit = 1;
        let page = index::list(&services.database, &query)
            .await
            .map_err(database_failure)?;
        items.extend(bodies(&published, &services.database, &page.items, now).await);
    }
    Ok(json_response(StatusCode::OK, &LatestBody { items }))
}

/// `GET /api/v1/public/gallery/products/{id}`.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let (product, selector) = find_published(&context, &id).await?;
    let body = with_animation_facts(
        PublicProductBody::of(&product.entry, &selector),
        &services(&context)?.database,
        &product,
    )
    .await;
    Ok(json_response(StatusCode::OK, &body))
}

/// A private rendition answer made shareable: `public` with the short age of the gallery.
fn shareable(mut response: Response) -> Response {
    let private = response
        .headers()
        .get(header::CACHE_CONTROL)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("private"));
    if private
        && let Ok(value) = HeaderValue::from_str(&format!("public, max-age={PUBLIC_MAX_AGE}"))
    {
        response.headers_mut().insert(header::CACHE_CONTROL, value);
    }
    response
}

/// The product whose picture stands for `product`: itself for an image, its first frame for an
/// animation (`404` when the first frame is gone).
fn still_of(product: &IndexedProduct) -> Result<String, ApiFailure> {
    if !is_animation(&product.entry) {
        return Ok(product.entry.id.clone());
    }
    product.parent_id.clone().ok_or_else(not_found)
}

/// The answer for the picture of an animation whose first frame is not there: the public `404`,
/// never the private one that names the frame.
fn frame_missing(failure: ApiFailure, product: &IndexedProduct) -> ApiFailure {
    if is_animation(&product.entry) && failure.status == StatusCode::NOT_FOUND {
        not_found()
    } else {
        failure
    }
}

/// `GET /api/v1/public/gallery/products/{id}/thumbnail`.
pub(crate) async fn thumbnail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let (product, _) = find_published(&context, &id).await?;
    // An animation has no thumbnail of its own (a GIF or an MP4 has none): the card shows the
    // first frame, which is the product it is a derived version of.
    let shown = still_of(&product)?;
    products::thumbnail(State(context), Path(shown), headers)
        .await
        .map_err(|failure| frame_missing(failure, &product))
        .map(shareable)
}

/// `GET /api/v1/public/gallery/products/{id}/preview`.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let (product, _) = find_published(&context, &id).await?;
    let shown = still_of(&product)?;
    products::preview(State(context), Path(shown), headers)
        .await
        .map_err(|failure| frame_missing(failure, &product))
        .map(shareable)
}

/// `GET /api/v1/public/gallery/products/{id}/image[?maxSide=…]`.
pub(crate) async fn image(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    find_published_image(&context, &id).await?;
    products::content(State(context), Path(id), RawQuery(raw), headers)
        .await
        .map(shareable)
}

/// `GET /api/v1/public/gallery/products/{id}/tiles`.
pub(crate) async fn tiles(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    find_published_image(&context, &id).await?;
    products::tiles(State(context), Path(id), headers)
        .await
        .map(shareable)
}

/// `GET /api/v1/public/gallery/products/{id}/tiles/{z}/{x}/{y}`.
pub(crate) async fn tile(
    State(context): State<ApiContext>,
    Path((id, z, x, y)): Path<(String, String, String, String)>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    find_published_image(&context, &id).await?;
    products::tile(State(context), Path((id, z, x, y)), headers)
        .await
        .map(shareable)
}

/// The private answer of a map or pixel route without what points at other products: a derived
/// image names the sources it inherits from (`navigationFrom`, `source`), and a source can be a
/// product the gallery does not publish, so the public answer leaves out the navigation source and
/// blanks the identifier of the source of the values.
async fn without_sources(response: Response) -> Result<Response, ApiFailure> {
    let (mut parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 64 * 1024 * 1024)
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    let mut value: serde_json::Value = serde_json::from_slice(&bytes)
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    if let Some(object) = value.as_object_mut() {
        object.remove("navigationFrom");
        // The pixel of the source a derived image takes its value from keeps its role, channel and
        // count; its identifier, which can be an unpublished product, is blanked.
        if let Some(source) = object.get_mut("source").and_then(|s| s.as_object_mut()) {
            source.insert("id".to_owned(), serde_json::Value::String(String::new()));
        }
    }
    let bytes = serde_json::to_vec(&value)
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    parts.headers.remove(header::CONTENT_LENGTH);
    Ok(Response::from_parts(parts, axum::body::Body::from(bytes)))
}

/// `GET /api/v1/public/gallery/products/{id}/overlay[?layers=…&gridStep=…]`: the map layers of
/// the private route, for a published image. The body carries the lines of the image only: no
/// station marker, no reception data, no source product.
pub(crate) async fn overlay(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    find_published_image(&context, &id).await?;
    let response = crate::overlay::overlay(State(context), Path(id), RawQuery(raw)).await?;
    without_sources(response).await
}

/// `GET /api/v1/public/gallery/products/{id}/values`: what turns a count into a physical value: the
/// calibration of the image or of the source of its values. No reception, file, checksum or path.
pub(crate) async fn values(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let (product, _) = find_published_image(&context, &id).await?;
    let body = products::public_values(services(&context)?, &product).await?;
    Ok(json_response(StatusCode::OK, &body))
}

/// `GET /api/v1/public/gallery/products/{id}/pixel?x=…&y=…`: the value and the position under a
/// pixel of a published image, without the source pixel of a derived image.
pub(crate) async fn pixel(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    find_published_image(&context, &id).await?;
    let response = products::pixel(State(context), Path(id), RawQuery(raw)).await?;
    without_sources(response).await
}

/// A file name of letters, digits, `-`, `_` and `.` only.
fn file_part(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                c
            } else {
                '-'
            }
        })
        .collect()
}

/// The name a visitor's file gets: satellite, region, product and time.
fn download_name(entry: &IndexEntry, extension: &str) -> String {
    let what = entry
        .rule
        .as_deref()
        .or(entry.channel.as_deref())
        .or(entry.title.as_deref())
        .unwrap_or("image");
    let time = format_time(entry.product_time);
    let stamp: String = time
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .take(13)
        .collect();
    format!(
        "{}_{}_{}_{stamp}Z.{extension}",
        file_part(entry.satellite.as_deref().unwrap_or("satellite")),
        file_part(entry.region.as_deref().unwrap_or("region")),
        file_part(what),
    )
}

/// The file of a published animation, opened and answered with the headers of the public gallery:
/// `attachment` to save it, `inline` to play it. One byte range is served (a video seeks). Nothing
/// is written in the history of the product: a visitor's download is not an operator's export.
async fn animation_file(
    context: ApiContext,
    product: &IndexedProduct,
    method: Method,
    headers: HeaderMap,
    attachment: bool,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let permit = crate::export::permit(&services)?;
    let index = services.index.clone();
    let for_index = product.clone();
    let opened = tokio::task::spawn_blocking(move || index.open_original(&for_index))
        .await
        .map_err(|_| ApiFailure::api(crate::error::ApiError::Internal))?;
    let export = opened.map_err(|_| not_found())?;
    let extension = product
        .entry
        .format
        .clone()
        .unwrap_or_else(|| "gif".to_owned());
    let delivery = crate::export::Delivery::Public {
        name: download_name(&product.entry, &file_part(&extension)),
        attachment,
        max_age: PUBLIC_MAX_AGE,
    };
    crate::export::respond(
        &services,
        product,
        &product.entry.id,
        export,
        &method,
        &headers,
        permit,
        &delivery,
    )
}

/// `GET /api/v1/public/gallery/products/{id}/animation`: the file of a published animation, to play
/// in the page. Any other product answers `404`.
pub(crate) async fn animation(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let (product, _) = find_published(&context, &id).await?;
    if !is_animation(&product.entry) {
        return Err(not_found());
    }
    animation_file(context, &product, method, headers, false).await
}

/// `GET /api/v1/public/gallery/products/{id}/download`: the image of `…/image` (the stored file
/// when a browser shows it, else its display rendition) as an attachment; for an animation, its file.
/// Unlike the private download it writes nothing in the history of the product: a visitor's
/// download is not an operator's export.
pub(crate) async fn download(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let (product, _) = find_published(&context, &id).await?;
    if is_animation(&product.entry) {
        return animation_file(context, &product, method, headers, true).await;
    }
    let mut response = products::content(State(context), Path(id), RawQuery(None), headers)
        .await
        .map(shareable)?;
    let extension = match response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        Some("image/jpeg") => "jpg",
        Some("image/gif") => "gif",
        _ => "png",
    };
    let name = download_name(&product.entry, extension);
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(rule: Option<&str>, channel: Option<&str>, kind: &str) -> IndexEntry {
        IndexEntry {
            id: "0".repeat(32),
            satellite: Some("GOES-19".into()),
            channel: channel.map(Into::into),
            region: Some("Full Disk".into()),
            product_type: kind.into(),
            format: Some("png".into()),
            status: ReceptionStatus::Complete,
            media: Media::Image,
            product_time: SystemTime::UNIX_EPOCH + Duration::from_hours(500_000),
            time_from_reception: false,
            width: Some(10),
            height: Some(10),
            bit_depth: None,
            reception: None,
            indexed_at: SystemTime::UNIX_EPOCH,
            rule: rule.map(Into::into),
            title: None,
        }
    }

    #[test]
    fn a_channel_never_publishes_a_version_made_by_rule_or_by_hand() {
        let channel = PublicSelector::Channel("C13".into());
        assert!(matches(&channel, &entry(None, Some("C13"), "image-abi")));
        assert!(!matches(
            &channel,
            &entry(Some("fc"), Some("C13"), "enhanced")
        ));
        assert!(!matches(&channel, &entry(None, Some("C13"), "enhanced")));
        assert!(!matches(&channel, &entry(None, Some("C02"), "image-abi")));
        let rule = PublicSelector::Rule("fc".into());
        assert!(matches(&rule, &entry(Some("fc"), Some("C13"), "enhanced")));
        assert!(!matches(&rule, &entry(None, Some("C13"), "image-abi")));
    }

    #[test]
    fn the_file_name_is_plain() {
        let name = download_name(&entry(Some("false colour/fc"), None, "enhanced"), "png");
        assert_eq!(name, "GOES-19_Full-Disk_false-colour-fc_20270115T0800Z.png");
    }

    #[test]
    fn a_coordinate_is_rounded_to_a_tenth_of_a_degree() {
        assert!((rounded(-23.5478) - -23.5).abs() < 1e-9);
        assert!((rounded(-46.6361) - -46.6).abs() < 1e-9);
    }
}
