// SPDX-License-Identifier: GPL-3.0-or-later

//! The automatic enhanced products resources (task 249): the master switch, the rules with what each
//! did and whether it can run, saving, removing and resetting the rules, the preview of a rule on a
//! recent product, and the back-fill of a rule over a time range (count, start, progress, cancel).
//!
//! The rules are configuration (`images.enhancementRules`): every change goes through the validation
//! gate of the configuration, after the Image Manager has checked that the rule can run (the
//! operations of its chain and its built-in recipe exist): a rule that cannot is refused with `400
//! image.invalid_rule`, the field naming the member at fault. The runner reads the configuration at
//! each image, so a change applies to the next image that arrives. A back-fill never starts by itself.

use std::time::{Duration, SystemTime};

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use swr_config::{ConfigError, ConfigManager};
use swr_core::{ErrorClass, FieldError};
use swr_image::rules::{Attributes, Prepared, Rule, RuleError, Work};
use swr_image::{
    AutoProducts, BackfillRefused, BackfillStatus, ImageIndex, ProductStatus, RuleStatus,
};
use swr_storage::index::{IndexQuery, IndexedProduct, Media, ReceptionStatus, SortKey};

use crate::config::{current_document, manager};
use crate::enhance::{blocking_failed, enhance_failure, failure, picture_response};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::{database_failure, find, is_valid_id, parameters, services, time_of};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the state, the master switch and the rules.
pub const ENHANCED_PRODUCTS_PATH: &str = "/api/v1/images/enhanced-products";
/// Path of the master switch (`PUT {"enabled": bool}`).
pub const ENHANCED_PRODUCTS_ENABLED_PATH: &str = "/api/v1/images/enhanced-products/enabled";
/// Path of one rule (`PUT` saves, `DELETE` removes).
pub const ENHANCED_PRODUCTS_RULE_PATH: &str = "/api/v1/images/enhanced-products/rules/{id}";
/// Path of the reset of the rules to the defaults.
pub const ENHANCED_PRODUCTS_RESET_PATH: &str = "/api/v1/images/enhanced-products/reset";
/// Path of the action that adds the built-in rules the station does not have (task 398).
pub const ENHANCED_PRODUCTS_ADD_MISSING_PATH: &str = "/api/v1/images/enhanced-products/add-missing";
/// Path of the preview of a rule on a recent product.
pub const ENHANCED_PRODUCTS_PREVIEW_PATH: &str = "/api/v1/images/enhanced-products/preview";
/// Path of the back-fill of a rule (`GET` counts, `POST` starts).
pub const ENHANCED_PRODUCTS_BACKFILL_PATH: &str =
    "/api/v1/images/enhanced-products/rules/{id}/backfill";
/// Path of the running back-fill (`DELETE` cancels).
pub const ENHANCED_PRODUCTS_BACKFILL_CANCEL_PATH: &str =
    "/api/v1/images/enhanced-products/backfill";

/// Longest side of a preview when the request does not say.
const DEFAULT_PREVIEW_SIDE: u32 = 768;
/// How far back a preview looks for a product the rule selects.
const PREVIEW_LOOKBACK: Duration = Duration::from_hours(7 * 24);
/// The most recent originals a preview looks at.
const PREVIEW_CANDIDATES: u32 = 200;

// ---- failures ----------------------------------------------------------------------------------

fn invalid_rule(error: &RuleError) -> ApiFailure {
    ApiFailure::from(
        failure(
            "image.invalid_rule",
            ErrorClass::InvalidInput,
            "The rule cannot run.",
        )
        .with_field(FieldError {
            field: error.field.clone(),
            code: "image.invalid_rule",
            message: error.reason.clone(),
        }),
    )
}

fn rule_not_found() -> ApiFailure {
    ApiFailure::from(failure(
        "image.rule_not_found",
        ErrorClass::NotFound,
        "There is no rule with this identifier.",
    ))
}

fn backfill_failure(error: BackfillRefused) -> ApiFailure {
    match error {
        BackfillRefused::Running => ApiFailure::from(failure(
            "image.backfill_running",
            ErrorClass::Conflict,
            "A back-fill is already running. Cancel it or wait for its end.",
        )),
        BackfillRefused::UnknownRule => rule_not_found(),
        BackfillRefused::Invalid(error) => invalid_rule(&error),
        BackfillRefused::Range => ApiFailure::from(
            failure(
                "image.invalid_time",
                ErrorClass::InvalidInput,
                "The range is not valid.",
            )
            .with_field(FieldError {
                field: "to".to_owned(),
                code: "image.invalid_time",
                message: "to must be after from, at most 31 days later.".to_owned(),
            }),
        ),
        BackfillRefused::Database => database_failure(swr_storage::db::DbError::Failed),
        BackfillRefused::Stopped => ApiFailure::api(ApiError::NotImplemented),
    }
}

