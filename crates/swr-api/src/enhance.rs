// SPDX-License-Identifier: GPL-3.0-or-later

//! The enhancement resources (task 096): the list of operations with their parameters, the preview
//! of an operation chain on a product, the storing of the chain as a derived version, the list of
//! the derived versions made this way, and the picture of one of them.
//!
//! An original is never modified: a chain always produces a new file, in the `derived/` area, with
//! its parent and its chain recorded. The work runs on the low-priority worker of the Image Manager
//! behind a bounded queue; a request that finds it full is answered `429 image.enhancement_busy`
//! with `Retry-After` at once. The chain is checked against the operations of the build before
//! anything is read, and every problem names its step and parameter.

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_core::{ErrorClass, FieldError};
use swr_image::export::{self as image_export, is_version_id};
use swr_image::{EnhanceError, EnhancedPreview, ImageIndex};
use swr_image_proc::{ChainError, OperationError, ParamError};
use swr_storage::index::IndexedProduct;

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::{database_failure, find, invalid, parameters, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the list of operations.
pub const IMAGE_OPERATIONS_PATH: &str = "/api/v1/image-operations";
/// Path of the derived versions made by enhancement (`GET` lists, `POST` stores one).
pub const PRODUCT_ENHANCEMENTS_PATH: &str = "/api/v1/products/{id}/enhancements";
/// Path of the preview of a chain.
pub const PRODUCT_ENHANCEMENT_PREVIEW_PATH: &str = "/api/v1/products/{id}/enhancements/preview";
/// Path of the histogram of a chain (task 099).
pub const PRODUCT_ENHANCEMENT_HISTOGRAM_PATH: &str = "/api/v1/products/{id}/enhancements/histogram";
/// Path of the legend and the caption facts of a chain (task 248).
pub const PRODUCT_ENHANCEMENT_LEGEND_PATH: &str = "/api/v1/products/{id}/enhancements/legend";
/// Path of the picture of a stored version.
pub const PRODUCT_ENHANCEMENT_IMAGE_PATH: &str =
    "/api/v1/products/{id}/enhancements/{version}/image";

/// Longest side of a preview when the request does not say.
const DEFAULT_PREVIEW_SIDE: u32 = 1_024;
/// What a client that was refused for the queue is told to wait, in seconds.
const RETRY_SECONDS: u32 = 2;
/// The sides a picture of a stored version can have (`0`: the full size is not offered over the API
/// with no bound: 0 is accepted and means "as stored").
const PICTURE_SIDES: [u32; 4] = [0, 1_024, 2_048, 4_096];

pub(crate) fn failure(
    code: &'static str,
    class: ErrorClass,
    message: impl Into<String>,
) -> swr_core::Error {
    swr_core::Error::new("image", code, class, message)
}

pub(crate) fn blocking_failed<T>(_: T) -> ApiFailure {
    ApiFailure::api(ApiError::Internal)
}

/// The failure of a chain that is not valid: every problem names its step and parameter.
pub(crate) fn chain_failure(error: &ChainError) -> ApiFailure {
    chain_failure_at(error, "chain")
}

/// The chain applied after the combination of a composition or a composite (task 273): the member
/// `post` of the body, `[]` or absent for none; only the map overlay and the legend band. `400
/// image.invalid_chain` names the step as `post[N]`.
pub(crate) fn post_output(
    value: Option<&serde_json::Value>,
) -> Result<swr_image::Output, ApiFailure> {
    let Some(value) = value else {
        return Ok(swr_image::Output::default());
    };
    match swr_image::post_chain(value) {
        Ok(post) => Ok(swr_image::Output {
            post,
            rule: None,
            neighbour: None,
        }),
        Err(swr_image::PostError::Chain(error)) => Err(chain_failure_at(&error, "post")),
        Err(swr_image::PostError::NotAllowed { step }) => Err(ApiFailure::from(
            failure(
                "image.invalid_chain",
                ErrorClass::InvalidInput,
                "The operation chain is not valid.",
            )
            .with_field(FieldError {
                field: format!("post[{step}].id"),
                code: "image.invalid_chain",
                message: "Only the map overlay and the legend band can follow the combination."
                    .to_owned(),
            }),
        )),
    }
}

/// [`chain_failure`] for a chain that is the member `member` of the body (`chain`, `post`).
pub(crate) fn chain_failure_at(error: &ChainError, member: &str) -> ApiFailure {
    let (field, message): (String, &str) = match error {
        ChainError::Shape => (
            member.to_owned(),
            "The chain is a list of at most 16 steps, each with an id, an optional version and optional parameters.",
        ),
        ChainError::Empty => (member.to_owned(), "The chain has no step."),
        ChainError::Cancelled => (member.to_owned(), "The chain was stopped."),
        ChainError::UnknownOperation { step } => (
            format!("{member}[{step}].id"),
            "No operation has this identifier.",
        ),
        ChainError::UnknownVersion { step } => (
            format!("{member}[{step}].version"),
            "This version of the operation is not known.",
        ),
        ChainError::Parameter { step, error } => (
            match error {
                ParamError::Unknown(_) | ParamError::Type(_) | ParamError::Range(_) => {
                    format!(
                        "{member}[{step}].parameters.{}",
                        safe_name(error.parameter())
                    )
                }
            },
            match error {
                ParamError::Unknown(_) => "The operation has no such parameter.",
                ParamError::Type(_) => "The value is not of the type of the parameter.",
                ParamError::Range(_) => "The value is outside what the parameter accepts.",
            },
        ),
        ChainError::Operation { step, error } => (
            format!("{member}[{step}]"),
            match error {
                OperationError::InvalidCombination(message)
                | OperationError::InvalidTable(message) => message,
                OperationError::EmptyResult => "The step leaves no image.",
                OperationError::Cancelled => "The step was cancelled.",
                OperationError::ColourInput => {
                    "This step takes a grayscale image and an earlier step made a colour image."
                }
                OperationError::NoCalibration => {
                    "This step needs the physical values of the pixels: the image has none, or an earlier step changed its counts."
                }
                OperationError::UnitMismatch => {
                    "The unit of the table is not the unit of the values of the image."
                }
                OperationError::NoGeoreference => {
                    "This step needs the navigation of the image: the image has none, or an earlier step moved its pixels (crop, rotate or flip)."
                }
            },
        ),
    };
    ApiFailure::from(
        failure(
            "image.invalid_chain",
            ErrorClass::InvalidInput,
            "The operation chain is not valid.",
        )
        .with_field(FieldError {
            field,
            code: "image.invalid_chain",
            message: message.to_owned(),
        }),
    )
}

/// A parameter name that came from the client, kept to the characters a name can have.
fn safe_name(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect()
}

pub(crate) fn enhance_failure(error: EnhanceError, id: &str) -> ApiFailure {
    match error {
        EnhanceError::NotAnImage => ApiFailure::from(failure(
            "image.not_an_image",
            ErrorClass::NotFound,
            "This product is not an image.",
        )),
        EnhanceError::Unavailable(reason) => ApiFailure::from(failure(
            "image.enhancement_unavailable",
            ErrorClass::Unsupported,
            format!("This image cannot be enhanced: {reason}."),
        )),
        EnhanceError::Chain(error) => chain_failure(&error),
        EnhanceError::Busy => ApiFailure::from(
            failure(
                "image.enhancement_busy",
                ErrorClass::ResourceLimitExceeded,
                "The enhancement queue is full. Try again in a moment.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        ),
        EnhanceError::TimedOut => ApiFailure::from(
            failure(
                "image.enhancement_busy",
                ErrorClass::TemporarilyUnavailable,
                "The enhancement did not finish in time. Try again in a moment.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        ),
        EnhanceError::Stopped => ApiFailure::from(failure(
            "image.enhancement_unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The image service is stopping.",
        )),
        EnhanceError::TooManyVersions => ApiFailure::from(failure(
            "image.too_many_versions",
            ErrorClass::ResourceLimitExceeded,
            "This image already has the most derived versions it can list.",
        )),
        EnhanceError::NotStored(reason) => {
            swr_logging::image!(
                warn,
                product = id,
                reason,
                "a derived version could not be stored"
            );
            ApiFailure::from(failure(
                "image.enhancement_failed",
                ErrorClass::Internal,
                "The enhanced version could not be stored.",
            ))
        }
        EnhanceError::NoSuchVersion => ApiFailure::from(failure(
            "image.version_not_found",
            ErrorClass::NotFound,
            "This product has no such version.",
        )),
    }
}

// ---- the operations ----------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OperationsBody {
    operations: Vec<Value>,
    /// Most steps a chain can have.
    max_steps: usize,
    /// Smallest and largest side of a preview.
    min_preview_side: u32,
    max_preview_side: u32,
}

/// `GET /api/v1/image-operations`: the operations the build knows, each with its identifier, its
/// version, the descriptors of its parameters (type, range, default, unit, display scale) and its
/// bit depth and channel rules. The interface builds its forms from this answer. No parameter is
/// accepted.
pub(crate) async fn operations(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "The list of operations takes no parameter.",
        )]));
    }
    services(&context)?;
    Ok(json_response(
        StatusCode::OK,
        &OperationsBody {
            operations: ImageIndex::enhancement_operations()
                .iter()
                .map(swr_image_proc::Info::to_json)
                .collect(),
            max_steps: swr_image_proc::MAX_STEPS,
            min_preview_side: swr_image::enhance::PREVIEW_SIDES.0,
            max_preview_side: swr_image::enhance::PREVIEW_SIDES.1,
        },
    ))
}

