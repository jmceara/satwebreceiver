// SPDX-License-Identifier: GPL-3.0-or-later

//! Blended and layered composites (task 247): the Image Manager's side of
//! `swr_image_proc::composite`. Two colour renditions of **one scan** (a composition of channels
//! such as the false colour, or one channel through a gradient) are combined by a recipe (a blend at
//! an opacity, a layer, or a day/night merge) into one 8-bit colour image, previewed or stored as a
//! **derived version** linked to every source it was made from.
//!
//! * **Matching.** The facts of each source come from the index ([`facts_of`]) and the rules of the
//!   engine decide whether they belong together ([`match_slots`]: the rules of the composition of
//!   task 104 over any number of sources). A refusal names the slot and the reason, never hidden.
//!   [`ImageIndex::resolve_composite`] finds the file of each slot of a recipe in the scan of an
//!   anchor.
//! * **Preview and save** go through the same bounded low-priority worker as every enhancement. The
//!   preview reduces each source before its chain, so a composite of three channels at 1 024 px costs
//!   three small decodings, kept for a while ([`super::KEEP`]); the save works at full resolution, one
//!   source decoded at a time, and checks the bytes of each against the checksum that was matched.
//!   Both renditions must have the same size (the HRIT channels all do): a difference is refused.
//! * **Sun elevation.** A day/night merge needs the elevation of each pixel. It is computed from the
//!   navigation of the first source (task 245) at the **scan start time** on a grid of one sample per
//!   [`SUN_STEP`] pixels and interpolated; the scan of a full disk takes about ten minutes, so the
//!   terminator of the lower part of the disk is up to about two degrees from where it was at the
//!   start (recorded as a limit). An image that is not georeferenced is refused.
//! * **Parents.** `stored_files.parent_id` holds the first source (the primary parent, so the
//!   retention removes the version with it and the limit of derived versions counts it there); every
//!   source is recorded in the metadata (`enhance.parent.<slot>`, [`PARENT_FIELDS`]), so each lists
//!   the version among its enhancements. The name of the file is the stem of the primary source,
//!   `_mix-` and a digest of the canonical recipe **and** of the id and checksum of every source.

use std::sync::atomic::Ordering;
use std::time::SystemTime;

use serde_json::{Value, json};
use swr_image_proc::compose::SourceFacts;
use swr_image_proc::composite::{
    CompositeError, CompositeRecipe, ElevationGrid, MismatchReason, Mode, Part, Rendition,
    SCAN_TOLERANCE_SECONDS, Slot, SlotMismatch, combine, match_slots,
};
use swr_image_proc::{ChainError, Image, OperationError, Registry};

use swr_storage::Area;
use swr_storage::db::DbError;
use swr_storage::derived::{self, NewDerived};
use swr_storage::files::{self, checksum_of};
use swr_storage::index::{self, IndexedProduct, Media, ReceptionStatus};
use swr_storage::layout;
use swr_storage::metadata::{self, MetadataField};

use super::compose::{Resolution, Sibling, facts_of, run, short, stored_failure};
use super::{
    EnhanceError, EnhancedPreview, KIND, MAKER, Output, PREVIEW_SIDES, PREVIEW_WAIT, SAVE_WAIT,
    SavedEnhancement, Working, image_of, index_version, picture, png, read_bytes, scale_of,
};
use crate::manager::{Shared, load_record};
use crate::navigation::{GeoPoint, Navigation, NavigationLookup, sun_elevation};

/// What a derived version made by a composite says it is (`derivation` in the API).
pub const COMPOSITE: &str = "composite";
/// The metadata fields that name a parent of a composite, one per slot: the names
/// [`swr_storage::files::derived_named_in_metadata`] looks for to list a composite among the
/// enhancements of each of its sources.
pub const PARENT_FIELDS: [&str; 8] = [
    "enhance.parent.base",
    "enhance.parent.base.red",
    "enhance.parent.base.green",
    "enhance.parent.base.blue",
    "enhance.parent.top",
    "enhance.parent.top.red",
    "enhance.parent.top.green",
    "enhance.parent.top.blue",
];
/// Pixels between two samples of the sun elevation grid.
pub const SUN_STEP: u32 = 16;
/// The longest value a metadata field holds, in characters, with room to spare.
const FIELD_CHARS: usize = 900;
/// The product type of the file name.
const NAME_TAG: &str = "mix";

// ---- sources -----------------------------------------------------------------------------------

