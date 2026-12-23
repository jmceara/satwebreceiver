// SPDX-License-Identifier: GPL-3.0-or-later

//! Blended and layered composites (task 247): two **colour renditions of the same scan** become one
//! picture. A rendition is what the rest of the crate already makes: a composition of channels (the
//! false colour of task 105, a three-channel RGB) or one channel through a chain that ends in a
//! colour step (a gradient). A [`CompositeRecipe`] (data, schema version 1) names the two
//! renditions (`base` and `top`) and the [`Mode`] that combines them:
//!
//! - **blend**: the top over the base at an opacity (the usradioguy.com false colour with the
//!   enhanced infrared of channel 15 at 55 %). If the top has transparency (a gradient with
//!   transparent stops) its own alpha counts too.
//! - **layer**: only the *coloured* part of the top lies over the base. The part that is "empty" is
//!   told by the alpha channel of the top (a transparent gradient, warm pixels transparent) or by a
//!   colour key with a tolerance (every pixel of the top within the tolerance of the key colour is
//!   transparent).
//! - **day/night merge**: the base is the day side and the top the night side, mixed per pixel by
//!   the **sun elevation** of the pixel through a twilight band (full day above the upper elevation,
//!   full night below the lower one, linear in between). The elevation comes from the navigation of
//!   the image (task 245) as an [`ElevationGrid`]; a pixel off the disk is night.
//!
//! The engine is pure like the rest of the crate: no file, thread or clock, and only integer
//! arithmetic, so the same inputs give the same octets on every platform. The Image Manager finds
//! the sources, checks that they come from the same scan, renders both renditions and stores the
//! result as a derived version linked to every source. Both renditions must have the same size
//! (the HRIT channels all do); a difference is refused, never stretched.
//!
//! Colour: all the arithmetic is on the 8-bit **encoded** values, without linearization, the way
//! the other colour products of this crate are made (a blend of encoded values is the blend the
//! community products show; it is a visual enhancement, not a radiometric mix).

mod examples;

use serde_json::{Map, Value, json};

use crate::chain::Chain;
use crate::compose::{Recipe, RecipeError, Role, SourceFacts, same_channel};
use crate::image::Image;
use crate::registry::Registry;

pub use examples::{EXAMPLE_NOTICE, Example, examples};

/// The version of the recipe schema.
pub const SCHEMA: u64 = 1;
/// Longest name of a recipe, in characters.
pub const MAX_NAME_CHARS: usize = 60;
/// Longest description of a recipe, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 200;
/// The largest opacity: 100.00 %, in hundredths of a percent.
pub const MAX_OPACITY: u32 = 10_000;
/// Tenths of a degree in a degree.
pub const TENTHS: i32 = 10;
/// Lowest sun elevation a twilight band can start at, in tenths of a degree.
pub const MIN_ELEVATION: i32 = -180;
/// Highest sun elevation a twilight band can end at, in tenths of a degree.
pub const MAX_ELEVATION: i32 = 900;
/// The elevation marker of a grid sample that is off the disk.
pub const OFF_DISK: i32 = i32::MIN;

/// The denominator of an opacity applied to an 8-bit alpha.
const ALPHA_DENOMINATOR: u64 = 255 * 10_000;

// ---- the recipe --------------------------------------------------------------------------------

/// Which of the two renditions of a composite.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// The rendition underneath (the day side of a day/night merge).
    Base,
    /// The rendition over it (the night side of a day/night merge).
    Top,
}

impl std::fmt::Display for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Base => "base",
            Self::Top => "top",
        })
    }
}

/// How a pixel of the top is told to be empty in a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// By its own alpha channel (a transparent gradient).
    Alpha,
    /// By its colour: within `tolerance` (on each channel) of `colour` it is transparent.
    Colour {
        /// The colour that stands for "empty".
        colour: [u8; 3],
        /// The largest difference on any channel that still counts as the same colour.
        tolerance: u8,
    },
}

/// How the two renditions are combined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The top over the base at `opacity` (hundredths of a percent, `0..=10 000`).
    Blend {
        /// The opacity of the top.
        opacity: u32,
    },
    /// The coloured part of the top over the base.
    Layer {
        /// What is empty in the top.
        key: Key,
    },
    /// The base by day and the top by night, mixed by the sun elevation (tenths of a degree).
    DayNight {
        /// At or below this elevation the pixel is the top (night).
        twilight_low: i32,
        /// At or above this elevation the pixel is the base (day).
        twilight_high: i32,
    },
}