// ---- the preview -------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct PreviewRequest {
    chain: Value,
    max_side: Option<u32>,
}

fn text(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

pub(crate) fn picture_response(picture: EnhancedPreview, variant: &str) -> Response {
    let mut response = Response::new(axum::body::Body::from(picture.png));
    let out = response.headers_mut();
    out.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    out.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-store"),
    );
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    out.insert(HeaderName::from_static("x-image-variant"), text(variant));
    out.insert(
        HeaderName::from_static("x-image-width"),
        HeaderValue::from(picture.width),
    );
    out.insert(
        HeaderName::from_static("x-image-height"),
        HeaderValue::from(picture.height),
    );
    out.insert(
        HeaderName::from_static("x-image-bit-depth"),
        HeaderValue::from(u16::from(picture.bits)),
    );
    out.insert(
        HeaderName::from_static("x-image-channels"),
        HeaderValue::from(u16::from(picture.channels)),
    );
    out.insert(
        HeaderName::from_static("x-source-width"),
        HeaderValue::from(picture.source_width),
    );
    out.insert(
        HeaderName::from_static("x-source-height"),
        HeaderValue::from(picture.source_height),
    );
    out.insert(
        HeaderName::from_static("x-image-reduced"),
        HeaderValue::from_static(if picture.reduced { "true" } else { "false" }),
    );
    response
}

