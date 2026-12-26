// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules of automatic enhanced products (task 249) in the `images` section: the master switch
//! `images.enhancedProducts` and the map `images.enhancementRules` (rule identifier → rule). Each
//! rule selects products (satellites, regions, channels, Level 2+ product codes), names a recipe (an
//! operation chain on one channel, a built-in composition such as the false colour, or a built-in
//! composite such as a blend) and options (map overlay, legend band, the wait of a rule of several
//! channels).
//!
//! This crate checks the **shape** of a rule (the keys, the types, the lists and their limits, the
//! names of the kinds, recipe types and colours). Whether the operations of a chain exist with
//! valid parameters and whether a named composition or composite is built in is checked by the
//! Image Manager, which knows the operations (`swr-image::rules`): the API refuses such a rule
//! before it is saved and the runner reports it, never runs it.
//!
//! **Defaults and the easy mode of task 252.** Without `enhancementRules` in the file the default
//! set is used ([`default_rules`]): the enhanced infrared images of channels 07, 08, 09, 13, 14 and
//! 15 (the Goestools gradients), the false colour of the full disk and the two mesoscale regions,
//! and the Level 2+ products in colour, all with the borders (the owner's `goesproc` configuration,
//! whose handlers are those of the GOES-R satellites). The default rules take any satellite: no
//! crate but `swr-satellite` names one, and the images with these channels and regions are those of
//! the GOES-R imagery the broadcast carries. Without `enhancedProducts` the master switch follows the old
//! switches: it is on when `colourFalseColour` or `colourInfrared` is on. When one of them is on and
//! the file has no rules, the default rules follow them too (the false colour rules on the regions
//! that were on when `colourFalseColour` was; the infrared rules when `colourInfrared` was; the
//! Level 2+ rules off, as the easy mode never made them), so an upgraded station keeps making what it
//! made. The old switches are compatibility aliases from then on: once the rules are in the file
//! they decide.

use std::collections::BTreeMap;

use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

/// Most rules.
pub const MAX_ENHANCEMENT_RULES: usize = 32;
/// Longest rule name, in bytes.
pub const MAX_RULE_NAME_BYTES: usize = 64;
/// Most values of one selector list.
pub const MAX_SELECTOR_VALUES: usize = 16;
/// Longest value of a selector, in bytes.
pub const MAX_SELECTOR_BYTES: usize = 32;
/// Most steps of the chain of a rule (the limit of an operation chain).
pub const MAX_RULE_STEPS: usize = 16;
/// Longest identifier of a built-in recipe, in bytes.
pub const MAX_RECIPE_ID_BYTES: usize = 64;
/// Default minutes a rule of several channels waits for the other channels of a scan.
pub const DEFAULT_RULE_WAIT_MINUTES: u32 = 5;
/// Fewest accepted minutes.
pub const MIN_RULE_WAIT_MINUTES: u32 = 1;
/// Most accepted minutes.
pub const MAX_RULE_WAIT_MINUTES: u32 = 60;
/// Frames of the animation of a rule when its entry has no `animationFrames` key: 0 makes none (task
/// 392). A saved rule without the key stays without an animation; the built-in rules carry
/// [`BUILT_IN_RULE_ANIMATION_FRAMES`] explicitly (task 400).
pub const DEFAULT_RULE_ANIMATION_FRAMES: u32 = 0;
/// Frames of the animation every built-in rule makes (task 400), within the limits below.
pub const BUILT_IN_RULE_ANIMATION_FRAMES: u32 = 24;
/// Fewest frames of the animation of a rule, when it makes one.
pub const MIN_RULE_ANIMATION_FRAMES: u32 = 2;
/// Most frames of the animation of a rule.
pub const MAX_RULE_ANIMATION_FRAMES: u32 = 48;
/// Default time one frame of the animation of a rule is shown, in milliseconds.
pub const DEFAULT_RULE_ANIMATION_FRAME_MS: u32 = 500;
/// Shortest time a frame is shown, in milliseconds.
pub const MIN_RULE_ANIMATION_FRAME_MS: u32 = 100;
/// Longest time a frame is shown, in milliseconds.
pub const MAX_RULE_ANIMATION_FRAME_MS: u32 = 2000;
/// Default minutes between the scans a rule may combine: one scan only (task 446).
pub const DEFAULT_RULE_NEIGHBOUR_MINUTES: u32 = 0;
/// Most minutes between the scans a rule may combine.
pub const MAX_RULE_NEIGHBOUR_MINUTES: u32 = 15;
/// The keys a rule may have.
pub const RULE_KEYS: [&str; 15] = [
    "name",
    "enabled",
    "kind",
    "satellites",
    "regions",
    "channels",
    "products",
    "recipe",
    "overlay",
    "legend",
    "waitMinutes",
    "neighbourMinutes",
    "animationFrames",
    "animationFrameMs",
    "description",
];
/// The keys of an overlay.
pub const OVERLAY_KEYS: [&str; 4] = ["borders", "states", "grid", "colour"];
/// The colours of the overlay lines.
pub const OVERLAY_COLOURS: [&str; 3] = ["white", "black", "gray"];
/// The regions of the default rules.
pub const DEFAULT_REGIONS: [&str; 3] = ["FD", "M1", "M2"];