/// One of the two renditions: how its colour image is made.
#[derive(Clone, Debug)]
pub enum Rendition {
    /// A composition of channels (task 104, the false colour of task 105).
    Composition(Box<Recipe>),
    /// One channel through a chain that makes a colour image (a gradient or a colour map).
    Channel {
        /// The channel, as the index stores it.
        channel: String,
        /// The chain; the last step makes the colour image.
        chain: Chain,
    },
}

impl Rendition {
    /// The channels it reads, one per source image: the role (for a composition) and the channel.
    #[must_use]
    pub fn slots(&self) -> Vec<(Option<Role>, String)> {
        match self {
            Self::Composition(recipe) => recipe
                .roles_read()
                .iter()
                .map(|&role| (Some(role), recipe.channel(role).to_owned()))
                .collect(),
            Self::Channel { channel, .. } => vec![(None, channel.clone())],
        }
    }

    fn canonical(&self) -> String {
        match self {
            Self::Composition(recipe) => format!("composition[{}]", recipe.canonical()),
            Self::Channel { channel, chain } => {
                format!("channel={channel}[{}]", chain.canonical())
            }
        }
    }

    fn to_json(&self) -> Value {
        match self {
            Self::Composition(recipe) => json!({"composition": recipe.to_json()}),
            Self::Channel { channel, chain } => {
                json!({"channel": channel, "chain": chain.to_json()})
            }
        }
    }
}

/// A source of a composite: which rendition it is for, the role in it (a composition) and the
/// channel it must be.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The rendition.
    pub part: Part,
    /// The role in a composition; `None` for a single channel.
    pub role: Option<Role>,
    /// The channel the recipe asks for.
    pub channel: String,
}

impl Slot {
    /// A stable name of the slot: `base.red`, `top`, ... (the field name of a refusal and the
    /// suffix of the metadata of a stored composite).
    #[must_use]
    pub fn label(&self) -> String {
        match self.role {
            Some(role) => format!("{}.{role}", self.part),
            None => self.part.to_string(),
        }
    }
}

/// The recipe of a composite.
#[derive(Clone, Debug)]
pub struct CompositeRecipe {
    name: String,
    description: Option<String>,
    base: Rendition,
    top: Rendition,
    mode: Mode,
}

fn error(field: impl Into<String>, code: &'static str, message: impl Into<String>) -> RecipeError {
    RecipeError {
        field: field.into(),
        code,
        message: message.into(),
    }
}

fn object<'a>(
    value: &'a Value,
    field: &str,
    allowed: &[&str],
) -> Result<&'a Map<String, Value>, RecipeError> {
    let Value::Object(map) = value else {
        return Err(error(field, "shape", "an object is expected"));
    };
    if let Some(unknown) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
        return Err(error(
            format!("{field}.{unknown}"),
            "unknown_member",
            "the member is not part of the recipe",
        ));
    }
    Ok(map)
}

fn integer(map: &Map<String, Value>, name: &str, field: &str) -> Result<i64, RecipeError> {
    map.get(name)
        .ok_or_else(|| error(format!("{field}.{name}"), "missing", "the member is needed"))?
        .as_i64()
        .ok_or_else(|| {
            error(
                format!("{field}.{name}"),
                "parameter",
                "an integer is expected",
            )
        })
}

/// Moves the field of an error of a nested recipe under `prefix`.
fn under(prefix: &str, e: RecipeError) -> RecipeError {
    let field = if e.field == crate::compose::ROOT {
        prefix.to_owned()
    } else {
        format!("{prefix}.{}", e.field)
    };
    RecipeError { field, ..e }
}