/// `POST /api/v1/products/{id}/enhancements/preview`, body `{"chain": [...], "maxSide": 1024}`: the
/// picture of the result of the chain on the original, a PNG of at most `maxSide` pixels (64 to
/// 2048, 1024 by default): 8-bit grayscale, or 8-bit RGB or RGBA when the chain ends in a colour
/// operation (`X-Image-Channels` says which). The chain runs on the reduced image; an empty chain answers
/// the original. Nothing is stored. The headers say the size of the picture, of the full image, the
/// bit depth the image keeps and whether the picture was reduced. `400 image.invalid_chain` names the
/// step and the parameter; `429 image.enhancement_busy` says to wait.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<PreviewRequest>,
) -> Result<Response, ApiFailure> {
    let side = body.max_side.unwrap_or(DEFAULT_PREVIEW_SIDE);
    let (low, high) = swr_image::enhance::PREVIEW_SIDES;
    if !(low..=high).contains(&side) {
        return Err(invalid(vec![(
            "maxSide",
            "image.invalid_size",
            "Use a size from 64 to 2048.",
        )]));
    }
    let chain = ImageIndex::enhancement_chain(&body.chain).map_err(|e| chain_failure(&e))?;
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let picture =
        tokio::task::spawn_blocking(move || index.enhance_preview(&product, &chain, side))
            .await
            .map_err(blocking_failed)?
            .map_err(|error| enhance_failure(error, &id))?;
    Ok(picture_response(picture, "enhancement-preview"))
}

// ---- the legend --------------------------------------------------------------------------------

