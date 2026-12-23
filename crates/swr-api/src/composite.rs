// SPDX-License-Identifier: GPL-3.0-or-later

//! The composite resources (task 247): the built-in recipes and the limits, the files a recipe
//! needs for a scan, the preview of a composite, and the storing of a composite as a derived
//! version with all its parents.
//!
//! Two colour renditions of **one scan** (a composition of channels such as the false colour, or one
//! channel through a gradient) are combined by a recipe: a blend at an opacity, a layer, or a
//! day/night merge by the sun elevation of each pixel. Sources that do not belong together are
//! refused (`409 image.composition_mismatch`, the field says the slot, the code says why), never
//! hidden. The work runs on the same bounded low-priority worker as every enhancement (`429
//! image.enhancement_busy` when its queue is full). The originals are never modified. The built-in
//! recipes are examples, labelled as visual enhancements; there is no library of saved composite
//! recipes (a recipe is sent in the body).

use std::collections::BTreeMap;

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_core::{ErrorClass, FieldError};
use swr_image::ImageIndex;
use swr_image::enhance::compose::Resolution;
use swr_image::enhance::composite::{
    COMPOSITE, CompositeSources, MixError, Resolved, SUN_STEP, SavedComposite,
};
use swr_image_proc::compose::SCAN_TOLERANCE_SECONDS;
use swr_image_proc::composite::{
    CompositeRecipe, MAX_DESCRIPTION_CHARS, MAX_ELEVATION, MAX_NAME_CHARS, MAX_OPACITY,
    MIN_ELEVATION, MismatchReason, SCHEMA, SlotMismatch, examples,
};
use swr_storage::index::{self, IndexedProduct};