fn rendition_from_json(
    value: &Value,
    field: &str,
    registry: &Registry,
) -> Result<Rendition, RecipeError> {
    let map = object(value, field, &["composition", "channel", "chain"])?;
    if let Some(composition) = map.get("composition") {
        if map.len() != 1 {
            return Err(error(
                field,
                "shape",
                "a rendition is a composition or a channel with a chain, not both",
            ));
        }
        let recipe = Recipe::from_json(composition, registry)
            .map_err(|e| under(&format!("{field}.composition"), e))?;
        return Ok(Rendition::Composition(Box::new(recipe)));
    }
    let channel = map
        .get("channel")
        .ok_or_else(|| {
            error(
                format!("{field}.channel"),
                "missing",
                "a rendition is a composition or a channel with a chain",
            )
        })?
        .as_str()
        .filter(|c| !c.trim().is_empty() && c.chars().count() <= crate::compose::MAX_CHANNEL_CHARS)
        .ok_or_else(|| {
            error(
                format!("{field}.channel"),
                "channel",
                "the channel is a short text",
            )
        })?
        .trim()
        .to_owned();
    let chain_value = map.get("chain").ok_or_else(|| {
        error(
            format!("{field}.chain"),
            "missing",
            "the chain that makes the colour image is needed",
        )
    })?;
    // The same classification as the roles of a composition: nothing that would move this
    // rendition against the other one.
    if let Value::Array(steps) = chain_value {
        for (i, step) in steps.iter().enumerate() {
            let id = step.get("id").and_then(Value::as_str).unwrap_or_default();
            if matches!(id, "crop" | "rotate" | "flip") {
                return Err(error(
                    format!("{field}.chain[{i}]"),
                    "geometry_in_rendition",
                    format!("`{id}` would move this rendition against the other one"),
                ));
            }
        }
    }
    let chain = Chain::from_json(chain_value, registry).map_err(|e| {
        let (step, code, message) = match &e {
            crate::chain::ChainError::Operation { step, error } => (
                Some(*step),
                "invalid_combination",
                format!("the step cannot be used: {error:?}"),
            ),
            crate::chain::ChainError::Parameter { step, error } => (
                Some(*step),
                "parameter",
                format!("a parameter is wrong: {}", error.parameter()),
            ),
            crate::chain::ChainError::UnknownOperation { step } => (
                Some(*step),
                "unknown_operation",
                "no operation has this id".to_owned(),
            ),
            crate::chain::ChainError::UnknownVersion { step } => (
                Some(*step),
                "unknown_version",
                "no such version of the operation".to_owned(),
            ),
            _ => (None, "shape", "the chain is not valid".to_owned()),
        };
        let at = step.map_or_else(
            || format!("{field}.chain"),
            |s| format!("{field}.chain[{s}]"),
        );
        error(at, code, message)
    })?;
    if chain.is_empty() || !chain.makes_color() {
        return Err(error(
            format!("{field}.chain"),
            "not_colour",
            "the chain of a rendition must end in a colour step (a gradient or a colour map)",
        ));
    }
    Ok(Rendition::Channel { channel, chain })
}

fn colour_from_text(text: &str) -> Option<[u8; 3]> {
    let digits = text.strip_prefix('#')?;
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some([
        u8::try_from(value >> 16).ok()?,
        u8::try_from((value >> 8) & 0xff).ok()?,
        u8::try_from(value & 0xff).ok()?,
    ])
}

fn colour_text(colour: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", colour[0], colour[1], colour[2])
}