/// The product kind of the outputs of a rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleKind {
    /// One channel through a chain (a gradient, a colour table).
    Enhanced,
    /// The false colour of two channels of one scan.
    FalseColour,
    /// A blend, a layer or a day/night merge of two renditions of one scan.
    Composite,
}

impl RuleKind {
    /// The accepted names.
    pub const NAMES: [&'static str; 3] = ["enhanced", "false-colour", "composite"];

    /// The name written in the file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Enhanced => "enhanced",
            Self::FalseColour => "false-colour",
            Self::Composite => "composite",
        }
    }

    /// The kind with this name.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "enhanced" => Some(Self::Enhanced),
            "false-colour" => Some(Self::FalseColour),
            "composite" => Some(Self::Composite),
            _ => None,
        }
    }
}

/// What a rule makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleRecipe {
    /// An operation chain on each selected product (`{"type": "chain", "steps": [...]}`): the steps
    /// as the enhancement API writes them.
    Chain(Vec<Value>),
    /// A built-in composition of several channels of one scan (`{"type": "composition", "example":
    /// "false-colour-fc"}`).
    Composition(String),
    /// A built-in composite of two renditions of one scan (`{"type": "composite", "example": ...}`).
    Composite(String),
}

impl RuleRecipe {
    /// The accepted `type` names.
    pub const TYPES: [&'static str; 3] = ["chain", "composition", "composite"];

    /// The recipe as written in the file.
    #[must_use]
    pub fn to_value(&self) -> Value {
        match self {
            Self::Chain(steps) => json!({"type": "chain", "steps": steps}),
            Self::Composition(id) => json!({"type": "composition", "example": id}),
            Self::Composite(id) => json!({"type": "composite", "example": id}),
        }
    }

    fn from_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        match map.get("type")?.as_str()? {
            "chain" => Some(Self::Chain(map.get("steps")?.as_array()?.clone())),
            "composition" => Some(Self::Composition(map.get("example")?.as_str()?.to_owned())),
            "composite" => Some(Self::Composite(map.get("example")?.as_str()?.to_owned())),
            _ => None,
        }
    }
}

/// The map layers a rule burns into its outputs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOverlay {
    /// Country borders, coastlines and lakes.
    pub borders: bool,
    /// State and province lines.
    pub states: bool,
    /// A latitude and longitude grid.
    pub grid: bool,
    /// `white`, `black` or `gray`.
    pub colour: String,
}

impl RuleOverlay {
    fn to_value(&self) -> Value {
        json!({
            "borders": self.borders,
            "states": self.states,
            "grid": self.grid,
            "colour": self.colour,
        })
    }

    fn from_value(value: &Value) -> Option<Self> {
        let map = value.as_object()?;
        let flag = |key: &str| match map.get(key) {
            None => Some(false),
            Some(value) => value.as_bool(),
        };
        Some(Self {
            borders: flag("borders")?,
            states: flag("states")?,
            grid: flag("grid")?,
            colour: match map.get("colour") {
                None => "white".to_owned(),
                Some(value) => value.as_str()?.to_owned(),
            },
        })
    }
}

