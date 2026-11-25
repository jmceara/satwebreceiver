// SPDX-License-Identifier: GPL-3.0-or-later

//! Map layers and values under the cursor of a derived version (task 292).
//!
//! A derived version has no record of its own, so it has no navigation and no calibration. It does
//! share the scan of its sources: an enhanced channel, a false colour or a composite is made pixel
//! for pixel from originals of one satellite, region and time. When the recorded recipe (task 106)
//! moved no pixel, the version **inherits** from its sources:
//!
//! - the **navigation** of a source, brought to the grid of the version (the size the sources were
//!   aligned to; a legend band appended by `annotate` lies outside it). A source of the grid's size is
//!   preferred, as the `overlay` step of a recipe uses it; another is scaled by the alignment of the
//!   composition ([`Navigation::scaled_to`]);
//! - the **values** of one calibrated source: the first brightness temperature channel of the recipe
//!   (the infrared), or else the first calibrated one. The value of a pixel of the version is the count
//!   of the source pixel whose area holds the centre of the version pixel: a measurement of that place,
//!   never the interpolated value the alignment used for the colour (an interpolated count is not a
//!   transmitted one).
//!
//! What cannot be inherited says why, in a stable text: no recorded recipe, a step that moved the
//! pixels (crop, rotation, flip), sources no longer stored, a size that does not match the sources, no
//! georeferenced source, no calibrated source. Nothing is stored; every request reads the record.

use serde_json::Value;
use swr_storage::index::{IndexedProduct, Media};

use crate::calibration::{Calibration, Quantity};
use crate::navigation::{Navigation, NavigationLookup};
use crate::pixel::PixelLookup;

/// The steps that move the pixels of an image: after one of them the pixels are no longer those of
/// the scan.
pub const MOVING_STEPS: [&str; 3] = ["crop", "rotate", "flip"];
/// The step that appends a band to the image (task 248), outside the pixels of the scan.
const BAND_STEP: &str = "annotate";

/// The product is not an image.
pub const NOT_AN_IMAGE: &str = "the product is not an image";
/// The product is an original: it has its own record.
pub const NOT_DERIVED: &str = "the product is not a derived version";
/// The version was made before the processing history (task 106).
pub const NO_RECIPE: &str = "the version has no recorded recipe";
/// A step of the recipe is one of [`MOVING_STEPS`].
pub const MOVED: &str = "a step of the version moved its pixels (crop, rotation or flip)";
/// No source of the version is in the index any more.
pub const SOURCES_GONE: &str = "the sources of the version are no longer stored";
/// The size of the version is not the size of its sources (with a legend band at most).
pub const SIZE_MISMATCH: &str = "the size of the version does not match its sources";
/// No source has a native navigation.
pub const NO_NAVIGATION: &str = "no source of the version is georeferenced";
/// No source has a calibration with a readable count (8 bits).
pub const NO_VALUES: &str = "no source of the version has a physical value";

/// A source of a derived version.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceRef {
    /// The identifier of the source product.
    pub id: String,
    /// The role or slot it plays in the recipe; empty for a chain.
    pub role: String,
    /// Its channel, from the index.
    pub channel: Option<String>,
    /// Its size, pixels.
    pub size: (u32, u32),
}

/// What a derived version inherits from its sources.
#[derive(Clone, Debug)]
pub struct Inherited {
    /// The size of the version, pixels.
    pub size: (u32, u32),
    /// The pixels of the version the sources describe, from its top left corner: the grid the
    /// sources were aligned to. A legend band appended below or to the right lies outside it.
    pub grid: (u32, u32),
    /// The source of the navigation and the navigation of the grid; or why there is none.
    pub navigation: Result<(SourceRef, Navigation), &'static str>,
    /// The source of the values, its product and its calibration; or why there is none.
    pub values: Result<(SourceRef, IndexedProduct, Calibration), &'static str>,
}

/// What a derived version inherits, or why it inherits nothing.
#[derive(Clone, Debug)]
pub enum InheritedLookup {
    /// The version shares the pixels of its sources.
    Ready(Box<Inherited>),
    /// It does not: the reason, a stable text.
    Unavailable(&'static str),
}

/// The pixel of a source the value of a version pixel comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourcePixel {
    /// The source.
    pub source: SourceRef,
    /// The pixel of the source, as [`crate::ImageIndex::pixel`] reads it.
    pub pixel: PixelLookup,
}