#[allow(clippy::too_many_lines)]
fn mode_from_json(value: &Value, field: &str) -> Result<Mode, RecipeError> {
    let map = object(
        value,
        field,
        &["type", "opacity", "key", "twilightLow", "twilightHigh"],
    )?;
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| error(format!("{field}.type"), "missing", "the mode needs a type"))?;
    let only = |allowed: &[&str]| -> Result<(), RecipeError> {
        if let Some(extra) = map
            .keys()
            .find(|k| k.as_str() != "type" && !allowed.contains(&k.as_str()))
        {
            return Err(error(
                format!("{field}.{extra}"),
                "unknown_member",
                "the member does not belong to this mode",
            ));
        }
        Ok(())
    };
    match kind {
        "blend" => {
            only(&["opacity"])?;
            let opacity = integer(map, "opacity", field)?;
            let opacity = u32::try_from(opacity)
                .ok()
                .filter(|o| *o <= MAX_OPACITY)
                .ok_or_else(|| {
                    error(
                        format!("{field}.opacity"),
                        "parameter",
                        "the opacity is 0 to 10 000 (hundredths of a percent)",
                    )
                })?;
            Ok(Mode::Blend { opacity })
        }
        "layer" => {
            only(&["key"])?;
            let key = map
                .get("key")
                .ok_or_else(|| error(format!("{field}.key"), "missing", "the layer needs a key"))?;
            let key_field = format!("{field}.key");
            let key_map = object(key, &key_field, &["type", "colour", "tolerance"])?;
            match key_map.get("type").and_then(Value::as_str) {
                Some("alpha") => {
                    if key_map.len() != 1 {
                        return Err(error(
                            &key_field,
                            "shape",
                            "the alpha key has no other member",
                        ));
                    }
                    Ok(Mode::Layer { key: Key::Alpha })
                }
                Some("colour") => {
                    let colour = key_map
                        .get("colour")
                        .and_then(Value::as_str)
                        .and_then(colour_from_text)
                        .ok_or_else(|| {
                            error(
                                format!("{key_field}.colour"),
                                "parameter",
                                "the colour is #rrggbb",
                            )
                        })?;
                    let tolerance = integer(key_map, "tolerance", &key_field)?;
                    let tolerance = u8::try_from(tolerance).map_err(|_| {
                        error(
                            format!("{key_field}.tolerance"),
                            "parameter",
                            "the tolerance is 0 to 255",
                        )
                    })?;
                    Ok(Mode::Layer {
                        key: Key::Colour { colour, tolerance },
                    })
                }
                _ => Err(error(
                    format!("{key_field}.type"),
                    "parameter",
                    "the key is `alpha` or `colour`",
                )),
            }
        }
        "dayNight" => {
            only(&["twilightLow", "twilightHigh"])?;
            let in_range = |name: &str| -> Result<i32, RecipeError> {
                let v = integer(map, name, field)?;
                i32::try_from(v)
                    .ok()
                    .filter(|v| (MIN_ELEVATION..=MAX_ELEVATION).contains(v))
                    .ok_or_else(|| {
                        error(
                            format!("{field}.{name}"),
                            "parameter",
                            "the elevation is -18.0 to 90.0 degrees (tenths of a degree)",
                        )
                    })
            };
            let (low, high) = (in_range("twilightLow")?, in_range("twilightHigh")?);
            if low >= high {
                return Err(error(
                    field,
                    "invalid_combination",
                    "the lower elevation of the twilight must be below the upper one",
                ));
            }
            Ok(Mode::DayNight {
                twilight_low: low,
                twilight_high: high,
            })
        }
        _ => Err(error(
            format!("{field}.type"),
            "parameter",
            "the mode is `blend`, `layer` or `dayNight`",
        )),
    }
}

impl Mode {
    /// The mode as JSON.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match self {
            Self::Blend { opacity } => json!({"type": "blend", "opacity": opacity}),
            Self::Layer { key: Key::Alpha } => json!({"type": "layer", "key": {"type": "alpha"}}),
            Self::Layer {
                key: Key::Colour { colour, tolerance },
            } => json!({
                "type": "layer",
                "key": {"type": "colour", "colour": colour_text(*colour), "tolerance": tolerance},
            }),
            Self::DayNight {
                twilight_low,
                twilight_high,
            } => json!({
                "type": "dayNight", "twilightLow": twilight_low, "twilightHigh": twilight_high,
            }),
        }
    }

    fn canonical(&self) -> String {
        match self {
            Self::Blend { opacity } => format!("blend{{opacity={opacity}}}"),
            Self::Layer { key: Key::Alpha } => "layer{key=alpha}".to_owned(),
            Self::Layer {
                key: Key::Colour { colour, tolerance },
            } => format!(
                "layer{{key={},tolerance={tolerance}}}",
                colour_text(*colour)
            ),
            Self::DayNight {
                twilight_low,
                twilight_high,
            } => format!("daynight{{low={twilight_low},high={twilight_high}}}"),
        }
    }
}