/// The source product of every slot of a recipe, in the order of [`CompositeRecipe::slots`].
#[derive(Clone, Debug)]
pub struct CompositeSources {
    parts: Vec<(Slot, IndexedProduct)>,
}

impl CompositeSources {
    /// The sources: one per slot of the recipe, in its order.
    #[must_use]
    pub fn new(parts: Vec<(Slot, IndexedProduct)>) -> Self {
        Self { parts }
    }

    /// The slots with their products.
    #[must_use]
    pub fn parts(&self) -> &[(Slot, IndexedProduct)] {
        &self.parts
    }

    fn product(&self, slot: &Slot) -> Option<&IndexedProduct> {
        self.parts
            .iter()
            .find(|(s, _)| s.label() == slot.label())
            .map(|(_, p)| p)
    }

    /// The first source: the primary parent.
    fn primary(&self) -> Option<&IndexedProduct> {
        self.parts.first().map(|(_, p)| p)
    }

    fn facts(&self) -> Vec<(Slot, SourceFacts)> {
        self.parts
            .iter()
            .map(|(slot, product)| (slot.clone(), facts_of(product)))
            .collect()
    }
}

// ---- errors ------------------------------------------------------------------------------------

/// Why a composite was not previewed or stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MixError {
    /// The sources do not belong to the same observation, or are not usable.
    Mismatch(SlotMismatch),
    /// The sources are not those of the recipe, or a rendition is not the size of the other.
    Shape,
    /// The file of this slot is not the one that was matched (its checksum changed).
    Changed(String),
    /// A step of a chain of the recipe could not be applied: where and why.
    Step {
        /// The path of the step in the recipe.
        field: String,
        /// The reason.
        message: String,
    },
    /// A day/night merge needs the navigation of the image and it has none: the reason.
    NotGeoreferenced(&'static str),
    /// Anything else: the queue is full, the worker timed out, an original cannot be read, the
    /// version cannot be stored.
    Enhance(EnhanceError),
}

impl From<EnhanceError> for MixError {
    fn from(error: EnhanceError) -> Self {
        Self::Enhance(error)
    }
}

fn step_message(error: OperationError) -> String {
    match error {
        OperationError::InvalidCombination(message) | OperationError::InvalidTable(message) => {
            message.to_owned()
        }
        OperationError::EmptyResult => "The step leaves no image.".to_owned(),
        OperationError::Cancelled => "The step was cancelled.".to_owned(),
        OperationError::ColourInput
        | OperationError::NoCalibration
        | OperationError::NoGeoreference
        | OperationError::UnitMismatch => "The step cannot be applied to this image.".to_owned(),
    }
}

fn from_combine(error: CompositeError) -> MixError {
    match error {
        CompositeError::Shape => MixError::Shape,
        CompositeError::NoTransparency => MixError::Step {
            field: "mode.key".to_owned(),
            message: "The top rendition has no transparency: use a colour key, or a gradient with transparent stops.".to_owned(),
        },
        CompositeError::NotColour(part) => MixError::Step {
            field: part.to_string(),
            message: "The rendition is not a colour image.".to_owned(),
        },
        CompositeError::NoElevation | CompositeError::Image => {
            EnhanceError::NotStored("the composite could not be made as an image").into()
        }
    }
}

// ---- the check ---------------------------------------------------------------------------------

fn check(sources: &CompositeSources, recipe: &CompositeRecipe) -> Result<(), MixError> {
    let wanted = recipe.slots();
    let same = wanted.len() == sources.parts.len()
        && wanted
            .iter()
            .zip(&sources.parts)
            .all(|(want, (slot, _))| want == slot);
    if !same {
        return Err(MixError::Shape);
    }
    if sources
        .parts
        .iter()
        .any(|(_, p)| p.entry.media != Media::Image)
    {
        return Err(EnhanceError::NotAnImage.into());
    }
    match_slots(&sources.facts()).map_err(MixError::Mismatch)
}

// ---- rendering ---------------------------------------------------------------------------------

type Loader<'a> = dyn FnMut(&Slot) -> Result<Image, MixError> + 'a;

