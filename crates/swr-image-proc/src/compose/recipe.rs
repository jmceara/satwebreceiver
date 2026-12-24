// SPDX-License-Identifier: GPL-3.0-or-later

//! The composition recipe (schema version 1): which channel feeds each colour role, the operations
//! applied to that channel before the three are merged, and the chain applied to the result.
//!
//! A recipe is data. It is read from JSON and checked against the [`Registry`] before any image is
//! touched; an invalid recipe is refused with a [`RecipeError`] that names the member at fault
//! (`roles.green.channel`, `roles.red.chain[1].parameters.gamma`, `finish[0]`) and a stable code.
//!
//! ```json
//! {"schema": 1, "name": "...", "description": "...",
//!  "roles": {"red":   {"channel": "13", "chain": [ {"id": "invert"} ]},
//!            "green": {"channel": "2"},
//!            "blue":  {"channel": "7"}},
//!  "finish": [ {"id": "gamma", "parameters": {"gamma": 120}} ]}
//! ```
//!
//! Which operations a chain may hold:
//!
//! - a **role chain** applies to one source at the bit depth it was transmitted with, before the
//!   conversion to 8 bits. Only the pointwise operations (`invert`, `levels`, `brightness`, `contrast`, `gamma`, `lut`) and `sharpen` are
//!   accepted: a geometric operation (`crop`, `rotate`, `flip`) on one role would move that channel
//!   against the others, so it belongs in `finish`;
//! - the **finish chain** applies to each of the three 8-bit colour channels independently after the
//!   merge. Every accepted operation is pointwise or geometric: a pointwise operation maps each sample
//!   by the same table whatever the other channels hold, and the geometric ones move every channel the
//!   same way, so applying the chain to the three channels one by one is the same as applying it to
//!   the RGB image;
//! - the colour operations (`colormap`, `gradient`) are refused in both: the result of a composition
//!   is already a colour image. An operation the composition has not classified is refused too.

use serde_json::{Map, Value, json};

use crate::chain::{Chain, ChainError, MAX_STEPS};
use crate::operation::{ChannelRule, OperationError};
use crate::param::ParamError;
use crate::registry::Registry;

use super::role::{ROLES, Role};

/// The schema version of the recipe this build reads and writes.
pub const SCHEMA: u64 = 1;

/// Most characters in the name of a recipe.
pub const MAX_NAME_CHARS: usize = 60;

/// Most characters in the description of a recipe.
pub const MAX_DESCRIPTION_CHARS: usize = 200;

/// Most characters in a channel identifier.
pub const MAX_CHANNEL_CHARS: usize = 16;

/// The field of an error that is about the whole document.
pub const ROOT: &str = "$";

/// Why a recipe was refused. `field` is a path into the JSON (`roles.red.chain[1].parameters.gamma`;
/// [`ROOT`] for the document itself), `code` is stable (clients may branch on it) and `message` is
/// English text for the person who wrote the recipe.
///
/// Codes: `shape`, `missing`, `unknown_member`, `schema`, `name`, `description`, `channel`,
/// `too_many_steps`, `unknown_operation`, `unknown_version`, `parameter`, `invalid_combination`,
/// `empty_result`, `colour_operation`, `geometry_in_role_chain`, `operation_not_composable`,
/// `no_calibration`, `unit_mismatch`, `invalid_table`, `difference_roles`, `difference_term`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeError {
    /// The member at fault.
    pub field: String,
    /// The stable code.
    pub code: &'static str,
    /// The reason, for a person.
    pub message: String,
}

impl RecipeError {
    fn new(field: impl Into<String>, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            code,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for RecipeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {} ({})", self.field, self.message, self.code)
    }
}

impl std::error::Error for RecipeError {}

/// The source and the pre-operations of one role.
#[derive(Clone, Debug)]
pub struct RoleSpec {
    channel: String,
    chain: Chain,
}

impl RoleSpec {
    /// The channel identifier of the source, as the index stores it (`"13"`).
    #[must_use]
    pub fn channel(&self) -> &str {
        &self.channel
    }

    /// The operations applied to this source before the merge (may be empty).
    #[must_use]
    pub fn chain(&self) -> &Chain {
        &self.chain
    }
}

/// How the planes of the roles become the colour image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merge {
    /// The three planes are the red, green and blue channels.
    Rgb,
    /// A two-dimensional lookup (task 105): the `red` role is the row of a 256 x 256 table and the
    /// `green` role its column, as the false colour of Goestools (`red` = channel 02, `green` = channel 13).
    /// The `blue` role is not read (the schema has three roles): it must name the channel of `green`,
    /// carry no chain, and the Image Manager does not decode it.
    Lookup2d {
        /// The table: a built-in identifier or an imported one.
        table: String,
        /// The remap curve of the rows (the `remap.ch02` of Goestools), when there is one.
        curve: Option<String>,
        /// The remap curve of the columns (the `remap.ir` of the Himawari-9 handler of the `USRadioguy`
        /// edition of Goestools, task 380), when there is one.
        column_curve: Option<String>,
    },
    /// A difference of two sources in calibrated values (task 253), the *Nighttime Microphysics* kind:
    /// each colour is `plus - minus` read through the image data function of the sources (kelvin) at the
    /// transmitted bit depth, then stretched to 0-255 over a documented range. The three roles are the
    /// sources, they carry no chain (a chain would change the counts and drop the scale), and every
    /// source needs a scale of the same unit.
    Difference {
        /// The terms of red, green and blue, in that order.
        terms: [DifferenceTerm; 3],
    },
    /// A two-dimensional lookup whose land takes the colour of the season (`USRG GeoColor`, task 381),
    /// with the enhanced infrared colours over it when there is a fusion (`USRG GeoFusion`). The roles
    /// are those of a lookup. The red source must be georeferenced.
    GeoColor(GeoColor),
}