impl CompositeRecipe {
    /// Reads a recipe from JSON and checks it, including every step of every chain against
    /// `registry`. Nothing is applied.
    ///
    /// # Errors
    ///
    /// [`RecipeError`] naming the first member at fault.
    pub fn from_json(value: &Value, registry: &Registry) -> Result<Self, RecipeError> {
        let root = crate::compose::ROOT;
        let map = object(
            value,
            root,
            &["schema", "name", "description", "base", "top", "mode"],
        )?;
        if map.get("schema").and_then(Value::as_u64) != Some(SCHEMA) {
            return Err(error(
                "schema",
                "schema",
                "the schema version of the recipe is 1",
            ));
        }
        let name = map
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|n| !n.is_empty() && n.chars().count() <= MAX_NAME_CHARS)
            .ok_or_else(|| error("name", "name", "the name is 1 to 60 characters"))?
            .to_owned();
        let description = match map.get("description") {
            None | Some(Value::Null) => None,
            Some(Value::String(d)) if d.chars().count() <= MAX_DESCRIPTION_CHARS => Some(d.clone()),
            Some(_) => {
                return Err(error(
                    "description",
                    "description",
                    "the description is at most 200 characters",
                ));
            }
        };
        let part = |name: &str| {
            map.get(name)
                .ok_or_else(|| error(name, "missing", "the rendition is needed"))
                .and_then(|v| rendition_from_json(v, name, registry))
        };
        let (base, top) = (part("base")?, part("top")?);
        let mode = mode_from_json(
            map.get("mode")
                .ok_or_else(|| error("mode", "missing", "the mode is needed"))?,
            "mode",
        )?;
        Ok(Self {
            name,
            description,
            base,
            top,
            mode,
        })
    }

    /// The name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The description, when there is one.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The rendition of `part`.
    #[must_use]
    pub fn rendition(&self, part: Part) -> &Rendition {
        match part {
            Part::Base => &self.base,
            Part::Top => &self.top,
        }
    }

    /// The mode.
    #[must_use]
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// The same recipe with another mode (the interface changes the opacity or the twilight of an
    /// example without rewriting its renditions).
    #[must_use]
    pub fn with_mode(&self, mode: Mode) -> Self {
        Self {
            mode,
            ..self.clone()
        }
    }

    /// Every source image the recipe reads, base first.
    #[must_use]
    pub fn slots(&self) -> Vec<Slot> {
        [Part::Base, Part::Top]
            .into_iter()
            .flat_map(|part| {
                self.rendition(part)
                    .slots()
                    .into_iter()
                    .map(move |(role, channel)| Slot {
                        part,
                        role,
                        channel,
                    })
            })
            .collect()
    }

    /// The recipe as JSON, every member present.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("schema".to_owned(), Value::from(SCHEMA));
        out.insert("name".to_owned(), Value::from(self.name.clone()));
        if let Some(d) = &self.description {
            out.insert("description".to_owned(), Value::from(d.clone()));
        }
        out.insert("base".to_owned(), self.base.to_json());
        out.insert("top".to_owned(), self.top.to_json());
        out.insert("mode".to_owned(), self.mode.to_json());
        Value::Object(out)
    }

    /// The canonical text: what the recipe does to the pixels, without the name and description, so
    /// a renamed recipe is the same version.
    #[must_use]
    pub fn canonical(&self) -> String {
        format!(
            "composite@{SCHEMA}|base={}|top={}|mode={}",
            self.base.canonical(),
            self.top.canonical(),
            self.mode.canonical()
        )
    }
}

// ---- matching ----------------------------------------------------------------------------------

/// Why the sources of a composite do not belong together (the codes are those of the composition).
pub use crate::compose::{Mismatch, MismatchReason, SCAN_TOLERANCE_SECONDS};

/// A refusal of [`match_slots`]: the rule, the slot at fault and, for a difference, the slot it was
/// compared with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotMismatch {
    /// The rule that failed.
    pub reason: MismatchReason,
    /// The label of the slot at fault (see [`Slot::label`]).
    pub slot: String,
    /// The slot it was compared with.
    pub against: Option<String>,
}

fn known(text: Option<&String>) -> Option<&str> {
    text.map(|t| t.trim()).filter(|t| !t.is_empty())
}

