// SPDX-License-Identifier: GPL-3.0-or-later

//! The composition itself: three grayscale sources, one per role, become one 8-bit RGB image.
//!
//! Steps, in this order (each role is finished before the next is loaded, so at most one 16-bit
//! image is alive at a time):
//!
//! 1. **Pre-chain** of the role, at the bit depth the source was transmitted with (an empty chain
//!    does nothing);
//! 2. **conversion to 8 bits** with the display mapping of the crate ([`Image::display_samples`]:
//!    `value >> (bits - 8)` above 8 bits, unchanged at 8, spread over 0 to 255 below), after which
//!    the 16-bit cells are dropped;
//! 3. **alignment** to the common grid (the plane with the most pixels, red, green, blue on a tie): a
//!    smaller plane is enlarged by the bilinear formula of the `align` module; a plane whose shape
//!    differs from the grid's by more than one pixel is refused with [`ComposeError::Shape`], never
//!    stretched;
//! 4. the **finish chain**, applied to each of the three 8-bit planes independently (every allowed
//!    operation is pointwise or geometric, so this is the same as applying it to the RGB image; see
//!    the recipe module);
//! 5. the **merge** into an interleaved RGB [`Image`] (8 bits, no alpha).
//!
//! Peak memory, for `P` pixels on the grid: 3 planes of 1 octet + the output of 6 octets (16-bit
//! cells, 3 per pixel) = 9 octets per pixel at the merge, 265 MB for a 5424 x 5424 full disk
//! (29.4 Mpx); while a source is converted the peak is its 16-bit image (2 octets per pixel, 59 MB)
//! with the planes of the roles already done (1 octet each), and while the finish chain works on a
//! plane there is a 16-bit working copy of it (2 octets per pixel, 4 with a crop or a rotation).
//! None of these exceeds the merge; a `GeoColor` merge (task 381) keeps the two source planes and the
//! three colour planes (5 octets per pixel) with about 60 MB of land data, also under it. The caller that decodes the sources lazily ([`compose_with`]) never
//! holds more than one 16-bit source at a time; [`compose`] takes the three already decoded.

use super::align::{compatible, resample};
use std::time::SystemTime;

use super::recipe::{DifferenceTerm, Fusion, FusionColours, Merge, Recipe};
use super::role::{ROLES, Role};
use crate::chain::{Chain, ChainError};
use crate::geocolor::{GeoColorError, Levels, paint_land};
use crate::image::{Image, ImageError};
use crate::operation::OperationError;
use crate::{catalog, false_colour, geofusion};

/// The chain of a composition a failure happened in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The pre-chain of a role.
    Role(Role),
    /// The finish chain.
    Finish,
}

/// Why a composition produced no image.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComposeError {
    /// A role has no source image.
    Missing {
        /// The role.
        role: Role,
    },
    /// The source of a role is a colour image: only grayscale sources compose.
    NotGray {
        /// The role.
        role: Role,
    },
    /// The loader of [`compose_with`] could not provide the source of a role.
    Source {
        /// The role.
        role: Role,
    },
    /// The shape (the proportions) of the source of a role differs from the grid's by more than one
    /// pixel at the grid size: the sources are not the same area.
    Shape {
        /// The role.
        role: Role,
    },
    /// A step of a chain failed.
    Operation {
        /// The chain.
        stage: Stage,
        /// The step, from 0.
        step: usize,
        /// The reason.
        error: OperationError,
    },
    /// The recipe names a table or a curve this build and the library do not have.
    UnknownTable,
    /// A difference merge needs the scale of the image data function of every source, and the source
    /// of this role has none.
    NoCalibration {
        /// The role.
        role: Role,
    },
    /// The scales of the sources of a difference merge are not in the same unit.
    UnitMismatch,
    /// The land of a `GeoColor` merge cannot be found: the red source has no georeference, or the time
    /// of the scan was not given.
    NotGeoreferenced,
    /// The built-in land data could not be read.
    LandData,
    /// The composition was asked to stop.
    Cancelled,
    /// The result could not be made as an image.
    Image(ImageError),
}

impl std::fmt::Display for ComposeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing { role } => write!(f, "the {role} role has no source image"),
            Self::NotGray { role } => write!(f, "the {role} source is not a grayscale image"),
            Self::Source { role } => write!(f, "the {role} source could not be read"),
            Self::Shape { role } => write!(
                f,
                "the {role} source does not have the proportions of the largest source"
            ),
            Self::Operation { stage, step, error } => {
                let which = match stage {
                    Stage::Role(role) => format!("the {role} chain"),
                    Stage::Finish => "the finish chain".to_owned(),
                };
                write!(f, "step {step} of {which} failed: {error:?}")
            }
            Self::UnknownTable => {
                f.write_str("the table or the curve of the recipe does not exist")
            }
            Self::NoCalibration { role } => write!(
                f,
                "the {role} source has no image data function (scale), which a difference needs"
            ),
            Self::UnitMismatch => {
                f.write_str("the sources of a difference are not in the same unit")
            }
            Self::NotGeoreferenced => {
                f.write_str("the visible source is not georeferenced, so its land is not known")
            }
            Self::LandData => f.write_str("the built-in land data could not be read"),
            Self::Cancelled => f.write_str("the composition was cancelled"),
            Self::Image(error) => write!(f, "the result is not a valid image: {error:?}"),
        }
    }
}

impl std::error::Error for ComposeError {}

/// The grayscale source images of a composition, addressed by role.
#[derive(Clone, Debug, Default)]
pub struct Inputs {
    images: [Option<Image>; 3],
}

impl Inputs {
    /// No image yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The same set with `image` as the source of `role`.
    #[must_use]
    pub fn with(mut self, role: Role, image: Image) -> Self {
        self.images[role.index()] = Some(image);
        self
    }

    /// Sets the source of `role`, returning the one it replaces.
    pub fn insert(&mut self, role: Role, image: Image) -> Option<Image> {
        self.images[role.index()].replace(image)
    }

    /// The source of `role`, when there is one.
    #[must_use]
    pub fn get(&self, role: Role) -> Option<&Image> {
        self.images[role.index()].as_ref()
    }
}

