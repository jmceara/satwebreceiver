// SPDX-License-Identifier: GPL-3.0-or-later

//! The rules of automatic enhanced products (task 249), as the Image Manager reads them: what a rule
//! selects and what it makes, checked against the operations and the built-in recipes of this build.
//!
//! A rule arrives as the JSON the configuration writes (`images.enhancementRules`, whose shape
//! `swr-config` checks); [`Rule::from_value`] reads it and [`Rule::prepare`] turns it into the work
//! of the runner ([`Prepared`]): an operation chain on one product, or a built-in composition or
//! composite of several channels of one scan, each followed by the **finish** of the rule (the map
//! overlay and the legend band). A rule whose chain names an unknown operation, a parameter out of
//! its limits, or a built-in recipe that does not exist is refused with the member at fault
//! ([`RuleError`]); the API refuses such a rule before it is saved and the runner counts it as
//! failed, never runs it.
//!
//! **Selection.** A chain rule selects a complete original image whose satellite, region, channel and
//! Level 2+ product code (the `image.product` of its record, `ACHT`) are among those it lists (an
//! empty list selects any value; a product without the attribute is selected only by an empty list).
//! A rule of several channels is triggered by any complete original of one of its channels in the
//! satellites and regions it lists; the other channels of the scan are found by the rules of the
//! composition (task 104).

use std::time::Duration;

use serde_json::{Value, json};
use swr_image_proc::compose::{Recipe, SCAN_TOLERANCE_SECONDS, same_channel};
use swr_image_proc::composite::CompositeRecipe;
use swr_image_proc::{Chain, Registry};

use crate::enhance::{Output, RuleTag};

/// Most minutes a rule of several channels waits.
pub const MAX_WAIT_MINUTES: u64 = 60;
/// Most frames of the animation of a rule (the configuration limit, task 392).
pub const MAX_ANIMATION_FRAMES: u64 = 48;
/// Default time of a frame of the animation of a rule, in milliseconds.
const DEFAULT_FRAME_MS: u64 = 500;
/// Shortest and longest time of a frame, in milliseconds.
const MIN_FRAME_MS: u64 = 100;
const MAX_FRAME_MS: u64 = 2000;
/// Most minutes between the scans a rule may combine (the configuration limit, task 446).
pub const MAX_NEIGHBOUR_MINUTES: u64 = 15;

/// What a rule makes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecipeSpec {
    /// An operation chain (the steps as the enhancement API writes them).
    Chain(Value),
    /// A built-in composition, by identifier.
    Composition(String),
    /// A built-in composite, by identifier.
    Composite(String),
}

/// The map overlay of a rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OverlaySpec {
    /// Country borders, coastlines and lakes.
    pub borders: bool,
    /// State and province lines.
    pub states: bool,
    /// A latitude and longitude grid.
    pub grid: bool,
    /// `white`, `black` or `gray`.
    pub colour: String,
}

/// The animation a rule asks for (`animationFrames` from 2, `animationFrameMs`), `None` when it asks for none.
fn animation_of(map: &serde_json::Map<String, Value>) -> Option<AnimationSpec> {
    let frames = map
        .get("animationFrames")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(MAX_ANIMATION_FRAMES);
    let frame_ms = map
        .get("animationFrameMs")
        .and_then(Value::as_u64)
        .unwrap_or(DEFAULT_FRAME_MS)
        .clamp(MIN_FRAME_MS, MAX_FRAME_MS);
    (frames >= 2).then(|| AnimationSpec {
        frames: u32::try_from(frames).unwrap_or(2),
        frame_ms: u32::try_from(frame_ms).unwrap_or(500),
    })
}

/// One rule.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    /// The identifier: the product line of its outputs.
    pub id: String,
    /// The name shown to the operator.
    pub name: String,
    /// Whether it runs.
    pub enabled: bool,
    /// The product kind of its outputs.
    pub kind: String,
    /// Satellites it selects (empty: any).
    pub satellites: Vec<String>,
    /// Regions it selects (empty: any).
    pub regions: Vec<String>,
    /// Channels a chain rule selects (empty: any).
    pub channels: Vec<String>,
    /// Level 2+ product codes a chain rule selects (empty: any).
    pub products: Vec<String>,
    /// What it makes.
    pub recipe: RecipeSpec,
    /// The map overlay; `None`: none.
    pub overlay: Option<OverlaySpec>,
    /// Whether the outputs carry the legend and caption band.
    pub legend: bool,
    /// How long a rule of several channels waits for the other channels of a scan.
    pub wait: Duration,
    /// Task 446: how far in time the other channels may be when the scan itself does not have them once
    /// the wait is over; `None`: one scan only. For a composition.
    pub neighbour: Option<Duration>,
    /// Task 392: the animation of the last N outputs (2 to 48) made after each new output; `None`:
    /// the rule makes none.
    pub animation: Option<AnimationSpec>,
}

