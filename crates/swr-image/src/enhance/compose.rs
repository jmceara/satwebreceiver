// SPDX-License-Identifier: GPL-3.0-or-later

//! RGB composition (task 104): the Image Manager's side of `swr_image_proc::compose`. Three
//! grayscale originals of **one scan** (one per role: red, green, blue) are merged by a recipe into
//! one 8-bit colour image, previewed or stored as a **derived version** linked to all of its parents.
//!
//! * **Matching.** The facts of each source come from the index ([`facts_of`]: satellite, region,
//!   channel, scan time, complete, derived) and the rules of the engine decide whether they belong
//!   together ([`match_recipe`]). A refusal is returned with the role and the reason, never hidden.
//!   [`ImageIndex::scan_siblings`] lists the originals of the scan of a product and
//!   [`ImageIndex::resolve_recipe`] finds the file of each role of a recipe.
//! * **Preview.** The same bounded low-priority worker as every enhancement job. Each source is
//!   decoded once and reduced to the preview side **before** its pre-chain, so the chain runs on a
//!   small image; the reduced sources of the last preview are kept for [`KEEP`] (three images of at
//!   most 2 048 pixels), so changing a step costs one composition of small images and not three
//!   decodings. The scale of the counts (task 244) travels with each source, for the `stretch` operation.
//! * **Save.** The full-size composition ([`compose_with`]: one source decoded at a time, its 16-bit
//!   cells dropped as soon as the role is converted to 8 bits) is written through
//!   [`swr_storage::derived`] like any derived version: name = stem of the **red** file +
//!   `_rgb-` + a digest of the canonical recipe **and** of the ids and checksums of the three
//!   sources, so the same recipe on the same sources is the same version and is not stored twice.
//!   Before a source is used its bytes are hashed and compared with the checksum the caller matched:
//!   a file that changed since is refused ([`CompositionError::Changed`]).
//! * **Parents.** `stored_files.parent_id` holds one parent: the **red** source is the primary one
//!   (so the retention removes the version with its red source, and the limit of derived versions
//!   counts it there). All the parents are recorded in the metadata of the version
//!   (`enhance.parent.<role>`, `enhance.parent_checksum.<role>`), so every source lists the version
//!   among its enhancements and the version describes its parents with their roles
//!   ([`ImageIndex::describe_composition`], [`parents_of`]). Deleting a source other than the red
//!   one leaves the version (a file of its own) and its record intact: the parent is then reported
//!   as no longer available.

use std::fmt::Write as _;
use std::sync::atomic::Ordering;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use swr_image_proc::compose::{
    ComposeError, Mismatch, MismatchReason, ROLES, Recipe, RecipeError, Role,
    SCAN_TOLERANCE_SECONDS, SourceFacts, Stage, compose_with_tables, match_recipe, same_channel,
};
use swr_image_proc::false_colour;
use swr_image_proc::{Image, OperationError, Registry};

use crate::table2d::Library;
use swr_storage::Area;
use swr_storage::db::DbError;
use swr_storage::derived::{self, DerivedError, NewDerived};
use swr_storage::files::{self, checksum_of};
use swr_storage::index::{self, IndexedProduct, Media, ReceptionStatus};
use swr_storage::layout;
use swr_storage::metadata::{self, MetadataField};

use super::{
    EnhanceError, EnhancedPreview, KEEP, KIND, MAKER, Output, PREVIEW_SIDES, PREVIEW_WAIT,
    SAVE_WAIT, SavedEnhancement, Working, image_of, index_version, load_file, lock, picture, png,
    read_bytes, scale_of,
};
use crate::manager::Shared;

/// What a derived version made by a composition says it is (`derivation` in the API).
pub const COMPOSITION: &str = "composition";
/// What a derived version made by an operation chain says it is.
pub const CHAIN: &str = "chain";
/// The metadata fields that name a parent of a composition, one per role (without the role's
/// source being the primary parent): the names [`swr_storage::files::derived_named_in_metadata`]
/// looks for to list a composition among the enhancements of each of its sources.
pub const PARENT_FIELDS: [&str; 3] = [
    "enhance.parent.red",
    "enhance.parent.green",
    "enhance.parent.blue",
];
/// Most reduced sources kept between two previews.
const KEPT_SOURCES: usize = 5;
/// Most originals looked at around a scan: far more than the channels there are.
const MAX_CANDIDATES: u32 = 200;

// ---- sources and their facts -------------------------------------------------------------------

/// The three source products of a composition, one per role.
#[derive(Clone, Debug)]
pub struct Sources {
    /// The source of the red role (the primary parent of the version).
    pub red: IndexedProduct,
    /// The source of the green role.
    pub green: IndexedProduct,
    /// The source of the blue role.
    pub blue: IndexedProduct,
}

impl Sources {
    /// The product of `role`.
    #[must_use]
    pub fn get(&self, role: Role) -> &IndexedProduct {
        match role {
            Role::Red => &self.red,
            Role::Green => &self.green,
            Role::Blue => &self.blue,
        }
    }

    fn facts(&self) -> Vec<(Role, SourceFacts)> {
        ROLES
            .into_iter()
            .map(|role| (role, facts_of(self.get(role))))
            .collect()
    }
}

pub(super) fn unix_ms(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_millis()).unwrap_or(i64::MAX),
    }
}