/// The settings of a [`Merge::GeoColor`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeoColor {
    /// The table that paints the ocean, the clouds and the night.
    pub table: String,
    /// The curve of the rows, when there is one.
    pub curve: Option<String>,
    /// The curve of the columns, when there is one.
    pub column_curve: Option<String>,
    /// How much of the colour of the season the land takes, in percent (100 by default).
    pub strength: u8,
    /// The infrared colours laid over the result, when there are any.
    pub fusion: Option<Fusion>,
}

/// The enhanced infrared colours laid over a `GeoColor` image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fusion {
    /// Where the colours come from.
    pub colours: FusionColours,
    /// How much of the picture under a solid colour is covered, in percent (75 by default).
    pub strength: u8,
}

/// The colours of a [`Fusion`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FusionColours {
    /// A built-in gradient in kelvin, read through the image data function of the green source.
    Gradient(String),
    /// A built-in list of one colour per infrared level after its curve
    /// ([`infrared_colours`](crate::false_colour::infrared_colours)), for files with no temperatures.
    Levels(String),
}

/// The strength of the land colour when a recipe gives none, percent.
const DEFAULT_LAND_STRENGTH: u8 = 100;
/// The strength of the infrared colours when a recipe gives none, percent.
const DEFAULT_FUSION_STRENGTH: u8 = 75;

/// One colour of a difference merge (task 253): `plus - minus`, in thousandths of the unit of the
/// sources' image data function, stretched linearly so that `from` becomes 0 and `to` becomes 255
/// (clamped outside; `from` may be above `to`). With no `minus` the value of `plus` is stretched alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DifferenceTerm {
    /// The role whose calibrated value is added.
    pub plus: Role,
    /// The role whose calibrated value is subtracted, when there is one.
    pub minus: Option<Role>,
    /// The value, in thousandths, that becomes 0.
    pub from: i64,
    /// The value, in thousandths, that becomes 255.
    pub to: i64,
}

/// Most characters in the identifier of a table or a curve.
pub const MAX_TABLE_ID_CHARS: usize = 40;

/// A checked composition recipe.
#[derive(Clone, Debug)]
pub struct Recipe {
    name: String,
    description: Option<String>,
    roles: [RoleSpec; 3],
    merge: Merge,
    finish: Chain,
}

impl Recipe {
    /// Reads a recipe from JSON and checks it, including every step of every chain against
    /// `registry`. Nothing is applied.
    ///
    /// # Errors
    ///
    /// [`RecipeError`] naming the first member at fault.
    pub fn from_json(value: &Value, registry: &Registry) -> Result<Self, RecipeError> {
        let Value::Object(map) = value else {
            return Err(RecipeError::new(ROOT, "shape", "a recipe is a JSON object"));
        };
        reject_unknown(
            map,
            &["schema", "name", "description", "roles", "merge", "finish"],
            "",
        )?;

        match map.get("schema") {
            None => {
                return Err(RecipeError::new(
                    "schema",
                    "missing",
                    "the schema version is required",
                ));
            }
            Some(v) if v.as_u64() == Some(SCHEMA) => {}
            Some(_) => {
                return Err(RecipeError::new(
                    "schema",
                    "schema",
                    format!("only schema version {SCHEMA} is supported"),
                ));
            }
        }

        let name = read_name(map.get("name"))?;
        let description = read_description(map.get("description"))?;

        let roles_value = map
            .get("roles")
            .ok_or_else(|| RecipeError::new("roles", "missing", "the roles are required"))?;
        let Value::Object(roles_map) = roles_value else {
            return Err(RecipeError::new("roles", "shape", "roles is an object"));
        };
        reject_unknown(roles_map, &["red", "green", "blue"], "roles")?;
        let mut specs = Vec::with_capacity(3);
        for role in ROLES {
            let path = format!("roles.{}", role.id());
            let item = roles_map
                .get(role.id())
                .ok_or_else(|| RecipeError::new(&path, "missing", "every role needs a source"))?;
            specs.push(read_role(item, &path, registry)?);
        }
        let Ok(roles) = <[RoleSpec; 3]>::try_from(specs) else {
            return Err(RecipeError::new(
                "roles",
                "shape",
                "red, green and blue are required",
            ));
        };

        let merge = match map.get("merge") {
            None => Merge::Rgb,
            Some(v) => read_merge(v, &roles)?,
        };

        let finish = match map.get("finish") {
            None => Chain::default(),
            Some(v) => read_chain(v, "finish", registry, Use::Finish)?,
        };

        Ok(Self {
            name,
            description,
            roles,
            merge,
            finish,
        })
    }

    /// The name of the recipe (1 to 60 characters).
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The description, when the recipe has one.
    #[must_use]
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The source and pre-operations of a role.
    #[must_use]
    pub fn role(&self, role: Role) -> &RoleSpec {
        &self.roles[role.index()]
    }

    /// The channel identifier of a role.
    #[must_use]
    pub fn channel(&self, role: Role) -> &str {
        self.role(role).channel()
    }

    /// The pre-operations of a role.
    #[must_use]
    pub fn chain(&self, role: Role) -> &Chain {
        self.role(role).chain()
    }

    /// How the planes become the colour image.
    #[must_use]
    pub fn merge(&self) -> &Merge {
        &self.merge
    }