/// The animation a rule makes of its own outputs (task 392).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationSpec {
    /// The frames: the newest outputs of one product line of the rule.
    pub frames: u32,
    /// How long one frame is shown, in milliseconds.
    pub frame_ms: u32,
}

/// Why a rule cannot run: the member at fault (`recipe.steps[1]`, `recipe.example`) and the reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleError {
    /// The member at fault.
    pub field: String,
    /// The reason, in words.
    pub reason: String,
}

impl RuleError {
    fn new(field: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            reason: reason.into(),
        }
    }
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.field, self.reason)
    }
}

/// The work of a prepared rule.
#[derive(Clone, Debug)]
pub enum Work {
    /// A chain on one product; the finish is part of the chain.
    Chain(Chain),
    /// A built-in composition of several channels.
    Composition(Recipe),
    /// A built-in composite of two renditions.
    Composite(CompositeRecipe),
}

/// A rule checked and ready to run.
#[derive(Clone, Debug)]
pub struct Prepared {
    /// The rule.
    pub rule: Rule,
    /// What it does.
    pub work: Work,
    /// The finish and the label of a version of several sources.
    pub output: Output,
}

impl Prepared {
    /// The tag every output of the rule carries.
    #[must_use]
    pub fn tag(&self) -> RuleTag {
        RuleTag {
            id: self.rule.id.clone(),
            kind: self.rule.kind.clone(),
        }
    }

    /// The channels of a rule of several channels (empty for a chain rule).
    #[must_use]
    pub fn channels(&self) -> Vec<String> {
        match &self.work {
            Work::Chain(_) => Vec::new(),
            Work::Composition(recipe) => recipe.channels().into_iter().map(str::to_owned).collect(),
            Work::Composite(recipe) => {
                let mut out: Vec<String> = Vec::new();
                for slot in recipe.slots() {
                    if !out.iter().any(|c| same_channel(c, &slot.channel)) {
                        out.push(slot.channel.clone());
                    }
                }
                out
            }
        }
    }
}

/// The attributes of a product a rule looks at.
#[derive(Clone, Copy, Debug, Default)]
pub struct Attributes<'a> {
    /// Satellite.
    pub satellite: Option<&'a str>,
    /// Region.
    pub region: Option<&'a str>,
    /// Channel.
    pub channel: Option<&'a str>,
    /// Level 2+ product code (`image.product` of the record).
    pub product: Option<&'a str>,
}

fn among(list: &[String], value: Option<&str>, same: impl Fn(&str, &str) -> bool) -> bool {
    list.is_empty() || value.is_some_and(|value| list.iter().any(|item| same(item, value)))
}