/// What the index knows about `product`, for the rules of the engine: the satellite, region and
/// channel it was received with, the scan time, whether it is complete, and whether it is a derived
/// version (it has a parent, or its product type is the one of an enhancement).
#[must_use]
pub fn facts_of(product: &IndexedProduct) -> SourceFacts {
    let entry = &product.entry;
    SourceFacts {
        satellite: entry.satellite.clone(),
        region: entry.region.clone(),
        channel: entry.channel.clone(),
        time_unix_ms: unix_ms(entry.product_time),
        complete: entry.status == ReceptionStatus::Complete,
        derived: product.parent_id.is_some() || entry.product_type == KIND,
    }
}

// ---- errors ------------------------------------------------------------------------------------

/// Why a composition was not previewed or stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CompositionError {
    /// The sources do not belong to the same observation, or are not usable: the rule that failed
    /// and the role it is about.
    Mismatch(Mismatch),
    /// The proportions of the source of this role are not those of the largest source: they are not
    /// the same area.
    Shape(Role),
    /// The file of the source of this role is not the one that was matched (its checksum changed).
    Changed(Role),
    /// A step of a chain of the recipe could not be applied to the image: where (a path in the
    /// recipe, `roles.red.chain[1]`, `finish[0]`) and why.
    Step {
        /// The path of the step in the recipe.
        field: String,
        /// The reason.
        message: String,
    },
    /// Anything else: the queue is full, the worker timed out, an original cannot be read, the
    /// version cannot be stored.
    Enhance(EnhanceError),
}

impl From<EnhanceError> for CompositionError {
    fn from(error: EnhanceError) -> Self {
        Self::Enhance(error)
    }
}

fn step_failure(stage: Stage, step: usize, error: OperationError) -> CompositionError {
    let field = match stage {
        Stage::Role(role) => format!("roles.{role}.chain[{step}]"),
        Stage::Finish => format!("finish[{step}]"),
    };
    let message = match error {
        OperationError::InvalidCombination(message) | OperationError::InvalidTable(message) => {
            message.to_owned()
        }
        OperationError::EmptyResult => "The step leaves no image.".to_owned(),
        OperationError::Cancelled => "The step was cancelled.".to_owned(),
        OperationError::ColourInput
        | OperationError::NoCalibration
        | OperationError::NoGeoreference
        | OperationError::UnitMismatch => "The step cannot be applied to this image.".to_owned(),
    };
    CompositionError::Step { field, message }
}

fn from_compose(error: ComposeError) -> CompositionError {
    match error {
        ComposeError::Shape { role } => CompositionError::Shape(role),
        ComposeError::Operation { stage, step, error } => step_failure(stage, step, error),
        ComposeError::Cancelled => EnhanceError::Stopped.into(),
        ComposeError::NotGray { .. } => EnhanceError::Unavailable(
            "a source is not a grayscale image: a composition starts from grayscale images",
        )
        .into(),
        ComposeError::Missing { .. } | ComposeError::Source { .. } => {
            EnhanceError::Unavailable("a source image cannot be read").into()
        }
        ComposeError::Image(_) => {
            EnhanceError::NotStored("the composition could not be made as an image").into()
        }
        ComposeError::UnknownTable => CompositionError::Step {
            field: "merge.table".to_owned(),
            message: "The table or the curve of the recipe does not exist.".to_owned(),
        },
    }
}

/// Runs the engine, asking `load` for each source. An error of `load` is returned as it is.
pub(super) fn run(
    shared: &Shared,
    recipe: &Recipe,
    cancelled: &dyn Fn() -> bool,
    load: &mut dyn FnMut(Role) -> Result<Image, CompositionError>,
) -> Result<Image, CompositionError> {
    let mut failure: Option<CompositionError> = None;
    let library = lock(&shared.enhancer.tables).clone().map(Library::new);
    let made = compose_with_tables(
        recipe,
        &mut |role| {
            load(role).map_err(|error| {
                failure = Some(error);
                ComposeError::Source { role }
            })
        },
        // The built-in tables first, then the imported ones.
        &|id| {
            false_colour::entry(id)
                .and_then(|e| e.table().ok())
                .or_else(|| library.as_ref().and_then(|l| l.table(id)))
        },
        &|id| {
            false_colour::curve(id)
                .map(|(c, _)| c)
                .or_else(|| library.as_ref().and_then(|l| l.curve(id)))
        },
        cancelled,
    );
    made.map_err(|error| failure.take().unwrap_or_else(|| from_compose(error)))
}

/// Checks that the sources are images and match the recipe.
fn check(sources: &Sources, recipe: &Recipe) -> Result<(), CompositionError> {
    if ROLES
        .into_iter()
        .any(|role| sources.get(role).entry.media != Media::Image)
    {
        return Err(EnhanceError::NotAnImage.into());
    }
    match_recipe(recipe, &sources.facts()).map_err(CompositionError::Mismatch)
}

// ---- the reduced sources of the last preview ---------------------------------------------------

struct Reduced {
    id: String,
    checksum: String,
    side: u32,
    image: Image,
    full: (u32, u32),
    last: Instant,
}

/// The reduced sources of the last composition preview, kept for [`KEEP`].
#[derive(Default)]
pub(crate) struct Planes {
    kept: Vec<Reduced>,
}