/// Checks that the source of every slot belongs to the same observation: originals, complete, with
/// a channel, a satellite and a region, the same satellite and region as the first slot, scan times
/// within [`SCAN_TOLERANCE_SECONDS`], and the channel the recipe asks for. The rules are those of
/// the composition of task 104, over any number of sources.
///
/// # Errors
///
/// [`SlotMismatch`] for the first rule that fails.
pub fn match_slots(slots: &[(Slot, SourceFacts)]) -> Result<(), SlotMismatch> {
    let fail = |reason, slot: &Slot, against: Option<&Slot>| SlotMismatch {
        reason,
        slot: slot.label(),
        against: against.map(Slot::label),
    };
    let Some((first_slot, first)) = slots.first() else {
        return Ok(());
    };
    for (slot, fact) in slots {
        let reason = if fact.derived {
            Some(MismatchReason::Derived)
        } else if !fact.complete {
            Some(MismatchReason::Incomplete)
        } else if known(fact.channel.as_ref()).is_none() {
            Some(MismatchReason::MissingChannel)
        } else if known(fact.satellite.as_ref()).is_none() {
            Some(MismatchReason::UnknownSatellite)
        } else if known(fact.region.as_ref()).is_none() {
            Some(MismatchReason::UnknownRegion)
        } else {
            None
        };
        if let Some(reason) = reason {
            return Err(fail(reason, slot, None));
        }
    }
    let same = |a: &str, b: &str| a.trim().eq_ignore_ascii_case(b.trim());
    for (slot, fact) in &slots[1..] {
        if let (Some(a), Some(b)) = (
            known(first.satellite.as_ref()),
            known(fact.satellite.as_ref()),
        ) && !same(a, b)
        {
            return Err(fail(
                MismatchReason::DifferentSatellite,
                slot,
                Some(first_slot),
            ));
        }
    }
    for (slot, fact) in &slots[1..] {
        if let (Some(a), Some(b)) = (known(first.region.as_ref()), known(fact.region.as_ref()))
            && !same(a, b)
        {
            return Err(fail(
                MismatchReason::DifferentRegion,
                slot,
                Some(first_slot),
            ));
        }
    }
    let mut earliest = &slots[0];
    let mut latest = &slots[0];
    for item in &slots[1..] {
        if item.1.time_unix_ms < earliest.1.time_unix_ms {
            earliest = item;
        }
        if item.1.time_unix_ms > latest.1.time_unix_ms {
            latest = item;
        }
    }
    let spread = i128::from(latest.1.time_unix_ms) - i128::from(earliest.1.time_unix_ms);
    if spread > i128::from(SCAN_TOLERANCE_SECONDS) * 1000 {
        return Err(fail(
            MismatchReason::TimeApart,
            &latest.0,
            Some(&earliest.0),
        ));
    }
    for (slot, fact) in slots {
        if !known(fact.channel.as_ref()).is_some_and(|c| same_channel(c, &slot.channel)) {
            return Err(fail(MismatchReason::WrongChannel, slot, None));
        }
    }
    Ok(())
}

// ---- the sun elevation of a pixel --------------------------------------------------------------

/// The sun elevation over an image, sampled on a coarse grid and interpolated bilinearly (the
/// elevation changes by a fraction of a degree over tens of pixels). Values are tenths of a degree;
/// a sample off the disk is [`OFF_DISK`]. A pixel whose four neighbouring samples are all off the
/// disk is off the disk; otherwise the valid samples are averaged with their weights.
#[derive(Clone, Debug)]
pub struct ElevationGrid {
    width: u32,
    height: u32,
    step: u32,
    columns: u32,
    rows: u32,
    values: Vec<i32>,
}

impl ElevationGrid {
    /// The number of samples along each side for an image of `width` by `height` with a sample
    /// every `step` pixels: the pixel `step * i` (the last one clamped to the edge).
    #[must_use]
    pub fn samples_of(width: u32, height: u32, step: u32) -> (u32, u32) {
        let step = step.max(1);
        ((width - 1) / step + 2, (height - 1) / step + 2)
    }

    /// The pixel a sample is taken at: its column and line.
    #[must_use]
    pub fn position(&self, column: u32, row: u32) -> (u32, u32) {
        (
            (column * self.step).min(self.width - 1),
            (row * self.step).min(self.height - 1),
        )
    }