/// Renders one rendition: the composition of its roles, or the chain of its channel.
fn render(
    shared: &Shared,
    recipe: &CompositeRecipe,
    part: Part,
    cancelled: &dyn Fn() -> bool,
    load: &mut Loader<'_>,
) -> Result<Image, MixError> {
    match recipe.rendition(part) {
        Rendition::Composition(inner) => {
            let mut stash: Option<MixError> = None;
            let result = run(shared, inner, None, cancelled, &mut |role| {
                let slot = Slot {
                    part,
                    role: Some(role),
                    channel: inner.channel(role).to_owned(),
                };
                load(&slot).map_err(|error| {
                    stash = Some(error);
                    super::compose::CompositionError::Enhance(EnhanceError::Unavailable(
                        "a source image cannot be read",
                    ))
                })
            });
            result.map_err(|error| {
                stash.take().unwrap_or_else(|| match error {
                    super::compose::CompositionError::Step { field, message } => MixError::Step {
                        field: format!("{part}.composition.{field}"),
                        message,
                    },
                    super::compose::CompositionError::Shape(_)
                    | super::compose::CompositionError::Mismatch(_) => MixError::Shape,
                    super::compose::CompositionError::Changed(role) => {
                        MixError::Changed(format!("{part}.{role}"))
                    }
                    super::compose::CompositionError::Enhance(e) => MixError::Enhance(e),
                })
            })
        }
        Rendition::Channel { channel, chain } => {
            let slot = Slot {
                part,
                role: None,
                channel: channel.clone(),
            };
            let image = load(&slot)?;
            chain
                .apply_until(image, cancelled)
                .map_err(|error| match error {
                    ChainError::Cancelled => EnhanceError::Stopped.into(),
                    ChainError::Operation { step, error } => MixError::Step {
                        field: format!("{part}.chain[{step}]"),
                        message: step_message(error),
                    },
                    _ => MixError::Step {
                        field: format!("{part}.chain"),
                        message: "The chain cannot be applied.".to_owned(),
                    },
                })
        }
    }
}

/// The sun elevation grid of an image of `size` that is the reduction of one of `full` pixels, from
/// the navigation of `product` at `time`.
fn elevation_of(
    shared: &Shared,
    product: &IndexedProduct,
    time: SystemTime,
    size: (u32, u32),
    full: (u32, u32),
) -> Result<ElevationGrid, MixError> {
    let file = (shared.directories)(product.area).join(&product.path);
    let navigation = match load_record(&file).0 {
        Some(record) => Navigation::from_record(&record),
        None => NavigationLookup::NotGeoreferenced("the image has no record"),
    };
    let NavigationLookup::Georeferenced(navigation) = navigation else {
        let NavigationLookup::NotGeoreferenced(reason) = navigation else {
            return Err(EnhanceError::Unavailable("no navigation").into());
        };
        return Err(MixError::NotGeoreferenced(reason));
    };
    let (width, height) = size;
    Ok(ElevationGrid::build(width, height, SUN_STEP, |x, y| {
        // The centre of the pixel of the reduced image, in the pixels of the full one.
        let column = (f64::from(x) + 0.5) * f64::from(full.0) / f64::from(width) - 0.5;
        let line = (f64::from(y) + 0.5) * f64::from(full.1) / f64::from(height) - 0.5;
        let point: GeoPoint = navigation.to_geographic(column, line)?;
        let elevation = sun_elevation(point, time) * 10.0;
        #[allow(clippy::cast_possible_truncation)]
        Some(elevation.round().clamp(-900.0, 900.0) as i32)
    }))
}

fn mix(
    shared: &Shared,
    recipe: &CompositeRecipe,
    primary: &IndexedProduct,
    full: (u32, u32),
    cancelled: &dyn Fn() -> bool,
    load: &mut Loader<'_>,
) -> Result<Image, MixError> {
    let base = render(shared, recipe, Part::Base, cancelled, load)?;
    let top = render(shared, recipe, Part::Top, cancelled, load)?;
    if cancelled() {
        return Err(EnhanceError::Stopped.into());
    }
    let grid = if matches!(recipe.mode(), Mode::DayNight { .. }) {
        Some(elevation_of(
            shared,
            primary,
            primary.entry.product_time,
            (base.width(), base.height()),
            full,
        )?)
    } else {
        None
    };
    combine(&base, &top, recipe.mode(), grid.as_ref()).map_err(from_combine)
}

// ---- preview -----------------------------------------------------------------------------------

fn preview(
    shared: &Shared,
    working: &mut Working,
    sources: &CompositeSources,
    recipe: &CompositeRecipe,
    side: u32,
    output: &Output,
) -> Result<EnhancedPreview, MixError> {
    working.source = None;
    let planes = &mut working.composed;
    let primary = sources.primary().ok_or(MixError::Shape)?;
    let full = primary_full(primary);
    let mut reduced = false;
    let cancelled = || shared.enhancer.stopped.load(Ordering::Acquire);
    let mut load = |slot: &Slot| -> Result<Image, MixError> {
        let product = sources.product(slot).ok_or(MixError::Shape)?;
        let (plane, whole) = planes.reduced(shared, product, side)?;
        reduced |= (plane.width(), plane.height()) != whole;
        Ok(plane)
    };
    let image = mix(shared, recipe, primary, full, &cancelled, &mut load)?;
    let all: Vec<&IndexedProduct> = sources.parts.iter().map(|(_, product)| product).collect();
    let image = output.finish_within(shared, image, &all, full)?;
    Ok(picture(&image, full, reduced)?)
}