impl Planes {
    pub(crate) fn release_idle(&mut self, now: Instant) {
        self.kept.retain(|r| now.duration_since(r.last) < KEEP);
    }

    pub(crate) fn clear(&mut self) {
        self.kept.clear();
    }

    /// The original of `product` reduced to `side` and its full size, from memory or read and
    /// decoded now (the full image is dropped as soon as it is reduced).
    pub(super) fn reduced(
        &mut self,
        shared: &Shared,
        product: &IndexedProduct,
        side: u32,
    ) -> Result<(Image, (u32, u32)), EnhanceError> {
        let now = Instant::now();
        if let Some(found) = self
            .kept
            .iter_mut()
            .find(|r| r.id == product.entry.id && r.checksum == product.checksum && r.side == side)
        {
            found.last = now;
            return Ok((found.image.clone(), found.full));
        }
        let path = (shared.directories)(product.area).join(&product.path);
        let (image, full) = {
            let original = load_file(&path, false)?;
            let bits = original.bits();
            let original = original.with_scale(scale_of(shared, product, bits));
            (
                original.reduced(side),
                (original.width(), original.height()),
            )
        };
        if self.kept.len() >= KEPT_SOURCES
            && let Some(oldest) = (0..self.kept.len()).min_by_key(|&n| self.kept[n].last)
        {
            self.kept.remove(oldest);
        }
        self.kept.push(Reduced {
            id: product.entry.id.clone(),
            checksum: product.checksum.clone(),
            side,
            image: image.clone(),
            full,
            last: now,
        });
        Ok((image, full))
    }
}

/// The size of the grid the sources are brought to: the one with the most pixels, red before green
/// before blue on a tie (the rule of the engine).
fn grid_of(sizes: &[Option<(u32, u32)>; 3]) -> Option<(u32, u32)> {
    let mut best: Option<(u32, u32)> = None;
    for size in sizes.iter().flatten() {
        let pixels = u64::from(size.0) * u64::from(size.1);
        if best.is_none_or(|b| pixels > u64::from(b.0) * u64::from(b.1)) {
            best = Some(*size);
        }
    }
    best
}

fn preview(
    shared: &Shared,
    working: &mut Working,
    sources: &Sources,
    recipe: &Recipe,
    side: u32,
    output: &Output,
) -> Result<EnhancedPreview, CompositionError> {
    // The reduced original of a single-image preview is not needed here.
    working.source = None;
    let planes = &mut working.composed;
    let mut full: [Option<(u32, u32)>; 3] = [None; 3];
    let mut reduced = false;
    let cancelled = || shared.enhancer.stopped.load(Ordering::Acquire);
    let image = run(shared, recipe, &cancelled, &mut |role| {
        let (plane, whole) = planes.reduced(shared, sources.get(role), side)?;
        reduced |= (plane.width(), plane.height()) != whole;
        full[role.index()] = Some(whole);
        Ok(plane)
    })?;
    let grid = grid_of(&full).unwrap_or((image.width(), image.height()));
    let image = output.finish_within(
        shared,
        image,
        &[&sources.red, &sources.green, &sources.blue],
        grid,
    )?;
    Ok(picture(&image, grid, reduced)?)
}

// ---- saving ------------------------------------------------------------------------------------

/// A parent of a stored composition.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    /// The role the parent plays.
    pub role: Role,
    /// The identifier of the parent product.
    pub id: String,
    /// The checksum of the parent file the version was made from, when recorded.
    pub checksum: Option<String>,
    /// The channel of the parent, as the recipe asked for it, when recorded.
    pub channel: Option<String>,
    /// Whether the parent is still in the index (a source can be removed by the retention).
    pub available: bool,
}

/// A composition that was stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedComposition {
    /// The version, as a saved enhancement is described: `bits` is 8 and `channels` 3; `digest` is
    /// the one in the file name (recipe and sources).
    pub version: SavedEnhancement,
    /// The parents, red first.
    pub parents: Vec<Parent>,
    /// The short digest of the canonical recipe alone.
    pub recipe_digest: String,
    /// The size of the grid the sources were brought to, before the finish chain.
    pub grid: (u32, u32),
}

pub(super) fn short(text: &str) -> String {
    checksum_of(text.as_bytes())[..8].to_owned()
}

/// The short digest of the canonical text of `recipe`: what the recipe does to the pixels.
#[must_use]
pub fn recipe_digest(recipe: &Recipe) -> String {
    short(&recipe.canonical())
}

/// The digest in the name of the file: the recipe and the three sources (identifier and checksum of
/// each), so the same recipe on the same files is the same version and any other combination is
/// another one.
fn version_digest(recipe: &Recipe, sources: &Sources) -> String {
    let mut text = recipe.canonical();
    for role in ROLES {
        let product = sources.get(role);
        let _ = write!(text, "|{role}={}@{}", product.entry.id, product.checksum);
    }
    short(&text)
}

/// The name of the file of a composition whose red source is at `path`.
fn composition_name(path: &str, digest: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}_rgb-{digest}.png")
}