    /// Builds the grid by asking `sample(x, y)` for the elevation (tenths of a degree, `None` off
    /// the disk) of the pixel at each sample position.
    #[must_use]
    pub fn build(
        width: u32,
        height: u32,
        step: u32,
        mut sample: impl FnMut(u32, u32) -> Option<i32>,
    ) -> Self {
        let step = step.max(1);
        let (columns, rows) = Self::samples_of(width, height, step);
        let mut grid = Self {
            width,
            height,
            step,
            columns,
            rows,
            values: Vec::new(),
        };
        let mut values = Vec::with_capacity(columns as usize * rows as usize);
        for row in 0..rows {
            for column in 0..columns {
                let (x, y) = grid.position(column, row);
                values.push(sample(x, y).unwrap_or(OFF_DISK));
            }
        }
        grid.values = values;
        grid
    }

    /// The elevation, in tenths of a degree, at pixel `(x, y)`; `None` off the disk.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> Option<i32> {
        let (x, y) = (x.min(self.width - 1), y.min(self.height - 1));
        let (c0, r0) = (x / self.step, y / self.step);
        let (c1, r1) = ((c0 + 1).min(self.columns - 1), (r0 + 1).min(self.rows - 1));
        let (x0, y0) = self.position(c0, r0);
        let (x1, y1) = self.position(c1, r1);
        let fraction = |p: u32, p0: u32, p1: u32| -> u64 {
            if p1 == p0 {
                0
            } else {
                (u64::from(p - p0) << 16) / u64::from(p1 - p0)
            }
        };
        let (wx, wy) = (fraction(x, x0, x1), fraction(y, y0, y1));
        let mut sum = 0_i128;
        let mut weight = 0_u128;
        for (c, r, w) in [
            (c0, r0, (65_536 - wx) * (65_536 - wy)),
            (c1, r0, wx * (65_536 - wy)),
            (c0, r1, (65_536 - wx) * wy),
            (c1, r1, wx * wy),
        ] {
            let value = self.values[r as usize * self.columns as usize + c as usize];
            if value != OFF_DISK && w > 0 {
                sum += i128::from(value) * i128::from(w);
                weight += u128::from(w);
            }
        }
        if weight == 0 {
            return None;
        }
        let mean = (sum + i128::try_from(weight / 2).unwrap_or(0)) / i128::try_from(weight).ok()?;
        i32::try_from(mean).ok()
    }
}

// ---- the engine --------------------------------------------------------------------------------

/// Why two renditions could not be combined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompositeError {
    /// A rendition is not an 8-bit colour image (RGB or RGBA).
    NotColour(Part),
    /// The renditions have different sizes (they are never stretched).
    Shape,
    /// A day/night merge needs the sun elevation and none was given.
    NoElevation,
    /// A layer keyed on alpha, but the top has no alpha channel.
    NoTransparency,
    /// The result would not be an image.
    Image,
}

fn check_colour(image: &Image, part: Part) -> Result<(), CompositeError> {
    if image.is_color() && image.bits() == 8 {
        Ok(())
    } else {
        Err(CompositeError::NotColour(part))
    }
}

/// Combines `base` and `top` as `mode` says. `elevation` is needed by a day/night merge only.
///
/// The result has the channels of the base (3, or 4 when the base has an alpha channel); the base
/// and the top must be 8-bit RGB or RGBA of the same size.
///
/// # Errors
///
/// [`CompositeError`].
pub fn combine(
    base: &Image,
    top: &Image,
    mode: Mode,
    elevation: Option<&ElevationGrid>,
) -> Result<Image, CompositeError> {
    check_colour(base, Part::Base)?;
    check_colour(top, Part::Top)?;
    if (base.width(), base.height()) != (top.width(), top.height()) {
        return Err(CompositeError::Shape);
    }
    match mode {
        Mode::Blend { opacity } => over(base, top, opacity, None),
        Mode::Layer { key } => {
            if key == Key::Alpha && top.channels() != 4 {
                return Err(CompositeError::NoTransparency);
            }
            over(base, top, MAX_OPACITY, Some(key))
        }
        Mode::DayNight {
            twilight_low,
            twilight_high,
        } => {
            let grid = elevation.ok_or(CompositeError::NoElevation)?;
            day_night(base, top, grid, twilight_low, twilight_high)
        }
    }
}