fn config_failure(error: ConfigError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

fn runner(context: &ApiContext) -> Result<&AutoProducts, ApiFailure> {
    context
        .enhanced_products()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

// ---- bodies ------------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CountersBody {
    waiting: u64,
    done: u64,
    skipped: u64,
    given_up: u64,
    failed: u64,
    dropped: u64,
}

impl From<ProductStatus> for CountersBody {
    fn from(s: ProductStatus) -> Self {
        Self {
            waiting: s.waiting,
            done: s.done,
            skipped: s.skipped,
            given_up: s.given_up,
            failed: s.failed,
            dropped: s.dropped,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleStatusBody {
    done: u64,
    skipped: u64,
    failed: u64,
    given_up: u64,
    replaced: u64,
    last_error: Option<String>,
    last_made: Option<String>,
}

impl From<RuleStatus> for RuleStatusBody {
    fn from(s: RuleStatus) -> Self {
        Self {
            done: s.done,
            skipped: s.skipped,
            failed: s.failed,
            given_up: s.given_up,
            replaced: s.replaced,
            last_error: s.last_error,
            last_made: s.last_made.map(format_time),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ProblemBody {
    field: String,
    reason: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RuleBody {
    id: String,
    #[serde(flatten)]
    rule: Value,
    /// Why the rule cannot run; `null` when it can.
    problem: Option<ProblemBody>,
    /// The channels a rule of several channels needs (empty for a chain rule).
    needs: Vec<String>,
    /// What it did since the start; `null` without the runner.
    status: Option<RuleStatusBody>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct BackfillBody {
    rule: String,
    from: String,
    to: String,
    total: u64,
    processed: u64,
    made: u64,
    skipped: u64,
    failed: u64,
    running: bool,
    cancelled: bool,
}

impl From<BackfillStatus> for BackfillBody {
    fn from(s: BackfillStatus) -> Self {
        Self {
            rule: s.rule,
            from: format_time(s.from),
            to: format_time(s.to),
            total: s.total,
            processed: s.processed,
            made: s.made,
            skipped: s.skipped,
            failed: s.failed,
            running: s.running,
            cancelled: s.cancelled,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RecipeBody {
    id: &'static str,
    title: &'static str,
    note: &'static str,
    requires: Vec<&'static str>,
    /// The credit of the tables or curves the recipe uses (task 380), when it uses any.
    credit: Option<&'static str>,
}

/// A built-in rule the station does not have (task 398).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MissingBody {
    id: String,
    name: String,
    /// Whether the built-in is on by default; a restored or added rule gets this.
    enabled: bool,
}

fn missing_of(saved: &[&str]) -> Vec<MissingBody> {
    swr_config::missing_default_rules(saved.iter().copied())
        .into_iter()
        .map(|(id, rule)| MissingBody {
            id,
            name: rule.name,
            enabled: rule.enabled,
        })
        .collect()
}

/// The saved built-ins that are unedited and have no animation, as the action of task 400 offers it.
fn upgradable_of(rules: &Map<String, Value>) -> Vec<MissingBody> {
    let built_in = swr_config::default_rules();
    swr_config::animation_upgradable_rules(rules)
        .into_iter()
        .filter_map(|id| {
            let rule = built_in.get(&id)?;
            Some(MissingBody {
                name: rule.name.clone(),
                enabled: rule.enabled,
                id,
            })
        })
        .collect()
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AddedBody {
    /// The rules the action added, in identifier order (empty when none was missing).
    added: Vec<MissingBody>,
    /// The unedited built-in rules the action gave the animation (task 400; empty unless asked).
    animated: Vec<MissingBody>,
    state: StateBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody {
    /// The master switch.
    enabled: bool,
    /// Whether the runner is there (the rules can be edited without it).
    running: bool,
    counters: Option<CountersBody>,
    backfill: Option<BackfillBody>,
    rules: Vec<RuleBody>,
    /// The built-in rules not saved on this station, by identifier (task 398; additive).
    missing_built_in: Vec<MissingBody>,
    /// The unedited built-in rules saved without the animation, which the action can give it (task 400;
    /// additive).
    animation_upgradable: Vec<MissingBody>,
    compositions: Vec<RecipeBody>,
    composites: Vec<RecipeBody>,
    /// Limits the screen shows.
    max_rules: usize,
    max_backfill_days: u64,
}

fn rule_body(id: &str, value: Value, runner: Option<&AutoProducts>) -> RuleBody {
    let prepared = Rule::from_value(id, &value).and_then(|rule| rule.prepare());
    let (problem, needs) = match &prepared {
        Ok(prepared) => (None, prepared.channels()),
        Err(error) => (
            Some(ProblemBody {
                field: error.field.clone(),
                reason: error.reason.clone(),
            }),
            Vec::new(),
        ),
    };
    RuleBody {
        id: id.to_owned(),
        rule: value,
        problem,
        needs,
        status: runner.map(|r| r.rule_status().remove(id).unwrap_or_default().into()),
    }
}

fn state_body(manager: &ConfigManager, runner: Option<&AutoProducts>) -> StateBody {
    let snapshot = manager.snapshot();
    let images = &snapshot.settings().images;
    StateBody {
        enabled: images.enhanced_products,
        running: runner.is_some(),
        counters: runner.map(|r| r.status().into()),
        backfill: runner.and_then(AutoProducts::backfill).map(Into::into),
        rules: images
            .enhancement_rules
            .iter()
            .map(|(id, rule)| rule_body(id, rule.to_value(), runner))
            .collect(),
        missing_built_in: missing_of(
            &images
                .enhancement_rules
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
        ),
        animation_upgradable: upgradable_of(
            &images
                .enhancement_rules
                .iter()
                .map(|(id, rule)| (id.clone(), rule.to_value()))
                .collect(),
        ),
        compositions: swr_image_proc::compose::examples()
            .into_iter()
            .map(|e| RecipeBody {
                id: e.id,
                title: e.title,
                note: e.note,
                requires: e.requires,
                credit: e.credit,
            })
            .collect(),
        composites: swr_image_proc::composite::examples()
            .into_iter()
            .map(|e| RecipeBody {
                id: e.id,
                title: e.title,
                note: e.note,
                requires: e.requires,
                credit: None,
            })
            .collect(),
        max_rules: swr_config::MAX_ENHANCEMENT_RULES,
        max_backfill_days: swr_image::auto_products::MAX_BACKFILL_RANGE.as_secs() / 86_400,
    }
}

// ---- configuration changes ---------------------------------------------------------------------

/// Applies a change of the `images` section through the validation gate of the configuration.
fn change_images(
    manager: &ConfigManager,
    change: impl FnOnce(&mut Map<String, Value>) -> Result<(), ApiFailure>,
) -> Result<(), ApiFailure> {
    let snapshot = manager.snapshot();
    let mut document = current_document(manager)?;
    let images = document
        .get_mut("images")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))?;
    change(images)?;
    manager
        .apply_document(snapshot.revision(), &document)
        .map(|_| ())
        .map_err(config_failure)
}

fn rules_of(images: &mut Map<String, Value>) -> Result<&mut Map<String, Value>, ApiFailure> {
    images
        .entry("enhancementRules")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))
}

// ---- handlers ----------------------------------------------------------------------------------

/// `GET /api/v1/images/enhanced-products`: the master switch, the counters, the back-fill, every rule
/// with what it did and whether it can run, and the built-in recipes a rule can name.
pub(crate) async fn state(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    Ok(json_response(
        StatusCode::OK,
        &state_body(manager, context.enhanced_products()),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EnabledRequest {
    enabled: bool,
}

/// `PUT /api/v1/images/enhanced-products/enabled`: the master switch ("colour images like
/// Goestools").
pub(crate) async fn set_enabled(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<EnabledRequest>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    change_images(manager, |images| {
        images.insert("enhancedProducts".to_owned(), Value::Bool(request.enabled));
        Ok(())
    })?;
    Ok(json_response(
        StatusCode::OK,
        &state_body(manager, context.enhanced_products()),
    ))
}

/// `PUT /api/v1/images/enhanced-products/rules/{id}`: saves a rule (new or changed). The Image
/// Manager checks first that it can run; the configuration then checks its shape.
pub(crate) async fn save_rule(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<Value>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    if !body.is_object() {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    let rule = Rule::from_value(&id, &body).map_err(|e| invalid_rule(&e))?;
    rule.prepare().map_err(|e| invalid_rule(&e))?;
    change_images(manager, |images| {
        let max = swr_config::MAX_ENHANCEMENT_RULES;
        let rules = rules_of(images)?;
        if !rules.contains_key(&id) && rules.len() >= max {
            return Err(ApiFailure::from(failure(
                "image.invalid_rule",
                ErrorClass::ResourceLimitExceeded,
                format!("There are already {max} rules."),
            )));
        }
        rules.insert(id.clone(), body);
        Ok(())
    })?;
    let saved = manager
        .snapshot()
        .settings()
        .images
        .enhancement_rules
        .get(&id)
        .map(swr_config::EnhancementRule::to_value)
        .ok_or_else(rule_not_found)?;
    Ok(json_response(
        StatusCode::OK,
        &rule_body(&id, saved, context.enhanced_products()),
    ))
}

/// `DELETE /api/v1/images/enhanced-products/rules/{id}`: removes the rule (never a product it made).
pub(crate) async fn remove_rule(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    change_images(manager, |images| {
        rules_of(images)?
            .remove(&id)
            .map(|_| ())
            .ok_or_else(rule_not_found)
    })?;
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}

/// `POST /api/v1/images/enhanced-products/reset`: the rules become the default set (the master
/// switch is left as it is; the products already made are kept).
pub(crate) async fn reset(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let defaults = serde_json::to_value(swr_config::default_rules())
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    change_images(manager, |images| {
        images.insert("enhancementRules".to_owned(), defaults);
        Ok(())
    })?;
    Ok(json_response(
        StatusCode::OK,
        &state_body(manager, context.enhanced_products()),
    ))
}

/// `POST /api/v1/images/enhanced-products/add-missing`: adds the built-in rules whose identifier the
/// station does not have (one that the owner deleted counts as missing), each with the built-in's own
/// settings (the animation included, task 400) and `enabled`. A saved rule is never changed or removed,
/// the master switch is left as it is and nothing is back-filled. With none missing nothing is written
/// (the revision stays).
///
/// With `?enableAnimation=true` the built-in animation is also given to the saved built-in rules that
/// are still unedited and have none (`animationUpgradable` in the state); a rule the owner edited in any
/// other way is left as it is. Both happen in one change of the configuration.
pub(crate) async fn add_missing(
    State(context): State<ApiContext>,
    RawQuery(query): RawQuery,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let enable_animation = query
        .as_deref()
        .is_some_and(|q| q.split('&').any(|pair| pair == "enableAnimation=true"));
    let mut added = Vec::new();
    let mut animated = Vec::new();
    change_images(manager, |images| {
        let max = swr_config::MAX_ENHANCEMENT_RULES;
        let rules = rules_of(images)?;
        let saved: Vec<String> = rules.keys().cloned().collect();
        let missing = swr_config::missing_default_rules(saved.iter().map(String::as_str));
        if rules.len() + missing.len() > max {
            return Err(ApiFailure::from(failure(
                "image.invalid_rule",
                ErrorClass::ResourceLimitExceeded,
                format!("The missing rules do not fit: at most {max} rules."),
            )));
        }
        if enable_animation {
            animated = upgradable_of(rules);
            for rule in &animated {
                let (frames, frame_ms) =
                    swr_config::built_in_animation_keys(&rule.id).ok_or_else(rule_not_found)?;
                if let Some(entry) = rules.get_mut(&rule.id).and_then(Value::as_object_mut) {
                    entry.insert("animationFrames".to_owned(), Value::from(frames));
                    entry.insert("animationFrameMs".to_owned(), Value::from(frame_ms));
                }
            }
        }
        for (id, rule) in missing {
            added.push(MissingBody {
                id: id.clone(),
                name: rule.name.clone(),
                enabled: rule.enabled,
            });
            rules.insert(id, rule.to_value());
        }
        Ok(())
    })?;
    Ok(json_response(
        StatusCode::OK,
        &AddedBody {
            added,
            animated,
            state: state_body(manager, context.enhanced_products()),
        },
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    /// The rule as it would be saved (it need not be saved).
    rule: Value,
    /// The product to preview on; without it, the most recent one the rule selects.
    product_id: Option<String>,
    max_side: Option<u32>,
}

/// The most recent complete original of the last seven days the rule selects (for a rule of several
/// channels, one of its first channel).
fn recent_product(
    index: &ImageIndex,
    prepared: &Prepared,
    candidates: Vec<IndexedProduct>,
) -> Option<IndexedProduct> {
    let channels = prepared.channels();
    candidates.into_iter().find(|product| {
        if product.parent_id.is_some() || product.entry.status != ReceptionStatus::Complete {
            return false;
        }
        if let Some(first) = channels.first()
            && !product
                .entry
                .channel
                .as_deref()
                .is_some_and(|c| swr_image_proc::compose::same_channel(first, c))
        {
            return false;
        }
        let code = if prepared.rule.products.is_empty() {
            None
        } else {
            index.product_code(product)
        };
        let entry = &product.entry;
        prepared.rule.selects(
            &Attributes {
                satellite: entry.satellite.as_deref(),
                region: entry.region.as_deref(),
                channel: entry.channel.as_deref(),
                product: code.as_deref(),
            },
            &channels,
        )
    })
}

/// `POST /api/v1/images/enhanced-products/preview`: the picture of what `rule` makes, on the product
/// named or on the most recent one it selects (`x-product-id` says which). A chain rule is previewed
/// with its overlay and legend; a rule of several channels shows its composition (the finish is drawn
/// on the stored product). Nothing is stored.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<PreviewRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let rule = Rule::from_value("preview", &request.rule).map_err(|e| invalid_rule(&e))?;
    let prepared = rule.prepare().map_err(|e| invalid_rule(&e))?;
    let side = request.max_side.unwrap_or(DEFAULT_PREVIEW_SIDE);
    let product = if let Some(id) = &request.product_id {
        if !is_valid_id(id) {
            return Err(ApiFailure::from(failure(
                "image.invalid_identifier",
                ErrorClass::InvalidInput,
                "A product identifier is 32 hexadecimal characters.",
            )));
        }
        find(&context, id).await?
    } else {
        let query = IndexQuery {
            media: Some(Media::Image),
            from: SystemTime::now().checked_sub(PREVIEW_LOOKBACK),
            sort: SortKey::Time,
            descending: true,
            limit: PREVIEW_CANDIDATES,
            ..IndexQuery::default()
        };
        let page = swr_storage::index::list(&services.database, &query)
            .await
            .map_err(database_failure)?;
        let index = services.index.clone();
        let chosen = prepared.clone();
        tokio::task::spawn_blocking(move || recent_product(&index, &chosen, page.items))
            .await
            .map_err(blocking_failed)?
            .ok_or_else(|| {
                ApiFailure::from(failure(
                    "image.product_not_found",
                    ErrorClass::NotFound,
                    "No product of the last seven days is selected by this rule.",
                ))
            })?
    };
    let index = services.index.clone();
    let product_id = product.entry.id.clone();
    let id = product_id.clone();
    let picture = tokio::task::spawn_blocking(move || match &prepared.work {
        Work::Chain(chain) => index
            .enhance_preview(&product, chain, side)
            .map_err(|error| enhance_failure(error, &id)),
        Work::Composition(recipe) => composition_preview(&index, &prepared, recipe, &product, side),
        Work::Composite(recipe) => {
            let resolved = index
                .resolve_composite(recipe, &product)
                .map_err(database_failure)?;
            let mut parts = Vec::new();
            for item in resolved {
                match item.resolution {
                    swr_image::enhance::compose::Resolution::Found { product, .. } => {
                        parts.push((item.slot, product));
                    }
                    _ => return Err(missing_channel(&item.slot.channel)),
                }
            }
            let sources = swr_image::enhance::composite::CompositeSources::new(parts);
            index
                .composite_preview(&sources, recipe, side)
                .map_err(|_| missing_channel("?"))
        }
    })
    .await
    .map_err(blocking_failed)??;
    let mut response = picture_response(picture, "enhanced-product");
    if let Ok(value) = axum::http::HeaderValue::from_str(&product_id) {
        response
            .headers_mut()
            .insert(axum::http::HeaderName::from_static("x-product-id"), value);
    }
    Ok(response)
}

/// The composition of a rule on the scan of `product`; when a channel of the scan is missing and the rule accepts
/// the neighbouring scan (task 446), with the closest one, as the runner does after the wait.
fn composition_preview(
    index: &ImageIndex,
    prepared: &Prepared,
    recipe: &swr_image_proc::compose::Recipe,
    product: &IndexedProduct,
    side: u32,
) -> Result<swr_image::EnhancedPreview, ApiFailure> {
    use swr_image::enhance::compose::{Resolution, Sources};

    let resolved = index
        .resolve_recipe(recipe, product)
        .map_err(database_failure)?;
    let mut found: Vec<IndexedProduct> = Vec::new();
    let mut missing = None;
    for item in resolved {
        match item.resolution {
            Resolution::Found { product, .. } => found.push(product),
            _ => missing = missing.or(Some(item.channel)),
        }
    }
    let mut output = swr_image::Output::default();
    let sources = match (
        <[IndexedProduct; 3]>::try_from(found),
        prepared.rule.neighbour,
    ) {
        (Ok([red, green, blue]), _) => Sources { red, green, blue },
        (Err(_), Some(tolerance)) => {
            output.neighbour = Some(tolerance);
            index
                .resolve_neighbours(recipe, product, tolerance)
                .map_err(database_failure)?
                .ok_or_else(|| missing_channel(missing.as_deref().unwrap_or("?")))?
        }
        (Err(_), None) => return Err(missing_channel(missing.as_deref().unwrap_or("?"))),
    };
    index
        .compose_preview_with(&sources, recipe, side, &output)
        .map_err(|_| missing_channel("?"))
}

fn missing_channel(channel: &str) -> ApiFailure {
    ApiFailure::from(
        failure(
            "image.composition_mismatch",
            ErrorClass::Conflict,
            "The scan of the product cannot be combined by this rule.",
        )
        .with_field(FieldError {
            field: "rule.recipe".to_owned(),
            code: "image.composition_mismatch",
            message: format!("Channel {channel} of the scan is missing or cannot be used."),
        }),
    )
}

fn range_of(raw: Option<&str>) -> Result<(SystemTime, SystemTime), ApiFailure> {
    let mut from = None;
    let mut to = None;
    for (name, value) in parameters(raw)? {
        match name.as_str() {
            "from" => from = time_of(&value),
            "to" => to = time_of(&value),
            _ => {
                return Err(ApiFailure::from(failure(
                    "image.unknown_parameter",
                    ErrorClass::InvalidInput,
                    "A parameter of the query is not known.",
                )));
            }
        }
    }
    match (from, to) {
        (Some(from), Some(to)) => Ok((from, to)),
        _ => Err(backfill_failure(BackfillRefused::Range)),
    }
}

/// `GET /api/v1/images/enhanced-products/rules/{id}/backfill?from&to`: how many originals of the
/// range the rule would work on (each scan once for a rule of several channels).
pub(crate) async fn backfill_count(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let runner = runner(&context)?.clone();
    let (from, to) = range_of(raw.as_deref())?;
    let counted = tokio::task::spawn_blocking(move || runner.backfill_count(&id, from, to))
        .await
        .map_err(blocking_failed)?
        .map_err(backfill_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &json!({"count": counted.count, "truncated": counted.truncated,
            "from": format_time(from), "to": format_time(to)}),
    ))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BackfillRequest {
    from: String,
    to: String,
}

/// `POST /api/v1/images/enhanced-products/rules/{id}/backfill`: starts the back-fill of the rule over
/// `[from, to]` (`202` with its state; the state resource shows its progress).
pub(crate) async fn start_backfill(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<BackfillRequest>,
) -> Result<Response, ApiFailure> {
    let runner = runner(&context)?.clone();
    let (Some(from), Some(to)) = (time_of(&request.from), time_of(&request.to)) else {
        return Err(backfill_failure(BackfillRefused::Range));
    };
    let started = tokio::task::spawn_blocking(move || runner.start_backfill(&id, from, to))
        .await
        .map_err(blocking_failed)?
        .map_err(backfill_failure)?;
    Ok(json_response(
        StatusCode::ACCEPTED,
        &BackfillBody::from(started),
    ))
}

/// `DELETE /api/v1/images/enhanced-products/backfill`: asks the running back-fill to stop after the
/// product it is working on (`204`); `404` when none runs.
pub(crate) async fn cancel_backfill(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let runner = runner(&context)?;
    if !runner.cancel_backfill() {
        return Err(ApiFailure::from(failure(
            "image.backfill_not_running",
            ErrorClass::NotFound,
            "No back-fill is running.",
        )));
    }
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}