/// The size of the full original of `product`, from the index row (a reduced preview scales the
/// navigation by it).
fn primary_full(product: &IndexedProduct) -> (u32, u32) {
    (
        product.entry.width.unwrap_or(1).max(1),
        product.entry.height.unwrap_or(1).max(1),
    )
}

// ---- saving ------------------------------------------------------------------------------------

/// A parent of a stored composite.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Parent {
    /// The label of the slot (`base.red`, `top`).
    pub slot: String,
    /// The identifier of the parent product.
    pub id: String,
    /// The checksum of the parent file the version was made from, when recorded.
    pub checksum: Option<String>,
    /// The channel of the parent, as the recipe asked for it, when recorded.
    pub channel: Option<String>,
    /// Whether the parent is still in the index.
    pub available: bool,
}

/// A composite that was stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedComposite {
    /// The version, as a saved enhancement is described.
    pub version: SavedEnhancement,
    /// The parents, base first.
    pub parents: Vec<Parent>,
    /// The short digest of the canonical recipe alone.
    pub recipe_digest: String,
}

/// The short digest of the canonical text of `recipe`.
#[must_use]
pub fn recipe_digest(recipe: &CompositeRecipe) -> String {
    short(&recipe.canonical())
}

fn version_digest(recipe: &CompositeRecipe, sources: &CompositeSources) -> String {
    use std::fmt::Write as _;
    let mut text = recipe.canonical();
    for (slot, product) in &sources.parts {
        let _ = write!(
            text,
            "|{}={}@{}",
            slot.label(),
            product.entry.id,
            product.checksum
        );
    }
    short(&text)
}

fn composite_name(path: &str, digest: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(stem, _)| stem);
    format!("{stem}_{NAME_TAG}-{digest}.png")
}

fn parents_of_sources(sources: &CompositeSources) -> Vec<Parent> {
    sources
        .parts
        .iter()
        .map(|(slot, product)| Parent {
            slot: slot.label(),
            id: product.entry.id.clone(),
            checksum: Some(product.checksum.clone()),
            channel: Some(slot.channel.clone()),
            available: true,
        })
        .collect()
}