impl Inherited {
    /// Whether `(x, y)` of the version is a pixel of the scan (not of a legend band).
    #[must_use]
    pub const fn in_grid(&self, x: u32, y: u32) -> bool {
        x < self.grid.0 && y < self.grid.1
    }
}

/// The index of the source pixel whose area holds the centre of pixel `i` of a grid of `grid`
/// pixels made from `source` pixels by the alignment of a composition: `floor((i + 1/2) * s / g)`,
/// within the source.
#[must_use]
pub fn source_index(i: u32, grid: u32, source: u32) -> u32 {
    if grid == 0 || source == 0 {
        return 0;
    }
    let n = (2 * u64::from(i) + 1) * u64::from(source) / (2 * u64::from(grid));
    u32::try_from(n).unwrap_or(u32::MAX).min(source - 1)
}

/// Every operation identifier of the steps in `value` (a chain, or a recipe holding chains): an
/// object with an `id` text and a `parameters` member or no other member than `version` is a step.
fn step_ids(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for item in items {
                step_ids(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(Value::String(id)) = map.get("id")
                && (map.contains_key("parameters")
                    || map.keys().all(|k| k == "id" || k == "version"))
            {
                out.push(id.clone());
            }
            for item in map.values() {
                step_ids(item, out);
            }
        }
        _ => {}
    }
}

impl crate::ImageIndex {
    /// What the derived version `product` inherits from its sources: the navigation of its grid and
    /// the source of its values. Reads the processing record, the index and the records of the
    /// sources: meant for a thread that may block.
    #[must_use]
    pub fn inherited(&self, product: &IndexedProduct) -> InheritedLookup {
        if product.entry.media != Media::Image {
            return InheritedLookup::Unavailable(NOT_AN_IMAGE);
        }
        if product.parent_id.is_none() {
            return InheritedLookup::Unavailable(NOT_DERIVED);
        }
        let Some(record) = self.processing_of(&product.entry.id) else {
            return InheritedLookup::Unavailable(NO_RECIPE);
        };
        let mut steps = Vec::new();
        step_ids(&record.chain, &mut steps);
        if let Some(recipe) = &record.recipe {
            step_ids(recipe, &mut steps);
        }
        if steps.iter().any(|id| MOVING_STEPS.contains(&id.as_str())) {
            return InheritedLookup::Unavailable(MOVED);
        }
        let band = steps.iter().any(|id| id == BAND_STEP);
        // The sources still stored, once each, in the order of the recipe.
        let mut sources: Vec<(SourceRef, IndexedProduct)> = Vec::new();
        for (role, id, _) in &record.parents {
            if sources.iter().any(|(s, _)| &s.id == id) {
                continue;
            }
            let Some(source) = swr_storage::index::get_blocking(&self.shared.database, id)
                .ok()
                .flatten()
            else {
                continue;
            };
            let (Some(width), Some(height)) = (source.entry.width, source.entry.height) else {
                continue;
            };
            sources.push((
                SourceRef {
                    id: id.clone(),
                    role: role.clone(),
                    channel: source.entry.channel.clone(),
                    size: (width, height),
                },
                source,
            ));
        }
        // The grid: the size of the source with the most pixels, the first on a tie (the rule of
        // the alignment of a composition; a chain has one source).
        let Some(grid) = sources
            .iter()
            .map(|(s, _)| s.size)
            .reduce(|best, size| {
                if u64::from(size.0) * u64::from(size.1) > u64::from(best.0) * u64::from(best.1) {
                    size
                } else {
                    best
                }
            })
        else {
            return InheritedLookup::Unavailable(SOURCES_GONE);
        };
        let (Some(width), Some(height)) = (product.entry.width, product.entry.height) else {
            return InheritedLookup::Unavailable(SIZE_MISMATCH);
        };
        let size = (width, height);
        let fits = size == grid
            || (band
                && ((size.0 == grid.0 && size.1 > grid.1) || (size.1 == grid.1 && size.0 > grid.0)));
        if !fits {
            return InheritedLookup::Unavailable(SIZE_MISMATCH);
        }
        InheritedLookup::Ready(Box::new(Inherited {
            size,
            grid,
            navigation: self.navigation_of_sources(&sources, grid),
            values: self.values_of_sources(&sources),
        }))
    }