use crate::enhance::{
    VersionBody, blocking_failed, chain_failure_at, enhance_failure, failure, picture_response,
    post_output, version_body,
};
use crate::json::JsonBody;
use crate::products::{database_failure, invalid, is_valid_id, parameters, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the examples and the limits.
pub const IMAGE_COMPOSITES_PATH: &str = "/api/v1/image-composites";
/// Path of the resolution of a recipe against a scan.
pub const COMPOSITES_RESOLVE_PATH: &str = "/api/v1/composites/resolve";
/// Path of the preview of a composite.
pub const COMPOSITES_PREVIEW_PATH: &str = "/api/v1/composites/preview";
/// Path of the storing of a composite.
pub const COMPOSITES_PATH: &str = "/api/v1/composites";

/// Longest side of a preview when the request does not say.
const DEFAULT_PREVIEW_SIDE: u32 = 1_024;

// ---- failures ----------------------------------------------------------------------------------

fn field_failure(
    code: &'static str,
    class: ErrorClass,
    message: &str,
    field: String,
    field_code: &'static str,
    field_message: String,
) -> ApiFailure {
    ApiFailure::from(failure(code, class, message).with_field(FieldError {
        field,
        code: field_code,
        message: field_message,
    }))
}

fn recipe_failure(error: &swr_image_proc::RecipeError) -> ApiFailure {
    field_failure(
        "image.invalid_recipe",
        ErrorClass::InvalidInput,
        "The recipe is not valid.",
        error.field.clone(),
        error.code,
        error.message.clone(),
    )
}

fn invalid_recipe(field: &str, code: &'static str, message: &str) -> ApiFailure {
    field_failure(
        "image.invalid_recipe",
        ErrorClass::InvalidInput,
        "The recipe is not valid.",
        field.to_owned(),
        code,
        message.to_owned(),
    )
}

fn mismatch_failure(slot: &str, code: &'static str, message: String) -> ApiFailure {
    field_failure(
        "image.composition_mismatch",
        ErrorClass::Conflict,
        "These images cannot be combined.",
        format!("sources.{slot}"),
        code,
        message,
    )
}

/// The sentence that says why a source does not match, from the rule and the slots.
fn mismatch_text(mismatch: &SlotMismatch) -> String {
    let slot = &mismatch.slot;
    match (mismatch.reason, mismatch.against.as_deref()) {
        (MismatchReason::MissingSource, _) => format!("the {slot} slot has no source"),
        (MismatchReason::DuplicateSource, _) => {
            format!("the {slot} slot was given more than one source")
        }
        (MismatchReason::Derived, _) => {
            format!("the {slot} source is a derived image; only originals combine")
        }
        (MismatchReason::Incomplete, _) => {
            format!("the {slot} source is not complete: its missing lines would show as black")
        }
        (MismatchReason::MissingChannel, _) => format!("the {slot} source has no channel"),
        (MismatchReason::UnknownSatellite, _) => {
            format!("the satellite of the {slot} source is not known")
        }
        (MismatchReason::UnknownRegion, _) => {
            format!("the region of the {slot} source is not known")
        }
        (MismatchReason::WrongChannel, _) => {
            format!("the {slot} source is not the channel the recipe asks for")
        }
        (MismatchReason::TimeApart, Some(against)) => format!(
            "the scan times of the {slot} and {against} sources are more than {SCAN_TOLERANCE_SECONDS} s apart"
        ),
        (MismatchReason::DifferentSatellite, Some(against)) => {
            format!("the satellite of the {slot} source differs from the {against} source")
        }
        (MismatchReason::DifferentRegion, Some(against)) => {
            format!("the region of the {slot} source differs from the {against} source")
        }
        (_, _) => format!("the {slot} source does not match"),
    }
}

/// The failure of a composite: the refusal of the sources with the slot, a step that cannot be
/// applied, an image that cannot give the sun elevation, or the failures of every enhancement.
fn mix_failure(error: MixError, id: &str) -> ApiFailure {
    match error {
        MixError::Mismatch(m) => mismatch_failure(&m.slot, m.reason.code(), mismatch_text(&m)),
        MixError::Shape => mismatch_failure(
            "all",
            "shape_different",
            "The renditions do not have the same size, or the sources are not those of the recipe."
                .to_owned(),
        ),
        MixError::Changed(slot) => mismatch_failure(
            &slot,
            "source_changed",
            format!(
                "The file of the {slot} source changed since it was chosen: choose the sources again."
            ),
        ),
        MixError::Step { field, message } => field_failure(
            "image.invalid_recipe",
            ErrorClass::InvalidInput,
            "The recipe is not valid.",
            field,
            "step",
            message,
        ),
        MixError::NotGeoreferenced(reason) => ApiFailure::from(failure(
            "image.enhancement_unavailable",
            ErrorClass::Unsupported,
            format!(
                "A day/night merge needs the navigation of the image, and this one has none: {reason}."
            ),
        )),
        // A chain error of the whole picture comes from the chain applied after the combination.
        MixError::Enhance(swr_image::EnhanceError::Chain(error)) => {
            chain_failure_at(&error, "post")
        }
        MixError::Enhance(error) => enhance_failure(error, id),
    }
}

fn no_parameters(raw: Option<&str>) -> Result<(), ApiFailure> {
    if parameters(raw)?.is_empty() {
        Ok(())
    } else {
        Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "This resource takes no parameter.",
        )]))
    }
}

async fn source_product(
    context: &ApiContext,
    field: &str,
    id: &str,
) -> Result<IndexedProduct, ApiFailure> {
    let services = services(context)?;
    if !is_valid_id(id) {
        return Err(ApiFailure::from(
            failure(
                "image.invalid_identifier",
                ErrorClass::InvalidInput,
                "The product identifier is not valid.",
            )
            .with_field(FieldError {
                field: field.to_owned(),
                code: "image.invalid_identifier",
                message: "A product identifier is 32 lower case hexadecimal characters.".to_owned(),
            }),
        ));
    }
    index::get(&services.database, id)
        .await
        .map_err(database_failure)?
        .ok_or_else(|| {
            ApiFailure::from(
                failure(
                    "image.product_not_found",
                    ErrorClass::NotFound,
                    "There is no product with this identifier.",
                )
                .with_field(FieldError {
                    field: field.to_owned(),
                    code: "image.product_not_found",
                    message: "There is no product with this identifier.".to_owned(),
                }),
            )
        })
}

fn recipe_of(value: &Value) -> Result<CompositeRecipe, ApiFailure> {
    ImageIndex::composite_recipe(value).map_err(|error| recipe_failure(&error))
}

