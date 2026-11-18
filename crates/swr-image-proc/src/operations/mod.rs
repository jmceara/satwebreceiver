// SPDX-License-Identifier: GPL-3.0-or-later

//! The operations of this version: invert, crop, rotate, flip, levels and gamma. Later tasks add theirs
//! to the [`Registry`](crate::Registry); each one is a unit of this module with its own tests.

mod crop;
mod flip;
mod gamma;
mod invert;
mod levels;
mod lut;
mod rotate;

pub use crop::Crop;
pub use flip::Flip;
pub use gamma::Gamma;
pub use invert::Invert;
pub use levels::Levels;
pub use rotate::Rotate;

/// Rounds `value * numerator / 10 000` to the nearest integer (half up), in 128 bits so no image
/// size overflows.
pub(crate) fn per_ten_thousand(value: i64, numerator: u64) -> u64 {
    let value = u64::try_from(value).unwrap_or(0);
    let product = u128::from(value) * u128::from(numerator) + 5_000;
    u64::try_from(product / 10_000).unwrap_or(u64::MAX)
}