pub(super) fn stored_failure(error: &DerivedError) -> EnhanceError {
    match error {
        DerivedError::TooMany => EnhanceError::TooManyVersions,
        DerivedError::Database(_) => EnhanceError::NotStored("the database does not answer"),
        DerivedError::Io(_) => EnhanceError::NotStored("the file could not be written"),
        DerivedError::NameTaken => EnhanceError::NotStored("no free name for the file"),
    }
}

fn parents_of_sources(sources: &Sources, recipe: &Recipe) -> Vec<Parent> {
    ROLES
        .into_iter()
        .map(|role| {
            let product = sources.get(role);
            Parent {
                role,
                id: product.entry.id.clone(),
                checksum: Some(product.checksum.clone()),
                channel: Some(recipe.channel(role).to_owned()),
                available: true,
            }
        })
        .collect()
}

#[allow(clippy::too_many_lines)]
fn save(
    shared: &Shared,
    working: &mut Working,
    sources: &Sources,
    recipe: &Recipe,
    output: &Output,
) -> Result<SavedComposition, CompositionError> {
    // The reduced originals of a preview are not the originals: free their memory first.
    working.source = None;
    working.composed.clear();

    let find = |product: &IndexedProduct| {
        files::find_blocking(&shared.database, product.area, &product.path)
            .map_err(|_| EnhanceError::NotStored("the database does not answer"))?
            .ok_or(EnhanceError::Unavailable(
                "an original has no stored reference",
            ))
    };
    let primary = find(&sources.red)?;
    for role in [Role::Green, Role::Blue] {
        find(sources.get(role))?;
    }

    let mut sizes: [Option<(u32, u32)>; 3] = [None; 3];
    let cancelled = || shared.enhancer.stopped.load(Ordering::Acquire);
    let result = run(shared, recipe, &cancelled, &mut |role| {
        let product = sources.get(role);
        let path = (shared.directories)(product.area).join(&product.path);
        let bytes = read_bytes(&path)?;
        // The file that was matched is the file that is used.
        if checksum_of(&bytes) != product.checksum {
            return Err(CompositionError::Changed(role));
        }
        let image = image_of(bytes, false)?;
        let scale = scale_of(shared, product, image.bits());
        let image = image.with_scale(scale);
        sizes[role.index()] = Some((image.width(), image.height()));
        Ok(image)
    })?;
    let grid = grid_of(&sizes).unwrap_or((result.width(), result.height()));
    let result = output.finish(
        shared,
        result,
        &[&sources.red, &sources.green, &sources.blue],
    )?;

    let canonical = recipe.canonical();
    let recipe_digest = recipe_digest(recipe);
    let digest = output.digest(version_digest(recipe, sources));
    // What is written in the file is what the recipe does, so a renamed recipe is the same bytes.
    let bytes = png::encode_with(&result, png::RECIPE_KEYWORD, Some(&canonical));
    let name = composition_name(&sources.red.path, &digest);
    let now = SystemTime::now();
    let stored = derived::store_blocking(
        &shared.database,
        &(shared.directories)(Area::Derived),
        &NewDerived {
            parent_id: &sources.red.entry.id,
            parent: &primary,
            kind: KIND,
            maker: MAKER,
            name: &name,
            bytes: &bytes,
            now,
        },
    )
    .map_err(|error| stored_failure(&error))?;

    // A version found again keeps the record it was given the first time.
    let described = metadata::list_blocking(&shared.database, &stored.id)
        .is_ok_and(|fields| !fields.is_empty());
    if stored.created || !described {
        let mut fields = fields_of(sources, recipe, &result, &digest, &recipe_digest, grid, now);
        fields.extend(output.fields());
        derived::set_metadata_blocking(&shared.database, &stored.id, &fields)
            .map_err(|_| EnhanceError::NotStored("the metadata could not be stored"))?;
    }
    // The version is listed beside its red source, with a channel of its own: none (it is three).
    let mut listed = sources.red.clone();
    listed.entry.channel = None;
    // Without a rule or a channel the version is named after its recipe and the channels it mixes (task 270).
    listed.entry.title = crate::extract::composite_title(recipe.name(), recipe.channels());
    let rule = output.rule.as_ref().map(|rule| rule.id.as_str());
    index_version(shared, &listed, &stored.id, &result, &primary, rule, now)?;

    let parents = parents_of_sources(sources, recipe);
    let roles: Vec<(String, String)> = ROLES
        .into_iter()
        .map(|role| (role.id().to_owned(), sources.get(role).entry.id.clone()))
        .collect();
    let recorded = output.recorded(recipe.to_json());
    crate::processing::record_recipe(shared, COMPOSITION, &recorded, &roles, &stored.id, now)?;
    if stored.created {
        record_history(shared, sources, &stored.id, &digest, &recipe_digest, now);
    }
    Ok(SavedComposition {
        version: SavedEnhancement {
            id: stored.id,
            created: stored.created,
            reference: stored.reference,
            width: result.width(),
            height: result.height(),
            bits: result.bits(),
            channels: result.channels(),
            digest,
        },
        parents,
        recipe_digest,
        grid,
    })
}

