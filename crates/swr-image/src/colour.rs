// SPDX-License-Identifier: GPL-3.0-or-later

//! The averaging of 8-bit colour pixels (task 251), shared by the thumbnail, the preview, the levels
//! of the tile pyramid and the partial rendition.
//!
//! A pixel has 3 samples (red, green, blue, opaque) or 4 (and alpha). The mean of a box of pixels is
//! taken with the alpha as a weight (premultiplied): a transparent pixel adds nothing to the colour
//! of its neighbours, so a colour map with a transparent background does not get a dark fringe where
//! the colour meets it. The alpha of the result is the plain mean of the alphas. Integer arithmetic
//! only: the same pixels always give the same octets.

/// The running sum of the pixels of one output pixel.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct ColourSum {
    /// For each colour channel the sum of `alpha * value`.
    weighted: [u64; 3],
    /// The sum of the alphas: the weight of the colour.
    weight: u64,
    /// The pixels added.
    count: u64,
}

impl ColourSum {
    /// Adds a pixel of 3 (opaque) or 4 samples.
    #[inline]
    pub(crate) fn add(&mut self, pixel: &[u8]) {
        let alpha = pixel.get(3).copied().map_or(255, u64::from);
        self.weighted[0] += alpha * u64::from(pixel[0]);
        self.weighted[1] += alpha * u64::from(pixel[1]);
        self.weighted[2] += alpha * u64::from(pixel[2]);
        self.weight += alpha;
        self.count += 1;
    }

    /// Appends the mean to `out` as 3 samples, or 4 (`with_alpha`: the alpha is the mean of the
    /// alphas). A sum with no pixel, or only fully transparent ones, is black and, with alpha,
    /// transparent: there is no colour to give it.
    pub(crate) fn write(&self, with_alpha: bool, out: &mut Vec<u8>) {
        for sum in self.weighted {
            let value = (sum + self.weight / 2)
                .checked_div(self.weight)
                .unwrap_or(0);
            out.push(u8::try_from(value.min(255)).unwrap_or(u8::MAX));
        }
        if with_alpha {
            let alpha = (self.weight + self.count / 2)
                .checked_div(self.count)
                .unwrap_or(0);
            out.push(u8::try_from(alpha.min(255)).unwrap_or(u8::MAX));
        }
    }

    /// Starts again with no pixel.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mean(pixels: &[&[u8]], with_alpha: bool) -> Vec<u8> {
        let mut sum = ColourSum::default();
        for pixel in pixels {
            sum.add(pixel);
        }
        let mut out = Vec::new();
        sum.write(with_alpha, &mut out);
        out
    }

    #[test]
    fn opaque_pixels_average_each_channel_rounded_to_the_nearest() {
        assert_eq!(mean(&[&[0, 10, 255], &[1, 20, 255]], false), [1, 15, 255]);
        assert_eq!(
            mean(&[&[0, 0, 0], &[0, 1, 2], &[0, 1, 1]], false),
            [0, 1, 1]
        );
        // An alpha of 255 everywhere is the same mean as no alpha.
        assert_eq!(
            mean(&[&[0, 10, 255, 255], &[1, 20, 255, 255]], true),
            [1, 15, 255, 255]
        );
    }

    #[test]
    fn a_transparent_pixel_does_not_darken_its_neighbours() {
        // Opaque red and a transparent pixel (stored black): the colour stays red, the alpha halves.
        assert_eq!(
            mean(&[&[200, 40, 10, 255], &[0, 0, 0, 0]], true),
            [200, 40, 10, 128]
        );
        // Without the weighting the red would have been halved.
        assert_eq!(mean(&[&[0, 0, 0, 0], &[0, 0, 0, 0]], true), [0, 0, 0, 0]);
        // Weights follow the alpha: 3 parts of 100 and 1 of 200.
        assert_eq!(mean(&[&[100, 0, 0, 192], &[200, 0, 0, 64]], true)[0], 125);
    }

    #[test]
    fn nothing_added_is_transparent_black() {
        let sum = ColourSum::default();
        let mut out = Vec::new();
        sum.write(true, &mut out);
        assert_eq!(out, [0, 0, 0, 0]);
    }
}