fn save(
    shared: &Shared,
    working: &mut Working,
    sources: &CompositeSources,
    recipe: &CompositeRecipe,
    output: &Output,
) -> Result<SavedComposite, MixError> {
    working.source = None;
    working.composed.clear();
    let primary_product = sources.primary().ok_or(MixError::Shape)?;
    let find = |product: &IndexedProduct| {
        files::find_blocking(&shared.database, product.area, &product.path)
            .map_err(|_| EnhanceError::NotStored("the database does not answer"))?
            .ok_or(EnhanceError::Unavailable(
                "an original has no stored reference",
            ))
    };
    let primary = find(primary_product)?;
    for (_, product) in &sources.parts[1..] {
        find(product)?;
    }
    let cancelled = || shared.enhancer.stopped.load(Ordering::Acquire);
    let mut load = |slot: &Slot| -> Result<Image, MixError> {
        let product = sources.product(slot).ok_or(MixError::Shape)?;
        let path = (shared.directories)(product.area).join(&product.path);
        let bytes = read_bytes(&path)?;
        // The file that was matched is the file that is used.
        if checksum_of(&bytes) != product.checksum {
            return Err(MixError::Changed(slot.label()));
        }
        let image = image_of(bytes, false)?;
        let scale = scale_of(shared, product, image.bits());
        Ok(image.with_scale(scale))
    };
    let full = primary_full(primary_product);
    let result = mix(shared, recipe, primary_product, full, &cancelled, &mut load)?;
    let all: Vec<&IndexedProduct> = sources.parts.iter().map(|(_, product)| product).collect();
    let result = output.finish(shared, result, &all)?;

    let canonical = recipe.canonical();
    let recipe_digest = recipe_digest(recipe);
    let digest = output.digest(version_digest(recipe, sources));
    let bytes = png::encode_with(&result, png::RECIPE_KEYWORD, Some(&canonical));
    let name = composite_name(&primary_product.path, &digest);
    let now = SystemTime::now();
    let stored = derived::store_blocking(
        &shared.database,
        &(shared.directories)(Area::Derived),
        &NewDerived {
            parent_id: &primary_product.entry.id,
            parent: &primary,
            kind: KIND,
            maker: MAKER,
            name: &name,
            bytes: &bytes,
            now,
        },
    )
    .map_err(|error| MixError::Enhance(stored_failure(&error)))?;

    let described = metadata::list_blocking(&shared.database, &stored.id)
        .is_ok_and(|fields| !fields.is_empty());
    if stored.created || !described {
        let mut fields = fields_of(sources, recipe, &result, &digest, &recipe_digest, now);
        fields.extend(output.fields());
        derived::set_metadata_blocking(&shared.database, &stored.id, &fields)
            .map_err(|_| EnhanceError::NotStored("the metadata could not be stored"))?;
    }
    // Listed beside its primary source, with no channel of its own (it is several).
    let mut listed = primary_product.clone();
    listed.entry.channel = None;
    // Without a rule or a channel the version is named after its recipe and the channels it mixes (task 270).
    listed.entry.title = crate::extract::composite_title(
        recipe.name(),
        sources.parts.iter().map(|(slot, _)| slot.channel.as_str()),
    );
    let rule = output.rule.as_ref().map(|rule| rule.id.as_str());
    index_version(shared, &listed, &stored.id, &result, &primary, rule, now)?;
    let slots: Vec<(String, String)> = sources
        .parts
        .iter()
        .map(|(slot, product)| (slot.label().clone(), product.entry.id.clone()))
        .collect();
    let recorded = output.recorded(recipe.to_json());
    crate::processing::record_recipe(shared, COMPOSITE, &recorded, &slots, &stored.id, now)?;
    if stored.created {
        record_history(shared, sources, &stored.id, &digest, &recipe_digest, now);
    }
    Ok(SavedComposite {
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
        parents: parents_of_sources(sources),
        recipe_digest,
    })
}

fn record_history(
    shared: &Shared,
    sources: &CompositeSources,
    id: &str,
    digest: &str,
    recipe_digest: &str,
    now: SystemTime,
) {
    let mut distinct: Vec<(&str, Vec<String>)> = Vec::new();
    for (slot, product) in &sources.parts {
        let parent = product.entry.id.as_str();
        match distinct.iter_mut().find(|(known, _)| *known == parent) {
            Some((_, slots)) => slots.push(slot.label()),
            None => distinct.push((parent, vec![slot.label()])),
        }
    }
    for (parent, slots) in &distinct {
        let detail = json!({
            "version": id, "kind": COMPOSITE, "digest": digest,
            "slots": slots, "recipe": recipe_digest,
        });
        let _ = shared
            .history
            .append(parent, now, "derived_created", &detail);
    }
    let parents: Vec<Value> = sources
        .parts
        .iter()
        .map(|(slot, product)| json!({"slot": slot.label(), "id": product.entry.id}))
        .collect();
    let own = json!({
        "kind": COMPOSITE, "parents": parents, "digest": digest, "recipe": recipe_digest,
    });
    let _ = shared.history.append(id, now, "derived_created", &own);
}

/// Pushes `value` as one field, or as `<name>.chunks` and `<name>.chunk.N` when it is long (a field
/// holds at most 1 024 characters).
fn push_long(fields: &mut Vec<MetadataField>, name: &str, value: &str) {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() <= FIELD_CHARS {
        fields.push(MetadataField {
            name: format!("enhance.{name}"),
            value: value.to_owned(),
            flags: 0,
        });
        return;
    }
    let chunks: Vec<String> = chars
        .chunks(FIELD_CHARS)
        .map(|c| c.iter().collect())
        .collect();
    fields.push(MetadataField {
        name: format!("enhance.{name}.chunks"),
        value: chunks.len().to_string(),
        flags: 0,
    });
    for (n, chunk) in chunks.into_iter().enumerate() {
        fields.push(MetadataField {
            name: format!("enhance.{name}.chunk.{}", n + 1),
            value: chunk,
            flags: 0,
        });
    }
}