/// An 8-bit grayscale plane.
struct Plane {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl Plane {
    fn count(&self) -> u64 {
        u64::from(self.width) * u64::from(self.height)
    }
}

/// Composes `inputs` by `recipe` into an 8-bit RGB image. `cancelled` is asked between the stages and
/// before each step of a chain; a `true` ends the composition with [`ComposeError::Cancelled`].
///
/// # Errors
///
/// [`ComposeError`]. Nothing is produced for sources that do not fit: whether they belong to the same
/// observation is the business of [`match_sources`](super::match_sources), which the caller runs
/// first.
pub fn compose(
    recipe: &Recipe,
    inputs: Inputs,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, ComposeError> {
    let mut inputs = inputs;
    compose_with(
        recipe,
        &mut |role| {
            inputs.images[role.index()]
                .take()
                .ok_or(ComposeError::Missing { role })
        },
        cancelled,
    )
}

/// Like [`compose`], asking `load` for the source of each role just before it is processed, in the
/// order red, green, blue, and dropping its 16-bit cells as soon as the role is converted to 8 bits:
/// a caller that decodes the sources itself keeps at most one 16-bit image in memory.
///
/// # Errors
///
/// [`ComposeError`]; an error of `load` is returned as it is.
pub fn compose_with(
    recipe: &Recipe,
    load: &mut dyn FnMut(Role) -> Result<Image, ComposeError>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, ComposeError> {
    compose_with_tables(
        recipe,
        load,
        &|id| false_colour::entry(id).and_then(|e| e.table().ok()),
        &|id| false_colour::curve(id).map(|(c, _)| c),
        None,
        cancelled,
    )
}

/// Like [`compose_with`], with the tables and curves a two-dimensional lookup recipe names found by
/// `tables` and `curves` (the built-in ones and the imported ones). A recipe that merges as RGB never
/// asks for them, and the `blue` source of a lookup is never loaded. `time` is the time of the scan,
/// which a `GeoColor` merge needs for the season.
///
/// # Errors
///
/// [`ComposeError`]; [`ComposeError::UnknownTable`] when a table or a curve is not found.
pub fn compose_with_tables(
    recipe: &Recipe,
    load: &mut dyn FnMut(Role) -> Result<Image, ComposeError>,
    tables: &dyn Fn(&str) -> Option<false_colour::Table2d>,
    curves: &dyn Fn(&str) -> Option<false_colour::Curve>,
    time: Option<SystemTime>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, ComposeError> {
    if let Merge::Difference { terms } = recipe.merge() {
        let planes = difference_planes(terms, load, cancelled)?;
        return finish_and_merge(recipe, planes, cancelled);
    }
    let read = recipe.roles_read();
    let mut planes: Vec<Plane> = Vec::with_capacity(3);
    let mut land = None;
    let mut fusion = None;
    for &role in read {
        if cancelled() {
            return Err(ComposeError::Cancelled);
        }
        let image = load(role)?;
        if let Merge::GeoColor(geo) = recipe.merge() {
            // What the merge needs of a source beyond its pixels; refused before any work is done.
            if role == Role::Red {
                let georeference = image.georeference().cloned();
                land = Some(
                    georeference
                        .zip(time)
                        .ok_or(ComposeError::NotGeoreferenced)?,
                );
            } else if let Some(spec) = &geo.fusion {
                fusion = Some((fusion_colours(spec, &image)?, spec.strength));
            }
        }
        planes.push(prepare(recipe, role, image, cancelled)?);
    }

    align(read, &mut planes, cancelled)?;

    let lookup = match recipe.merge() {
        Merge::Lookup2d {
            table,
            curve,
            column_curve,
        } => Some((table, curve, column_curve, None)),
        Merge::GeoColor(geo) => Some((
            &geo.table,
            &geo.curve,
            &geo.column_curve,
            Some(geo.strength),
        )),
        Merge::Rgb | Merge::Difference { .. } => None,
    };
    if let Some((table, curve, column_curve, strength)) = lookup {
        let table = tables(table).ok_or(ComposeError::UnknownTable)?;
        let named = |id: &Option<String>| {
            let curve = id
                .as_deref()
                .map(|id| curves(id).ok_or(ComposeError::UnknownTable));
            curve.transpose()
        };
        let (curve, column_curve) = (named(curve)?, named(column_curve)?);
        let mut columns = planes
            .pop()
            .ok_or(ComposeError::Missing { role: Role::Green })?;
        let mut rows = planes
            .pop()
            .ok_or(ComposeError::Missing { role: Role::Red })?;
        let (width, height) = (rows.width, rows.height);
        let columns_wide = width as usize;
        false_colour::to_levels(&mut rows.pixels, columns_wide, curve.as_ref());
        false_colour::to_levels(&mut columns.pixels, columns_wide, column_curve.as_ref());
        let mut colour = false_colour::read_table(&rows.pixels, &columns.pixels, &table);
        if let Some((strength, (georeference, time))) = strength.zip(land) {
            let levels = Levels {
                visible: &rows.pixels,
                infrared: &columns.pixels,
                width: columns_wide,
            };
            let strength = f32::from(strength) / 100.0;
            let georeference = georeference.as_ref();
            paint_land(&mut colour, levels, georeference, time, strength, cancelled)?;
        }
        drop(rows);
        if let Some((colours, strength)) = fusion {
            let strength = f32::from(strength) / 100.0;
            geofusion::fuse(
                &mut colour,
                &columns.pixels,
                &colours,
                columns_wide,
                strength,
                cancelled,
            )
            .map_err(|_| ComposeError::Cancelled)?;
        }
        drop(columns);
        planes = colour
            .into_iter()
            .map(|pixels| Plane {
                width,
                height,
                pixels,
            })
            .collect();
    }

    finish_and_merge(recipe, planes, cancelled)
}

impl From<GeoColorError> for ComposeError {
    fn from(error: GeoColorError) -> Self {
        match error {
            GeoColorError::Cancelled => Self::Cancelled,
            GeoColorError::Data => Self::LandData,
        }
    }
}

/// Brings the `planes` of the roles `read` to one grid.
fn align(
    read: &[Role],
    planes: &mut [Plane],
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ComposeError> {
    // The grid: the plane with the most pixels, red, green, blue on a tie.
    let mut best = 0;
    for n in 1..planes.len() {
        if planes[n].count() > planes[best].count() {
            best = n;
        }
    }
    let (grid_w, grid_h) = (planes[best].width, planes[best].height);
    for &role in read {
        let plane = &planes[role.index()];
        if !compatible(plane.width, plane.height, grid_w, grid_h) {
            return Err(ComposeError::Shape { role });
        }
    }
    for &role in read {
        if cancelled() {
            return Err(ComposeError::Cancelled);
        }
        let plane = &mut planes[role.index()];
        if (plane.width, plane.height) != (grid_w, grid_h) {
            plane.pixels = resample(&plane.pixels, plane.width, plane.height, grid_w, grid_h);
            plane.width = grid_w;
            plane.height = grid_h;
        }
    }
    Ok(())
}

/// The enhanced colour of each 8-bit level of the infrared source of a fusion.
fn fusion_colours(spec: &Fusion, image: &Image) -> Result<[[u8; 3]; 256], ComposeError> {
    let mut out = [[0; 3]; 256];
    match &spec.colours {
        FusionColours::Levels(id) => {
            let (colours, _) =
                false_colour::infrared_colours(id).ok_or(ComposeError::UnknownTable)?;
            for (to, from) in out.iter_mut().zip(colours) {
                *to = from;
            }
        }
        FusionColours::Gradient(id) => {
            let gradient = catalog::gradient_named(id).ok_or(ComposeError::UnknownTable)?;
            let role = Role::Green;
            let scale = image.scale().ok_or(ComposeError::NoCalibration { role })?;
            if !scale.is_kelvin() {
                return Err(ComposeError::UnitMismatch);
            }
            // The counts an 8-bit level stands for (`Image::display_samples`): the middle one.
            let max = u32::from(image.max_value());
            for (level, to) in (0_u32..).zip(out.iter_mut()) {
                let count = if image.bits() > 8 {
                    let shift = u32::from(image.bits()) - 8;
                    level << shift | 1 << (shift - 1)
                } else {
                    (level * max + 127) / 255
                };
                let count = u16::try_from(count).unwrap_or(u16::MAX);
                if let Some(value) = scale.milli(count) {
                    let [r, g, b, _] = gradient.color_at(value);
                    *to = [r, g, b];
                }
            }
        }
    }
    Ok(out)
}

/// The finish chain on each plane, then the merge into the RGB image.
fn finish_and_merge(
    recipe: &Recipe,
    mut planes: Vec<Plane>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, ComposeError> {
    if !recipe.finish().is_empty() {
        for role in ROLES {
            let plane = &mut planes[role.index()];
            finish_plane(recipe.finish(), plane, cancelled)?;
        }
    }

    if cancelled() {
        return Err(ComposeError::Cancelled);
    }
    merge(planes)
}

/// The planes of a difference merge (task 253): the three sources are read at their transmitted bit
/// depth, each pixel's value comes from the scale of its source (`plus - minus`, in thousandths) and is
/// stretched linearly to 0-255, rounding half up and clamping outside the range. A count the scale has
/// no value for gives 0. The sources must be grayscale, have a scale of one unit and the same size.
fn difference_planes(
    terms: &[DifferenceTerm; 3],
    load: &mut dyn FnMut(Role) -> Result<Image, ComposeError>,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<Plane>, ComposeError> {
    let mut images: Vec<Image> = Vec::with_capacity(3);
    for role in ROLES {
        if cancelled() {
            return Err(ComposeError::Cancelled);
        }
        let image = load(role)?;
        if image.is_color() {
            return Err(ComposeError::NotGray { role });
        }
        if image.scale().is_none() {
            return Err(ComposeError::NoCalibration { role });
        }
        images.push(image);
    }
    let unit = images[0]
        .scale()
        .map(|s| s.unit().trim().to_ascii_lowercase());
    for image in &images {
        let this = image.scale().map(|s| s.unit().trim().to_ascii_lowercase());
        let same = this == unit
            || image
                .scale()
                .zip(images[0].scale())
                .is_some_and(|(a, b)| a.is_kelvin() && b.is_kelvin());
        if !same {
            return Err(ComposeError::UnitMismatch);
        }
    }
    let (width, height) = (images[0].width(), images[0].height());
    for role in ROLES {
        let image = &images[role.index()];
        if (image.width(), image.height()) != (width, height) {
            return Err(ComposeError::Shape { role });
        }
    }
    let mut planes = Vec::with_capacity(3);
    for term in terms {
        if cancelled() {
            return Err(ComposeError::Cancelled);
        }
        let plus = &images[term.plus.index()];
        let minus = term.minus.map(|r| &images[r.index()]);
        let (Some(plus_scale), minus_scale) = (plus.scale(), minus.and_then(|m| m.scale())) else {
            return Err(ComposeError::NoCalibration { role: term.plus });
        };
        let span = i128::from(term.to - term.from);
        let (d, flip) = if span < 0 {
            (-span, true)
        } else {
            (span, false)
        };
        let pixels = plus
            .samples()
            .iter()
            .enumerate()
            .map(|(n, &count)| {
                let Some(mut value) = plus_scale.milli(count) else {
                    return 0;
                };
                if let (Some(m), Some(ms)) = (minus, minus_scale) {
                    let Some(sub) = ms.milli(m.samples()[n]) else {
                        return 0;
                    };
                    value -= sub;
                }
                let numerator = i128::from(value - term.from) * 255;
                let n = if flip { -numerator } else { numerator };
                let stretched = (2 * n + d).div_euclid(2 * d);
                u8::try_from(stretched.clamp(0, 255)).unwrap_or(u8::MAX)
            })
            .collect();
        planes.push(Plane {
            width,
            height,
            pixels,
        });
    }
    Ok(planes)
}

/// Pre-chain and conversion to 8 bits of one source; the 16-bit image is dropped on return.
fn prepare(
    recipe: &Recipe,
    role: Role,
    image: Image,
    cancelled: &dyn Fn() -> bool,
) -> Result<Plane, ComposeError> {
    if image.is_color() {
        return Err(ComposeError::NotGray { role });
    }
    let chain = recipe.chain(role);
    let image = if chain.is_empty() {
        image
    } else {
        run(chain, image, Stage::Role(role), cancelled)?
    };
    Ok(Plane {
        width: image.width(),
        height: image.height(),
        pixels: image.display_samples(),
    })
}

fn run(
    chain: &Chain,
    image: Image,
    stage: Stage,
    cancelled: &dyn Fn() -> bool,
) -> Result<Image, ComposeError> {
    chain.apply_until(image, cancelled).map_err(|e| match e {
        ChainError::Cancelled => ComposeError::Cancelled,
        ChainError::Operation { step, error } => ComposeError::Operation { stage, step, error },
        // A checked chain cannot be empty or malformed; report it as the step it stopped at.
        ChainError::Empty
        | ChainError::Shape
        | ChainError::UnknownOperation { .. }
        | ChainError::UnknownVersion { .. }
        | ChainError::Parameter { .. } => ComposeError::Operation {
            stage,
            step: 0,
            error: OperationError::EmptyResult,
        },
    })
}

/// Applies the finish chain to one 8-bit plane; the plane takes the size the chain gives it.
fn finish_plane(
    chain: &Chain,
    plane: &mut Plane,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), ComposeError> {
    let cells: Vec<u16> = plane.pixels.iter().map(|&v| u16::from(v)).collect();
    plane.pixels = Vec::new();
    let image = run(
        chain,
        Image::from_parts(plane.width, plane.height, 8, cells),
        Stage::Finish,
        cancelled,
    )?;
    plane.width = image.width();
    plane.height = image.height();
    plane.pixels = image
        .into_samples()
        .into_iter()
        .map(|s| u8::try_from(s).unwrap_or(u8::MAX))
        .collect();
    Ok(())
}

/// Interleaves three planes of the same size into an RGB image, dropping each plane once copied.
fn merge(planes: Vec<Plane>) -> Result<Image, ComposeError> {
    let (width, height) = (planes[0].width, planes[0].height);
    for role in ROLES {
        // The finish chain treats the planes alike, so this holds; it is checked, not assumed.
        if (planes[role.index()].width, planes[role.index()].height) != (width, height) {
            return Err(ComposeError::Shape { role });
        }
    }
    let pixels = (width as usize) * (height as usize);
    let mut out = vec![0_u16; pixels * 3];
    for (k, plane) in planes.into_iter().enumerate() {
        for (cell, &value) in out.iter_mut().skip(k).step_by(3).zip(&plane.pixels) {
            *cell = u16::from(value);
        }
    }
    Image::new_color(width, height, 3, out).map_err(ComposeError::Image)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Registry;
    use serde_json::{Value, json};

    fn recipe(red: &Value, green: &Value, blue: &Value, finish: &Value) -> Recipe {
        Recipe::from_json(
            &json!({"schema": 1, "name": "t", "roles": {
                "red": {"channel": "13", "chain": red},
                "green": {"channel": "2", "chain": green},
                "blue": {"channel": "7", "chain": blue}},
                "finish": finish}),
            &Registry::standard(),
        )
        .unwrap()
    }

    fn plain() -> Recipe {
        recipe(&json!([]), &json!([]), &json!([]), &json!([]))
    }

    fn gray(w: u32, h: u32, bits: u8, samples: &[u16]) -> Image {
        Image::new(w, h, bits, samples.to_vec()).unwrap()
    }

    fn never() -> bool {
        false
    }

    fn inputs(r: Image, g: Image, b: Image) -> Inputs {
        Inputs::new()
            .with(Role::Red, r)
            .with(Role::Green, g)
            .with(Role::Blue, b)
    }

    fn lookup(blue_channel: &str) -> Result<Recipe, crate::compose::RecipeError> {
        Recipe::from_json(
            &json!({"schema": 1, "name": "fc", "roles": {
                "red": {"channel": "2"}, "green": {"channel": "13"},
                "blue": {"channel": blue_channel}},
                "merge": {"kind": "lookup2d", "table": "wxstar", "curve": "wxstar"}}),
            &Registry::standard(),
        )
    }

    #[test]
    fn a_lookup_recipe_reads_two_sources_and_never_asks_for_the_blue_one() {
        let recipe = lookup("13").unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let out = compose_with(
            &recipe,
            &mut |role| {
                asked.borrow_mut().push(role);
                Ok(gray(2, 1, 8, &[0, 255]))
            },
            &never,
        )
        .unwrap();
        assert_eq!(*asked.borrow(), [Role::Red, Role::Green]);
        let table = crate::false_colour::entry("wxstar")
            .unwrap()
            .table()
            .unwrap();
        let (curve, _) = crate::false_colour::curve("wxstar").unwrap();
        // Pixel 0: row 0 (curve 0) and column 0; pixel 1: both 255 are the white fill, made black.
        assert_eq!(out.samples()[..3], table.at(curve.get(0), 0).map(u16::from));
        assert_eq!(out.samples()[3..], table.at(0, 0).map(u16::from));
        assert_eq!((out.channels(), out.bits()), (3, 8));
    }

    #[test]
    fn a_lookup_recipe_needs_blue_to_repeat_green_and_a_known_table() {
        assert_eq!(lookup("7").unwrap_err().code, "lookup_roles");
        let mut recipe = lookup("13").unwrap().to_json();
        recipe["merge"]["table"] = json!("nothing");
        let recipe = Recipe::from_json(&recipe, &Registry::standard()).unwrap();
        let e = compose_with(&recipe, &mut |_| Ok(gray(1, 1, 8, &[1])), &never);
        assert_eq!(e.unwrap_err(), ComposeError::UnknownTable);
    }

    #[test]
    fn a_lookup_recipe_is_written_back_and_has_its_own_canonical_text() {
        let recipe = lookup("13").unwrap();
        assert_eq!(
            recipe.canonical(),
            "lookup2d@1:wxstar:wxstar|red=2[]|green=13[]|finish[]"
        );
        let again = Recipe::from_json(&recipe.to_json(), &Registry::standard()).unwrap();
        assert_eq!(again.canonical(), recipe.canonical());
        assert_ne!(recipe.canonical(), plain().canonical());
    }

    /// Task 380: the curve of the columns is applied to the second source, and a recipe without it is
    /// written and named as before.
    #[test]
    fn a_lookup_recipe_can_name_a_curve_for_the_columns_too() {
        let json = json!({"schema": 1, "name": "h9", "roles": {
            "red": {"channel": "VIS"}, "green": {"channel": "IR1"},
            "blue": {"channel": "IR1"}},
            "merge": {"kind": "lookup2d", "table": "himawari9",
                      "curve": "himawari9-vs", "columnCurve": "himawari9-ir"}});
        let recipe = Recipe::from_json(&json, &Registry::standard()).unwrap();
        assert_eq!(
            recipe.canonical(),
            "lookup2d@1:himawari9:himawari9-vs:columns=himawari9-ir|red=VIS[]|green=IR1[]|finish[]"
        );
        assert_eq!(recipe.to_json()["merge"]["columnCurve"], "himawari9-ir");
        let again = Recipe::from_json(&recipe.to_json(), &Registry::standard()).unwrap();
        assert_eq!(again.canonical(), recipe.canonical());
        // Without the key the recipe has no `columnCurve` and the text it always had.
        assert!(lookup("13").unwrap().to_json()["merge"]["columnCurve"].is_null());

        let out = compose_with(
            &recipe,
            &mut |role| {
                Ok(match role {
                    Role::Red => gray(2, 1, 8, &[40, 120]),
                    _ => gray(2, 1, 8, &[30, 60]),
                })
            },
            &never,
        )
        .unwrap();
        let table = crate::false_colour::entry("himawari9")
            .unwrap()
            .table()
            .unwrap();
        let (vs, _) = crate::false_colour::curve("himawari9-vs").unwrap();
        let (ir, _) = crate::false_colour::curve("himawari9-ir").unwrap();
        let mut expected = Vec::new();
        for (r, c) in [(40_u8, 30_u8), (120, 60)] {
            expected.extend(table.at(vs.get(r), ir.get(c)).map(u16::from));
        }
        assert_eq!(out.samples(), expected);

        let mut unknown = recipe.to_json();
        unknown["merge"]["columnCurve"] = json!("nothing");
        let unknown = Recipe::from_json(&unknown, &Registry::standard()).unwrap();
        let e = compose_with(&unknown, &mut |_| Ok(gray(1, 1, 8, &[1])), &never);
        assert_eq!(e.unwrap_err(), ComposeError::UnknownTable);
    }

    // ---- the GeoColor merge (task 381) ----

    /// The whole Earth as a plain map of one pixel per degree of the 360 x 180 test images.
    #[derive(Debug)]
    struct PlainMap;

    impl crate::Georeference for PlainMap {
        fn to_pixel(&self, latitude: f64, longitude: f64) -> Option<(f64, f64)> {
            Some((longitude + 179.5, 89.5 - latitude))
        }

        fn to_geographic(&self, column: f64, line: f64) -> Option<(f64, f64)> {
            Some((89.5 - line, column - 179.5))
        }

        fn size(&self) -> (u32, u32) {
            (360, 180)
        }

        fn key(&self) -> String {
            "plain".to_owned()
        }
    }

    fn example(id: &str) -> Value {
        let found = crate::compose::examples().into_iter().find(|e| e.id == id);
        found.unwrap().recipe
    }

    fn read(value: &Value) -> Recipe {
        Recipe::from_json(value, &Registry::standard()).unwrap()
    }

    /// Clear warm ground with a storm (level 200, far under -20 C) over the middle of South America.
    fn storm(role: Role) -> Image {
        let of = |x: usize, y: usize| match role {
            Role::Red => 90,
            _ if (110..140).contains(&x) && (90..110).contains(&y) => 200,
            _ => 30,
        };
        let samples = (0..360 * 180).map(|n| of(n % 360, n / 360)).collect();
        let milli = (0..256).map(|c| Some(330_000 - c * 600)).collect();
        gray_of(samples).with_scale(Some(std::sync::Arc::new(crate::ValueScale::new(
            "K", milli,
        ))))
    }

    fn gray_of(samples: Vec<u16>) -> Image {
        Image::new(360, 180, 8, samples)
            .unwrap()
            .with_georeference(Some(std::sync::Arc::new(PlainMap)))
    }

    fn made(recipe: &Recipe, time: Option<SystemTime>) -> Result<Image, ComposeError> {
        compose_with_tables(
            recipe,
            &mut |role| Ok(storm(role)),
            &|id| false_colour::entry(id).and_then(|e| e.table().ok()),
            &|id| false_colour::curve(id).map(|(c, _)| c),
            time,
            &never,
        )
    }

    fn at(image: &Image, latitude: usize, longitude_west: usize) -> [u16; 3] {
        let n = ((89 - latitude) * 360 + 180 - longitude_west) * 3;
        [0, 1, 2].map(|k| image.samples()[n + k])
    }

    #[test]
    fn geocolor_paints_the_land_and_leaves_the_rest_as_the_lookup_makes_it() {
        let july = SystemTime::UNIX_EPOCH + std::time::Duration::from_hours(504_166);
        let geo = made(&read(&example("usrg-geocolor")), Some(july)).unwrap();
        let plain = made(&read(&example("false-colour-usradioguy")), None).unwrap();
        assert_eq!(at(&geo, 10, 140), at(&plain, 10, 140), "the Pacific");
        assert_ne!(at(&geo, 42, 94), at(&plain, 42, 94), "Iowa");
        let storm = (90 * 360 + 125) * 3;
        assert_eq!(
            geo.samples()[storm..storm + 3],
            plain.samples()[storm..storm + 3]
        );

        // The fusion lays the enhanced colour over the storm at 75 % and changes nothing else.
        let fused = made(&read(&example("usrg-geofusion")), Some(july)).unwrap();
        assert_eq!(at(&fused, 42, 94), at(&geo, 42, 94));
        let gradient = catalog::gradient_named("ssec-cira-ch13").unwrap();
        let colour = gradient.color_at(330_000 - 200 * 600);
        for (k, &enhanced) in colour[..3].iter().enumerate() {
            let below = f32::from(u8::try_from(geo.samples()[storm + k]).unwrap());
            let want = below.mul_add(0.25, f32::from(enhanced) * 0.75);
            assert!(
                (f32::from(fused.samples()[storm + k]) - want).abs() <= 1.0,
                "{k}"
            );
        }
    }

    #[test]
    fn geocolor_shows_the_cold_clouds_at_night_and_the_warm_ground_stays_dark() {
        let july = SystemTime::UNIX_EPOCH + std::time::Duration::from_hours(504_166);
        // The visible channel sees nothing: the night side of a real disk is at level 0, or a little over it.
        let night = |recipe: &str| {
            compose_with_tables(
                &read(&example(recipe)),
                &mut |role| match role {
                    Role::Red => Ok(gray_of(vec![0; 360 * 180])),
                    _ => Ok(storm(role)),
                },
                &|id| false_colour::entry(id).and_then(|e| e.table().ok()),
                &|id| false_colour::curve(id).map(|(c, _)| c),
                Some(july),
                &never,
            )
            .unwrap()
        };
        let brightest = |image: &Image, n: usize| *image.samples()[n..n + 3].iter().max().unwrap();
        let storm = (90 * 360 + 125) * 3;
        let ground = ((89 - 42) * 360 + 180 - 94) * 3;
        let geo = night("usrg-geocolor");
        assert!(brightest(&geo, storm) > 100, "{}", brightest(&geo, storm));
        assert!(brightest(&geo, ground) < 60, "{}", brightest(&geo, ground));
        // The day table alone, as the rule used before, is black there.
        assert!(brightest(&night("false-colour-usradioguy"), storm) < 9);
    }

    #[test]
    fn geocolor_needs_the_place_and_the_time_and_a_fusion_needs_temperatures() {
        let recipe = read(&example("usrg-geofusion"));
        assert_eq!(
            made(&recipe, None).unwrap_err(),
            ComposeError::NotGeoreferenced
        );
        let bare = |place: bool| {
            compose_with_tables(
                &recipe,
                &mut |_| {
                    let image = gray_of(vec![30; 360 * 180]);
                    Ok(if place {
                        image
                    } else {
                        image.with_georeference(None)
                    })
                },
                &|id| false_colour::entry(id).and_then(|e| e.table().ok()),
                &|id| false_colour::curve(id).map(|(c, _)| c),
                Some(SystemTime::UNIX_EPOCH),
                &never,
            )
        };
        assert_eq!(bare(false).unwrap_err(), ComposeError::NotGeoreferenced);
        let green = ComposeError::NoCalibration { role: Role::Green };
        assert_eq!(bare(true).unwrap_err(), green);
    }

    #[test]
    fn a_geocolor_recipe_is_read_with_its_defaults_and_written_back() {
        let mut value = example("usrg-geofusion");
        assert_eq!(
            read(&value).canonical(),
            "geocolor@1:usradioguy:usradioguy:-:land=100:fusion=gradient/ssec-cira-ch13/75\
             |red=2[]|green=13[]|finish[]"
        );
        value["merge"] = json!({"kind": "geocolor", "table": "usradioguy",
                                "fusion": {"colours": "himawari9-geofusion"}});
        let recipe = read(&value);
        assert_eq!(
            recipe.to_json()["merge"],
            json!({"kind": "geocolor", "table": "usradioguy", "curve": null, "strength": 100,
                   "fusion": {"colours": "himawari9-geofusion", "strength": 75}})
        );
        assert_eq!(read(&recipe.to_json()).canonical(), recipe.canonical());
        assert_eq!(recipe.credit(), Some(crate::geocolor::CREDIT));
        assert_eq!(lookup("13").unwrap().credit(), None);

        for (member, bad, field) in [
            ("strength", json!(101), "merge.strength"),
            ("strength", json!(0.5), "merge.strength"),
            ("fusion", json!({"strength": 50}), "merge.fusion"),
            (
                "fusion",
                json!({"gradient": "l2-tpw"}),
                "merge.fusion.gradient",
            ),
            (
                "fusion",
                json!({"colours": "nothing"}),
                "merge.fusion.colours",
            ),
            ("season", json!(1), "merge.season"),
        ] {
            let mut value = value.clone();
            value["merge"][member] = bad;
            let error = Recipe::from_json(&value, &Registry::standard()).unwrap_err();
            assert_eq!(error.field, field);
        }
    }

    // ---- the difference merge (task 253) ----

    fn night() -> Recipe {
        let example = crate::compose::examples()
            .into_iter()
            .find(|e| e.id == "nighttime-microphysics")
            .unwrap();
        Recipe::from_json(&example.recipe, &Registry::standard()).unwrap()
    }

    /// A source of `bits` bits whose count `c` stands for `150 + c` K, or `scaled(offset, step)`.
    fn kelvin(bits: u8, samples: &[u16], milli_per_count: i64) -> Image {
        let levels = 1_i64 << bits;
        let scale = crate::ValueScale::new(
            "K",
            (0..levels)
                .map(|c| Some(150_000 + c * milli_per_count))
                .collect(),
        );
        Image::new(
            u32::try_from(samples.len()).unwrap(),
            1,
            bits,
            samples.to_vec(),
        )
        .unwrap()
        .with_scale(Some(std::sync::Arc::new(scale)))
    }

    /// The stretch of `value` (thousandths) from `from` to `to` over 0-255, in floating point.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn expected(value: i64, from: i64, to: i64) -> u8 {
        let t = (value - from) as f64 / (to - from) as f64 * 255.0;
        t.clamp(0.0, 255.0).round() as u8
    }

    #[test]
    fn a_difference_is_made_in_kelvin_and_stretched_over_the_documented_ranges() {
        // Red source (channel 15), green (13), blue (07): counts of 1 K each, 150 K at count 0.
        let r = kelvin(8, &[100, 101, 90, 110], 1_000);
        let g = kelvin(8, &[100, 100, 100, 100], 1_000);
        let b = kelvin(8, &[100, 98, 100, 150], 1_000);
        let out = compose(&night(), inputs(r, g, b), &never).unwrap();
        assert_eq!((out.width(), out.channels(), out.bits()), (4, 3, 8));
        // (red - green, green - blue, green) in thousandths of a kelvin for each pixel.
        let cases = [
            (0, 0, 250_000),
            (1_000, 2_000, 250_000),
            (-10_000, 0, 250_000),
            (10_000, -50_000, 250_000),
        ];
        for (n, (rg, gb, g)) in cases.into_iter().enumerate() {
            let want = [
                expected(rg, -6_700, 2_600),
                expected(gb, -3_100, 5_200),
                expected(g, 243_550, 292_650),
            ];
            let got = &out.samples()[n * 3..n * 3 + 3];
            assert_eq!(
                got.iter()
                    .map(|&v| u8::try_from(v).unwrap())
                    .collect::<Vec<_>>(),
                want,
                "pixel {n}"
            );
        }
        // Clamping: +10 K above the +2.6 K top is 255, -10 K under the -6.7 K bottom is 0, and
        // -50 K under the green range is 0.
        assert_eq!(out.samples()[9], 255);
        assert_eq!(out.samples()[6], 0);
        assert_eq!(out.samples()[10], 0);
    }

    #[test]
    fn the_difference_uses_the_transmitted_bit_depth_not_an_8_bit_plane() {
        // 10-bit sources at 0.25 K per count: a one-count (0.25 K) difference is kept, which an
        // 8-bit plane could not carry as 0.25 K is far under one step of the 9.3 K red range / 255.
        let r = kelvin(10, &[401, 400], 250);
        let g = kelvin(10, &[400, 400], 250);
        let b = kelvin(10, &[400, 400], 250);
        let out = compose(&night(), inputs(r, g, b), &never).unwrap();
        let want = expected(250, -6_700, 2_600);
        assert_eq!(out.samples()[0], u16::from(want));
        assert_eq!(out.samples()[3], u16::from(expected(0, -6_700, 2_600)));
        assert_ne!(out.samples()[0], out.samples()[3]);
    }

    #[test]
    fn a_difference_refuses_a_source_with_no_scale_or_another_unit_or_size() {
        let scaled = || kelvin(8, &[1, 2], 1_000);
        let bare = || gray(2, 1, 8, &[1, 2]);
        let e = compose(&night(), inputs(scaled(), bare(), scaled()), &never);
        assert_eq!(
            e.unwrap_err(),
            ComposeError::NoCalibration { role: Role::Green }
        );
        let percent = {
            let scale = crate::ValueScale::new("%", (0..256).map(Some).collect());
            bare().with_scale(Some(std::sync::Arc::new(scale)))
        };
        let e = compose(&night(), inputs(scaled(), scaled(), percent), &never);
        assert_eq!(e.unwrap_err(), ComposeError::UnitMismatch);
        let e = compose(
            &night(),
            inputs(scaled(), scaled(), kelvin(8, &[1, 2, 3], 1_000)),
            &never,
        );
        assert_eq!(e.unwrap_err(), ComposeError::Shape { role: Role::Blue });
    }

    #[test]
    fn a_difference_recipe_is_written_back_and_refuses_chains_and_bad_terms() {
        let recipe = night();
        assert_eq!(
            recipe.canonical(),
            "difference@1:red-green:-6700:2600,green-blue:-3100:5200,green--:243550:292650\
             |red=15[]|green=13[]|blue=7[]|finish[]"
        );
        assert_eq!(recipe.channels(), ["15", "13", "7"]);
        let again = Recipe::from_json(&recipe.to_json(), &Registry::standard()).unwrap();
        assert_eq!(again.canonical(), recipe.canonical());
        let registry = Registry::standard();
        let mut with_chain = recipe.to_json();
        with_chain["roles"]["red"]["chain"] =
            json!([{"id": "gamma", "parameters": {"gamma": 150}}]);
        assert_eq!(
            Recipe::from_json(&with_chain, &registry).unwrap_err().code,
            "difference_roles"
        );
        let mut flat = recipe.to_json();
        flat["merge"]["terms"]["red"]["to"] = json!(-6_700);
        assert_eq!(
            Recipe::from_json(&flat, &registry).unwrap_err().code,
            "difference_term"
        );
        let mut unknown = recipe.to_json();
        unknown["merge"]["terms"]["red"]["plus"] = json!("alpha");
        assert_eq!(
            Recipe::from_json(&unknown, &registry).unwrap_err().code,
            "difference_term"
        );
        let mut missing = recipe.to_json();
        missing["merge"]["terms"]
            .as_object_mut()
            .unwrap()
            .remove("blue");
        assert_eq!(
            Recipe::from_json(&missing, &registry).unwrap_err().code,
            "missing"
        );
    }

    #[test]
    fn stretch_is_refused_after_the_merge_where_no_scale_exists() {
        let e = Recipe::from_json(
            &json!({"schema": 1, "name": "t", "roles": {
                "red": {"channel": "1"}, "green": {"channel": "2"}, "blue": {"channel": "3"}},
                "finish": [{"id": "stretch", "parameters": {"from": 0, "to": 1000}}]}),
            &Registry::standard(),
        );
        assert_eq!(e.unwrap_err().code, "no_calibration");
    }

    #[test]
    fn three_channels_become_the_planes_of_an_rgb_image() {
        let out = compose(
            &plain(),
            inputs(
                gray(2, 2, 8, &[0, 64, 128, 255]),
                gray(2, 2, 8, &[10, 20, 30, 40]),
                gray(2, 2, 8, &[255, 0, 255, 0]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!(
            (out.width(), out.height(), out.channels(), out.bits()),
            (2, 2, 3, 8)
        );
        assert_eq!(
            out.samples(),
            [0, 10, 255, 64, 20, 0, 128, 30, 255, 255, 40, 0]
        );
    }

    #[test]
    fn a_source_is_converted_to_8_bits_as_the_display_does() {
        let out = compose(
            &plain(),
            inputs(
                gray(4, 1, 10, &[0, 3, 512, 1023]),
                gray(4, 1, 2, &[0, 1, 2, 3]),
                gray(4, 1, 16, &[0, 255, 256, 65535]),
            ),
            &never,
        )
        .unwrap();
        // red: v >> 2; green: spread 0..3 over 0..255; blue: v >> 8.
        assert_eq!(
            out.samples(),
            [0, 0, 0, 0, 85, 0, 128, 170, 1, 255, 255, 255]
        );
    }

    #[test]
    fn each_role_has_its_own_pre_chain_at_the_transmitted_bit_depth() {
        let r = recipe(
            &json!([{"id": "invert"}]),
            &json!([{"id": "levels", "parameters": {"whitePoint": 5000}}]),
            &json!([]),
            &json!([]),
        );
        let out = compose(
            &r,
            inputs(
                gray(4, 1, 8, &[0, 1, 100, 255]),
                gray(4, 1, 8, &[0, 32, 128, 200]),
                gray(4, 1, 8, &[9, 9, 9, 9]),
            ),
            &never,
        )
        .unwrap();
        // red inverted, green stretched (32 -> 64, 128 and above -> 255), blue untouched.
        assert_eq!(
            out.samples(),
            [255, 0, 9, 254, 64, 9, 155, 255, 9, 0, 255, 9]
        );

        // The chain works on the counts as transmitted: at 10 bits the levels point is 512 of 1023,
        // 102 -> 204, which shows as 51; the same chain after the conversion would give 50.
        let r = recipe(
            &json!([{"id": "levels", "parameters": {"whitePoint": 5000}}]),
            &json!([]),
            &json!([]),
            &json!([]),
        );
        let out = compose(
            &r,
            inputs(
                gray(1, 1, 10, &[102]),
                gray(1, 1, 8, &[0]),
                gray(1, 1, 8, &[0]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!(out.samples()[0], 51);
    }

    #[test]
    fn the_finish_chain_acts_on_each_colour_channel_like_on_the_rgb_image() {
        let r = recipe(
            &json!([]),
            &json!([]),
            &json!([]),
            &json!([{"id": "levels", "parameters": {"whitePoint": 5000}}, {"id": "invert"}]),
        );
        let out = compose(
            &r,
            inputs(
                gray(2, 1, 8, &[0, 32]),
                gray(2, 1, 8, &[128, 200]),
                gray(2, 1, 8, &[64, 255]),
            ),
            &never,
        )
        .unwrap();
        // levels: 0 -> 0, 32 -> 64, 128 -> 255, 200 -> 255, 64 -> 128, 255 -> 255; then 255 - v.
        assert_eq!(out.samples(), [255, 0, 127, 191, 0, 0]);
    }

    #[test]
    fn the_geometry_of_the_finish_chain_moves_the_three_channels_alike() {
        let r = recipe(
            &json!([]),
            &json!([]),
            &json!([]),
            &json!([{"id": "crop", "parameters": {"right": 5000}}, {"id": "rotate"}]),
        );
        // 2 x 2 planes: crop the right half -> 1 x 2; a turn of 90 degrees -> 2 x 1.
        let out = compose(
            &r,
            inputs(
                gray(2, 2, 8, &[1, 2, 3, 4]),
                gray(2, 2, 8, &[11, 12, 13, 14]),
                gray(2, 2, 8, &[21, 22, 23, 24]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (2, 1));
        // Left column is [1, 3] top to bottom; clockwise it reads 3, 1 left to right.
        assert_eq!(out.samples(), [3, 13, 23, 1, 11, 21]);

        let flipped = recipe(
            &json!([]),
            &json!([]),
            &json!([]),
            &json!([{"id": "flip", "parameters": {"axis": "horizontal"}}]),
        );
        let out = compose(
            &flipped,
            inputs(
                gray(2, 1, 8, &[1, 2]),
                gray(2, 1, 8, &[3, 4]),
                gray(2, 1, 8, &[5, 6]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!(out.samples(), [2, 4, 6, 1, 3, 5]);
    }

    #[test]
    fn a_smaller_source_is_enlarged_to_the_grid_of_the_largest() {
        // Red and blue are 4 x 4, green is the 2 x 2 plane of the hand-worked enlargement.
        let red = gray(4, 4, 8, &[7; 16]);
        let green = gray(2, 2, 8, &[0, 100, 200, 40]);
        let out = compose(
            &plain(),
            inputs(red, green, gray(4, 4, 8, &[9; 16])),
            &never,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (4, 4));
        let greens: Vec<u16> = out.samples().iter().skip(1).step_by(3).copied().collect();
        assert_eq!(
            greens,
            [
                0, 25, 75, 100, 50, 59, 76, 85, 150, 126, 79, 55, 200, 160, 80, 40
            ]
        );
        assert!(out.samples().iter().step_by(3).all(|&v| v == 7));
        assert!(out.samples().iter().skip(2).step_by(3).all(|&v| v == 9));
    }

    #[test]
    fn the_grid_is_the_first_largest_and_odd_sizes_work() {
        // Red 3 x 1 and green 5 x 1 (the largest), blue 5 x 1: the grid is the green one.
        let out = compose(
            &plain(),
            inputs(
                gray(3, 1, 8, &[0, 100, 200]),
                gray(5, 1, 8, &[1, 2, 3, 4, 5]),
                gray(5, 1, 8, &[9, 9, 9, 9, 9]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (5, 1));
        let reds: Vec<u16> = out.samples().iter().step_by(3).copied().collect();
        assert_eq!(reds, [0, 40, 100, 160, 200]);
        // A tie in pixels goes to red: two images of the same size make the same grid either way.
        let out = compose(
            &plain(),
            inputs(
                gray(4, 2, 8, &[0; 8]),
                gray(4, 2, 8, &[1; 8]),
                gray(4, 2, 8, &[2; 8]),
            ),
            &never,
        )
        .unwrap();
        assert_eq!((out.width(), out.height()), (4, 2));
    }

    #[test]
    fn equal_sizes_leave_every_source_exactly_as_it_is() {
        let ramp: Vec<u16> = (0..35).map(|n| n * 7).collect();
        let out = compose(
            &plain(),
            inputs(
                gray(7, 5, 8, &ramp),
                gray(7, 5, 8, &ramp),
                gray(7, 5, 8, &ramp),
            ),
            &never,
        )
        .unwrap();
        let red: Vec<u16> = out.samples().iter().step_by(3).copied().collect();
        assert_eq!(red, ramp);
        // The reduced images of a preview of the same area have the same size: identity.
        let samples = (0..120_000_u32)
            .map(|n| u16::try_from(n % 251).unwrap())
            .collect();
        let big = Image::new(400, 300, 8, samples).unwrap();
        let (a, b, c) = (big.reduced(64), big.reduced(64), big.reduced(64));
        assert_eq!((a.width(), a.height()), (64, 48));
        let out = compose(&plain(), inputs(a.clone(), b, c), &never).unwrap();
        let red: Vec<u16> = out.samples().iter().step_by(3).copied().collect();
        assert_eq!(red, a.samples());
    }

    #[test]
    fn sources_of_a_different_shape_are_refused_naming_the_role() {
        assert_eq!(
            compose(
                &plain(),
                inputs(
                    gray(4, 2, 8, &[0; 8]),
                    gray(8, 4, 8, &[0; 32]),
                    gray(8, 8, 8, &[0; 64]),
                ),
                &never,
            ),
            Err(ComposeError::Shape { role: Role::Red })
        );
        assert_eq!(
            compose(
                &plain(),
                inputs(
                    gray(8, 8, 8, &[0; 64]),
                    gray(4, 4, 8, &[0; 16]),
                    gray(4, 3, 8, &[0; 12]),
                ),
                &never,
            ),
            Err(ComposeError::Shape { role: Role::Blue })
        );
        // The same number of pixels, another orientation: not stretched either.
        assert_eq!(
            compose(
                &plain(),
                inputs(
                    gray(8, 2, 8, &[0; 16]),
                    gray(2, 8, 8, &[0; 16]),
                    gray(8, 2, 8, &[0; 16]),
                ),
                &never,
            ),
            Err(ComposeError::Shape { role: Role::Green })
        );
        let (full, short) = (vec![0_u16; 10_000], vec![0_u16; 9_900]);
        // A pixel of difference is within the rule (5424 x 5423 against 5424 x 5424, scaled down).
        assert!(
            compose(
                &plain(),
                inputs(
                    gray(100, 100, 8, &full),
                    gray(100, 99, 8, &short),
                    gray(100, 100, 8, &full),
                ),
                &never,
            )
            .is_ok()
        );
    }

    #[test]
    fn a_missing_or_colour_source_is_refused() {
        let partial = Inputs::new()
            .with(Role::Red, gray(1, 1, 8, &[0]))
            .with(Role::Blue, gray(1, 1, 8, &[0]));
        assert_eq!(
            compose(&plain(), partial, &never),
            Err(ComposeError::Missing { role: Role::Green })
        );
        let colour = Image::new_color(1, 1, 3, vec![1, 2, 3]).unwrap();
        assert_eq!(
            compose(
                &plain(),
                inputs(gray(1, 1, 8, &[0]), gray(1, 1, 8, &[0]), colour),
                &never
            ),
            Err(ComposeError::NotGray { role: Role::Blue })
        );
    }

    #[test]
    fn a_failing_step_names_its_chain_and_position() {
        // At 2 bits the points of 50 % and 51 % both round to the count 2: refused when applied.
        let r = recipe(
            &json!([]),
            &json!([{"id": "invert"}, {"id": "levels", "parameters": {"blackPoint": 5000, "whitePoint": 5100}}]),
            &json!([]),
            &json!([]),
        );
        let result = compose(
            &r,
            inputs(
                gray(1, 1, 2, &[0]),
                gray(1, 1, 2, &[0]),
                gray(1, 1, 2, &[0]),
            ),
            &never,
        );
        assert!(
            matches!(
                result,
                Err(ComposeError::Operation {
                    stage: Stage::Role(Role::Green),
                    step: 1,
                    error: OperationError::InvalidCombination(_)
                })
            ),
            "{result:?}"
        );
        assert!(result.unwrap_err().to_string().contains("green"));
    }

    #[test]
    fn composition_is_deterministic() {
        let r = recipe(
            &json!([{"id": "gamma", "parameters": {"gamma": 150}}]),
            &json!([{"id": "invert"}]),
            &json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 9000}}]),
            &json!([{"id": "crop", "parameters": {"left": 1000}}, {"id": "flip", "parameters": {"axis": "both"}}]),
        );
        let pattern = |w: u32, h: u32, bits: u8, step: u32| {
            let samples = (0..w * h)
                .map(|n| u16::try_from(n * step % (1_u32 << bits)).unwrap())
                .collect();
            Image::new(w, h, bits, samples).unwrap()
        };
        let make = || {
            inputs(
                pattern(37, 29, 10, 13),
                pattern(19, 15, 8, 7),
                pattern(37, 29, 16, 977),
            )
        };
        let first = compose(&r, make(), &never).unwrap();
        let second = compose(&r, make(), &never).unwrap();
        assert_eq!(first, second);
        assert_eq!((first.width(), first.height()), (33, 29));
    }

    #[test]
    fn cancellation_stops_the_composition_at_every_stage() {
        let r = recipe(
            &json!([{"id": "invert"}]),
            &json!([]),
            &json!([]),
            &json!([{"id": "invert"}]),
        );
        let make = || {
            inputs(
                gray(2, 2, 8, &[1; 4]),
                gray(4, 4, 8, &[2; 16]),
                gray(4, 4, 8, &[3; 16]),
            )
        };
        assert!(compose(&r, make(), &never).is_ok());
        // Asked to stop from the first question, and from every later one.
        let mut stops = 0;
        loop {
            let calls = std::cell::Cell::new(0);
            let cancel = || {
                calls.set(calls.get() + 1);
                calls.get() > stops
            };
            match compose(&r, make(), &cancel) {
                Err(ComposeError::Cancelled) => stops += 1,
                Ok(_) => break,
                other => panic!("{other:?}"),
            }
            assert!(stops < 100);
        }
        assert!(stops >= 6, "{stops}");
        assert_eq!(compose(&r, make(), &|| true), Err(ComposeError::Cancelled));
    }

    #[test]
    fn a_lazy_loader_is_asked_one_role_at_a_time_in_order() {
        let order = std::cell::RefCell::new(Vec::new());
        let out = compose_with(
            &plain(),
            &mut |role| {
                order.borrow_mut().push(role);
                Ok(gray(1, 1, 8, &[u16::try_from(role.index()).unwrap() + 1]))
            },
            &never,
        )
        .unwrap();
        assert_eq!(*order.borrow(), ROLES);
        assert_eq!(out.samples(), [1, 2, 3]);
        // A failure of the loader stops it before the next role.
        let asked = std::cell::Cell::new(0);
        let result = compose_with(
            &plain(),
            &mut |role| {
                asked.set(asked.get() + 1);
                if role == Role::Green {
                    Err(ComposeError::Source { role })
                } else {
                    Ok(gray(1, 1, 8, &[0]))
                }
            },
            &never,
        );
        assert_eq!(result, Err(ComposeError::Source { role: Role::Green }));
        assert_eq!(asked.get(), 2);
    }

    #[test]
    fn inputs_are_addressed_by_role() {
        let mut set = Inputs::new();
        assert!(set.get(Role::Red).is_none());
        assert!(set.insert(Role::Red, gray(1, 1, 8, &[1])).is_none());
        assert!(set.insert(Role::Red, gray(1, 1, 8, &[2])).is_some());
        assert_eq!(set.get(Role::Red).unwrap().samples(), [2]);
    }
}