fn same_text(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

impl Rule {
    /// Reads the rule `id` from the JSON the configuration writes.
    ///
    /// # Errors
    ///
    /// [`RuleError`] when a member is missing or of the wrong type.
    pub fn from_value(id: &str, value: &Value) -> Result<Self, RuleError> {
        let map = value
            .as_object()
            .ok_or_else(|| RuleError::new("$", "a rule is an object"))?;
        let text = |key: &str| -> Result<String, RuleError> {
            map.get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| RuleError::new(key, "required text"))
        };
        let list = |key: &str| -> Result<Vec<String>, RuleError> {
            match map.get(key) {
                None | Some(Value::Null) => Ok(Vec::new()),
                Some(Value::Array(items)) => items
                    .iter()
                    .map(|item| {
                        item.as_str()
                            .map(str::to_owned)
                            .ok_or_else(|| RuleError::new(key, "a list of texts"))
                    })
                    .collect(),
                Some(_) => Err(RuleError::new(key, "a list of texts")),
            }
        };
        let recipe = map
            .get("recipe")
            .and_then(Value::as_object)
            .ok_or_else(|| RuleError::new("recipe", "required object"))?;
        let example = || -> Result<String, RuleError> {
            recipe
                .get("example")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| RuleError::new("recipe.example", "required text"))
        };
        let recipe = match recipe.get("type").and_then(Value::as_str) {
            Some("chain") => RecipeSpec::Chain(
                recipe
                    .get("steps")
                    .filter(|steps| steps.is_array())
                    .cloned()
                    .ok_or_else(|| RuleError::new("recipe.steps", "required list of steps"))?,
            ),
            Some("composition") => RecipeSpec::Composition(example()?),
            Some("composite") => RecipeSpec::Composite(example()?),
            _ => {
                return Err(RuleError::new(
                    "recipe.type",
                    "chain, composition or composite",
                ));
            }
        };
        let overlay = match map.get("overlay") {
            None | Some(Value::Null) => None,
            Some(Value::Object(o)) => {
                let flag = |key: &str| o.get(key).and_then(Value::as_bool).unwrap_or(false);
                Some(OverlaySpec {
                    borders: flag("borders"),
                    states: flag("states"),
                    grid: flag("grid"),
                    colour: o
                        .get("colour")
                        .and_then(Value::as_str)
                        .unwrap_or("white")
                        .to_owned(),
                })
            }
            Some(_) => return Err(RuleError::new("overlay", "an object or null")),
        };
        let minutes = map
            .get("waitMinutes")
            .and_then(Value::as_u64)
            .unwrap_or(5)
            .clamp(1, MAX_WAIT_MINUTES);
        let animation = animation_of(map);
        let neighbour = map
            .get("neighbourMinutes")
            .and_then(Value::as_u64)
            .unwrap_or(0)
            .min(MAX_NEIGHBOUR_MINUTES);
        Ok(Self {
            id: id.to_owned(),
            name: text("name")?,
            enabled: map.get("enabled").and_then(Value::as_bool).unwrap_or(false),
            kind: text("kind")?,
            satellites: list("satellites")?,
            regions: list("regions")?,
            channels: list("channels")?,
            products: list("products")?,
            recipe,
            overlay,
            legend: map.get("legend").and_then(Value::as_bool).unwrap_or(false),
            wait: Duration::from_secs(minutes * 60),
            neighbour: (neighbour > 0).then(|| {
                // The clocks of the scans are not exact: "10 minutes" is the next disk, give or take what
                // still counts as one scan.
                Duration::from_secs(neighbour * 60 + SCAN_TOLERANCE_SECONDS.unsigned_abs())
            }),
            animation,
        })
    }

    /// The finish steps of the rule: the overlay (when it draws a layer) then the legend band.
    fn finish_steps(&self) -> Vec<Value> {
        let mut steps = Vec::new();
        if let Some(o) = self
            .overlay
            .as_ref()
            .filter(|o| o.borders || o.states || o.grid)
        {
            steps.push(json!({"id": "overlay", "parameters": {
                "borders": o.borders, "states": o.states, "grid": o.grid, "colour": o.colour,
            }}));
        }
        if self.legend {
            steps.push(json!({"id": "annotate", "parameters": {"legend": true, "caption": true}}));
        }
        steps
    }

    /// Checks the rule against the operations and the built-in recipes of this build.
    ///
    /// # Errors
    ///
    /// [`RuleError`] naming the member at fault.
    pub fn prepare(&self) -> Result<Prepared, RuleError> {
        if self.neighbour.is_some() && !matches!(self.recipe, RecipeSpec::Composition(_)) {
            return Err(RuleError::new(
                "neighbourMinutes",
                "only a composition can take a channel from the neighbouring scan",
            ));
        }
        let registry = Registry::standard();
        let finish = self.finish_steps();
        let post = if finish.is_empty() {
            None
        } else {
            Some(
                Chain::from_json(&Value::Array(finish.clone()), &registry)
                    .map_err(|error| RuleError::new("overlay", format!("{error:?}")))?,
            )
        };
        let (work, post) = match &self.recipe {
            RecipeSpec::Chain(steps) => {
                let mut all = steps.as_array().cloned().unwrap_or_default();
                all.extend(finish);
                let chain = Chain::from_json(&Value::Array(all), &registry)
                    .map_err(|error| RuleError::new("recipe.steps", chain_reason(&error)))?;
                if chain.is_empty() {
                    return Err(RuleError::new("recipe.steps", "the chain has no step"));
                }
                (Work::Chain(chain), None)
            }
            RecipeSpec::Composition(id) => {
                let example = swr_image_proc::compose::examples()
                    .into_iter()
                    .find(|e| e.id == id)
                    .ok_or_else(|| RuleError::new("recipe.example", "unknown recipe"))?;
                let recipe = Recipe::from_json(&example.recipe, &registry)
                    .map_err(|error| RuleError::new("recipe.example", error.message))?;
                (Work::Composition(recipe), post)
            }
            RecipeSpec::Composite(id) => {
                let example = swr_image_proc::composite::examples()
                    .into_iter()
                    .find(|e| e.id == id)
                    .ok_or_else(|| RuleError::new("recipe.example", "unknown recipe"))?;
                let recipe = CompositeRecipe::from_json(&example.recipe, &registry)
                    .map_err(|error| RuleError::new("recipe.example", error.message))?;
                (Work::Composite(recipe), post)
            }
        };
        let output = Output {
            post,
            rule: Some(RuleTag {
                id: self.id.clone(),
                kind: self.kind.clone(),
            }),
            // Set only for the versions that do use a neighbouring scan.
            neighbour: None,
        };
        Ok(Prepared {
            rule: self.clone(),
            work,
            output,
        })
    }

    /// Whether the rule looks at a product with these attributes: the satellite and the region in
    /// its lists; for a chain rule the channel and the Level 2+ product code too.
    #[must_use]
    pub fn selects(&self, attributes: &Attributes<'_>, channels: &[String]) -> bool {
        if !among(&self.satellites, attributes.satellite, same_text)
            || !among(&self.regions, attributes.region, same_text)
        {
            return false;
        }
        match self.recipe {
            RecipeSpec::Chain(_) => {
                among(&self.channels, attributes.channel, same_channel)
                    && among(&self.products, attributes.product, same_text)
            }
            RecipeSpec::Composition(_) | RecipeSpec::Composite(_) => attributes
                .channel
                .is_some_and(|channel| channels.iter().any(|c| same_channel(c, channel))),
        }
    }
}