/// A `derived_created` entry in the history of every parent (once for a file that feeds two roles,
/// naming the roles) and one in the history of the version.
fn record_history(
    shared: &Shared,
    sources: &Sources,
    id: &str,
    digest: &str,
    recipe_digest: &str,
    now: SystemTime,
) {
    let mut distinct: Vec<(&str, Vec<&str>)> = Vec::new();
    for role in ROLES {
        let parent = sources.get(role).entry.id.as_str();
        match distinct.iter_mut().find(|(known, _)| *known == parent) {
            Some((_, roles)) => roles.push(role.id()),
            None => distinct.push((parent, vec![role.id()])),
        }
    }
    for (parent, roles) in &distinct {
        let detail = json!({
            "version": id,
            "kind": COMPOSITION,
            "digest": digest,
            "roles": roles,
            "recipe": recipe_digest,
        });
        let _ = shared
            .history
            .append(parent, now, "derived_created", &detail);
    }
    let parents: Vec<Value> = ROLES
        .into_iter()
        .map(|role| json!({"role": role.id(), "id": sources.get(role).entry.id}))
        .collect();
    let own = json!({
        "kind": COMPOSITION,
        "parents": parents,
        "digest": digest,
        "recipe": recipe_digest,
    });
    let _ = shared.history.append(id, now, "derived_created", &own);
}

/// The metadata fields of a composition: how it was made. The fields that every derived version has
/// (`engine`, `created`, `width`, `height`, `bit_depth`, `channels`, `chain_digest`) are the same,
/// so the readers of a chain version read it too; there is no `step.N` (no chain), and the recipe is
/// written one step per field like a chain (a value is limited to 1 024 characters).
fn fields_of(
    sources: &Sources,
    recipe: &Recipe,
    result: &Image,
    digest: &str,
    recipe_digest: &str,
    grid: (u32, u32),
    now: SystemTime,
) -> Vec<MetadataField> {
    let mut fields = Vec::new();
    let mut add = |name: String, value: String| {
        fields.push(MetadataField {
            name: format!("enhance.{name}"),
            value,
            flags: 0,
        });
    };
    add("engine".to_owned(), "swr-image-proc".to_owned());
    add("kind".to_owned(), COMPOSITION.to_owned());
    // The primary parent: the red source.
    add("parent".to_owned(), sources.red.entry.id.clone());
    add("parent_checksum".to_owned(), sources.red.checksum.clone());
    add(
        "parent_status".to_owned(),
        sources.red.entry.status.name().to_owned(),
    );
    for role in ROLES {
        let product = sources.get(role);
        add(format!("parent.{role}"), product.entry.id.clone());
        add(format!("parent_checksum.{role}"), product.checksum.clone());
        add(format!("channel.{role}"), recipe.channel(role).to_owned());
    }
    add("chain_digest".to_owned(), digest.to_owned());
    add("recipe_digest".to_owned(), recipe_digest.to_owned());
    add(
        "tolerance_seconds".to_owned(),
        SCAN_TOLERANCE_SECONDS.to_string(),
    );
    add("grid_width".to_owned(), grid.0.to_string());
    add("grid_height".to_owned(), grid.1.to_string());
    add("created".to_owned(), layout::utc_timestamp(now));
    add("width".to_owned(), result.width().to_string());
    add("height".to_owned(), result.height().to_string());
    add("bit_depth".to_owned(), result.bits().to_string());
    add("channels".to_owned(), result.channels().to_string());
    add("recipe.name".to_owned(), recipe.name().to_owned());
    if let Some(description) = recipe.description() {
        add("recipe.description".to_owned(), description.to_owned());
    }
    let mut chain = |which: &str, chain: &swr_image_proc::Chain| {
        add(
            format!("recipe.{which}.step_count"),
            chain.steps().len().to_string(),
        );
        for (n, step) in chain.steps().iter().enumerate() {
            add(
                format!("recipe.{which}.step.{}", n + 1),
                step.to_json().to_string(),
            );
        }
    };
    for role in ROLES {
        chain(role.id(), recipe.chain(role));
    }
    chain("finish", recipe.finish());
    fields
}

// ---- what a stored composition says about itself -----------------------------------------------

/// How a stored composition was made, from its metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositionInfo {
    /// The parents with their roles, red first. A parent that was not recorded is left out.
    pub parents: Vec<Parent>,
    /// The recipe, rebuilt from the metadata (`None` when it is missing or cannot be read again).
    pub recipe: Option<Value>,
    /// The digest of the canonical recipe.
    pub recipe_digest: Option<String>,
    /// The scan tolerance the sources were matched with, in seconds.
    pub tolerance_seconds: Option<i64>,
    /// The size of the grid the sources were brought to, before the finish chain.
    pub grid: Option<(u32, u32)>,
}

/// The parents a composition records in its `fields`, red first, as (role, identifier). Empty for a
/// version that is not a composition.
#[must_use]
pub fn parents_of(fields: &[MetadataField]) -> Vec<(Role, String)> {
    ROLES
        .into_iter()
        .zip(PARENT_FIELDS)
        .filter_map(|(role, name)| {
            fields
                .iter()
                .find(|f| f.name == name && f.flags == 0)
                .map(|f| (role, f.value.clone()))
        })
        .collect()
}

fn field<'a>(fields: &'a [MetadataField], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|f| f.name.strip_prefix("enhance.") == Some(name))
        .map(|f| f.value.as_str())
}