/// The recipe a request carries or names. Exactly one of the two; a name is a built-in example.
fn requested_recipe(
    recipe: Option<&Value>,
    recipe_id: Option<&str>,
) -> Result<CompositeRecipe, ApiFailure> {
    match (recipe, recipe_id) {
        (Some(value), None) => recipe_of(value),
        (None, Some(id)) => examples()
            .into_iter()
            .find(|e| e.id == id)
            .ok_or_else(|| {
                ApiFailure::from(failure(
                    "image.recipe_not_found",
                    ErrorClass::NotFound,
                    "There is no built-in composite recipe with this identifier.",
                ))
            })
            .and_then(|example| recipe_of(&example.recipe)),
        _ => Err(invalid_recipe(
            "$",
            "missing",
            "Give the recipe or the identifier of a built-in recipe (recipeId), and not both.",
        )),
    }
}

/// The sources of a request: one product per slot of the recipe, by the label of the slot.
async fn sources_of(
    context: &ApiContext,
    recipe: &CompositeRecipe,
    ids: &BTreeMap<String, String>,
) -> Result<CompositeSources, ApiFailure> {
    let slots = recipe.slots();
    if let Some(unknown) = ids.keys().find(|k| !slots.iter().any(|s| &s.label() == *k)) {
        return Err(mismatch_failure(
            unknown,
            "source_unknown",
            format!("The recipe has no `{unknown}` slot."),
        ));
    }
    let mut parts = Vec::with_capacity(slots.len());
    for slot in slots {
        let label = slot.label();
        let Some(id) = ids.get(&label) else {
            return Err(mismatch_failure(
                &label,
                MismatchReason::MissingSource.code(),
                format!("The {label} slot has no source."),
            ));
        };
        let product = source_product(context, &format!("sources.{label}"), id).await?;
        parts.push((slot, product));
    }
    Ok(CompositeSources::new(parts))
}