/// One rule; its identifier is its key in `images.enhancementRules`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnhancementRule {
    /// Name shown to the operator.
    pub name: String,
    /// Whether the rule runs (with the master switch on).
    pub enabled: bool,
    /// The product kind of its outputs.
    pub kind: RuleKind,
    /// Only products of these satellites (profile identifiers, `goes-19`); empty: any.
    pub satellites: Vec<String>,
    /// Only products of these regions (`FD`, `M1`, `M2`); empty: any.
    pub regions: Vec<String>,
    /// For a chain: only these channels (`13`); empty: any. Not used by a recipe of several
    /// channels, whose channels are those of the recipe.
    pub channels: Vec<String>,
    /// For a chain: only these Level 2+ product codes (`ACHT`, the `image.product` of the record);
    /// empty: any.
    pub products: Vec<String>,
    /// What it makes.
    pub recipe: RuleRecipe,
    /// The map layers burned into its outputs; `None`: no overlay.
    pub overlay: Option<RuleOverlay>,
    /// Whether the outputs carry the legend and caption band (task 248).
    pub legend: bool,
    /// Minutes a rule of several channels waits for the other channels of a scan.
    pub wait_minutes: u32,
    /// Task 446: for a composition, how many minutes away the other channels may be when the scan itself
    /// does not have them once the wait is over; `0`: one scan only.
    pub neighbour_minutes: u32,
    /// Task 392: the animation of the last N outputs of the rule, made after each new output; `0`:
    /// none.
    pub animation_frames: u32,
    /// Task 392: how long one frame of that animation is shown, in milliseconds.
    pub animation_frame_ms: u32,
    /// An optional note for the operator.
    pub description: Option<String>,
}

impl EnhancementRule {
    /// The rule as written in the file.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("name".to_owned(), Value::from(self.name.clone()));
        map.insert("enabled".to_owned(), Value::Bool(self.enabled));
        map.insert("kind".to_owned(), Value::from(self.kind.name()));
        for (key, list) in [
            ("satellites", &self.satellites),
            ("regions", &self.regions),
            ("channels", &self.channels),
            ("products", &self.products),
        ] {
            map.insert(key.to_owned(), Value::from(list.clone()));
        }
        map.insert("recipe".to_owned(), self.recipe.to_value());
        map.insert(
            "overlay".to_owned(),
            self.overlay
                .as_ref()
                .map_or(Value::Null, RuleOverlay::to_value),
        );
        map.insert("legend".to_owned(), Value::Bool(self.legend));
        map.insert("waitMinutes".to_owned(), Value::from(self.wait_minutes));
        if self.neighbour_minutes > 0 {
            map.insert(
                "neighbourMinutes".to_owned(),
                Value::from(self.neighbour_minutes),
            );
        }
        if self.animation_frames > 0 {
            map.insert(
                "animationFrames".to_owned(),
                Value::from(self.animation_frames),
            );
            map.insert(
                "animationFrameMs".to_owned(),
                Value::from(self.animation_frame_ms),
            );
        }
        if let Some(description) = &self.description {
            map.insert("description".to_owned(), Value::from(description.clone()));
        }
        Value::Object(map)
    }
}

impl Serialize for EnhancementRule {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.to_value().serialize(serializer)
    }
}

/// The rules of `images.enhancementRules` from a value that passed validation; `None` when it does
/// not have the expected shape.
pub(crate) fn rules_from_value(value: &Value) -> Option<BTreeMap<String, EnhancementRule>> {
    value
        .as_object()?
        .iter()
        .map(|(id, entry)| Some((id.clone(), rule_from_value(entry.as_object()?)?)))
        .collect()
}