fn recipe_of(fields: &[MetadataField]) -> Option<Value> {
    let get = |name: &str| field(fields, name);
    let chain = |which: &str| -> Option<Vec<Value>> {
        let count: usize = get(&format!("recipe.{which}.step_count"))?.parse().ok()?;
        (1..=count)
            .map(|n| serde_json::from_str(get(&format!("recipe.{which}.step.{n}"))?).ok())
            .collect()
    };
    let mut roles = serde_json::Map::new();
    for role in ROLES {
        roles.insert(
            role.id().to_owned(),
            json!({"channel": get(&format!("channel.{role}"))?, "chain": chain(role.id())?}),
        );
    }
    let mut document = serde_json::Map::new();
    document.insert("schema".to_owned(), json!(swr_image_proc::compose::SCHEMA));
    document.insert("name".to_owned(), json!(get("recipe.name")?));
    if let Some(description) = get("recipe.description") {
        document.insert("description".to_owned(), json!(description));
    }
    document.insert("roles".to_owned(), Value::Object(roles));
    document.insert("finish".to_owned(), Value::Array(chain("finish")?));
    Recipe::from_json(&Value::Object(document), &Registry::standard())
        .ok()
        .map(|recipe| recipe.to_json())
}

/// Reads what the metadata `fields` of a version say about its composition; `None` when the version
/// was not made by one. `available` is false for every parent: the caller knows the index.
#[must_use]
pub fn info_from_fields(fields: &[MetadataField]) -> Option<CompositionInfo> {
    let get = |name: &str| field(fields, name);
    if get("kind") != Some(COMPOSITION) {
        return None;
    }
    let parents = parents_of(fields)
        .into_iter()
        .map(|(role, id)| Parent {
            role,
            id,
            checksum: get(&format!("parent_checksum.{role}")).map(str::to_owned),
            channel: get(&format!("channel.{role}")).map(str::to_owned),
            available: false,
        })
        .collect();
    let dimension = |name: &str| get(name).and_then(|v| v.parse::<u32>().ok());
    Some(CompositionInfo {
        parents,
        recipe: recipe_of(fields),
        recipe_digest: get("recipe_digest").map(str::to_owned),
        tolerance_seconds: get("tolerance_seconds").and_then(|v| v.parse().ok()),
        grid: dimension("grid_width").zip(dimension("grid_height")),
    })
}

// ---- the scan of a product ---------------------------------------------------------------------

/// An original image of the same scan as another product.
#[derive(Clone, Debug)]
pub struct Sibling {
    /// The product.
    pub product: IndexedProduct,
    /// Its scan time minus the scan time of the anchor, in milliseconds.
    pub offset_ms: i64,
    /// Whether it can be a source of a composition now (it is complete).
    pub usable: bool,
    /// Why it cannot, when it cannot.
    pub reason: Option<MismatchReason>,
    /// Whether it is the anchor itself.
    pub anchor: bool,
}

/// What a role of a recipe finds in the scan of an anchor. (A value of three at a time and short
/// lived: the size of the largest variant is of no consequence.)
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Resolution {
    /// The file to use and its scan time minus the anchor's, in milliseconds.
    Found {
        /// The product.
        product: IndexedProduct,
        /// Scan time difference with the anchor, in milliseconds.
        offset_ms: i64,
    },
    /// No original of the channel was received within the tolerance of the anchor.
    Missing,
    /// There is a file, or the files together, but they cannot be composed: the rule that failed.
    Refused(Mismatch),
}

/// The answer for one role of a recipe.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The role.
    pub role: Role,
    /// The channel the recipe asks for the role.
    pub channel: String,
    /// What was found.
    pub resolution: Resolution,
}

fn channel_number(channel: &str) -> u64 {
    channel.trim().parse().unwrap_or(u64::MAX)
}

/// Chooses, for each channel, one of `candidates` (the originals around the anchor): the usable
/// ones before the others, then the closest in time to the anchor, then the lowest identifier.
/// Ordered by channel (numbers first, in numeric order).
pub(super) fn pick_siblings(anchor: &IndexedProduct, candidates: Vec<IndexedProduct>) -> Vec<Sibling> {
    let anchor_ms = unix_ms(anchor.entry.product_time);
    let mut chosen: Vec<Sibling> = Vec::new();
    for product in candidates {
        let Some(channel) = product
            .entry
            .channel
            .clone()
            .filter(|c| !c.trim().is_empty())
        else {
            continue;
        };
        let usable = product.entry.status == ReceptionStatus::Complete;
        let sibling = Sibling {
            offset_ms: unix_ms(product.entry.product_time).saturating_sub(anchor_ms),
            usable,
            reason: (!usable).then_some(MismatchReason::Incomplete),
            anchor: product.entry.id == anchor.entry.id,
            product,
        };
        let key = |s: &Sibling| {
            (
                !s.usable,
                s.offset_ms.unsigned_abs(),
                s.product.entry.id.clone(),
            )
        };
        match chosen.iter_mut().find(|known| {
            known
                .product
                .entry
                .channel
                .as_deref()
                .is_some_and(|c| same_channel(c, &channel))
        }) {
            Some(known) => {
                if key(&sibling) < key(known) {
                    *known = sibling;
                }
            }
            None => chosen.push(sibling),
        }
    }
    chosen.sort_by_key(|s| {
        let channel = s.product.entry.channel.clone().unwrap_or_default();
        (channel_number(&channel), channel)
    });
    chosen
}