    /// The navigation of the grid: a georeferenced source of the grid's size first, else the first
    /// georeferenced one scaled to it.
    fn navigation_of_sources(
        &self,
        sources: &[(SourceRef, IndexedProduct)],
        grid: (u32, u32),
    ) -> Result<(SourceRef, Navigation), &'static str> {
        let navigated: Vec<(&SourceRef, Navigation)> = sources
            .iter()
            .filter_map(|(source, product)| match self.navigation(product) {
                NavigationLookup::Georeferenced(n) if n.size() == source.size => Some((source, n)),
                _ => None,
            })
            .collect();
        navigated
            .iter()
            .find(|(source, _)| source.size == grid)
            .or_else(|| navigated.first())
            .map(|(source, n)| ((*source).clone(), n.scaled_to(grid.0, grid.1)))
            .ok_or(NO_NAVIGATION)
    }

    /// The source of the values: the first brightness temperature channel, else the first
    /// calibrated one; only an 8-bit original has a count to read.
    fn values_of_sources(
        &self,
        sources: &[(SourceRef, IndexedProduct)],
    ) -> Result<(SourceRef, IndexedProduct, Calibration), &'static str> {
        let calibrated: Vec<(&SourceRef, &IndexedProduct, Calibration)> = sources
            .iter()
            .filter(|(_, product)| product.entry.bit_depth == Some(8))
            .filter_map(|(source, product)| {
                self.calibration(product)
                    .ok()
                    .flatten()
                    .map(|c| (source, product, c))
            })
            .collect();
        calibrated
            .iter()
            .find(|(_, _, c)| c.quantity() == Quantity::BrightnessTemperature)
            .or_else(|| calibrated.first())
            .map(|(source, product, c)| ((*source).clone(), (*product).clone(), c.clone()))
            .ok_or(NO_VALUES)
    }

    /// The source pixel the value of pixel (`x`, `y`) of the version comes from, read as
    /// [`pixel`](Self::pixel) reads it; `None` when the version has no source of values or the pixel
    /// is outside the grid (a legend band). Decodes the source original: meant for a thread that
    /// may block.
    #[must_use]
    pub fn inherited_pixel(&self, inherited: &Inherited, x: u32, y: u32) -> Option<SourcePixel> {
        let (source, product, _) = inherited.values.as_ref().ok()?;
        if !inherited.in_grid(x, y) {
            return None;
        }
        let sx = source_index(x, inherited.grid.0, source.size.0);
        let sy = source_index(y, inherited.grid.1, source.size.1);
        Some(SourcePixel {
            source: source.clone(),
            pixel: self.pixel(product, sx, sy),
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_source_pixel_holds_the_centre_of_the_grid_pixel() {
        // The same size is the same pixel.
        for i in 0..10 {
            assert_eq!(source_index(i, 10, 10), i);
        }
        // A source half the size: two grid pixels per source pixel.
        let halves: Vec<u32> = (0..8).map(|i| source_index(i, 8, 4)).collect();
        assert_eq!(halves, [0, 0, 1, 1, 2, 2, 3, 3]);
        // A source a quarter of the size: four per source pixel.
        assert_eq!(source_index(3, 16, 4), 0);
        assert_eq!(source_index(4, 16, 4), 1);
        assert_eq!(source_index(15, 16, 4), 3);
        // A source one pixel larger (the shapes the alignment accepts) samples within it.
        assert_eq!(source_index(9, 10, 11), 10);
        assert_eq!(source_index(0, 0, 5), 0);
    }

    #[test]
    fn the_steps_of_a_chain_and_of_a_recipe_are_found() {
        let mut ids = Vec::new();
        step_ids(&json!([{"id": "invert", "version": 1, "parameters": {}}, {"id": "crop"}]), &mut ids);
        assert_eq!(ids, ["invert", "crop"]);
        let mut ids = Vec::new();
        step_ids(
            &json!({
                "id": "false-colour-fc",
                "name": "False colour",
                "roles": {"red": {"channel": "2", "chain": [{"id": "rotate", "parameters": {"angle": 90}}]}},
                "post": [{"id": "annotate", "version": 1, "parameters": {}}]
            }),
            &mut ids,
        );
        // The recipe's own identifier is not a step (it has other members).
        ids.sort();
        assert_eq!(ids, ["annotate", "rotate"]);
    }
}