/// One rule from an object that passed validation.
fn rule_from_value(entry: &Map<String, Value>) -> Option<EnhancementRule> {
    let list = |key: &str| -> Option<Vec<String>> {
        match entry.get(key) {
            None | Some(Value::Null) => Some(Vec::new()),
            Some(Value::Array(items)) => items
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect(),
            Some(_) => None,
        }
    };
    Some(EnhancementRule {
        name: entry.get("name")?.as_str()?.to_owned(),
        enabled: match entry.get("enabled") {
            None => false,
            Some(value) => value.as_bool()?,
        },
        kind: RuleKind::parse(entry.get("kind")?.as_str()?)?,
        satellites: list("satellites")?,
        regions: list("regions")?,
        channels: list("channels")?,
        products: list("products")?,
        recipe: RuleRecipe::from_value(entry.get("recipe")?)?,
        overlay: match entry.get("overlay") {
            None | Some(Value::Null) => None,
            Some(value) => Some(RuleOverlay::from_value(value)?),
        },
        legend: match entry.get("legend") {
            None => false,
            Some(value) => value.as_bool()?,
        },
        wait_minutes: match entry.get("waitMinutes") {
            None => DEFAULT_RULE_WAIT_MINUTES,
            Some(value) => u32::try_from(value.as_u64()?).ok()?,
        },
        neighbour_minutes: match entry.get("neighbourMinutes") {
            None | Some(Value::Null) => DEFAULT_RULE_NEIGHBOUR_MINUTES,
            Some(value) => u32::try_from(value.as_u64()?).ok()?,
        },
        animation_frames: match entry.get("animationFrames") {
            None | Some(Value::Null) => DEFAULT_RULE_ANIMATION_FRAMES,
            Some(value) => u32::try_from(value.as_u64()?).ok()?,
        },
        animation_frame_ms: match entry.get("animationFrameMs") {
            None | Some(Value::Null) => DEFAULT_RULE_ANIMATION_FRAME_MS,
            Some(value) => u32::try_from(value.as_u64()?).ok()?,
        },
        description: match entry.get("description") {
            None | Some(Value::Null) => None,
            Some(value) => Some(value.as_str()?.to_owned()),
        },
    })
}

