// SPDX-License-Identifier: GPL-3.0-or-later

//! The operations of this version: invert, crop, rotate, flip, levels, brightness, contrast, gamma, sharpen, median, gaussian, bilateral, histogram equalization, percentile stretch, CLAHE, lookup table, colour map and gradient. Later tasks add theirs
//! to the [`Registry`](crate::Registry); each one is a unit of this module with its own tests.

mod annotate;
mod brightness_contrast;
mod clahe;
mod colormap;
mod crop;
mod curve;
mod denoise;
mod flip;
mod gamma;
mod gradient;
mod histogram;
mod invert;
mod levels;
mod lut;
mod overlay;
mod rotate;
mod sharpen;
mod stretch;

pub use annotate::Annotate;
pub use brightness_contrast::{Brightness, Contrast};
pub use clahe::Clahe;
pub use colormap::ColorMap;
pub use crop::Crop;
pub use curve::LookupTable;
pub use denoise::{Bilateral, Gaussian, Median};
pub use flip::Flip;
pub use gamma::Gamma;
pub use gradient::GradientMap;
pub use histogram::{Equalize, Histogram, PercentileStretch};
pub use invert::Invert;
pub use levels::Levels;
pub use overlay::Overlay;
pub use rotate::Rotate;
pub use sharpen::Sharpen;
pub use stretch::Stretch;

/// Rounds `value * numerator / 10 000` to the nearest integer (half up), in 128 bits so no image
/// size overflows.
pub(crate) fn per_ten_thousand(value: i64, numerator: u64) -> u64 {
    let value = u64::try_from(value).unwrap_or(0);
    let product = u128::from(value) * u128::from(numerator) + 5_000;
    u64::try_from(product / 10_000).unwrap_or(u64::MAX)
}