fn fields_of(
    sources: &CompositeSources,
    recipe: &CompositeRecipe,
    result: &Image,
    digest: &str,
    recipe_digest: &str,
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
    add("kind".to_owned(), COMPOSITE.to_owned());
    if let Some(primary) = sources.primary() {
        add("parent".to_owned(), primary.entry.id.clone());
        add("parent_checksum".to_owned(), primary.checksum.clone());
        add(
            "parent_status".to_owned(),
            primary.entry.status.name().to_owned(),
        );
    }
    for (slot, product) in &sources.parts {
        let label = slot.label();
        add(format!("parent.{label}"), product.entry.id.clone());
        add(format!("parent_checksum.{label}"), product.checksum.clone());
        add(format!("channel.{label}"), slot.channel.clone());
    }
    add("chain_digest".to_owned(), digest.to_owned());
    add("recipe_digest".to_owned(), recipe_digest.to_owned());
    add(
        "tolerance_seconds".to_owned(),
        SCAN_TOLERANCE_SECONDS.to_string(),
    );
    add("created".to_owned(), layout::utc_timestamp(now));
    add("width".to_owned(), result.width().to_string());
    add("height".to_owned(), result.height().to_string());
    add("bit_depth".to_owned(), result.bits().to_string());
    add("channels".to_owned(), result.channels().to_string());
    add("recipe.name".to_owned(), recipe.name().to_owned());
    if let Some(description) = recipe.description() {
        add("recipe.description".to_owned(), description.to_owned());
    }
    add(
        "recipe.mode".to_owned(),
        recipe.mode().to_json().to_string(),
    );
    let document = recipe.to_json();
    push_long(&mut fields, "recipe.base", &document["base"].to_string());
    push_long(&mut fields, "recipe.top", &document["top"].to_string());
    fields
}

// ---- what a stored composite says about itself -------------------------------------------------

/// How a stored composite was made, from its metadata.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositeInfo {
    /// The parents, in the order of the recipe.
    pub parents: Vec<Parent>,
    /// The recipe, rebuilt from the metadata (`None` when it is missing or cannot be read again).
    pub recipe: Option<Value>,
    /// The digest of the canonical recipe.
    pub recipe_digest: Option<String>,
}

fn field<'a>(fields: &'a [MetadataField], name: &str) -> Option<&'a str> {
    fields
        .iter()
        .find(|f| f.name.strip_prefix("enhance.") == Some(name))
        .map(|f| f.value.as_str())
}

fn long_field(fields: &[MetadataField], name: &str) -> Option<String> {
    if let Some(value) = field(fields, name) {
        return Some(value.to_owned());
    }
    let count: usize = field(fields, &format!("{name}.chunks"))?.parse().ok()?;
    (1..=count)
        .map(|n| field(fields, &format!("{name}.chunk.{n}")).map(str::to_owned))
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.concat())
}

fn recipe_of(fields: &[MetadataField]) -> Option<Value> {
    let mut document = serde_json::Map::new();
    document.insert(
        "schema".to_owned(),
        json!(swr_image_proc::composite::SCHEMA),
    );
    document.insert("name".to_owned(), json!(field(fields, "recipe.name")?));
    if let Some(description) = field(fields, "recipe.description") {
        document.insert("description".to_owned(), json!(description));
    }
    document.insert(
        "base".to_owned(),
        serde_json::from_str(&long_field(fields, "recipe.base")?).ok()?,
    );
    document.insert(
        "top".to_owned(),
        serde_json::from_str(&long_field(fields, "recipe.top")?).ok()?,
    );
    document.insert(
        "mode".to_owned(),
        serde_json::from_str(field(fields, "recipe.mode")?).ok()?,
    );
    CompositeRecipe::from_json(&Value::Object(document), &Registry::standard())
        .ok()
        .map(|recipe| recipe.to_json())
}

/// Reads what the metadata `fields` of a version say about its composite; `None` when the version
/// was not made by one. `available` is false for every parent: the caller knows the index.
#[must_use]
pub fn info_from_fields(fields: &[MetadataField]) -> Option<CompositeInfo> {
    if field(fields, "kind") != Some(COMPOSITE) {
        return None;
    }
    let mut parents = Vec::new();
    for name in PARENT_FIELDS {
        let Some(found) = fields.iter().find(|f| f.name == name && f.flags == 0) else {
            continue;
        };
        let slot = name.trim_start_matches("enhance.parent.").to_owned();
        parents.push(Parent {
            id: found.value.clone(),
            checksum: field(fields, &format!("parent_checksum.{slot}")).map(str::to_owned),
            channel: field(fields, &format!("channel.{slot}")).map(str::to_owned),
            slot,
            available: false,
        });
    }
    Some(CompositeInfo {
        parents,
        recipe: recipe_of(fields),
        recipe_digest: field(fields, "recipe_digest").map(str::to_owned),
    })
}