    /// The credit of the method and of the land data a product of this recipe carries, when the merge
    /// has one of its own.
    #[must_use]
    pub fn credit(&self) -> Option<&'static str> {
        matches!(self.merge, Merge::GeoColor(_)).then_some(crate::geocolor::CREDIT)
    }

    /// The roles whose source is read: all three, or red and green for a two-dimensional lookup.
    #[must_use]
    pub fn roles_read(&self) -> &'static [Role] {
        match self.merge {
            Merge::Rgb | Merge::Difference { .. } => &ROLES,
            Merge::Lookup2d { .. } | Merge::GeoColor(_) => &ROLES[..2],
        }
    }

    /// The chain applied to the three colour channels after the merge (may be empty).
    #[must_use]
    pub fn finish(&self) -> &Chain {
        &self.finish
    }

    /// The distinct channels the recipe needs, in the order of the roles.
    #[must_use]
    pub fn channels(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::with_capacity(3);
        for role in ROLES {
            let channel = self.channel(role);
            if !out.contains(&channel) {
                out.push(channel);
            }
        }
        out
    }

    /// The recipe as JSON, every chain with every parameter. Read again it is the same recipe.
    #[must_use]
    pub fn to_json(&self) -> Value {
        let mut roles = Map::new();
        for role in ROLES {
            let spec = self.role(role);
            roles.insert(
                role.id().to_owned(),
                json!({"channel": spec.channel, "chain": spec.chain.to_json()}),
            );
        }
        let mut out = Map::new();
        out.insert("schema".to_owned(), json!(SCHEMA));
        out.insert("name".to_owned(), json!(self.name));
        if let Some(description) = &self.description {
            out.insert("description".to_owned(), json!(description));
        }
        out.insert("roles".to_owned(), Value::Object(roles));
        if let Merge::Lookup2d {
            table,
            curve,
            column_curve,
        } = &self.merge
        {
            let mut merge = json!({"kind": "lookup2d", "table": table, "curve": curve});
            if let Some(column_curve) = column_curve {
                merge["columnCurve"] = json!(column_curve);
            }
            out.insert("merge".to_owned(), merge);
        }
        if let Merge::GeoColor(geo) = &self.merge {
            out.insert("merge".to_owned(), geo.to_json());
        }
        if let Merge::Difference { terms } = &self.merge {
            let mut colours = Map::new();
            for (role, term) in ROLES.into_iter().zip(terms) {
                colours.insert(
                    role.id().to_owned(),
                    json!({"plus": term.plus.id(), "minus": term.minus.map(Role::id),
                           "from": term.from, "to": term.to}),
                );
            }
            out.insert(
                "merge".to_owned(),
                json!({"kind": "difference", "terms": Value::Object(colours)}),
            );
        }
        out.insert("finish".to_owned(), self.finish.to_json());
        Value::Object(out)
    }

    /// The canonical text of what the recipe does to the pixels:
    /// `rgb@1|red=13[levels@1{...}]|green=2[]|blue=7[]|finish[...]`, the chains in their canonical
    /// form. The same recipe always has the same text, and the Image Manager names a derived file with
    /// a short digest of it. The **name and the description are not part of it**: they do not change a
    /// pixel, so a renamed recipe makes the same picture and the same file.
    #[must_use]
    pub fn canonical(&self) -> String {
        let mut parts = vec![match &self.merge {
            Merge::Rgb => format!("rgb@{SCHEMA}"),
            Merge::Lookup2d {
                table,
                curve,
                column_curve,
            } => format!(
                "lookup2d@{SCHEMA}:{table}:{}{}",
                curve.as_deref().unwrap_or("-"),
                column_curve
                    .as_deref()
                    .map_or_else(String::new, |id| format!(":columns={id}"))
            ),
            Merge::GeoColor(geo) => geo.canonical(),
            Merge::Difference { terms } => {
                let list: Vec<String> = terms
                    .iter()
                    .map(|t| {
                        format!(
                            "{}-{}:{}:{}",
                            t.plus.id(),
                            t.minus.map_or("-", Role::id),
                            t.from,
                            t.to
                        )
                    })
                    .collect();
                format!("difference@{SCHEMA}:{}", list.join(","))
            }
        }];
        for &role in self.roles_read() {
            let spec = self.role(role);
            parts.push(format!(
                "{}={}[{}]",
                role.id(),
                spec.channel,
                spec.chain.canonical()
            ));
        }
        parts.push(format!("finish[{}]", self.finish.canonical()));
        parts.join("|")
    }
}

impl GeoColor {
    fn to_json(&self) -> Value {
        let mut merge = json!({"kind": "geocolor", "table": self.table, "curve": self.curve,
                               "strength": self.strength});
        if let Some(column_curve) = &self.column_curve {
            merge["columnCurve"] = json!(column_curve);
        }
        if let Some(fusion) = &self.fusion {
            merge["fusion"] = match &fusion.colours {
                FusionColours::Gradient(id) => json!({"gradient": id, "strength": fusion.strength}),
                FusionColours::Levels(id) => json!({"colours": id, "strength": fusion.strength}),
            };
        }
        merge
    }

    fn canonical(&self) -> String {
        let or_none = |id: &Option<String>| id.clone().unwrap_or_else(|| "-".to_owned());
        let fusion = self.fusion.as_ref().map_or_else(String::new, |f| {
            let (kind, id) = match &f.colours {
                FusionColours::Gradient(id) => ("gradient", id),
                FusionColours::Levels(id) => ("colours", id),
            };
            format!(":fusion={kind}/{id}/{}", f.strength)
        });
        format!(
            "geocolor@{SCHEMA}:{}:{}:{}:land={}{fusion}",
            self.table,
            or_none(&self.curve),
            or_none(&self.column_curve),
            self.strength
        )
    }
}

fn read_table_id(value: Option<&Value>, field: &str) -> Result<Option<String>, RecipeError> {
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    value
        .as_str()
        .filter(|s| {
            (1..=MAX_TABLE_ID_CHARS).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
        })
        .map(|s| Some(s.to_owned()))
        .ok_or_else(|| {
            RecipeError::new(
                field,
                "table",
                format!(
                    "an identifier is 1 to {MAX_TABLE_ID_CHARS} characters of a-z, 0-9, `-` and `_`"
                ),
            )
        })
}

fn read_merge(value: &Value, roles: &[RoleSpec; 3]) -> Result<Merge, RecipeError> {
    let Value::Object(map) = value else {
        return Err(RecipeError::new("merge", "shape", "merge is an object"));
    };
    match map.get("kind").and_then(Value::as_str) {
        Some("lookup2d") => read_lookup2d(map, roles),
        Some("difference") => read_difference(map, roles),
        Some("geocolor") => read_geocolor(map, roles),
        _ => Err(RecipeError::new(
            "merge.kind",
            "merge",
            "the merge kinds are `lookup2d`, `geocolor` and `difference` (leave `merge` out for an RGB composition)",
        )),
    }
}