fn resolve(recipe: &Recipe, siblings: &[Sibling]) -> Vec<Resolved> {
    let mut resolved: Vec<Resolved> = ROLES
        .into_iter()
        .map(|role| {
            let channel = recipe.channel(role).to_owned();
            let found = siblings.iter().find(|s| {
                s.product
                    .entry
                    .channel
                    .as_deref()
                    .is_some_and(|c| same_channel(c, &channel))
            });
            let resolution = match found {
                None => Resolution::Missing,
                Some(sibling) if !sibling.usable => Resolution::Refused(Mismatch {
                    reason: MismatchReason::Incomplete,
                    role,
                    against: None,
                }),
                Some(sibling) => Resolution::Found {
                    product: sibling.product.clone(),
                    offset_ms: sibling.offset_ms,
                },
            };
            Resolved {
                role,
                channel,
                resolution,
            }
        })
        .collect();
    // Each file is within the tolerance of the anchor; the three together may not be (the earliest
    // and the latest can be twice the tolerance apart): the engine's rules have the last word.
    let found: Vec<(Role, SourceFacts)> = resolved
        .iter()
        .filter_map(|r| match &r.resolution {
            Resolution::Found { product, .. } => Some((r.role, facts_of(product))),
            _ => None,
        })
        .collect();
    if found.len() == ROLES.len()
        && let Err(mismatch) = match_recipe(recipe, &found)
        && let Some(item) = resolved.iter_mut().find(|r| r.role == mismatch.role)
    {
        item.resolution = Resolution::Refused(mismatch);
    }
    resolved
}

// ---- the operations of the index ---------------------------------------------------------------

impl crate::ImageIndex {
    /// Reads a recipe from JSON and checks it against the operations of the build.
    ///
    /// # Errors
    ///
    /// [`RecipeError`] naming the member at fault.
    pub fn composition_recipe(value: &Value) -> Result<Recipe, RecipeError> {
        Recipe::from_json(value, &Registry::standard())
    }

    /// The picture of the composition of `sources` by `recipe`, reduced to at most `max_side` pixels
    /// (a side between [`PREVIEW_SIDES`]): an 8-bit RGB PNG. Every source is decoded once and
    /// reduced **before** its pre-chain; a source half the size of the others is enlarged to the
    /// largest one (the geometry is the one of the stored version, scaled). Nothing is stored. The
    /// work goes through the same bounded low-priority queue as every enhancement
    /// ([`EnhanceError::Busy`] when it is full). Blocks until the worker has answered.
    ///
    /// # Errors
    ///
    /// [`CompositionError`]: the sources do not match (with the role and the reason), a step cannot
    /// be applied, the queue is full, a source cannot be read.
    pub fn compose_preview(
        &self,
        sources: &Sources,
        recipe: &Recipe,
        max_side: u32,
    ) -> Result<EnhancedPreview, CompositionError> {
        self.compose_preview_with(sources, recipe, max_side, &Output::default())
    }

    /// [`compose_preview`](Self::compose_preview) with the chain applied after the combination
    /// (task 273: the map overlay and the legend band the operator adds), as
    /// [`compose_save_with`](Self::compose_save_with) applies it to the stored version.
    ///
    /// # Errors
    ///
    /// [`CompositionError`].
    pub fn compose_preview_with(
        &self,
        sources: &Sources,
        recipe: &Recipe,
        max_side: u32,
        output: &Output,
    ) -> Result<EnhancedPreview, CompositionError> {
        let side = max_side.clamp(PREVIEW_SIDES.0, PREVIEW_SIDES.1);
        check(sources, recipe)?;
        let (sources, recipe, output) = (sources.clone(), recipe.clone(), output.clone());
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(PREVIEW_WAIT, move |shared, working| {
            Ok(preview(shared, working, &sources, &recipe, side, &output))
        });
        let flat = result
            .map_err(CompositionError::from)
            .and_then(|inner| inner);
        match &flat {
            Ok(_) => enhancer.previews.fetch_add(1, Ordering::Relaxed),
            Err(CompositionError::Enhance(EnhanceError::Busy | EnhanceError::Stopped)) => 0,
            Err(_) => enhancer.failed.fetch_add(1, Ordering::Relaxed),
        };
        flat
    }

    /// Says where the imported two-dimensional tables are kept (`<data>/image-tables-2d`), so a recipe
    /// that names one of them finds it. Cheap and idempotent: the API calls it before a composition.
    pub fn set_table_directory(&self, directory: std::path::PathBuf) {
        *lock(&self.shared.enhancer.tables) = Some(directory);
    }

    /// Composes `sources` by `recipe` at full resolution and stores the result as a derived version
    /// (kind `enhanced`, an 8-bit RGB PNG) linked to its three parents (see the module
    /// documentation). The same recipe on the same sources is the same version and is not stored
    /// twice. The sources are matched again here and their bytes are checked against the checksums
    /// that were matched. Blocks until the worker has finished.
    ///
    /// # Errors
    ///
    /// [`CompositionError`], as [`compose_preview`](Self::compose_preview), plus
    /// [`CompositionError::Changed`] and the errors of storing a version.
    pub fn compose_save(
        &self,
        sources: &Sources,
        recipe: &Recipe,
    ) -> Result<SavedComposition, CompositionError> {
        self.compose_save_with(sources, recipe, &Output::default())
    }