fn chain_reason(error: &swr_image_proc::ChainError) -> String {
    use swr_image_proc::ChainError;
    match error {
        ChainError::UnknownOperation { step } => format!("step {}: unknown operation", step + 1),
        ChainError::UnknownVersion { step } => {
            format!(
                "step {}: this version of the operation is not available",
                step + 1
            )
        }
        ChainError::Parameter { step, error } => format!("step {}: {error:?}", step + 1),
        ChainError::Operation { step, error } => format!("step {}: {error:?}", step + 1),
        other => format!("{other:?}"),
    }
}

/// Reads every rule of a configuration value (`images.enhancementRules`): the rules in identifier
/// order with what preparing each gave.
#[must_use]
pub fn read_all(value: &Value) -> Vec<(Rule, Result<Prepared, RuleError>)> {
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    map.iter()
        .filter_map(|(id, entry)| {
            let rule = Rule::from_value(id, entry).ok()?;
            let prepared = rule.prepare();
            Some((rule, prepared))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::needless_pass_by_value)] // Called with `json!` literals.
    fn rule(value: Value) -> Rule {
        Rule::from_value("r", &value).unwrap()
    }

    #[test]
    fn a_chain_rule_with_its_overlay_and_legend_prepares_into_one_chain() {
        let r = rule(json!({"name": "Ch 13", "enabled": true, "kind": "enhanced",
            "channels": ["13"], "regions": ["FD"],
            "recipe": {"type": "chain", "steps": [{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]},
            "overlay": {"borders": true, "states": true, "colour": "white"}, "legend": true}));
        let prepared = r.prepare().unwrap();
        let Work::Chain(chain) = &prepared.work else {
            panic!("a chain rule makes a chain");
        };
        let ids: Vec<&str> = chain.steps().iter().map(swr_image_proc::Step::id).collect();
        assert_eq!(ids, ["gradient", "overlay", "annotate"]);
        assert!(prepared.output.post.is_none());
        assert_eq!(prepared.tag().id, "r");
    }

    #[test]
    fn the_false_colour_rule_needs_channels_2_and_13_and_keeps_its_finish_apart() {
        let r = rule(json!({"name": "FC", "kind": "false-colour",
            "recipe": {"type": "composition", "example": "false-colour-fc"},
            "overlay": {"borders": true}}));
        let prepared = r.prepare().unwrap();
        assert!(matches!(prepared.work, Work::Composition(_)));
        assert_eq!(prepared.channels(), ["2", "13"]);
        assert!(prepared.output.post.is_some());
        let blend = rule(json!({"name": "B", "kind": "composite",
            "recipe": {"type": "composite", "example": "fc-ir-cold-tops-blend"}}));
        let prepared = blend.prepare().unwrap();
        assert!(matches!(prepared.work, Work::Composite(_)));
        assert!(prepared.output.post.is_none());
        assert!(!prepared.channels().is_empty());
    }

    #[test]
    fn an_unknown_operation_or_recipe_or_a_bad_parameter_is_refused_with_its_member() {
        let unknown = rule(json!({"name": "U", "kind": "enhanced",
            "recipe": {"type": "chain", "steps": [{"id": "invert"}, {"id": "no-such-thing"}]}}));
        let error = unknown.prepare().unwrap_err();
        assert_eq!(error.field, "recipe.steps");
        assert!(error.reason.contains("step 2"), "{error}");
        let missing = rule(json!({"name": "M", "kind": "false-colour",
            "recipe": {"type": "composition", "example": "no-such-recipe"}}));
        assert_eq!(
            missing.prepare().unwrap_err(),
            RuleError::new("recipe.example", "unknown recipe")
        );
        let composite = rule(json!({"name": "M", "kind": "composite",
            "recipe": {"type": "composite", "example": "no-such-recipe"}}));
        assert_eq!(composite.prepare().unwrap_err().reason, "unknown recipe");
        let parameter = rule(json!({"name": "P", "kind": "enhanced",
            "recipe": {"type": "chain", "steps": [{"id": "gamma", "parameters": {"gamma": 99999}}]}}));
        assert_eq!(parameter.prepare().unwrap_err().field, "recipe.steps");
        let empty = rule(json!({"name": "E", "kind": "enhanced",
            "recipe": {"type": "chain", "steps": []}}));
        assert!(empty.prepare().is_err());
        assert!(Rule::from_value("x", &json!({"name": "X", "kind": "enhanced"})).is_err());
    }

    #[test]
    fn selection_follows_the_lists_and_an_empty_list_selects_anything() {
        let chain = rule(json!({"name": "C", "kind": "enhanced",
            "satellites": ["goes-19"], "regions": ["FD", "M1"], "channels": ["13", "14"],
            "recipe": {"type": "chain", "steps": [{"id": "invert"}]}}));
        let at = |satellite, region, channel, product| Attributes {
            satellite,
            region,
            channel,
            product,
        };
        assert!(chain.selects(&at(Some("GOES-19"), Some("fd"), Some("13"), None), &[]));
        assert!(chain.selects(&at(Some("goes-19"), Some("M1"), Some("14"), None), &[]));
        assert!(!chain.selects(&at(Some("goes-18"), Some("FD"), Some("13"), None), &[]));
        assert!(!chain.selects(&at(Some("goes-19"), Some("M2"), Some("13"), None), &[]));
        assert!(!chain.selects(&at(Some("goes-19"), Some("FD"), Some("2"), None), &[]));
        assert!(!chain.selects(&at(Some("goes-19"), Some("FD"), None, None), &[]));
        let level2 = rule(
            json!({"name": "L2", "kind": "enhanced", "products": ["ACHT"],
            "recipe": {"type": "chain", "steps": [{"id": "invert"}]}}),
        );
        assert!(level2.selects(&at(Some("goes-19"), Some("FD"), None, Some("acht")), &[]));
        assert!(!level2.selects(&at(Some("goes-19"), Some("FD"), None, Some("TPW")), &[]));
        assert!(!level2.selects(&at(Some("goes-19"), Some("FD"), None, None), &[]));
        let fc = rule(json!({"name": "FC", "kind": "false-colour",
            "recipe": {"type": "composition", "example": "false-colour-fc"}}));
        let channels = ["2".to_owned(), "13".to_owned()];
        assert!(fc.selects(
            &at(Some("goes-19"), Some("FD"), Some("02"), None),
            &channels
        ));
        assert!(!fc.selects(&at(Some("goes-19"), Some("FD"), Some("7"), None), &channels));
    }

    #[test]
    fn every_default_rule_of_the_configuration_prepares() {
        let defaults = serde_json::to_value(swr_config_defaults()).unwrap();
        let all = read_all(&defaults);
        assert_eq!(all.len(), 24);
        for (rule, prepared) in &all {
            assert!(
                prepared.is_ok(),
                "{}: {:?}",
                rule.id,
                prepared.as_ref().err()
            );
        }
    }

    /// The default rules of the configuration (a dev-dependency of this crate).
    fn swr_config_defaults() -> std::collections::BTreeMap<String, swr_config::EnhancementRule> {
        swr_config::default_rules()
    }
}
