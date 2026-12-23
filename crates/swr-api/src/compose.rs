// SPDX-License-Identifier: GPL-3.0-or-later

//! The RGB composition resources (task 104): the roles, the tolerance, the built-in examples and the
//! saved recipes; the other images of the scan of a product; the files a recipe needs for a scan;
//! the preview of a composition; the storing of a composition as a derived version with all its
//! parents; and the library of saved recipes.
//!
//! Three originals of **one scan** are merged by a recipe into one colour image. Sources that do not
//! belong together are refused (`409 image.composition_mismatch`, the field says the role, the code
//! says why), never hidden. The work runs on the same bounded low-priority worker as every
//! enhancement: a request that finds its queue full is answered `429 image.enhancement_busy`. The
//! originals are never modified.

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_core::{ErrorClass, FieldError};
use swr_image::ImageIndex;
use swr_image::enhance::compose::{
    CompositionError, Resolution, Resolved, SavedComposition, Sibling, Sources,
};
use swr_image::recipe_library::{self, LibraryError, RecipeLibrary, SavedRecipe};
use swr_image_proc::compose::{
    MAX_CHANNEL_CHARS, MAX_DESCRIPTION_CHARS, MAX_NAME_CHARS, Mismatch, MismatchReason, ROLES,
    Recipe, RecipeError, Role, SCAN_TOLERANCE_SECONDS, SCHEMA, examples,
};
use swr_storage::index::{self, IndexedProduct};