    /// [`compose_save`](Self::compose_save) finished and labelled by `output` (task 249: the map
    /// overlay and legend of a rule, and the rule).
    ///
    /// # Errors
    ///
    /// [`CompositionError`].
    pub fn compose_save_with(
        &self,
        sources: &Sources,
        recipe: &Recipe,
        output: &Output,
    ) -> Result<SavedComposition, CompositionError> {
        check(sources, recipe)?;
        let (sources, recipe, output) = (sources.clone(), recipe.clone(), output.clone());
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(SAVE_WAIT, move |shared, working| {
            Ok(save(shared, working, &sources, &recipe, &output))
        });
        let flat = result
            .map_err(CompositionError::from)
            .and_then(|inner| inner);
        match &flat {
            Ok(saved) => {
                if saved.version.created {
                    enhancer.saved.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(CompositionError::Enhance(EnhanceError::Busy | EnhanceError::Stopped)) => {}
            Err(_) => {
                enhancer.failed.fetch_add(1, Ordering::Relaxed);
            }
        }
        flat
    }

    /// The original images of the scan of `product`: the same satellite and region, a scan time
    /// within [`SCAN_TOLERANCE_SECONDS`] of the product's, **one per channel** (when there are
    /// several the usable ones first, then the closest in time), ordered by channel. A file that is
    /// not complete is listed with its reason, not as usable. A derived version is not an original and is not listed. A
    /// product with no satellite or region has no scan to look at: the list is empty. Reads the
    /// database: meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn scan_siblings(&self, product: &IndexedProduct) -> Result<Vec<Sibling>, DbError> {
        let entry = &product.entry;
        let (Some(satellite), Some(region)) = (
            entry.satellite.as_deref().filter(|s| !s.trim().is_empty()),
            entry.region.as_deref().filter(|s| !s.trim().is_empty()),
        ) else {
            return Ok(Vec::new());
        };
        let tolerance = std::time::Duration::from_secs(SCAN_TOLERANCE_SECONDS.unsigned_abs());
        let from = entry
            .product_time
            .checked_sub(tolerance)
            .unwrap_or(UNIX_EPOCH);
        let to = entry
            .product_time
            .checked_add(tolerance)
            .unwrap_or(entry.product_time);
        let candidates = index::originals_between_blocking(
            &self.shared.database,
            satellite,
            region,
            from,
            to,
            MAX_CANDIDATES,
        )?;
        Ok(pick_siblings(product, candidates))
    }

    /// For each role of `recipe`, the file of the scan of `anchor` to use: the original of the channel
    /// the recipe asks for ([`scan_siblings`](Self::scan_siblings)), or why there is none: no file of
    /// the channel was received in the scan ([`Resolution::Missing`]), or it, or the files together,
    /// cannot be composed ([`Resolution::Refused`] with the rule that failed and its role, the same
    /// refusal the preview would give). Reads the database: meant for a thread that may block.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn resolve_recipe(
        &self,
        recipe: &Recipe,
        anchor: &IndexedProduct,
    ) -> Result<Vec<Resolved>, DbError> {
        let siblings = self.scan_siblings(anchor)?;
        Ok(resolve(recipe, &siblings))
    }

    /// What the metadata of the derived version `id` says about its composition, with whether each
    /// parent is still in the index; `None` when the version was not made by a composition. Reads
    /// the database: meant for a thread that may block.
    #[must_use]
    pub fn describe_composition(&self, id: &str) -> Option<CompositionInfo> {
        let fields = metadata::list_blocking(&self.shared.database, id).ok()?;
        let mut info = info_from_fields(&fields)?;
        for parent in &mut info.parents {
            parent.available = index::get_blocking(&self.shared.database, &parent.id)
                .ok()
                .flatten()
                .is_some();
        }
        Some(info)
    }

    /// The product the index lists under `id` (a stored version is listed beside its original), for
    /// the callers that describe a version by its own row. Reads the database: meant for a thread
    /// that may block.
    #[must_use]
    pub fn indexed_product(&self, id: &str) -> Option<IndexedProduct> {
        index::get_blocking(&self.shared.database, id)
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_of_a_composition_is_named_after_the_red_source_and_the_digest() {
        assert_eq!(
            composition_name(
                "goes-19/2026/11/14/image-abi/OR_ABI-L1b-FD-M6C07_G19.png",
                "ab12cd34"
            ),
            "OR_ABI-L1b-FD-M6C07_G19_rgb-ab12cd34.png"
        );
        assert_eq!(
            composition_name("noext", "00000000"),
            "noext_rgb-00000000.png"
        );
    }

    #[test]
    fn the_grid_is_the_largest_size_and_red_wins_a_tie() {
        assert_eq!(
            grid_of(&[Some((10, 10)), Some((20, 20)), Some((20, 20))]),
            Some((20, 20))
        );
        assert_eq!(
            grid_of(&[Some((20, 10)), Some((10, 20)), None]),
            Some((20, 10))
        );
        assert_eq!(grid_of(&[None, None, None]), None);
    }

    #[test]
    fn channels_sort_as_numbers() {
        assert!(channel_number("2") < channel_number("13"));
        assert!(channel_number("13") < channel_number("L2"));
    }
}