fn owned(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

fn overlay(colour: &str) -> RuleOverlay {
    RuleOverlay {
        borders: true,
        states: true,
        grid: false,
        colour: colour.to_owned(),
    }
}

fn gradient(preset: &str) -> RuleRecipe {
    RuleRecipe::Chain(vec![
        json!({"id": "gradient", "parameters": {"preset": preset}}),
    ])
}

/// The rules of tasks 380 and 381 (the `USRadioguy` tables and composites), added to `rules`; `base`
/// makes a rule as the other default rules are made.
fn add_usradioguy_rules(
    rules: &mut BTreeMap<String, EnhancementRule>,
    base: &dyn Fn(&str, RuleKind, RuleRecipe) -> EnhancementRule,
) {
    // The USRadioguy edition of Goestools (task 380): the full disk only, so the extra files are six
    // per GOES full disk (three tables, the channel 02 curve, GeoColor and GeoFusion) and four per
    // Himawari-9 full disk, not one set per mesoscale minute; the regions are editable.
    let usradioguy =
        |name: &str, kind: RuleKind, recipe: RuleRecipe, satellites: &[&str]| EnhancementRule {
            satellites: owned(satellites),
            regions: owned(&["FD"]),
            ..base(name, kind, recipe)
        };
    let goes = ["goes-19", "goes-18"];
    for (id, name, example) in [
        (
            "fc-usradioguy",
            "False colour, USRadioguy table (day)",
            "false-colour-usradioguy",
        ),
        (
            "fc-usradioguy-night",
            "False colour, USRadioguy night table",
            "false-colour-usradioguy-night",
        ),
        (
            "fc-usradioguy-natural",
            "False colour, USRadioguy natural table",
            "false-colour-usradioguy-natural",
        ),
        // Task 381: the land in the colour of the season, and the cold cloud tops over it.
        ("usrg-geocolor", "USRG GeoColor", "usrg-geocolor"),
        ("usrg-geofusion", "USRG GeoFusion", "usrg-geofusion"),
    ] {
        rules.insert(
            id.to_owned(),
            usradioguy(
                name,
                RuleKind::FalseColour,
                RuleRecipe::Composition(example.to_owned()),
                &goes,
            ),
        );
    }
    // Task 446: the relay often sends channels 2 and 13 of full disks 10 minutes apart.
    if let Some(rule) = rules.get_mut("usrg-geocolor") {
        rule.neighbour_minutes = 10;
    }
    for (id, name, example) in [
        (
            "fc-himawari9",
            "False colour, Himawari-9 table (day)",
            "false-colour-himawari9",
        ),
        (
            "fc-himawari9-night",
            "False colour, Himawari-9 night table",
            "false-colour-himawari9-night",
        ),
        (
            "usrg-geocolor-himawari9",
            "USRG GeoColor, Himawari-9",
            "usrg-geocolor-himawari9",
        ),
        (
            "usrg-geofusion-himawari9",
            "USRG GeoFusion, Himawari-9",
            "usrg-geofusion-himawari9",
        ),
    ] {
        rules.insert(
            id.to_owned(),
            usradioguy(
                name,
                RuleKind::FalseColour,
                RuleRecipe::Composition(example.to_owned()),
                &["himawari-9"],
            ),
        );
    }
    rules.insert(
        "ch02-usradioguy".to_owned(),
        EnhancementRule {
            channels: owned(&["2"]),
            ..usradioguy(
                "Channel 02, USRadioguy curve",
                RuleKind::Enhanced,
                RuleRecipe::Chain(vec![
                    json!({"id": "lut", "parameters": {"preset": "usradioguy-ch02"}}),
                ]),
                &goes,
            )
        },
    );
}

/// The default rule set, equal in effect to the owner's Goestools configuration
/// (`goes_config_samples/goesproc-goesr.conf`) and the Level 2+ colouring of `GOESnoncmip.conf`,
/// every rule enabled (the master switch decides whether any runs). Borders and state lines on all of
/// them, as the `[[handler.map]]` entries of that configuration; on the Level 2+ products in the
/// colour that file uses (black on SST, LST, DSI and TPW; white on RRQPE, ACHT and ACHA).
#[must_use]
pub fn default_rules() -> BTreeMap<String, EnhancementRule> {
    let mut rules = BTreeMap::new();
    let base = |name: &str, kind: RuleKind, recipe: RuleRecipe| EnhancementRule {
        name: name.to_owned(),
        enabled: true,
        kind,
        satellites: Vec::new(),
        regions: owned(&DEFAULT_REGIONS),
        channels: Vec::new(),
        products: Vec::new(),
        recipe,
        overlay: Some(overlay("white")),
        legend: false,
        wait_minutes: DEFAULT_RULE_WAIT_MINUTES,
        neighbour_minutes: DEFAULT_RULE_NEIGHBOUR_MINUTES,
        animation_frames: BUILT_IN_RULE_ANIMATION_FRAMES,
        animation_frame_ms: DEFAULT_RULE_ANIMATION_FRAME_MS,
        description: None,
    };
    for (channel, preset) in [
        ("07", "goestools-ch07"),
        ("08", "goestools-wv"),
        ("09", "goestools-wv"),
        ("13", "goestools-ir"),
        ("14", "goestools-ir"),
        ("15", "goestools-ir"),
    ] {
        let number = channel.trim_start_matches('0');
        rules.insert(
            format!("ch{channel}-enhanced"),
            EnhancementRule {
                channels: vec![number.to_owned()],
                ..base(
                    &format!("Channel {channel} enhanced"),
                    RuleKind::Enhanced,
                    gradient(preset),
                )
            },
        );
    }
    rules.insert(
        "fc".to_owned(),
        base(
            "False colour (FC)",
            RuleKind::FalseColour,
            RuleRecipe::Composition("false-colour-fc".to_owned()),
        ),
    );
    add_usradioguy_rules(&mut rules, &base);
    for (product, preset, colour, label) in [
        ("SST", "l2-sst", "black", "sea surface temperature"),
        ("LST", "l2-lst", "black", "land surface temperature"),
        ("DSI", "l2-dsi-cape", "black", "CAPE"),
        ("TPW", "l2-tpw", "black", "total precipitable water"),
        ("RRQPE", "l2-rrqpe", "white", "rainfall rate"),
        ("ACHT", "l2-acht", "white", "cloud top temperature"),
        ("ACHA", "l2-acha", "white", "cloud top height"),
    ] {
        rules.insert(
            format!("l2-{}", product.to_ascii_lowercase()),
            EnhancementRule {
                products: vec![product.to_owned()],
                overlay: Some(overlay(colour)),
                ..base(
                    &format!("Level 2+ {label} ({product})"),
                    RuleKind::Enhanced,
                    gradient(preset),
                )
            },
        );
    }
    rules
}

/// The built-in rules a station does not have, by id (task 398): the default rules whose id is not in
/// `saved`. A rule the owner deleted counts as missing; a rule the owner edited is never in the answer
/// because its id is present. Each comes with the built-in's own `enabled` and settings. This is the
/// single place that decides what a missing built-in looks like when it is added.
#[must_use]
pub fn missing_default_rules<'a>(
    saved: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, EnhancementRule> {
    let mut rules = default_rules();
    for id in saved {
        rules.remove(id);
    }
    rules
}

/// The saved built-in rules that are still the built-in as it was before task 400 (identical to it
/// except for having no animation), by id (task 400): the ones the **Add missing built-in rules** action
/// offers to give the built-in animation. A rule the owner edited in any other way (name, selectors,
/// recipe, overlay, on/off state, wait) is never in the answer; a rule with an animation is not either.
/// An unedited rule on which the owner switched the animation off cannot be told from one that never
/// had it, so it is offered too (the owner confirms; the confirmation says so).
#[must_use]
pub fn animation_upgradable_rules(saved: &Map<String, Value>) -> Vec<String> {
    let built_in = default_rules();
    saved
        .iter()
        .filter_map(|(id, value)| {
            let wanted = built_in.get(id)?;
            let rule = rule_from_value(value.as_object()?)?;
            let before = EnhancementRule {
                animation_frames: DEFAULT_RULE_ANIMATION_FRAMES,
                animation_frame_ms: rule.animation_frame_ms,
                // Newer than the animation (task 446): an old entry does not have it.
                neighbour_minutes: rule.neighbour_minutes,
                ..wanted.clone()
            };
            (rule.animation_frames == DEFAULT_RULE_ANIMATION_FRAMES && rule == before)
                .then(|| id.clone())
        })
        .collect()
}

/// The animation settings a built-in rule carries, as the keys of its saved entry (task 400).
#[must_use]
pub fn built_in_animation_keys(id: &str) -> Option<(u32, u32)> {
    default_rules()
        .get(id)
        .map(|rule| (rule.animation_frames, rule.animation_frame_ms))
}

/// The default rules of tasks 380 and 381 (the `USRadioguy` edition), which the easy mode never made.
const USRADIOGUY_RULES: [&str; 10] = [
    "fc-usradioguy",
    "fc-usradioguy-night",
    "fc-usradioguy-natural",
    "fc-himawari9",
    "fc-himawari9-night",
    "ch02-usradioguy",
    "usrg-geocolor",
    "usrg-geofusion",
    "usrg-geocolor-himawari9",
    "usrg-geofusion-himawari9",
];

/// The default rule set following the switches of the easy mode of task 252 (see the module):
/// every default rule enabled when neither switch is on, else only what the easy mode made.
#[must_use]
pub fn default_rules_following(
    false_colour: bool,
    infrared: bool,
    regions: [bool; 3],
    wait_minutes: u32,
) -> BTreeMap<String, EnhancementRule> {
    let mut rules = default_rules();
    if !(false_colour || infrared) {
        return rules;
    }
    let kept: Vec<String> = DEFAULT_REGIONS
        .iter()
        .zip(regions)
        .filter(|(_, on)| *on)
        .map(|(region, _)| (*region).to_owned())
        .collect();
    for (id, rule) in &mut rules {
        if USRADIOGUY_RULES.contains(&id.as_str()) {
            // What the easy mode never made stays off (the rule can be switched on), on its own regions.
            rule.enabled = false;
            continue;
        }
        rule.enabled = match rule.kind {
            RuleKind::FalseColour => false_colour,
            RuleKind::Enhanced if id.starts_with("ch") => infrared,
            _ => false,
        };
        if rule.kind != RuleKind::Enhanced || id.starts_with("ch") {
            rule.regions.clone_from(&kept);
        }
        if rule.kind == RuleKind::FalseColour {
            rule.wait_minutes = wait_minutes;
        }
    }
    rules
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_set_round_trips_and_mirrors_the_goestools_configuration() {
        let rules = default_rules();
        assert_eq!(rules.len(), 24);
        let value = serde_json::to_value(&rules).unwrap();
        assert_eq!(rules_from_value(&value).unwrap(), rules);
        let ch13 = &rules["ch13-enhanced"];
        assert_eq!(ch13.channels, ["13"]);
        assert_eq!(ch13.recipe, gradient("goestools-ir"));
        assert!(ch13.overlay.as_ref().is_some_and(|o| o.borders && o.states));
        assert_eq!(rules["ch08-enhanced"].recipe, gradient("goestools-wv"));
        assert_eq!(
            rules["fc"].recipe,
            RuleRecipe::Composition("false-colour-fc".to_owned())
        );
        assert_eq!(rules["fc"].regions, ["FD", "M1", "M2"]);
        assert_eq!(rules["l2-acht"].products, ["ACHT"]);
        assert_eq!(rules["l2-sst"].overlay.as_ref().unwrap().colour, "black");
        assert!(rules.values().all(|rule| rule.enabled));
    }

    #[test]
    fn every_built_in_rule_makes_the_animation_within_the_limits_of_task_392() {
        let rules = default_rules();
        for (id, rule) in &rules {
            assert_eq!(
                rule.animation_frames, BUILT_IN_RULE_ANIMATION_FRAMES,
                "{id}"
            );
            assert!(
                (MIN_RULE_ANIMATION_FRAMES..=MAX_RULE_ANIMATION_FRAMES)
                    .contains(&rule.animation_frames),
                "{id}"
            );
            assert_eq!(
                rule.animation_frame_ms, DEFAULT_RULE_ANIMATION_FRAME_MS,
                "{id}"
            );
            let value = rule.to_value();
            assert_eq!(value["animationFrames"], 24, "{id}");
            assert_eq!(value["animationFrameMs"], 500, "{id}");
        }
        // A saved entry without the keys is read as before: no animation (nothing changes silently).
        let mut old = rules["fc"].to_value();
        let map = old.as_object_mut().unwrap();
        map.remove("animationFrames");
        map.remove("animationFrameMs");
        let read = rule_from_value(old.as_object().unwrap()).unwrap();
        assert_eq!(read.animation_frames, DEFAULT_RULE_ANIMATION_FRAMES);
    }

    #[test]
    fn the_missing_rules_and_the_restored_ones_carry_the_animation() {
        let missing = missing_default_rules(["fc"]);
        assert!(!missing.contains_key("fc"));
        assert!(missing.values().all(|rule| rule.animation_frames == 24));
    }

    #[test]
    fn only_geocolor_takes_the_neighbouring_scan_and_an_old_entry_does_not() {
        let rules = default_rules();
        for (id, rule) in &rules {
            let minutes = if id == "usrg-geocolor" { 10 } else { 0 };
            assert_eq!(rule.neighbour_minutes, minutes, "{id}");
            assert_eq!(
                rule.to_value().get("neighbourMinutes").is_some(),
                minutes > 0
            );
        }
        // An entry saved before task 446 keeps one scan, and is still offered the animation.
        let mut saved = saved_without_animation();
        let old = saved["usrg-geocolor"].as_object_mut().unwrap();
        old.remove("neighbourMinutes");
        assert_eq!(rule_from_value(old).unwrap().neighbour_minutes, 0);
        assert!(animation_upgradable_rules(&saved).contains(&"usrg-geocolor".to_owned()));
    }

    fn saved_without_animation() -> Map<String, Value> {
        let mut saved = Map::new();
        for (id, rule) in default_rules() {
            let mut value = rule.to_value();
            let map = value.as_object_mut().unwrap();
            map.remove("animationFrames");
            map.remove("animationFrameMs");
            saved.insert(id, value);
        }
        saved
    }

    #[test]
    fn only_unedited_built_in_rules_without_the_animation_are_offered_it() {
        let mut saved = saved_without_animation();
        assert_eq!(animation_upgradable_rules(&saved).len(), 24);
        // Edited: another recipe, switched off, renamed, another region.
        saved.get_mut("fc").unwrap()["enabled"] = json!(false);
        saved.get_mut("ch13-enhanced").unwrap()["name"] = json!("My channel 13");
        saved.get_mut("ch14-enhanced").unwrap()["regions"] = json!(["M1"]);
        // Already animated (the owner's own value, 6 frames): left alone.
        saved.get_mut("ch15-enhanced").unwrap()["animationFrames"] = json!(6);
        // The owner's own rule is not a built-in.
        let own = saved["ch08-enhanced"].clone();
        saved.insert("own-rule".to_owned(), own);
        let offered = animation_upgradable_rules(&saved);
        assert_eq!(offered.len(), 20);
        for id in [
            "fc",
            "ch13-enhanced",
            "ch14-enhanced",
            "ch15-enhanced",
            "own-rule",
        ] {
            assert!(!offered.contains(&id.to_owned()), "{id}");
        }
        assert_eq!(built_in_animation_keys("fc"), Some((24, 500)));
        assert_eq!(built_in_animation_keys("own-rule"), None);
    }

    #[test]
    fn the_usradioguy_rules_are_on_by_default_for_the_full_disk_and_the_right_satellites() {
        let rules = default_rules();
        for id in USRADIOGUY_RULES {
            let rule = &rules[id];
            assert!(rule.enabled, "{id}");
            assert_eq!(rule.regions, ["FD"], "{id}");
            let himawari = id.contains("himawari9");
            assert_eq!(
                rule.satellites,
                if himawari {
                    vec!["himawari-9"]
                } else {
                    vec!["goes-19", "goes-18"]
                },
                "{id}"
            );
        }
        assert_eq!(
            rules["fc-usradioguy-night"].recipe,
            RuleRecipe::Composition("false-colour-usradioguy-night".to_owned())
        );
        assert_eq!(
            rules["ch02-usradioguy"].recipe,
            RuleRecipe::Chain(vec![
                json!({"id": "lut", "parameters": {"preset": "usradioguy-ch02"}})
            ])
        );
        assert_eq!(rules["ch02-usradioguy"].channels, ["2"]);
        assert!(rules.len() <= MAX_ENHANCEMENT_RULES);
    }

    #[test]
    fn the_missing_built_in_rules_are_the_default_ids_the_station_lacks() {
        let all = default_rules();
        assert!(missing_default_rules(all.keys().map(String::as_str)).is_empty());
        let missing = missing_default_rules(["fc", "own-rule", "ch13-enhanced"]);
        assert_eq!(missing.len(), all.len() - 2);
        assert!(!missing.contains_key("fc") && !missing.contains_key("own-rule"));
        assert_eq!(missing["ch07-enhanced"], all["ch07-enhanced"]);
        assert_eq!(missing_default_rules([]).len(), all.len());
    }

    #[test]
    fn the_easy_mode_does_not_switch_the_usradioguy_rules_on_or_change_their_regions() {
        let rules = default_rules_following(true, true, [true, false, true], 9);
        for id in USRADIOGUY_RULES {
            assert!(!rules[id].enabled, "{id}");
            assert_eq!(rules[id].regions, ["FD"], "{id}");
        }
    }

    #[test]
    fn the_defaults_follow_the_switches_of_the_easy_mode() {
        assert_eq!(
            default_rules_following(false, false, [true; 3], 5),
            default_rules()
        );
        let rules = default_rules_following(true, false, [true, false, true], 9);
        assert!(rules["fc"].enabled);
        assert_eq!(rules["fc"].regions, ["FD", "M2"]);
        assert_eq!(rules["fc"].wait_minutes, 9);
        assert!(!rules["ch13-enhanced"].enabled);
        assert!(!rules["l2-acht"].enabled);
        let rules = default_rules_following(false, true, [true; 3], 5);
        assert!(!rules["fc"].enabled);
        assert!(rules["ch07-enhanced"].enabled && rules["ch15-enhanced"].enabled);
    }

    #[test]
    fn a_minimal_rule_takes_the_defaults_of_its_options() {
        let value = json!({"a": {"name": "A", "kind": "enhanced",
            "recipe": {"type": "chain", "steps": [{"id": "invert"}]}}});
        let rules = rules_from_value(&value).unwrap();
        let rule = &rules["a"];
        assert!(!rule.enabled);
        assert!(rule.satellites.is_empty() && rule.overlay.is_none() && !rule.legend);
        assert_eq!(rule.wait_minutes, DEFAULT_RULE_WAIT_MINUTES);
        for bad in [
            json!({"a": {"name": "A", "kind": "other", "recipe": {"type": "chain", "steps": []}}}),
            json!({"a": {"name": "A", "kind": "enhanced", "recipe": {"type": "nothing"}}}),
            json!({"a": {"name": "A", "kind": "enhanced"}}),
        ] {
            assert_eq!(rules_from_value(&bad), None, "{bad}");
        }
    }
}
