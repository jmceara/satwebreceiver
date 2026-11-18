// SPDX-License-Identifier: GPL-3.0-or-later

//! The lookup table helper shared by the operations that map each sample independently (gamma,
//! brightness, contrast, and the user-defined tables of a later task). A table has one entry per
//! count of the bit depth, so applying it costs one read per sample whatever the function is.

use crate::image::Image;

/// Builds the table of `max + 1` entries: entry `v` is `f(v)` clamped to `0..=max`.
pub(crate) fn build_lut(max: u16, f: impl Fn(u16) -> u16) -> Vec<u16> {
    (0..=max).map(|v| f(v).min(max)).collect()
}

/// Replaces every colour sample `v` of `image` by `lut[v]`. `lut` must have an entry for every
/// count of the bit depth of the image (see [`build_lut`]). The alpha channel of a 4-channel image
/// is not a brightness and is left as it is.
pub(crate) fn apply_lut(image: &mut Image, lut: &[u16]) {
    if image.channels() == 4 {
        for (i, sample) in image.samples_mut().iter_mut().enumerate() {
            if i % 4 != 3 {
                *sample = lut[usize::from(*sample)];
            }
        }
    } else {
        for sample in image.samples_mut() {
            *sample = lut[usize::from(*sample)];
        }
    }
}