use crate::enhance::{
    VersionBody, blocking_failed, chain_failure_at, enhance_failure, failure, picture_response,
    post_output, version_body,
};
use crate::json::JsonBody;
use crate::products::{database_failure, find, invalid, is_valid_id, parameters, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the roles, the examples, the saved recipes and the limits.
pub const IMAGE_COMPOSITIONS_PATH: &str = "/api/v1/image-compositions";
/// Path of the other images of the scan of a product.
pub const PRODUCT_SCAN_SIBLINGS_PATH: &str = "/api/v1/products/{id}/scan-siblings";
/// Path of the resolution of a recipe against a scan.
pub const COMPOSITIONS_RESOLVE_PATH: &str = "/api/v1/compositions/resolve";
/// Path of the preview of a composition.
pub const COMPOSITIONS_PREVIEW_PATH: &str = "/api/v1/compositions/preview";
/// Path of the storing of a composition.
pub const COMPOSITIONS_PATH: &str = "/api/v1/compositions";
/// Path of the saved recipes (`GET` lists).
pub const COMPOSITION_RECIPES_PATH: &str = "/api/v1/composition-recipes";
/// Path of one saved recipe (`GET`, `PUT`, `DELETE`).
pub const COMPOSITION_RECIPE_PATH: &str = "/api/v1/composition-recipes/{id}";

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

/// A recipe that is not valid: the member at fault (a path into the recipe, `$` for the recipe
/// itself), the stable code of the recipe rules, and the reason.
fn recipe_failure(error: &RecipeError) -> ApiFailure {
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

fn mismatch_failure(role: Role, code: &'static str, message: String) -> ApiFailure {
    field_failure(
        "image.composition_mismatch",
        ErrorClass::Conflict,
        "These images cannot be composed.",
        format!("sources.{role}"),
        code,
        message,
    )
}

fn recipe_not_found() -> ApiFailure {
    ApiFailure::from(failure(
        "image.recipe_not_found",
        ErrorClass::NotFound,
        "There is no saved recipe with this identifier.",
    ))
}

fn library_failure(error: LibraryError) -> ApiFailure {
    match error {
        LibraryError::InvalidId => invalid_recipe(
            "id",
            "id",
            "Use 1 to 48 lower case letters, digits and single dashes.",
        ),
        LibraryError::Invalid(error) => recipe_failure(&error),
        LibraryError::TooLarge => invalid_recipe(
            "$",
            "too_large",
            "The recipe is larger than a saved recipe can be.",
        ),
        LibraryError::Exists => ApiFailure::from(failure(
            "image.recipe_exists",
            ErrorClass::Conflict,
            "A recipe or a built-in example already has this identifier.",
        )),
        LibraryError::Full => ApiFailure::from(failure(
            "image.recipe_library_full",
            ErrorClass::ResourceLimitExceeded,
            "The library already holds the most recipes it can.",
        )),
        LibraryError::NotFound => recipe_not_found(),
        LibraryError::Unavailable => ApiFailure::from(failure(
            "image.recipes_unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The recipes cannot be read or written now.",
        )),
    }
}

/// The failure of a composition: the refusal of the sources with the role, a step that cannot be
/// applied, or the failures of every enhancement.
fn composition_failure(error: CompositionError, id: &str) -> ApiFailure {
    match error {
        CompositionError::Mismatch(m) => mismatch_failure(m.role, m.reason.code(), m.to_string()),
        CompositionError::Shape(role) => mismatch_failure(
            role,
            "shape_different",
            format!("The {role} source does not have the proportions of the largest source."),
        ),
        CompositionError::Changed(role) => mismatch_failure(
            role,
            "source_changed",
            format!(
                "The file of the {role} source changed since it was chosen: choose the sources again."
            ),
        ),
        CompositionError::Step { field, message } => field_failure(
            "image.invalid_recipe",
            ErrorClass::InvalidInput,
            "The recipe is not valid.",
            field,
            "step",
            message,
        ),
        // A chain error of the whole picture comes from the chain applied after the combination.
        CompositionError::Enhance(swr_image::EnhanceError::Chain(error)) => {
            chain_failure_at(&error, "post")
        }
        CompositionError::Enhance(error) => enhance_failure(error, id),
    }
}

/// Tells the Image Manager where the imported two-dimensional tables are, so a recipe finds them.
pub(crate) fn tables_of(context: &ApiContext, index: &swr_image::ImageIndex) {
    if let Some(storage) = context.storage() {
        index.set_table_directory(storage.data_dir.join(swr_image::table2d::FOLDER));
    }
}

fn library(context: &ApiContext) -> Result<RecipeLibrary, ApiFailure> {
    context
        .storage()
        .map(|storage| RecipeLibrary::new(storage.data_dir.join(recipe_library::FOLDER)))
        .ok_or_else(|| ApiFailure::api(crate::error::ApiError::NotImplemented))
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

/// The product a request names as the source of `role` (or the anchor), or why there is none.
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

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceIds {
    red: String,
    green: String,
    blue: String,
}

async fn sources_of(context: &ApiContext, ids: &SourceIds) -> Result<Sources, ApiFailure> {
    Ok(Sources {
        red: source_product(context, "sources.red", &ids.red).await?,
        green: source_product(context, "sources.green", &ids.green).await?,
        blue: source_product(context, "sources.blue", &ids.blue).await?,
    })
}

fn recipe_of(value: &Value) -> Result<Recipe, ApiFailure> {
    ImageIndex::composition_recipe(value).map_err(|error| recipe_failure(&error))
}

// ---- the roles, the examples, the saved recipes and the limits ---------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Limits {
    /// Most saved recipes.
    max_recipes: usize,
    /// Largest saved recipe, as canonical JSON, in octets.
    max_recipe_bytes: usize,
    /// Longest identifier of a saved recipe.
    max_id_chars: usize,
    max_name_chars: usize,
    max_description_chars: usize,
    max_channel_chars: usize,
    /// Most steps of a chain (each role has one, and the finish chain).
    max_steps: usize,
    min_preview_side: u32,
    max_preview_side: u32,
    /// Most derived versions an original can have (a composition counts for its red source).
    max_versions: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBody {
    id: String,
    name: String,
    description: Option<String>,
    /// `false`: a saved recipe; the built-in examples are `true`.
    example: bool,
    created_at: String,
    updated_at: String,
    /// The recipe, every parameter written out; the body of a preview or a save carries it.
    recipe: Value,
}

fn saved_body(saved: SavedRecipe) -> SavedBody {
    SavedBody {
        id: saved.id,
        name: saved.recipe.name().to_owned(),
        description: saved.recipe.description().map(str::to_owned),
        example: false,
        created_at: saved.created_at,
        updated_at: saved.updated_at,
        recipe: saved.json,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompositionsBody {
    /// The roles, in the order of the result: red, green, blue.
    roles: Vec<&'static str>,
    /// The schema version of a recipe.
    schema: u64,
    /// The most the scan times of the three sources may differ, in seconds.
    tolerance_seconds: i64,
    /// The built-in recipes, each marked `"example": true` and labelled as an example, not a
    /// calibrated product.
    examples: Vec<Value>,
    /// The recipes the operator saved.
    recipes: Vec<SavedBody>,
    limits: Limits,
}

/// `GET /api/v1/image-compositions`: what an interface needs to offer compositions: the roles, the
/// tolerance of the scan times, the built-in examples, the saved recipes and the limits. No parameter
/// is accepted.
pub(crate) async fn compositions(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    services(&context)?;
    let library = library(&context)?;
    let recipes = tokio::task::spawn_blocking(move || library.list())
        .await
        .map_err(blocking_failed)?;
    Ok(json_response(
        StatusCode::OK,
        &CompositionsBody {
            roles: ROLES.iter().map(|role| role.id()).collect(),
            schema: SCHEMA,
            tolerance_seconds: SCAN_TOLERANCE_SECONDS,
            examples: examples()
                .iter()
                .map(swr_image_proc::compose::Example::to_json)
                .collect(),
            recipes: recipes.into_iter().map(saved_body).collect(),
            limits: Limits {
                max_recipes: recipe_library::MAX_RECIPES,
                max_recipe_bytes: recipe_library::MAX_RECIPE_BYTES,
                max_id_chars: recipe_library::MAX_ID_CHARS,
                max_name_chars: MAX_NAME_CHARS,
                max_description_chars: MAX_DESCRIPTION_CHARS,
                max_channel_chars: MAX_CHANNEL_CHARS,
                max_steps: swr_image_proc::MAX_STEPS,
                min_preview_side: swr_image::enhance::PREVIEW_SIDES.0,
                max_preview_side: swr_image::enhance::PREVIEW_SIDES.1,
                max_versions: swr_storage::files::MAX_DERIVED,
            },
        },
    ))
}

// ---- the scan ----------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReasonBody {
    /// The stable code (`source_incomplete`, `time_apart`, ...).
    code: &'static str,
    message: String,
}

fn reason_of(reason: MismatchReason, role: Role) -> ReasonBody {
    let mismatch = Mismatch {
        reason,
        role,
        against: None,
    };
    ReasonBody {
        code: reason.code(),
        message: mismatch.to_string(),
    }
}

/// A product of a scan, as the composition screen needs it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanProductBody {
    id: String,
    satellite: Option<String>,
    region: Option<String>,
    channel: Option<String>,
    status: &'static str,
    /// UTC.
    time: String,
    width_px: Option<u32>,
    height_px: Option<u32>,
    bit_depth: Option<u32>,
    size_bytes: u64,
}

fn scan_product(product: &IndexedProduct) -> ScanProductBody {
    let e = &product.entry;
    ScanProductBody {
        id: e.id.clone(),
        satellite: e.satellite.clone(),
        region: e.region.clone(),
        channel: e.channel.clone(),
        status: e.status.name(),
        time: format_time(e.product_time),
        width_px: e.width,
        height_px: e.height,
        bit_depth: e.bit_depth,
        size_bytes: product.size,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SiblingBody {
    #[serde(flatten)]
    product: ScanProductBody,
    /// The scan time of the file minus the anchor's, in milliseconds.
    offset_ms: i64,
    /// The file can be a source now: it is complete, or every missing part of it is known.
    usable: bool,
    /// It is not complete but every missing part of it is known: a composition carries them and is
    /// stored incomplete (ADR-037).
    coverage_known: bool,
    /// Why it cannot.
    reason: Option<ReasonBody>,
    /// The file is the anchor itself.
    anchor: bool,
}

fn sibling_body(sibling: &Sibling) -> SiblingBody {
    SiblingBody {
        product: scan_product(&sibling.product),
        offset_ms: sibling.offset_ms,
        usable: sibling.usable,
        coverage_known: sibling.coverage_known,
        reason: sibling.reason.map(|reason| reason_of(reason, Role::Red)),
        anchor: sibling.anchor,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SiblingsBody {
    anchor: ScanProductBody,
    tolerance_seconds: i64,
    /// One original per channel, ordered by channel.
    items: Vec<SiblingBody>,
}

/// `GET /api/v1/products/{id}/scan-siblings`: the original images of the same scan as the product
/// (the same satellite and region, a scan time within the tolerance), **one per channel** (when there
/// are several, the usable ones first, then the closest in time), ordered by channel. A file that is
/// not complete is listed with its reason, not as usable, unless every missing part of it is known
/// (`coverageKnown`, ADR-037); a derived version is not an original and is not listed. A product with
/// no region is looked up by its reception (the channel images of one pass); one with neither has no
/// siblings. No parameter is accepted.
pub(crate) async fn scan_siblings(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let anchor = scan_product(&product);
    let siblings = tokio::task::spawn_blocking(move || index.scan_siblings(&product))
        .await
        .map_err(blocking_failed)?
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &SiblingsBody {
            anchor,
            tolerance_seconds: SCAN_TOLERANCE_SECONDS,
            items: siblings.iter().map(sibling_body).collect(),
        },
    ))
}

// ---- the resolution ----------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct ResolveRequest {
    /// The recipe, or ...
    recipe: Option<Value>,
    /// ... the identifier of a saved recipe or of a built-in example.
    recipe_id: Option<String>,
    /// The product whose scan is looked at.
    anchor: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedBody {
    role: &'static str,
    /// The channel the recipe asks for the role.
    channel: String,
    /// `found`, `missing` (no file of the channel in the scan) or `refused` (it cannot be used).
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    product: Option<ResolvedProduct>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<ReasonBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedProduct {
    #[serde(flatten)]
    product: ScanProductBody,
    offset_ms: i64,
}

fn resolved_body(resolved: &Resolved) -> ResolvedBody {
    let (status, product, reason) = match &resolved.resolution {
        Resolution::Found { product, offset_ms } => (
            "found",
            Some(ResolvedProduct {
                product: scan_product(product),
                offset_ms: *offset_ms,
            }),
            None,
        ),
        Resolution::Missing => (
            "missing",
            None,
            Some(ReasonBody {
                code: "source_missing",
                message: format!(
                    "No complete original of channel {} was received in this scan.",
                    resolved.channel
                ),
            }),
        ),
        Resolution::Refused(mismatch) => (
            "refused",
            None,
            Some(ReasonBody {
                code: mismatch.reason.code(),
                message: mismatch.to_string(),
            }),
        ),
    };
    ResolvedBody {
        role: resolved.role.id(),
        channel: resolved.channel.clone(),
        status,
        product,
        reason,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolveBody {
    anchor: ScanProductBody,
    tolerance_seconds: i64,
    /// The recipe that was resolved, every parameter written out.
    recipe: Value,
    /// One answer per role, red, green, blue.
    roles: Vec<ResolvedBody>,
    /// Every role has a file: the preview and the save can be asked for them.
    complete: bool,
}

/// The recipe a request carries or names. Exactly one of the two.
async fn requested_recipe(
    context: &ApiContext,
    recipe: Option<&Value>,
    recipe_id: Option<&str>,
) -> Result<Recipe, ApiFailure> {
    match (recipe, recipe_id) {
        (Some(value), None) => recipe_of(value),
        (None, Some(id)) => {
            if let Some(example) = examples().into_iter().find(|e| e.id == id) {
                return recipe_of(&example.recipe);
            }
            let library = library(context)?;
            let id = id.to_owned();
            let saved = tokio::task::spawn_blocking(move || library.get(&id))
                .await
                .map_err(blocking_failed)?;
            match saved {
                Ok(saved) => Ok(saved.recipe),
                Err(LibraryError::InvalidId | LibraryError::NotFound) => Err(recipe_not_found()),
                Err(other) => Err(library_failure(other)),
            }
        }
        _ => Err(invalid_recipe(
            "$",
            "missing",
            "Give the recipe or the identifier of a saved recipe (recipeId), and not both.",
        )),
    }
}

/// `POST /api/v1/compositions/resolve`, body `{"recipe": {...} | "recipeId": "...", "anchor":
/// "<product id>"}`: for each role of the recipe, the original of the scan of the anchor to use, or
/// why there is none: `found` (with the product and its time offset from the anchor), `missing` (no
/// original of the channel in the scan), `refused` (the file, or the three together, cannot be
/// composed: the same reason the preview would give). Nothing is read from the images and nothing is
/// stored.
pub(crate) async fn resolve(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<ResolveRequest>,
) -> Result<Response, ApiFailure> {
    let recipe =
        requested_recipe(&context, body.recipe.as_ref(), body.recipe_id.as_deref()).await?;
    let anchor = source_product(&context, "anchor", &body.anchor).await?;
    let index = services(&context)?.index.clone();
    let summary = scan_product(&anchor);
    let recipe_json = recipe.to_json();
    // The operator's composition (ADR-037): a file whose missing parts are known is found too.
    let resolved =
        tokio::task::spawn_blocking(move || index.resolve_recipe_for_operator(&recipe, &anchor))
            .await
            .map_err(blocking_failed)?
            .map_err(database_failure)?;
    let complete = resolved
        .iter()
        .all(|r| matches!(r.resolution, Resolution::Found { .. }));
    Ok(json_response(
        StatusCode::OK,
        &ResolveBody {
            anchor: summary,
            tolerance_seconds: SCAN_TOLERANCE_SECONDS,
            recipe: recipe_json,
            roles: resolved.iter().map(resolved_body).collect(),
            complete,
        },
    ))
}

// ---- the preview and the save ------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct PreviewRequest {
    recipe: Value,
    sources: SourceIds,
    max_side: Option<u32>,
    /// The chain applied after the combination (task 273): the map overlay and the legend band.
    post: Option<Value>,
}

/// `POST /api/v1/compositions/preview`, body `{"recipe": {...}, "sources": {"red": id, "green": id,
/// "blue": id}, "maxSide": 1024}`: the picture of the composition, an 8-bit RGB PNG of at most
/// `maxSide` pixels (64 to 2048, 1024 by default); the headers are those of the preview of a chain
/// (`X-Image-Channels` is 3, `X-Source-Width` and `X-Source-Height` are the size of the grid of the
/// full-size version). Every source is reduced before its steps run. `post` (task 273) is the
/// chain applied after the combination: the map overlay and the legend band only (`400
/// image.invalid_chain` with `post[N]`), as the rules apply it. Nothing is stored. `400
/// image.invalid_recipe` names the member (and, for a step that cannot be applied, its place);
/// `409 image.composition_mismatch` names the role and says why the sources do not belong together;
/// `429 image.enhancement_busy` says to wait.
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
    let sources = sources_of(&context, &body.sources).await?;
    let index = services(&context)?.index.clone();
    tables_of(&context, &index);
    let id = body.sources.red.clone();
    let picture = tokio::task::spawn_blocking(move || {
        index.compose_preview_with(&sources, &recipe, side, &output)
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| composition_failure(error, &id))?;
    Ok(picture_response(picture, "composition-preview"))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SaveRequest {
    recipe: Value,
    sources: SourceIds,
    /// The chain applied after the combination (task 273).
    post: Option<Value>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedCompositionBody {
    /// Always `composition`.
    kind: &'static str,
    /// `false` when the same recipe on the same sources had been stored before.
    created: bool,
    /// The version, as a saved enhancement is described plus `parents`, `recipe` and
    /// `recipeDigest`; `channels` is 3 and `bitDepth` 8. `digest` is the one in the file name.
    version: VersionBody,
    /// The size of the grid the sources were brought to, before the finish chain.
    grid_width_px: u32,
    grid_height_px: u32,
}

fn saved_body_of(saved: &SavedComposition, version: VersionBody) -> SavedCompositionBody {
    SavedCompositionBody {
        kind: swr_image::enhance::compose::COMPOSITION,
        created: saved.version.created,
        version,
        grid_width_px: saved.grid.0,
        grid_height_px: saved.grid.1,
    }
}

/// `POST /api/v1/compositions`, body `{"recipe": {...}, "sources": {"red": id, "green": id, "blue":
/// id}}`: composes the full-size originals and stores the result as a derived version (product type
/// `enhanced`, an 8-bit RGB PNG) with its **three parents** recorded: the red source is the primary
/// one (`derivedFrom` of the version in the gallery), every parent is listed in `version.parents`,
/// and the version is listed among the enhancements of each source. `201` for a new version, `200`
/// when the same recipe on the same sources (and the same files) had been stored (nothing is written
/// twice). Errors as the preview, plus `409 image.composition_mismatch` with the code
/// `source_changed` when a file is not the one that was chosen any more, `429
/// image.too_many_versions` (at most 100 per red source) and `500 image.enhancement_failed`.
pub(crate) async fn save(
    State(context): State<ApiContext>,
    JsonBody(body): JsonBody<SaveRequest>,
) -> Result<Response, ApiFailure> {
    let recipe = recipe_of(&body.recipe)?;
    let output = post_output(body.post.as_ref())?;
    let sources = sources_of(&context, &body.sources).await?;
    let index = services(&context)?.index.clone();
    tables_of(&context, &index);
    let id = body.sources.red.clone();
    let (saved, version) = tokio::task::spawn_blocking(move || {
        let saved = index.compose_save_with(&sources, &recipe, &output)?;
        let version = version_body(
            &index,
            &sources.red,
            &saved.version.id,
            &saved.version.reference,
        );
        Ok::<_, CompositionError>((saved, version))
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| composition_failure(error, &id))?;
    if saved.version.created {
        swr_logging::image!(
            info,
            product = id,
            version = saved.version.id,
            digest = saved.version.digest,
            "an RGB composition was stored"
        );
    }
    Ok(json_response(
        if saved.version.created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &saved_body_of(&saved, version),
    ))
}

// ---- the library of recipes --------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecipesBody {
    items: Vec<SavedBody>,
    examples: Vec<Value>,
    max_recipes: usize,
}

/// `GET /api/v1/composition-recipes`: the saved recipes by identifier, and the built-in examples. No
/// parameter is accepted.
pub(crate) async fn recipes(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let library = library(&context)?;
    let items = tokio::task::spawn_blocking(move || library.list())
        .await
        .map_err(blocking_failed)?;
    Ok(json_response(
        StatusCode::OK,
        &RecipesBody {
            items: items.into_iter().map(saved_body).collect(),
            examples: examples()
                .iter()
                .map(swr_image_proc::compose::Example::to_json)
                .collect(),
            max_recipes: recipe_library::MAX_RECIPES,
        },
    ))
}

/// `GET /api/v1/composition-recipes/{id}`: a saved recipe, or a built-in example by its identifier
/// (`"example": true`). `404 image.recipe_not_found`.
pub(crate) async fn recipe(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    if let Some(example) = examples().into_iter().find(|e| e.id == id) {
        return Ok(json_response(StatusCode::OK, &example.to_json()));
    }
    let library = library(&context)?;
    let saved = tokio::task::spawn_blocking(move || library.get(&id))
        .await
        .map_err(blocking_failed)?
        .map_err(|error| match error {
            LibraryError::InvalidId | LibraryError::NotFound => recipe_not_found(),
            other => library_failure(other),
        })?;
    Ok(json_response(StatusCode::OK, &saved_body(saved)))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PutRequest {
    recipe: Value,
    /// Replace the recipe when one has this identifier (default: refuse).
    replace: Option<bool>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PutBody {
    created: bool,
    recipe: SavedBody,
}

/// `PUT /api/v1/composition-recipes/{id}`, body `{"recipe": {...}, "replace": false}`: checks the
/// recipe against the operations of the build and saves it under the identifier (1 to 48 lower case
/// letters, digits and single dashes). `201` for a new recipe, `200` when `replace` is true and it
/// replaced one; `409 image.recipe_exists` when the identifier is taken (or is the one of a built-in
/// example) and `replace` is not set; `400 image.invalid_recipe` names the member at fault;
/// `429 image.recipe_library_full`. The recipe is stored in canonical JSON, never as sent.
pub(crate) async fn put_recipe(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<PutRequest>,
) -> Result<Response, ApiFailure> {
    let library = library(&context)?;
    let replace = body.replace.unwrap_or(false);
    let log_id = id.clone();
    let (saved, created) =
        tokio::task::spawn_blocking(move || library.save(&id, &body.recipe, replace))
            .await
            .map_err(blocking_failed)?
            .map_err(library_failure)?;
    swr_logging::image!(
        info,
        recipe = log_id,
        created,
        "a composition recipe was saved"
    );
    Ok(json_response(
        if created {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        &PutBody {
            created,
            recipe: saved_body(saved),
        },
    ))
}

/// `DELETE /api/v1/composition-recipes/{id}`: removes a saved recipe (never a built-in example,
/// never an image: a stored version carries the recipe it was made with). `204`; `404
/// image.recipe_not_found`.
pub(crate) async fn delete_recipe(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let library = library(&context)?;
    let log_id = id.clone();
    tokio::task::spawn_blocking(move || library.delete(&id))
        .await
        .map_err(blocking_failed)?
        .map_err(|error| match error {
            LibraryError::InvalidId | LibraryError::NotFound => recipe_not_found(),
            other => library_failure(other),
        })?;
    swr_logging::image!(info, recipe = log_id, "a composition recipe was removed");
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

#[cfg(test)]
mod tests {
    use swr_image::EnhanceError;

    use super::*;

    /// (status, code, field, field code) of a failure.
    fn shape(failure: &ApiFailure) -> (u16, &'static str, Option<(String, &'static str)>) {
        (
            failure.status().as_u16(),
            failure.error().code(),
            failure
                .error()
                .fields()
                .first()
                .map(|f| (f.field.clone(), f.code)),
        )
    }

    #[test]
    fn every_failure_of_a_composition_has_a_status_a_stable_code_and_the_role_or_member() {
        let mismatch = |reason, role| {
            composition_failure(
                CompositionError::Mismatch(Mismatch {
                    reason,
                    role,
                    against: None,
                }),
                "x",
            )
        };
        assert_eq!(
            shape(&mismatch(MismatchReason::TimeApart, Role::Blue)),
            (
                409,
                "image.composition_mismatch",
                Some(("sources.blue".to_owned(), "time_apart"))
            )
        );
        assert_eq!(
            shape(&mismatch(MismatchReason::Derived, Role::Green)).2,
            Some(("sources.green".to_owned(), "source_derived"))
        );
        assert_eq!(
            shape(&composition_failure(
                CompositionError::Shape(Role::Red),
                "x"
            ))
            .2,
            Some(("sources.red".to_owned(), "shape_different"))
        );
        assert_eq!(
            shape(&composition_failure(
                CompositionError::Changed(Role::Green),
                "x"
            )),
            (
                409,
                "image.composition_mismatch",
                Some(("sources.green".to_owned(), "source_changed"))
            )
        );
        assert_eq!(
            shape(&composition_failure(
                CompositionError::Step {
                    field: "finish[0]".to_owned(),
                    message: "no".to_owned()
                },
                "x"
            )),
            (
                400,
                "image.invalid_recipe",
                Some(("finish[0]".to_owned(), "step"))
            )
        );
        // The queue is full: the same 429 and Retry-After as every enhancement.
        let busy = composition_failure(CompositionError::Enhance(EnhanceError::Busy), "x");
        assert_eq!(
            (shape(&busy).0, shape(&busy).1),
            (429, "image.enhancement_busy")
        );
        assert_eq!(busy.error().retry_after_seconds(), Some(2));
        let stopped = composition_failure(CompositionError::Enhance(EnhanceError::Stopped), "x");
        assert_eq!(shape(&stopped).1, "image.enhancement_unavailable");
        let many = composition_failure(
            CompositionError::Enhance(EnhanceError::TooManyVersions),
            "x",
        );
        assert_eq!(
            (shape(&many).0, shape(&many).1),
            (429, "image.too_many_versions")
        );
    }

    #[test]
    fn every_failure_of_the_library_has_a_status_and_a_stable_code() {
        let error = RecipeError {
            field: "roles.red.channel".to_owned(),
            code: "channel",
            message: "bad".to_owned(),
        };
        let cases = [
            (
                LibraryError::InvalidId,
                400,
                "image.invalid_recipe",
                Some("id"),
            ),
            (
                LibraryError::Invalid(error),
                400,
                "image.invalid_recipe",
                Some("roles.red.channel"),
            ),
            (
                LibraryError::TooLarge,
                400,
                "image.invalid_recipe",
                Some("$"),
            ),
            (LibraryError::Exists, 409, "image.recipe_exists", None),
            (LibraryError::Full, 429, "image.recipe_library_full", None),
            (LibraryError::NotFound, 404, "image.recipe_not_found", None),
            (
                LibraryError::Unavailable,
                503,
                "image.recipes_unavailable",
                None,
            ),
        ];
        for (error, status, code, field) in cases {
            let failure = library_failure(error.clone());
            let (got_status, got_code, got_field) = shape(&failure);
            assert_eq!((got_status, got_code), (status, code), "{error:?}");
            assert_eq!(got_field.map(|f| f.0).as_deref(), field, "{error:?}");
        }
        // Every code is one the image module lists.
        for code in [
            "image.invalid_recipe",
            "image.composition_mismatch",
            "image.recipe_not_found",
            "image.recipe_library_full",
            "image.recipe_exists",
            "image.recipes_unavailable",
        ] {
            assert!(swr_image::ERROR_CODES.contains(&code), "{code}");
        }
    }
}
