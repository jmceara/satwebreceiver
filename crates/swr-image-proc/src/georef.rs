// SPDX-License-Identifier: GPL-3.0-or-later

//! The georeference of an image (task 246): what an operation that is defined on the Earth (the map
//! overlay) needs to know about the pixels of the image it works on. The crate knows nothing of
//! satellites and records; the Image Manager (`swr-image`) implements [`Georeference`] with the
//! native navigation of the image (task 245) and attaches it to the image it decodes
//! ([`Image::with_georeference`](crate::Image::with_georeference)).
//!
//! The pixels a georeference speaks of are those of the **full-size** original, whatever the size of the
//! image it is attached to (a preview is a reduction of the original): an operation scales the
//! positions by `image width / full width`. Geometry (crop, rotate, flip) does not keep it: the
//! pixels moved and the georeference no longer describes them, the same rule as the scale of the counts.

use std::fmt;
use std::sync::Arc;

/// Where a point of the Earth is seen in an image.
pub trait Georeference: Send + Sync + fmt::Debug {
    /// The pixel `(column, line)` of the full-size image where the point is seen (a pixel centre is a
    /// whole number; the pixel may be outside the image), or `None` when it cannot be seen (beyond the
    /// limb of the Earth).
    fn to_pixel(&self, latitude: f64, longitude: f64) -> Option<(f64, f64)>;

    /// The point `(latitude, longitude)` in degrees seen at `(column, line)` of the full-size image, or
    /// `None` when the line of sight misses the Earth. The pixel may be outside the image.
    fn to_geographic(&self, column: f64, line: f64) -> Option<(f64, f64)>;

    /// The size of the full image the pixels are counted in.
    fn size(&self) -> (u32, u32);

    /// A text that is the same for the same navigation of the same kind of image and different for
    /// another one: the key of the caches of projected lines.
    fn key(&self) -> String;
}

/// A shared georeference. Two of them are equal when their keys are.
#[derive(Clone)]
pub struct GeoRef(pub(crate) Arc<dyn Georeference>);

impl GeoRef {
    /// Wraps a georeference.
    #[must_use]
    pub fn new(inner: Arc<dyn Georeference>) -> Self {
        Self(inner)
    }

    /// The georeference.
    #[must_use]
    pub fn get(&self) -> &Arc<dyn Georeference> {
        &self.0
    }
}

impl fmt::Debug for GeoRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GeoRef({})", self.0.key())
    }
}

impl PartialEq for GeoRef {
    fn eq(&self, other: &Self) -> bool {
        self.0.key() == other.0.key()
    }
}

impl Eq for GeoRef {}