/// The top over the base (Porter-Duff "over" on straight alpha, in integers).
fn over(
    base: &Image,
    top: &Image,
    opacity: u32,
    key: Option<Key>,
) -> Result<Image, CompositeError> {
    let (bc, tc) = (usize::from(base.channels()), usize::from(top.channels()));
    let denominator = ALPHA_DENOMINATOR;
    let pixels = base.width() as usize * base.height() as usize;
    let mut out = Vec::with_capacity(pixels * bc);
    for (b, t) in base
        .samples()
        .chunks_exact(bc)
        .zip(top.samples().chunks_exact(tc))
    {
        let mut alpha = if tc == 4 { u64::from(t[3]) } else { 255 };
        if let Some(Key::Colour { colour, tolerance }) = key {
            let near = (0..3).all(|k| u16::from(colour[k]).abs_diff(t[k]) <= u16::from(tolerance));
            if near {
                alpha = 0;
            }
        }
        let a = alpha * u64::from(opacity);
        let base_alpha = if bc == 4 { u64::from(b[3]) } else { 255 };
        if a == 0 {
            out.extend_from_slice(b);
        } else if base_alpha == 255 {
            for k in 0..3 {
                let value =
                    (u64::from(b[k]) * (denominator - a) + u64::from(t[k]) * a + denominator / 2)
                        / denominator;
                out.push(u16::try_from(value.min(255)).unwrap_or(255));
            }
            if bc == 4 {
                out.push(255);
            }
        } else {
            let ba = base_alpha * u64::from(MAX_OPACITY);
            let combined = a + ba * (denominator - a) / denominator;
            if combined == 0 {
                out.extend([0, 0, 0, 0]);
                continue;
            }
            for k in 0..3 {
                let numerator = u128::from(t[k]) * u128::from(a) * u128::from(denominator)
                    + u128::from(b[k]) * u128::from(ba) * u128::from(denominator - a);
                let divisor = u128::from(combined) * u128::from(denominator);
                let value = (numerator + divisor / 2) / divisor;
                out.push(u16::try_from(value.min(255)).unwrap_or(255));
            }
            let alpha_out = (combined + u64::from(MAX_OPACITY) / 2) / u64::from(MAX_OPACITY);
            out.push(u16::try_from(alpha_out.min(255)).unwrap_or(255));
        }
    }
    Image::new_color(base.width(), base.height(), base.channels(), out)
        .map_err(|_| CompositeError::Image)
}

/// The weight of the day side, `0..=65 536`, for an elevation in tenths of a degree.
fn day_weight(elevation: Option<i32>, low: i32, high: i32) -> u64 {
    let Some(e) = elevation else {
        return 0;
    };
    if e <= low {
        0
    } else if e >= high {
        65_536
    } else {
        u64::try_from(i64::from(e - low) * 65_536 / i64::from(high - low)).unwrap_or(0)
    }
}

fn day_night(
    day: &Image,
    night: &Image,
    grid: &ElevationGrid,
    low: i32,
    high: i32,
) -> Result<Image, CompositeError> {
    let (dc, nc) = (usize::from(day.channels()), usize::from(night.channels()));
    let channels = if dc == 4 || nc == 4 { 4 } else { 3 };
    let width = day.width() as usize;
    let mut out = Vec::with_capacity(width * day.height() as usize * channels);
    let mut x = 0_u32;
    let mut y = 0_u32;
    for (d, n) in day
        .samples()
        .chunks_exact(dc)
        .zip(night.samples().chunks_exact(nc))
    {
        let w = day_weight(grid.at(x, y), low, high);
        for k in 0..channels {
            let (dv, nv) = if k == 3 {
                (
                    if dc == 4 { u64::from(d[3]) } else { 255 },
                    if nc == 4 { u64::from(n[3]) } else { 255 },
                )
            } else {
                (u64::from(d[k]), u64::from(n[k]))
            };
            let value = (dv * w + nv * (65_536 - w) + 32_768) >> 16;
            out.push(u16::try_from(value.min(255)).unwrap_or(255));
        }
        x += 1;
        if x as usize == width {
            x = 0;
            y += 1;
        }
    }
    Image::new_color(
        day.width(),
        day.height(),
        u8::try_from(channels).unwrap_or(3),
        out,
    )
    .map_err(|_| CompositeError::Image)
}

#[cfg(test)]
mod tests;