/// Largest absolute bound of a difference range, in thousandths (a million units).
const MAX_RANGE_MILLI: i64 = 1_000_000_000;

fn read_difference(map: &Map<String, Value>, roles: &[RoleSpec; 3]) -> Result<Merge, RecipeError> {
    reject_unknown(map, &["kind", "terms"], "merge")?;
    if let Some(role) = ROLES
        .into_iter()
        .find(|r| !roles[r.index()].chain.is_empty())
    {
        return Err(RecipeError::new(
            format!("roles.{role}.chain"),
            "difference_roles",
            "a difference works on the calibrated values of the sources: the roles carry no chain",
        ));
    }
    let Some(Value::Object(terms)) = map.get("terms") else {
        return Err(RecipeError::new(
            "merge.terms",
            "missing",
            "the terms of red, green and blue are required",
        ));
    };
    reject_unknown(terms, &["red", "green", "blue"], "merge.terms")?;
    let mut out = Vec::with_capacity(3);
    for role in ROLES {
        let path = format!("merge.terms.{role}");
        let Some(Value::Object(item)) = terms.get(role.id()) else {
            return Err(RecipeError::new(
                &path,
                "missing",
                "every colour needs a term",
            ));
        };
        reject_unknown(item, &["plus", "minus", "from", "to"], &path)?;
        let read_role = |key: &str, required: bool| -> Result<Option<Role>, RecipeError> {
            match item.get(key).filter(|v| !v.is_null()) {
                None if required => Err(RecipeError::new(
                    format!("{path}.{key}"),
                    "missing",
                    "the role is required",
                )),
                None => Ok(None),
                Some(v) => v.as_str().and_then(Role::from_id).map(Some).ok_or_else(|| {
                    RecipeError::new(
                        format!("{path}.{key}"),
                        "difference_term",
                        "a role is `red`, `green` or `blue`",
                    )
                }),
            }
        };
        let plus = read_role("plus", true)?
            .ok_or_else(|| RecipeError::new(&path, "missing", "plus is required"))?;
        let minus = read_role("minus", false)?;
        let bound = |key: &str| -> Result<i64, RecipeError> {
            item.get(key)
                .and_then(Value::as_i64)
                .filter(|v| v.abs() <= MAX_RANGE_MILLI)
                .ok_or_else(|| {
                    RecipeError::new(
                        format!("{path}.{key}"),
                        "difference_term",
                        "a bound is an integer number of thousandths",
                    )
                })
        };
        let (from, to) = (bound("from")?, bound("to")?);
        if from == to {
            return Err(RecipeError::new(
                &path,
                "difference_term",
                "`from` and `to` must differ",
            ));
        }
        out.push(DifferenceTerm {
            plus,
            minus,
            from,
            to,
        });
    }
    let Ok(terms) = <[DifferenceTerm; 3]>::try_from(out) else {
        return Err(RecipeError::new(
            "merge.terms",
            "shape",
            "three terms are required",
        ));
    };
    Ok(Merge::Difference { terms })
}

fn read_lookup2d(map: &Map<String, Value>, roles: &[RoleSpec; 3]) -> Result<Merge, RecipeError> {
    reject_unknown(map, &["kind", "table", "curve", "columnCurve"], "merge")?;
    let (table, curve, column_curve) = read_lookup(map, roles)?;
    Ok(Merge::Lookup2d {
        table,
        curve,
        column_curve,
    })
}

/// A percentage at `key`, or `default` when it is left out.
fn read_percent(
    map: &Map<String, Value>,
    key: &str,
    field: &str,
    default: u8,
) -> Result<u8, RecipeError> {
    match map.get(key) {
        None => Ok(default),
        Some(value) => value
            .as_u64()
            .and_then(|v| u8::try_from(v).ok())
            .filter(|v| *v <= 100)
            .ok_or_else(|| {
                RecipeError::new(
                    field,
                    "strength",
                    "a strength is a whole percentage, 0 to 100",
                )
            }),
    }
}

fn read_geocolor(map: &Map<String, Value>, roles: &[RoleSpec; 3]) -> Result<Merge, RecipeError> {
    reject_unknown(
        map,
        &[
            "kind",
            "table",
            "curve",
            "columnCurve",
            "strength",
            "fusion",
        ],
        "merge",
    )?;
    let (table, curve, column_curve) = read_lookup(map, roles)?;
    let strength = read_percent(map, "strength", "merge.strength", DEFAULT_LAND_STRENGTH)?;
    let fusion = match map.get("fusion") {
        None | Some(Value::Null) => None,
        Some(Value::Object(fusion)) => Some(read_fusion(fusion)?),
        Some(_) => {
            return Err(RecipeError::new(
                "merge.fusion",
                "shape",
                "fusion is an object",
            ));
        }
    };
    Ok(Merge::GeoColor(GeoColor {
        table,
        curve,
        column_curve,
        strength,
        fusion,
    }))
}

fn read_fusion(map: &Map<String, Value>) -> Result<Fusion, RecipeError> {
    reject_unknown(map, &["gradient", "colours", "strength"], "merge.fusion")?;
    let gradient = read_table_id(map.get("gradient"), "merge.fusion.gradient")?;
    let levels = read_table_id(map.get("colours"), "merge.fusion.colours")?;
    let colours = match (gradient, levels) {
        (Some(id), None) => {
            let known = crate::catalog::gradient_named(&id)
                .is_some_and(|g| crate::scale::is_kelvin(g.unit()));
            if !known {
                return Err(RecipeError::new(
                    "merge.fusion.gradient",
                    "table",
                    "the gradient is a built-in one in kelvin",
                ));
            }
            FusionColours::Gradient(id)
        }
        (None, Some(id)) if crate::false_colour::infrared_colours(&id).is_some() => {
            FusionColours::Levels(id)
        }
        (None, Some(_)) => {
            return Err(RecipeError::new(
                "merge.fusion.colours",
                "table",
                "there are no infrared colours of this name",
            ));
        }
        _ => {
            return Err(RecipeError::new(
                "merge.fusion",
                "missing",
                "a fusion names either a `gradient` or `colours`",
            ));
        }
    };
    let strength = read_percent(
        map,
        "strength",
        "merge.fusion.strength",
        DEFAULT_FUSION_STRENGTH,
    )?;
    Ok(Fusion { colours, strength })
}