// ---- resolving the slots of a recipe in a scan -------------------------------------------------

/// The answer for one slot of a recipe.
#[derive(Clone, Debug)]
pub struct Resolved {
    /// The slot.
    pub slot: Slot,
    /// What was found.
    pub resolution: Resolution,
    /// The rule that failed, for a refusal: the slot at fault and the reason.
    pub refusal: Option<SlotMismatch>,
}

fn resolve(recipe: &CompositeRecipe, siblings: &[Sibling]) -> Vec<Resolved> {
    let mut resolved: Vec<Resolved> = recipe
        .slots()
        .into_iter()
        .map(|slot| {
            let found = siblings.iter().find(|s| {
                s.product
                    .entry
                    .channel
                    .as_deref()
                    .is_some_and(|c| swr_image_proc::compose::same_channel(c, &slot.channel))
            });
            let (resolution, refusal) = match found {
                None => (Resolution::Missing, None),
                // A composite takes complete originals only (ADR-037 is about RGB compositions).
                Some(sibling) if sibling.product.entry.status != ReceptionStatus::Complete => (
                    Resolution::Missing,
                    Some(SlotMismatch {
                        reason: MismatchReason::Incomplete,
                        slot: slot.label(),
                        against: None,
                    }),
                ),
                Some(sibling) => (
                    Resolution::Found {
                        product: sibling.product.clone(),
                        offset_ms: sibling.offset_ms,
                    },
                    None,
                ),
            };
            Resolved {
                slot,
                resolution,
                refusal,
            }
        })
        .collect();
    // Each file is within the tolerance of the anchor; all together may not be.
    let found: Vec<(Slot, SourceFacts)> = resolved
        .iter()
        .filter_map(|r| match &r.resolution {
            Resolution::Found { product, .. } => Some((r.slot.clone(), facts_of(product))),
            _ => None,
        })
        .collect();
    if found.len() == resolved.len()
        && let Err(mismatch) = match_slots(&found)
        && let Some(item) = resolved
            .iter_mut()
            .find(|r| r.slot.label() == mismatch.slot)
    {
        item.refusal = Some(mismatch);
    }
    resolved
}

// ---- the operations of the index ---------------------------------------------------------------

impl crate::ImageIndex {
    /// Reads a composite recipe from JSON and checks it against the operations of the build.
    ///
    /// # Errors
    ///
    /// [`swr_image_proc::RecipeError`] naming the member at fault.
    pub fn composite_recipe(value: &Value) -> Result<CompositeRecipe, swr_image_proc::RecipeError> {
        CompositeRecipe::from_json(value, &Registry::standard())
    }

    /// The picture of the composite of `sources` by `recipe`, reduced to at most `max_side` pixels:
    /// an 8-bit RGB or RGBA PNG. Nothing is stored. The work goes through the same bounded
    /// low-priority queue as every enhancement. Blocks until the worker has answered.
    ///
    /// # Errors
    ///
    /// [`MixError`].
    pub fn composite_preview(
        &self,
        sources: &CompositeSources,
        recipe: &CompositeRecipe,
        max_side: u32,
    ) -> Result<EnhancedPreview, MixError> {
        self.composite_preview_with(sources, recipe, max_side, &Output::default())
    }

    /// [`composite_preview`](Self::composite_preview) with the chain applied after the combination
    /// (task 273), as [`composite_save_with`](Self::composite_save_with) applies it.
    ///
    /// # Errors
    ///
    /// [`MixError`].
    pub fn composite_preview_with(
        &self,
        sources: &CompositeSources,
        recipe: &CompositeRecipe,
        max_side: u32,
        output: &Output,
    ) -> Result<EnhancedPreview, MixError> {
        let side = max_side.clamp(PREVIEW_SIDES.0, PREVIEW_SIDES.1);
        check(sources, recipe)?;
        let (sources, recipe, output) = (sources.clone(), recipe.clone(), output.clone());
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(PREVIEW_WAIT, move |shared, working| {
            Ok(preview(shared, working, &sources, &recipe, side, &output))
        });
        let flat = result.map_err(MixError::from).and_then(|inner| inner);
        match &flat {
            Ok(_) => enhancer.previews.fetch_add(1, Ordering::Relaxed),
            Err(MixError::Enhance(EnhanceError::Busy | EnhanceError::Stopped)) => 0,
            Err(_) => enhancer.failed.fetch_add(1, Ordering::Relaxed),
        };
        flat
    }