// ---- the examples and the limits ---------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    max_name_chars: usize,
    max_description_chars: usize,
    /// The largest opacity, in hundredths of a percent (10 000 is 100 %).
    max_opacity: u32,
    /// The lowest and the highest sun elevation of a twilight band, in tenths of a degree.
    min_elevation_tenths: i32,
    max_elevation_tenths: i32,
    /// Pixels between two samples of the sun elevation (it is interpolated between them).
    sun_step_px: u32,
    min_preview_side: u32,
    max_preview_side: u32,
    /// Most derived versions an original can have (a composite counts for its first source).
    max_versions: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompositesBody {
    /// The schema version of a recipe.
    schema: u64,
    /// The most the scan times of the sources may differ, in seconds.
    tolerance_seconds: i64,
    /// The modes a recipe can have.
    modes: [&'static str; 3],
    /// The built-in recipes, each marked `"example": true` and labelled as a visual enhancement.
    examples: Vec<Value>,
    limits: Limits,
}

/// `GET /api/v1/image-composites`: what an interface needs to offer composites: the schema, the
/// tolerance of the scan times, the modes, the built-in examples and the limits. No parameter is
/// accepted.
pub(crate) async fn composites(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    services(&context)?;
    Ok(json_response(
        StatusCode::OK,
        &CompositesBody {
            schema: SCHEMA,
            tolerance_seconds: SCAN_TOLERANCE_SECONDS,
            modes: ["blend", "layer", "dayNight"],
            examples: examples()
                .iter()
                .map(swr_image_proc::composite::Example::to_json)
                .collect(),
            limits: Limits {
                max_name_chars: MAX_NAME_CHARS,
                max_description_chars: MAX_DESCRIPTION_CHARS,
                max_opacity: MAX_OPACITY,
                min_elevation_tenths: MIN_ELEVATION,
                max_elevation_tenths: MAX_ELEVATION,
                sun_step_px: SUN_STEP,
                min_preview_side: swr_image::enhance::PREVIEW_SIDES.0,
                max_preview_side: swr_image::enhance::PREVIEW_SIDES.1,
                max_versions: swr_storage::files::MAX_DERIVED,
            },
        },
    ))
}

// ---- the resolution ----------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ResolveRequest {
    /// The recipe, or ...
    recipe: Option<Value>,
    /// ... the identifier of a built-in example.
    recipe_id: Option<String>,
    /// The product whose scan is looked at.
    anchor: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    /// The stable code (`source_missing`, `time_apart`, ...).
    code: &'static str,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedProduct {
    id: String,
    satellite: Option<String>,
    region: Option<String>,
    channel: Option<String>,
    status: &'static str,
    /// UTC.
    time: String,
    width_px: Option<u32>,
    height_px: Option<u32>,
    /// The scan time of the file minus the anchor's, in milliseconds.
    offset_ms: i64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedBody {
    /// The label of the slot (`base.red`, `top`): the key of `sources` in a preview or a save.
    slot: String,
    /// `base` or `top`.
    part: String,
    /// The role in a composition (`red`, `green`, `blue`); absent for a single channel.
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    /// The channel the recipe asks for.
    channel: String,
    /// `found`, `missing` (no file of the channel in the scan) or `refused` (it cannot be used).
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    product: Option<ResolvedProduct>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<ReasonBody>,
}

fn resolved_body(resolved: &Resolved) -> ResolvedBody {
    let slot = &resolved.slot;
    let (status, product, reason) = match (&resolved.resolution, &resolved.refusal) {
        (_, Some(refusal)) => (
            "refused",
            None,
            Some(ReasonBody {
                code: refusal.reason.code(),
                message: mismatch_text(refusal),
            }),
        ),
        (Resolution::Found { product, offset_ms }, None) => {
            let e = &product.entry;
            (
                "found",
                Some(ResolvedProduct {
                    id: e.id.clone(),
                    satellite: e.satellite.clone(),
                    region: e.region.clone(),
                    channel: e.channel.clone(),
                    status: e.status.name(),
                    time: format_time(e.product_time),
                    width_px: e.width,
                    height_px: e.height,
                    offset_ms: *offset_ms,
                }),
                None,
            )
        }
        _ => (
            "missing",
            None,
            Some(ReasonBody {
                code: "source_missing",
                message: format!(
                    "No complete original of channel {} was received in this scan.",
                    slot.channel
                ),
            }),
        ),
    };
    ResolvedBody {
        slot: slot.label(),
        part: slot.part.to_string(),
        role: slot.role.map(swr_image_proc::Role::id),
        channel: slot.channel.clone(),
        status,
        product,
        reason,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolveBody {
    anchor: String,
    tolerance_seconds: i64,
    /// The recipe that was resolved, every parameter written out.
    recipe: Value,
    /// One answer per slot, base first.
    slots: Vec<ResolvedBody>,
    /// Every slot has a file: the preview and the save can be asked for them.
    complete: bool,
}

/// `POST /api/v1/composites/resolve`, body `{"recipe": {...} | "recipeId": "...", "anchor": "<product
/// id>"}`: for each slot of the recipe, the original of the scan of the anchor to use, or why there
/// is none (`found`, `missing`, `refused`: the same reason the preview would give). Nothing is read
/// from the images and nothing is stored.
pub(crate) async fn resolve(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<ResolveRequest>,
) -> Result<Response, ApiFailure> {
    let recipe = requested_recipe(body.recipe.as_ref(), body.recipe_id.as_deref())?;
    let anchor = source_product(&context, "anchor", &body.anchor).await?;
    let index = services(&context)?.index.clone();
    let anchor_id = anchor.entry.id.clone();
    let recipe_json = recipe.to_json();
    let resolved = tokio::task::spawn_blocking(move || index.resolve_composite(&recipe, &anchor))
        .await
        .map_err(blocking_failed)?
        .map_err(database_failure)?;
    let complete = resolved
        .iter()
        .all(|r| matches!(r.resolution, Resolution::Found { .. }) && r.refusal.is_none());
    Ok(json_response(
        StatusCode::OK,
        &ResolveBody {
            anchor: anchor_id,
            tolerance_seconds: SCAN_TOLERANCE_SECONDS,
            recipe: recipe_json,
            slots: resolved.iter().map(resolved_body).collect(),
            complete,
        },
    ))
}

// ---- the preview and the save ------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct PreviewRequest {
    recipe: Value,
    /// The product of every slot, by the label of the slot.
    sources: BTreeMap<String, String>,
    max_side: Option<u32>,
    /// The chain applied after the combination (task 273): the map overlay and the legend band.
    post: Option<Value>,
}

/// `POST /api/v1/composites/preview`, body `{"recipe": {...}, "sources": {"base.red": id, ...,
/// "top": id}, "maxSide": 1024}`: the picture of the composite, an 8-bit RGB PNG of at most
/// `maxSide` pixels (64 to 2048, 1024 by default); the headers are those of the preview of a chain.
/// Every source is reduced before its steps run. `post` (task 273) is the chain applied after the
/// combination: the map overlay and the legend band only (`400 image.invalid_chain` with `post[N]`). Nothing is stored. `400 image.invalid_recipe` names
/// the member (and, for a step that cannot be applied, its place); `409 image.composition_mismatch`
/// names the slot and says why the sources do not belong together; `422
/// image.enhancement_unavailable` says a day/night merge has no navigation; `429
/// image.enhancement_busy` says to wait.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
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
    let recipe = recipe_of(&body.recipe)?;
    let output = post_output(body.post.as_ref())?;
    let sources = sources_of(&context, &recipe, &body.sources).await?;
    let index = services(&context)?.index.clone();
    let id = sources
        .parts()
        .first()
        .map(|(_, p)| p.entry.id.clone())
        .unwrap_or_default();
    let picture = tokio::task::spawn_blocking(move || {
        crate::compose::tables_of(&context, &index);
        index.composite_preview_with(&sources, &recipe, side, &output)
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| mix_failure(error, &id))?;
    Ok(picture_response(picture, "composite-preview"))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    recipe: Value,
    sources: BTreeMap<String, String>,
    /// The chain applied after the combination (task 273).
    post: Option<Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedCompositeBody {
    /// Always `composite`.
    kind: &'static str,
    /// `false` when the same recipe on the same sources had been stored before.
    created: bool,
    /// The version, as a saved enhancement is described plus `parents`, `recipe` and
    /// `recipeDigest`; `channels` is 3 or 4 and `bitDepth` 8.
    version: VersionBody,
}

/// `POST /api/v1/composites`, body `{"recipe": {...}, "sources": {"base.red": id, ...}}`: combines
/// the full-size originals and stores the result as a derived version (product type `enhanced`, an
/// 8-bit RGB or RGBA PNG) with **every source** recorded as a parent: the first source is the primary
/// one (`derivedFrom` of the version in the gallery), every parent is listed in `version.parents`,
/// and the version is listed among the enhancements of each source. `201` for a new version, `200`
/// when the same recipe on the same sources (and the same files) had been stored. Errors as the
/// preview, plus `409 image.composition_mismatch` with the code `source_changed`, `429
/// image.too_many_versions` and `500 image.enhancement_failed`.
pub(crate) async fn save(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<SaveRequest>,
) -> Result<Response, ApiFailure> {
    let recipe = recipe_of(&body.recipe)?;
    let output = post_output(body.post.as_ref())?;
    let sources = sources_of(&context, &recipe, &body.sources).await?;
    let index = services(&context)?.index.clone();
    let primary = sources
        .parts()
        .first()
        .map(|(_, p)| p.clone())
        .ok_or_else(|| invalid_recipe("$", "missing", "The recipe has no source."))?;
    let id = primary.entry.id.clone();
    let (saved, version): (SavedComposite, VersionBody) = tokio::task::spawn_blocking(move || {
        crate::compose::tables_of(&context, &index);
        let saved = index.composite_save_with(&sources, &recipe, &output)?;
        let version = version_body(
            &index,
            &primary,
            &saved.version.id,
            &saved.version.reference,
        );
        Ok::<_, MixError>((saved, version))
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| mix_failure(error, &id))?;
    if saved.version.created {
        swr_logging::image!(
            info,
            product = id,
            version = saved.version.id,
            digest = saved.version.digest,
            "a composite was stored"
        );
    }
    Ok(json_response(
        if saved.version.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &SavedCompositeBody {
            kind: COMPOSITE,
            created: saved.version.created,
            version,
        },
    ))
}