/// The table and the curves of a merge that reads one, with the check of its roles.
fn read_lookup(
    map: &Map<String, Value>,
    roles: &[RoleSpec; 3],
) -> Result<(String, Option<String>, Option<String>), RecipeError> {
    let table = read_table_id(map.get("table"), "merge.table")?
        .ok_or_else(|| RecipeError::new("merge.table", "missing", "the table is required"))?;
    let curve = read_table_id(map.get("curve"), "merge.curve")?;
    let column_curve = read_table_id(map.get("columnCurve"), "merge.columnCurve")?;
    let (green, blue) = (&roles[Role::Green.index()], &roles[Role::Blue.index()]);
    if blue.channel != green.channel || !blue.chain.is_empty() {
        return Err(RecipeError::new(
            "roles.blue",
            "lookup_roles",
            "a lookup uses two sources: `blue` is not read and must name the channel of `green` with no chain",
        ));
    }
    Ok((table, curve, column_curve))
}

fn reject_unknown(
    map: &Map<String, Value>,
    allowed: &[&str],
    base: &str,
) -> Result<(), RecipeError> {
    for key in map.keys() {
        if !allowed.contains(&key.as_str()) {
            let field = if base.is_empty() {
                key.clone()
            } else {
                format!("{base}.{key}")
            };
            return Err(RecipeError::new(
                field,
                "unknown_member",
                format!("`{key}` is not a member of this object"),
            ));
        }
    }
    Ok(())
}

