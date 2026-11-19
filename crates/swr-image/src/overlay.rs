// SPDX-License-Identifier: GPL-3.0-or-later

//! Map layers for the viewer (task 246): the lines of the map projected into the pixels of an image
//! in its native projection (the navigation of task 245), as vectors, so the viewer draws them over the
//! zoom layer without ever touching the image.
//!
//! The lines come from `swr_image_proc::map` (Natural Earth 1:50 000 000, public domain) and are
//! projected once per navigation (the cache of that module: the same satellite, region and navigation
//! share the work). For the viewer they are simplified to within [`SIMPLIFY_PX`] of the pixel and cut to
//! the area of the image plus [`CLIP_MARGIN_PX`], so a region image does not carry the lines of the whole
//! disk. Only an **original** is served: a derived version may have moved its pixels, and the map layers
//! of a version made by the `overlay` operation are in its pixels already.

use swr_image_proc::map::{self, Layer, Polyline};
use swr_storage::index::{IndexedProduct, Media};

use crate::navigation::{Navigation, NavigationLookup};

/// How far a simplified line may be from the projected one, in pixels of the full-size image.
pub const SIMPLIFY_PX: f32 = 0.3;
/// How far outside the image a line is kept, in pixels.
pub const CLIP_MARGIN_PX: f32 = 16.0;
/// The most lines of a graticule are needed at: the step of the graticule, in degrees.
pub const GRID_STEPS: std::ops::RangeInclusive<u32> = 1..=30;

/// Where the map data comes from: the credit shown with the layers.
pub const MAP_CREDIT: &str = "Natural Earth, public domain (naturalearthdata.com), 1:50 000 000, version 5.1.1";

/// The layers of an image, in its pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayGeometry {
    /// Width of the image (and of the navigation) in pixels.
    pub width: u32,
    /// Height of the image in pixels.
    pub height: u32,
    /// The degrees between two lines of the graticule.
    pub grid_step: u32,
    /// The lines of each layer asked for, in the order asked.
    pub layers: Vec<(Layer, Vec<Polyline>)>,
}

/// What the layers of a product are.
#[derive(Clone, Debug, PartialEq)]
pub enum OverlayLookup {
    /// The lines.
    Ready(OverlayGeometry),
    /// The product has no native navigation to project them with: the reason (a stable text).
    NotGeoreferenced(&'static str),
    /// The product is not an image.
    NotAnImage,
}

impl crate::ImageIndex {
    /// The map `layers` of `product` projected into its pixels, with the graticule every `grid_step`
    /// degrees. Reads the record file: meant for a thread that may block.
    #[must_use]
    pub fn overlay(&self, product: &IndexedProduct, layers: &[Layer], grid_step: u32) -> OverlayLookup {
        if product.entry.media != Media::Image {
            return OverlayLookup::NotAnImage;
        }
        if product.parent_id.is_some() {
            return OverlayLookup::NotGeoreferenced(
                "a derived version is not shown with map layers: use the original, or the overlay step",
            );
        }
        let navigation = match self.navigation(product) {
            NavigationLookup::Georeferenced(n) => n,
            NavigationLookup::NotGeoreferenced(reason) => {
                return OverlayLookup::NotGeoreferenced(reason);
            }
        };
        project(&navigation, layers, grid_step)
    }
}

/// The layers of an image of the size of `navigation`.
fn project(navigation: &Navigation, layers: &[Layer], grid_step: u32) -> OverlayLookup {
    let (width, height) = navigation.size();
    let georef: std::sync::Arc<dyn swr_image_proc::Georeference> = std::sync::Arc::new(navigation.clone());
    let step = grid_step.clamp(*GRID_STEPS.start(), *GRID_STEPS.end());
    #[allow(clippy::cast_precision_loss)]
    let (w, h) = (width as f32, height as f32);
    let layers = layers
        .iter()
        .map(|&layer| {
            let projected = map::projected(&georef, layer, step);
            let simplified = map::simplify(&projected, SIMPLIFY_PX);
            (layer, map::clip_to_view(&simplified, w, h, CLIP_MARGIN_PX))
        })
        .collect();
    OverlayLookup::Ready(OverlayGeometry {
        width,
        height,
        grid_step: step,
        layers,
    })
}

/// The layers for a navigation that is already known (tests, the real full disk).
#[must_use]
pub fn project_navigation(navigation: &Navigation, layers: &[Layer], grid_step: u32) -> OverlayLookup {
    project(navigation, layers, grid_step)
}