/// Ticks a legend has when the request does not say.
const DEFAULT_LEGEND_TICKS: usize = 6;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct LegendRequest {
    chain: Value,
    max_ticks: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StopBody {
    /// Where the colour is on the bar, 0 to 1.
    position: f64,
    /// `#rrggbb`.
    color: String,
    /// 0 (transparent) to 255.
    alpha: u8,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TickBody {
    /// The value in the unit of the legend.
    text: String,
    /// The value in degrees Celsius, for a temperature in kelvin.
    celsius: Option<String>,
    /// Where it is on the bar, 0 to 1.
    position: f64,
    /// Whether it is the hard step of the gradient.
    hard_step: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LegendBody {
    /// The unit of the values; empty when the colours stand for counts.
    unit: String,
    /// Whether the values are temperatures in kelvin.
    kelvin: bool,
    /// The colours of the bar, from the low end to the high end.
    stops: Vec<StopBody>,
    ticks: Vec<TickBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LegendResponse {
    /// `null` when the chain makes no gradient or colour map picture (a grayscale picture, or a
    /// false-colour table in two dimensions: it gets a caption only).
    legend: Option<LegendBody>,
    /// The values a caption can use (`satellite`, `product`, `channel`, `region`, `time`, `recipe`,
    /// `station`); a field the product does not have is left out.
    facts: std::collections::BTreeMap<String, String>,
    /// Whether the picture is a colour picture.
    colour: bool,
}

fn legend_body(legend: &swr_image_proc::Legend, max_ticks: usize) -> LegendBody {
    LegendBody {
        unit: legend.unit().to_owned(),
        kelvin: legend.is_kelvin(),
        stops: legend
            .bar_stops()
            .into_iter()
            .map(|(position, c)| StopBody {
                position,
                color: format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]),
                alpha: c[3],
            })
            .collect(),
        ticks: legend
            .ticks(max_ticks)
            .into_iter()
            .map(|t| TickBody {
                text: t.text,
                celsius: t.celsius,
                position: f64::from(t.position) / 1_000_000.0,
                hard_step: t.hard_step,
            })
            .collect(),
    }
}

/// `POST /api/v1/products/{id}/enhancements/legend`, body `{"chain": [...], "maxTicks": 6}`: what the
/// colours of the picture of the chain mean (task 248): the colour stops of the bar and nice tick
/// values in the unit of the values (and in degrees Celsius for kelvin), generated from the gradient
/// or the colour map the chain ends in, and the values a caption can use. `legend` is `null` when
/// the chain makes no such picture. The chain runs on a small reduction of the original; nothing is
/// stored. `maxTicks` is 2 to 12.
pub(crate) async fn legend(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<LegendRequest>,
) -> Result<Response, ApiFailure> {
    let max_ticks = body.max_ticks.unwrap_or(DEFAULT_LEGEND_TICKS);
    if !(2..=12).contains(&max_ticks) {
        return Err(invalid(vec![(
            "maxTicks",
            "image.invalid_ticks",
            "Use from 2 to 12 ticks.",
        )]));
    }
    ImageIndex::enhancement_chain(&body.chain).map_err(|e| chain_failure(&e))?;
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let chain = body.chain;
    let view = tokio::task::spawn_blocking(move || index.enhance_legend(&product, &chain))
        .await
        .map_err(blocking_failed)?
        .map_err(|error| enhance_failure(error, &id))?;
    let mut facts = std::collections::BTreeMap::new();
    for field in swr_image_proc::CAPTION_FIELDS {
        if let Some(value) = view.facts.as_ref().and_then(|f| f.get(field)) {
            facts.insert((*field).to_owned(), value.to_owned());
        }
    }
    Ok(json_response(
        StatusCode::OK,
        &LegendResponse {
            colour: view.legend.is_some(),
            legend: view.legend.as_ref().map(|l| legend_body(l, max_ticks)),
            facts,
        },
    ))
}

// ---- the histogram -----------------------------------------------------------------------------

/// The bins a histogram is grouped into when the request does not say.
const DEFAULT_BINS: usize = 256;
/// The most bins a request can ask for (the counts of a 16-bit image are 65 536).
const MAX_BINS: usize = 1_024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct HistogramRequest {
    chain: Value,
    max_side: Option<u32>,
    bins: Option<usize>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HistogramBody {
    /// Significant bits of the image the histogram is of (the transmitted depth).
    bit_depth: u8,
    /// The largest count of that depth.
    max_value: u16,
    /// The samples per bin, from the lowest counts: bin `i` holds the counts from
    /// `i * (maxValue + 1) / bins` (a colour image counts its three colour channels together).
    bins: Vec<u64>,
    /// The samples counted.
    total: u64,
    /// The samples left out because they stand for lines that were never received.
    excluded: u64,
}

/// `POST /api/v1/products/{id}/enhancements/histogram`, body `{"chain": [...], "maxSide": 1024,
/// "bins": 256}`: the histogram of the result of the chain on the original reduced to `maxSide`
/// (an empty chain: of the image itself), at the transmitted bit depth and grouped into `bins`
/// (1 to 1 024, default 256). The fill of the lines never received is not counted. Nothing is
/// stored.
pub(crate) async fn histogram(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<HistogramRequest>,
) -> Result<Response, ApiFailure> {
    let side = body.max_side.unwrap_or(DEFAULT_PREVIEW_SIDE);
    let (low, high) = swr_image::enhance::PREVIEW_SIDES;
    if !(low..=high).contains(&side) {
        return Err(invalid(vec![(
            "maxSide",
            "image.invalid_size",
            "Use a size from 64 to 2048.",
        )]));
    }
    let bins = body.bins.unwrap_or(DEFAULT_BINS);
    if !(1..=MAX_BINS).contains(&bins) {
        return Err(invalid(vec![(
            "bins",
            "image.invalid_bins",
            "Use from 1 to 1024 bins.",
        )]));
    }
    let chain = ImageIndex::enhancement_chain(&body.chain).map_err(|e| chain_failure(&e))?;
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let found =
        tokio::task::spawn_blocking(move || index.enhance_histogram(&product, &chain, side))
            .await
            .map_err(blocking_failed)?
            .map_err(|error| enhance_failure(error, &id))?;
    Ok(json_response(
        StatusCode::OK,
        &HistogramBody {
            bit_depth: found.bits(),
            max_value: found.max_value(),
            total: found.total(),
            excluded: found.excluded(),
            bins: found.binned(bins),
        },
    ))
}

// ---- the stored versions -----------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    chain: Value,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VersionBody {
    /// The identifier of the version (its download is `/exports/{id}/download`).
    id: String,
    kind: String,
    width_px: Option<u32>,
    height_px: Option<u32>,
    bit_depth: Option<u8>,
    /// Channels of the image: 1 grayscale, 3 RGB, 4 RGBA (a version stored before colour versions
    /// existed is grayscale).
    channels: u8,
    size_bytes: u64,
    created_at: String,
    file_name: String,
    checksum: String,
    checksum_algorithm: &'static str,
    /// The chain that made it, with every parameter; `null` when its metadata is missing.
    chain: Option<Value>,
    digest: Option<String>,
    /// The file is on disk now.
    available: bool,
    /// How the version was made: `chain` (an operation chain on one original) or `composition` (an
    /// RGB composition of three originals, task 104). `kind` stays the product type.
    derivation: &'static str,
    /// A composition: its parents with their roles, red first (the red source is the primary one);
    /// a composite (task 247): its parents with their slots, base first (the first is the primary one).
    #[serde(skip_serializing_if = "Option::is_none")]
    parents: Option<Vec<ParentBody>>,
    /// A composition: the recipe it was made with (left out when its metadata is damaged).
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe: Option<Value>,
    /// A composition: the short digest of the canonical recipe.
    #[serde(skip_serializing_if = "Option::is_none")]
    recipe_digest: Option<String>,
}

/// A parent of a composition.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ParentBody {
    /// The role in an RGB composition (`red`, `green`, `blue`); absent for a composite.
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    /// The slot in a composite (`base.red`, `top`); absent for an RGB composition.
    #[serde(skip_serializing_if = "Option::is_none")]
    slot: Option<String>,
    id: String,
    /// The checksum of the parent file the version was made from.
    #[serde(skip_serializing_if = "Option::is_none")]
    checksum: Option<String>,
    /// The channel the recipe asked for the role.
    #[serde(skip_serializing_if = "Option::is_none")]
    channel: Option<String>,
    /// The parent is still in the index.
    available: bool,
}

pub(crate) fn version_body(
    index: &ImageIndex,
    product: &IndexedProduct,
    id: &str,
    reference: &swr_storage::files::FileReference,
) -> VersionBody {
    let described = index.describe_enhancement(id, reference);
    let stored = index.describe_stored(id, reference);
    let composition = index.describe_composition(id);
    let composite = index.describe_composite(id);
    // A composition or a composite is named from its own row (it has no single channel), not from
    // the source it happens to be listed under.
    let own = (composition.is_some() || composite.is_some())
        .then(|| index.indexed_product(id))
        .flatten();
    let named = own.as_ref().map_or(&product.entry, |own| &own.entry);
    VersionBody {
        id: id.to_owned(),
        kind: reference.product_type.clone(),
        width_px: described.width.or(stored.width),
        height_px: described.height.or(stored.height),
        bit_depth: described.bits,
        channels: described.channels,
        size_bytes: reference.size,
        created_at: format_time(reference.stored_at),
        file_name: image_export::file_name(
            named,
            &format!("derived-{}", reference.product_type),
            Some("png"),
        ),
        checksum: reference.checksum.clone(),
        checksum_algorithm: swr_storage::files::CHECKSUM_ALGORITHM,
        chain: described.chain,
        digest: described.digest,
        available: stored.available,
        derivation: if composition.is_some() {
            swr_image::enhance::compose::COMPOSITION
        } else if composite.is_some() {
            swr_image::enhance::composite::COMPOSITE
        } else {
            swr_image::enhance::compose::CHAIN
        },
        parents: composition
            .as_ref()
            .map(|info| {
                info.parents
                    .iter()
                    .map(|parent| ParentBody {
                        role: Some(parent.role.id()),
                        slot: None,
                        id: parent.id.clone(),
                        checksum: parent.checksum.clone(),
                        channel: parent.channel.clone(),
                        available: parent.available,
                    })
                    .collect()
            })
            .or_else(|| {
                composite.as_ref().map(|info| {
                    info.parents
                        .iter()
                        .map(|parent| ParentBody {
                            role: None,
                            slot: Some(parent.slot.clone()),
                            id: parent.id.clone(),
                            checksum: parent.checksum.clone(),
                            channel: parent.channel.clone(),
                            available: parent.available,
                        })
                        .collect()
                })
            }),
        recipe: composition
            .as_ref()
            .and_then(|info| info.recipe.clone())
            .or_else(|| composite.as_ref().and_then(|info| info.recipe.clone())),
        recipe_digest: composition
            .and_then(|info| info.recipe_digest)
            .or_else(|| composite.and_then(|info| info.recipe_digest)),
    }
}

/// The derived versions of the product `id` made by enhancement, oldest first: the files whose
/// parent it is, and the compositions that name it as one of their sources (a composition has one
/// primary parent, its red source; every other source finds it through its metadata).
pub(crate) async fn versions_of(
    services: &crate::products::ImageServices,
    id: &str,
) -> Result<Vec<(String, swr_storage::files::FileReference)>, ApiFailure> {
    let mut found = swr_storage::files::derived_of(&services.database, id)
        .await
        .map_err(database_failure)?;
    let names: Vec<&str> = swr_image::enhance::compose::PARENT_FIELDS
        .iter()
        .chain(swr_image::enhance::composite::PARENT_FIELDS.iter())
        .copied()
        .collect();
    let shared = swr_storage::files::derived_named_in_metadata(&services.database, &names, id)
        .await
        .map_err(database_failure)?;
    for (version, reference) in shared {
        if !found.iter().any(|(known, _)| *known == version) {
            found.push((version, reference));
        }
    }
    found.retain(|(_, reference)| reference.product_type == swr_image::enhance::KIND);
    found.sort_by(|a, b| (a.1.stored_at, &a.0).cmp(&(b.1.stored_at, &b.0)));
    found.truncate(swr_storage::files::MAX_DERIVED as usize);
    Ok(found)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct VersionsBody {
    items: Vec<VersionBody>,
    /// Most derived versions an original can have.
    max_versions: u32,
}

/// `GET /api/v1/products/{id}/enhancements`: the derived versions made by enhancement, oldest
/// first, each with the chain that made it (`derivation` `chain`) or, for an RGB composition of
/// several originals (task 104, `derivation` `composition`), its parents and its recipe instead of a
/// chain; a composition is listed under every one of its sources. No parameter is accepted.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "The list takes no parameter.",
        )]));
    }
    let product = find(&context, &id).await?;
    let services = services(&context)?;
    let stored = versions_of(services, &id).await?;
    let index = services.index.clone();
    let items = tokio::task::spawn_blocking(move || {
        stored
            .iter()
            .map(|(file_id, reference)| version_body(&index, &product, file_id, reference))
            .collect::<Vec<_>>()
    })
    .await
    .map_err(blocking_failed)?;
    Ok(json_response(
        StatusCode::OK,
        &VersionsBody {
            items,
            max_versions: swr_storage::files::MAX_DERIVED,
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBody {
    /// `false` when the same chain on the same original had been stored before.
    created: bool,
    version: VersionBody,
}

/// `POST /api/v1/products/{id}/enhancements`, body `{"chain": [...]}`: runs the chain on the full
/// original at the bit depth it was transmitted with and stores the result as a derived version with
/// its parent and its chain recorded. A chain that ends in a colour operation is stored as an 8-bit
/// RGB or RGBA PNG (`channels` 3 or 4 in the answer), like a grayscale one. `201` for a new version, `200` when the same chain on the same
/// original had been stored before (nothing is written twice). The original is never modified.
pub(crate) async fn save(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<SaveRequest>,
) -> Result<Response, ApiFailure> {
    let chain = ImageIndex::enhancement_chain(&body.chain).map_err(|e| chain_failure(&e))?;
    if chain.is_empty() {
        return Err(chain_failure(&ChainError::Empty));
    }
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let for_index = product.clone();
    let saved = tokio::task::spawn_blocking(move || {
        let saved = index.enhance_save(&for_index, &chain)?;
        let version = version_body(&index, &for_index, &saved.id, &saved.reference);
        Ok::<_, EnhanceError>((saved.created, version))
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| enhance_failure(error, &id))?;
    let (created, version) = saved;
    if created {
        swr_logging::image!(
            info,
            product = id,
            version = version.id,
            digest = version.digest.as_deref().unwrap_or(""),
            "an enhanced version was stored"
        );
    }
    Ok(json_response(
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &SavedBody { created, version },
    ))
}

/// `GET /api/v1/products/{id}/enhancements/{version}/image[?maxSide=1024|2048|4096]`: the picture of
/// a stored derived version, an 8-bit PNG (grayscale; RGB or RGBA for a colour version, `X-Image-
/// Channels` says which; the version keeps the bit depth of the original; the picture is what a
/// screen shows). Without `maxSide` the full size. The version must
/// be one of the product, else `404 image.version_not_found`.
pub(crate) async fn picture(
    State(context): State<ApiContext>,
    Path((id, version)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let mut side = 0;
    for (name, value) in parameters(raw.as_deref())? {
        if name != "maxSide" {
            return Err(invalid(vec![(
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known.",
            )]));
        }
        side = value
            .parse::<u32>()
            .ok()
            .filter(|v| PICTURE_SIDES.contains(v))
            .ok_or_else(|| {
                invalid(vec![(
                    "maxSide",
                    "image.invalid_size",
                    "Use 1024, 2048 or 4096.",
                )])
            })?;
    }
    let product = find(&context, &id).await?;
    if !is_version_id(&version) || version == image_export::DISPLAY_VERSION {
        return Err(enhance_failure(EnhanceError::NoSuchVersion, &id));
    }
    let services = services(&context)?;
    let stored = versions_of(services, &id).await?;
    let reference = stored
        .into_iter()
        .find(|(file_id, _)| *file_id == version)
        .map(|(_, reference)| reference)
        .ok_or_else(|| enhance_failure(EnhanceError::NoSuchVersion, &id))?;
    let index = services.index.clone();
    let picture = tokio::task::spawn_blocking(move || index.enhancement_picture(&reference, side))
        .await
        .map_err(blocking_failed)?
        .map_err(|error| enhance_failure(error, &id))?;
    let _ = product;
    let mut response = picture_response(picture, "enhanced-version");
    // The version is immutable (its name carries the digest of its chain): a client may keep it.
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=300"),
    );
    Ok(response)
}