fn printable(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

fn read_name(value: Option<&Value>) -> Result<String, RecipeError> {
    let Some(value) = value else {
        return Err(RecipeError::new("name", "missing", "the name is required"));
    };
    let Some(name) = value.as_str() else {
        return Err(RecipeError::new("name", "name", "the name is text"));
    };
    let chars = name.chars().count();
    if chars == 0 || name.trim().is_empty() || chars > MAX_NAME_CHARS || !printable(name) {
        return Err(RecipeError::new(
            "name",
            "name",
            format!("the name is 1 to {MAX_NAME_CHARS} printable characters and not blank"),
        ));
    }
    Ok(name.to_owned())
}

fn read_description(value: Option<&Value>) -> Result<Option<String>, RecipeError> {
    let Some(value) = value else {
        return Ok(None);
    };
    let Some(text) = value.as_str() else {
        return Err(RecipeError::new(
            "description",
            "description",
            "the description is text",
        ));
    };
    if text.chars().count() > MAX_DESCRIPTION_CHARS || !printable(text) {
        return Err(RecipeError::new(
            "description",
            "description",
            format!("the description is at most {MAX_DESCRIPTION_CHARS} printable characters"),
        ));
    }
    Ok(Some(text.to_owned()))
}

fn read_role(value: &Value, path: &str, registry: &Registry) -> Result<RoleSpec, RecipeError> {
    let Value::Object(map) = value else {
        return Err(RecipeError::new(path, "shape", "a role is an object"));
    };
    reject_unknown(map, &["channel", "chain"], path)?;
    let channel_path = format!("{path}.channel");
    let channel = map
        .get("channel")
        .ok_or_else(|| RecipeError::new(&channel_path, "missing", "the channel is required"))?
        .as_str()
        .filter(|c| {
            (1..=MAX_CHANNEL_CHARS).contains(&c.len())
                && c.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        .ok_or_else(|| {
            RecipeError::new(
                &channel_path,
                "channel",
                format!(
                    "the channel is 1 to {MAX_CHANNEL_CHARS} characters of letters, digits, `_` and `-`"
                ),
            )
        })?
        .to_owned();
    let chain = match map.get("chain") {
        None => Chain::default(),
        Some(v) => read_chain(v, &format!("{path}.chain"), registry, Use::Role)?,
    };
    Ok(RoleSpec { channel, chain })
}

/// Where a chain is read for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Use {
    Role,
    Finish,
}

/// What an operation may be used for in a composition.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    /// Maps every sample by a rule that does not look at its position or its neighbours.
    Pointwise,
    /// Maps every sample from its neighbours (a blur-based operation), without moving the pixels.
    Neighbourhood,
    /// Maps every sample through a table made from the statistics of the whole image it gets (the
    /// histogram operations): each source or colour channel is treated on its own.
    Statistical,
    /// Maps every sample from the statistics of the tile it lies in (CLAHE): fine on a source, but
    /// not in `finish`, where it would act on each colour channel on its own and shift the colours
    /// (the colour path of CLAHE works on the luma, see `Clahe::apply_luminance`).
    Adaptive,
    /// Is defined on the Earth and needs the georeference of the image it gets (the map overlay): a
    /// source of a composition is not georeferenced, so it is refused everywhere in a recipe. The
    /// annotation band (it changes the size of the image) is refused there for the same reason.
    Positional,
    /// Moves the pixels, all of them the same way.
    Geometric,
    /// Makes a colour image.
    Colour,
    /// Not classified: refused until someone decides what it means for a composition.
    Unclassified,
}

pub(crate) fn kind_of(id: &str, registry: &Registry) -> Kind {
    if registry
        .get(id)
        .is_some_and(|op| op.channels() == ChannelRule::GrayToColor)
    {
        return Kind::Colour;
    }
    match id {
        "invert" | "levels" | "brightness" | "contrast" | "gamma" | "stretch" | "lut" => {
            Kind::Pointwise
        }
        "sharpen" | "median" | "gaussian" | "bilateral" => Kind::Neighbourhood,
        "equalize" | "percentile_stretch" => Kind::Statistical,
        "clahe" => Kind::Adaptive,
        "overlay" | "annotate" => Kind::Positional,
        "crop" | "rotate" | "flip" => Kind::Geometric,
        _ => Kind::Unclassified,
    }
}

fn read_chain(
    value: &Value,
    base: &str,
    registry: &Registry,
    usage: Use,
) -> Result<Chain, RecipeError> {
    let Value::Array(items) = value else {
        return Err(RecipeError::new(
            base,
            "shape",
            "a chain is an array of steps",
        ));
    };
    if items.len() > MAX_STEPS {
        return Err(RecipeError::new(
            base,
            "too_many_steps",
            format!("a chain has at most {MAX_STEPS} steps"),
        ));
    }
    for (step, item) in items.iter().enumerate() {
        let path = format!("{base}[{step}]");
        let Value::Object(map) = item else {
            return Err(RecipeError::new(path, "shape", "a step is an object"));
        };
        reject_unknown(map, &["id", "version", "parameters"], &path)?;
        let id = map
            .get("id")
            .ok_or_else(|| {
                RecipeError::new(format!("{path}.id"), "missing", "the step needs an id")
            })?
            .as_str()
            .ok_or_else(|| RecipeError::new(format!("{path}.id"), "shape", "the id is text"))?;
        match kind_of(id, registry) {
            Kind::Colour => {
                return Err(RecipeError::new(
                    path,
                    "colour_operation",
                    format!("`{id}` makes a colour image: a composition is already one"),
                ));
            }
            Kind::Geometric if usage == Use::Role => {
                return Err(RecipeError::new(
                    path,
                    "geometry_in_role_chain",
                    format!(
                        "`{id}` on one channel would move it against the others: put it in `finish`"
                    ),
                ));
            }
            Kind::Positional => {
                return Err(RecipeError::new(
                    path,
                    "positional_in_composition",
                    format!(
                        "`{id}` needs to know where the pixels are on the Earth, which a composition does not"
                    ),
                ));
            }
            Kind::Adaptive if usage == Use::Finish => {
                return Err(RecipeError::new(
                    path,
                    "adaptive_in_finish",
                    format!(
                        "`{id}` would act on each colour channel on its own and shift the colours: use it in the chain of a source"
                    ),
                ));
            }
            Kind::Pointwise if id == "stretch" && usage == Use::Finish => {
                return Err(RecipeError::new(
                    path,
                    "no_calibration",
                    "`stretch` needs the scale of a source: use it in the chain of a role, not in `finish`",
                ));
            }
            Kind::Unclassified if registry.get(id).is_some() => {
                return Err(RecipeError::new(
                    path,
                    "operation_not_composable",
                    format!("`{id}` cannot be used in a composition"),
                ));
            }
            _ => {}
        }
    }
    Chain::from_json(value, registry).map_err(|e| chain_error(&e, base))
}

fn chain_error(error: &ChainError, base: &str) -> RecipeError {
    match error {
        ChainError::UnknownOperation { step } => RecipeError::new(
            format!("{base}[{step}].id"),
            "unknown_operation",
            "no operation has this id",
        ),
        ChainError::UnknownVersion { step } => RecipeError::new(
            format!("{base}[{step}].version"),
            "unknown_version",
            "this build has no such version of the operation",
        ),
        ChainError::Parameter { step, error } => {
            let (code, message) = match error {
                ParamError::Unknown(_) => ("unknown_member", "the operation has no such parameter"),
                ParamError::Type(_) => {
                    ("parameter", "the value is not of the type of the parameter")
                }
                ParamError::Range(_) => ("parameter", "the value is out of range"),
            };
            RecipeError::new(
                format!("{base}[{step}].parameters.{}", error.parameter()),
                code,
                message,
            )
        }
        ChainError::Operation { step, error } => {
            let (code, message) = match error {
                OperationError::InvalidCombination(m) => ("invalid_combination", (*m).to_owned()),
                OperationError::EmptyResult => {
                    ("empty_result", "the step leaves no pixel".to_owned())
                }
                OperationError::ColourInput => (
                    "colour_operation",
                    "the step follows a colour step".to_owned(),
                ),
                OperationError::NoCalibration => (
                    "no_calibration",
                    "the step needs a scale of the values".to_owned(),
                ),
                OperationError::UnitMismatch => (
                    "unit_mismatch",
                    "the unit of the table is not the unit of the values".to_owned(),
                ),
                OperationError::InvalidTable(m) => ("invalid_table", (*m).to_owned()),
                OperationError::NoGeoreference => (
                    "no_georeference",
                    "the step needs the navigation of the image".to_owned(),
                ),
                OperationError::Cancelled => ("cancelled", "the step was cancelled".to_owned()),
            };
            RecipeError::new(format!("{base}[{step}]"), code, message)
        }
        ChainError::Shape | ChainError::Empty | ChainError::Cancelled => {
            RecipeError::new(base, "shape", "a chain is an array of at most 16 steps")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> Registry {
        Registry::standard()
    }

    fn valid() -> Value {
        json!({
            "schema": 1,
            "name": "Test recipe",
            "description": "three channels",
            "roles": {
                "red": {"channel": "13", "chain": [{"id": "invert"}]},
                "green": {"channel": "2"},
                "blue": {"channel": "7", "chain": [
                    {"id": "levels", "parameters": {"whitePoint": 9000}},
                    {"id": "gamma", "parameters": {"gamma": 120}}
                ]}
            },
            "finish": [{"id": "crop", "parameters": {"left": 1000}}, {"id": "rotate"}]
        })
    }

    fn refused(mut recipe: Value, edit: impl FnOnce(&mut Value)) -> RecipeError {
        edit(&mut recipe);
        Recipe::from_json(&recipe, &registry()).unwrap_err()
    }

    fn at(error: &RecipeError, field: &str, code: &str) {
        assert_eq!((error.field.as_str(), error.code), (field, code), "{error}");
        assert_ne!(error.message, "");
    }

    #[test]
    fn a_valid_recipe_is_read_and_exposes_its_parts() {
        let recipe = Recipe::from_json(&valid(), &registry()).unwrap();
        assert_eq!(recipe.name(), "Test recipe");
        assert_eq!(recipe.description(), Some("three channels"));
        assert_eq!(recipe.channel(Role::Red), "13");
        assert_eq!(recipe.channel(Role::Green), "2");
        assert_eq!(recipe.chain(Role::Red).steps().len(), 1);
        assert!(recipe.chain(Role::Green).is_empty());
        assert_eq!(recipe.chain(Role::Blue).steps().len(), 2);
        assert_eq!(recipe.finish().steps().len(), 2);
        assert_eq!(recipe.channels(), ["13", "2", "7"]);
    }

    #[test]
    fn chains_description_and_finish_are_optional() {
        let recipe = Recipe::from_json(
            &json!({"schema": 1, "name": "x", "roles": {
                "red": {"channel": "2"}, "green": {"channel": "2"}, "blue": {"channel": "13"}}}),
            &registry(),
        )
        .unwrap();
        assert_eq!(recipe.description(), None);
        assert!(recipe.finish().is_empty());
        // A channel can feed several roles; it is listed once.
        assert_eq!(recipe.channels(), ["2", "13"]);
    }

    #[test]
    fn the_recipe_round_trips_through_json_with_every_parameter() {
        let recipe = Recipe::from_json(&valid(), &registry()).unwrap();
        let written = recipe.to_json();
        assert_eq!(written["schema"], 1);
        assert_eq!(
            written["roles"]["blue"]["chain"][1],
            json!({"id": "gamma", "version": 1, "parameters": {"gamma": 120}})
        );
        let again = Recipe::from_json(&written, &registry()).unwrap();
        assert_eq!(again.to_json(), written);
        assert_eq!(again.canonical(), recipe.canonical());
    }

    #[test]
    fn the_canonical_text_is_stable_and_describes_the_pixels_only() {
        let recipe = Recipe::from_json(&valid(), &registry()).unwrap();
        assert_eq!(
            recipe.canonical(),
            "rgb@1|red=13[invert@1{}]|green=2[]|blue=7[levels@1{blackPoint=0,whitePoint=9000};gamma@1{gamma=120}]\
             |finish[crop@1{bottom=0,left=1000,right=0,top=0};rotate@1{angle=90}]"
        );
        // Another name and description, the same pixels, the same text.
        let mut other = valid();
        other["name"] = json!("Renamed");
        other["description"] = json!("");
        assert_eq!(
            Recipe::from_json(&other, &registry()).unwrap().canonical(),
            recipe.canonical()
        );
        // A different parameter, channel or role order changes it.
        let mut changed = valid();
        changed["roles"]["red"]["channel"] = json!("14");
        assert_ne!(
            Recipe::from_json(&changed, &registry())
                .unwrap()
                .canonical(),
            recipe.canonical()
        );
        let mut swapped = valid();
        swapped["roles"]["green"]["channel"] = json!("13");
        swapped["roles"]["red"]["channel"] = json!("2");
        swapped["roles"]["red"]["chain"] = json!([]);
        swapped["roles"]["green"]["chain"] = json!([{"id": "invert"}]);
        assert_ne!(
            Recipe::from_json(&swapped, &registry())
                .unwrap()
                .canonical(),
            recipe.canonical()
        );
    }

    #[test]
    fn the_document_and_its_members_are_checked() {
        at(
            &Recipe::from_json(&json!([]), &registry()).unwrap_err(),
            "$",
            "shape",
        );
        at(
            &refused(valid(), |v| v["extra"] = json!(1)),
            "extra",
            "unknown_member",
        );
        at(
            &refused(valid(), |v| {
                v.as_object_mut().unwrap().remove("schema");
            }),
            "schema",
            "missing",
        );
        for bad in [json!(2), json!(0), json!("1"), json!(1.5), json!(null)] {
            at(&refused(valid(), |v| v["schema"] = bad), "schema", "schema");
        }
        at(
            &refused(valid(), |v| {
                v.as_object_mut().unwrap().remove("name");
            }),
            "name",
            "missing",
        );
        at(
            &refused(valid(), |v| {
                v.as_object_mut().unwrap().remove("roles");
            }),
            "roles",
            "missing",
        );
        at(
            &refused(valid(), |v| v["roles"] = json!([])),
            "roles",
            "shape",
        );
        at(
            &refused(valid(), |v| v["roles"]["alpha"] = json!({})),
            "roles.alpha",
            "unknown_member",
        );
        at(
            &refused(valid(), |v| {
                v["roles"].as_object_mut().unwrap().remove("green");
            }),
            "roles.green",
            "missing",
        );
        at(
            &refused(valid(), |v| v["roles"]["green"] = json!("2")),
            "roles.green",
            "shape",
        );
        at(
            &refused(valid(), |v| v["roles"]["blue"]["colour"] = json!(1)),
            "roles.blue.colour",
            "unknown_member",
        );
    }

    #[test]
    fn the_name_and_the_description_are_bounded_and_printable() {
        for bad in [
            json!(""),
            json!("   "),
            json!("a".repeat(61)),
            json!("two\nlines"),
            json!(7),
        ] {
            at(&refused(valid(), |v| v["name"] = bad), "name", "name");
        }
        let mut sixty = valid();
        sixty["name"] = json!("é".repeat(60));
        assert!(Recipe::from_json(&sixty, &registry()).is_ok());
        for bad in [json!("d".repeat(201)), json!("tab\there"), json!(3)] {
            at(
                &refused(valid(), |v| v["description"] = bad),
                "description",
                "description",
            );
        }
        let mut long = valid();
        long["description"] = json!("d".repeat(200));
        assert!(Recipe::from_json(&long, &registry()).is_ok());
    }

    #[test]
    fn the_channel_is_one_to_sixteen_safe_characters() {
        for bad in [
            json!(""),
            json!("a".repeat(17)),
            json!("1 3"),
            json!("13/x"),
            json!("é"),
            json!(13),
        ] {
            at(
                &refused(valid(), |v| v["roles"]["green"]["channel"] = bad),
                "roles.green.channel",
                "channel",
            );
        }
        at(
            &refused(valid(), |v| {
                v["roles"]["red"].as_object_mut().unwrap().remove("channel");
            }),
            "roles.red.channel",
            "missing",
        );
        let mut ok = valid();
        ok["roles"]["green"]["channel"] = json!("A_b-9".repeat(3));
        assert!(Recipe::from_json(&ok, &registry()).is_ok());
    }

    #[test]
    fn a_chain_is_refused_with_the_position_of_the_step() {
        at(
            &refused(valid(), |v| v["roles"]["red"]["chain"] = json!({})),
            "roles.red.chain",
            "shape",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = Value::Array(vec![json!({"id": "invert"}); 17]);
            }),
            "roles.red.chain",
            "too_many_steps",
        );
        let mut sixteen = valid();
        sixteen["roles"]["red"]["chain"] = Value::Array(vec![json!({"id": "invert"}); 16]);
        assert!(Recipe::from_json(&sixteen, &registry()).is_ok());
        at(
            &refused(valid(), |v| v["roles"]["red"]["chain"] = json!([1])),
            "roles.red.chain[0]",
            "shape",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = json!([{"id": "invert", "extra": 1}]);
            }),
            "roles.red.chain[0].extra",
            "unknown_member",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = json!([{"version": 1}]);
            }),
            "roles.red.chain[0].id",
            "missing",
        );
        at(
            &refused(valid(), |v| v["roles"]["red"]["chain"] = json!([{"id": 4}])),
            "roles.red.chain[0].id",
            "shape",
        );
    }

    #[test]
    fn the_operations_and_parameters_of_a_chain_are_checked_against_the_registry() {
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = json!([{"id": "invert"}, {"id": "blur"}]);
            }),
            "roles.red.chain[1].id",
            "unknown_operation",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = json!([{"id": "invert", "version": 9}]);
            }),
            "roles.red.chain[0].version",
            "unknown_version",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] =
                    json!([{"id": "invert"}, {"id": "gamma", "parameters": {"gamma": 5}}]);
            }),
            "roles.red.chain[1].parameters.gamma",
            "parameter",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] =
                    json!([{"id": "gamma", "parameters": {"gamma": "bright"}}]);
            }),
            "roles.red.chain[0].parameters.gamma",
            "parameter",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["red"]["chain"] = json!([{"id": "gamma", "parameters": {"gam": 1}}]);
            }),
            "roles.red.chain[0].parameters.gam",
            "unknown_member",
        );
        at(
            &refused(valid(), |v| {
                v["roles"]["blue"]["chain"] = json!([
                    {"id": "levels", "parameters": {"blackPoint": 9000, "whitePoint": 1000}}
                ]);
            }),
            "roles.blue.chain[0]",
            "invalid_combination",
        );
        at(
            &refused(valid(), |v| {
                v["finish"] =
                    json!([{"id": "invert"}, {"id": "crop", "parameters": {"left": 99_990}}]);
            }),
            "finish[1].parameters.left",
            "parameter",
        );
        at(
            &refused(valid(), |v| v["finish"] = json!(5)),
            "finish",
            "shape",
        );
        at(
            &refused(valid(), |v| {
                v["finish"] =
                    json!([{"id": "lut", "parameters": {"preset": "custom", "custom": "x"}}]);
            }),
            "finish[0]",
            "invalid_table",
        );
    }

    #[test]
    fn colour_operations_are_refused_in_a_role_chain_and_in_finish() {
        for id in ["colormap", "gradient"] {
            at(
                &refused(valid(), |v| {
                    v["roles"]["green"]["chain"] = json!([{"id": id}]);
                }),
                "roles.green.chain[0]",
                "colour_operation",
            );
            at(
                &refused(valid(), |v| {
                    v["finish"] = json!([{"id": "invert"}, {"id": id}]);
                }),
                "finish[1]",
                "colour_operation",
            );
            // The step after a colour step is not what is reported: the colour step is.
            at(
                &refused(valid(), |v| {
                    v["finish"] = json!([{"id": id}, {"id": "invert"}]);
                }),
                "finish[0]",
                "colour_operation",
            );
        }
    }

    #[test]
    fn clahe_is_allowed_on_a_source_and_refused_in_finish() {
        let mut ok = valid();
        ok["roles"]["red"]["chain"] = json!([{"id": "clahe", "parameters": {"tilesX": 4}}]);
        assert!(Recipe::from_json(&ok, &registry()).is_ok());
        at(
            &refused(valid(), |v| v["finish"] = json!([{"id": "clahe"}])),
            "finish[0]",
            "adaptive_in_finish",
        );
    }

    #[test]
    fn geometry_is_refused_on_a_single_role_and_allowed_in_finish() {
        for id in ["crop", "rotate", "flip"] {
            at(
                &refused(valid(), |v| {
                    v["roles"]["red"]["chain"] = json!([{"id": id}]);
                }),
                "roles.red.chain[0]",
                "geometry_in_role_chain",
            );
        }
        let mut ok = valid();
        ok["finish"] = json!([{"id": "crop"}, {"id": "rotate"}, {"id": "flip"}]);
        assert!(Recipe::from_json(&ok, &registry()).is_ok());
    }

    #[test]
    fn every_operation_of_the_registry_is_classified_for_compositions() {
        let registry = registry();
        for info in registry.infos() {
            assert_ne!(
                kind_of(info.id, &registry),
                Kind::Unclassified,
                "`{}` needs a decision: pointwise, geometric or colour",
                info.id
            );
        }
    }
}