    /// Combines `sources` by `recipe` at full resolution and stores the result as a derived version
    /// (kind `enhanced`, an 8-bit RGB or RGBA PNG) linked to all its parents. The same recipe on the
    /// same sources is the same version and is not stored twice. Blocks until the worker is done.
    ///
    /// # Errors
    ///
    /// [`MixError`], as [`composite_preview`](Self::composite_preview), plus the errors of storing.
    pub fn composite_save(
        &self,
        sources: &CompositeSources,
        recipe: &CompositeRecipe,
    ) -> Result<SavedComposite, MixError> {
        self.composite_save_with(sources, recipe, &Output::default())
    }

    /// [`composite_save`](Self::composite_save) finished and labelled by `output` (task 249).
    ///
    /// # Errors
    ///
    /// [`MixError`].
    pub fn composite_save_with(
        &self,
        sources: &CompositeSources,
        recipe: &CompositeRecipe,
        output: &Output,
    ) -> Result<SavedComposite, MixError> {
        check(sources, recipe)?;
        let (sources, recipe, output) = (sources.clone(), recipe.clone(), output.clone());
        let enhancer = &self.shared.enhancer;
        let result = enhancer.submit(SAVE_WAIT, move |shared, working| {
            Ok(save(shared, working, &sources, &recipe, &output))
        });
        let flat = result.map_err(MixError::from).and_then(|inner| inner);
        match &flat {
            Ok(saved) => {
                if saved.version.created {
                    enhancer.saved.fetch_add(1, Ordering::Relaxed);
                }
            }
            Err(MixError::Enhance(EnhanceError::Busy | EnhanceError::Stopped)) => {}
            Err(_) => {
                enhancer.failed.fetch_add(1, Ordering::Relaxed);
            }
        }
        flat
    }

    /// For each slot of `recipe`, the file of the scan of `anchor` to use, or why there is none
    /// (see [`resolve_recipe`](Self::resolve_recipe)). Reads the database: meant for a thread that
    /// may block.
    ///
    /// # Errors
    ///
    /// The database error.
    pub fn resolve_composite(
        &self,
        recipe: &CompositeRecipe,
        anchor: &IndexedProduct,
    ) -> Result<Vec<Resolved>, DbError> {
        let siblings: Vec<Sibling> = self.scan_siblings(anchor)?;
        Ok(resolve(recipe, &siblings))
    }

    /// What the metadata of the derived version `id` says about its composite, with whether each
    /// parent is still in the index; `None` when the version was not made by a composite.
    #[must_use]
    pub fn describe_composite(&self, id: &str) -> Option<CompositeInfo> {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_of_a_composite_is_named_after_the_primary_source_and_the_digest() {
        assert_eq!(
            composite_name(
                "goes-19/2026/11/14/image-abi/GOES19_FD_CH02_20261114T170020Z.png",
                "ab12cd34"
            ),
            "GOES19_FD_CH02_20261114T170020Z_mix-ab12cd34.png"
        );
        assert_eq!(
            composite_name("noext", "00000000"),
            "noext_mix-00000000.png"
        );
    }

    #[test]
    fn a_long_value_is_split_in_chunks_and_read_back() {
        let value: String = (0..2_500)
            .map(|i| char::from(b'a' + u8::try_from(i % 26).unwrap()))
            .collect();
        let mut fields = Vec::new();
        push_long(&mut fields, "recipe.base", &value);
        assert!(fields.iter().all(|f| f.value.chars().count() <= 1_024));
        assert_eq!(
            long_field(&fields, "recipe.base").as_deref(),
            Some(value.as_str())
        );
        let mut short_fields = Vec::new();
        push_long(&mut short_fields, "recipe.top", "{}");
        assert_eq!(short_fields.len(), 1);
        assert_eq!(
            long_field(&short_fields, "recipe.top").as_deref(),
            Some("{}")
        );
    }

    #[test]
    fn the_parent_fields_are_the_slot_labels() {
        use swr_image_proc::compose::Role;
        for part in [Part::Base, Part::Top] {
            let whole = Slot {
                part,
                role: None,
                channel: "13".into(),
            };
            assert!(PARENT_FIELDS.contains(&format!("enhance.parent.{}", whole.label()).as_str()));
            for role in swr_image_proc::compose::ROLES {
                let slot = Slot {
                    part,
                    role: Some(role),
                    channel: "2".into(),
                };
                let name = format!("enhance.parent.{}", slot.label());
                assert!(PARENT_FIELDS.contains(&name.as_str()), "{name}");
                let _: Role = role;
            }
        }
    }
}
