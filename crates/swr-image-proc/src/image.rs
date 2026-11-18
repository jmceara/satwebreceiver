// SPDX-License-Identifier: GPL-3.0-or-later

//! The image an operation works on: a grayscale raster of samples of 1 to 16 significant bits, kept
//! in 16-bit cells, row by row. The significant bits are the bit depth the image was transmitted
//! with (a 10-bit image of a 16-bit PNG has `bits == 10`): operations never change them.

/// Most pixels an image can have (36 Mpx: a 5424 x 5424 full disk is 29.4 Mpx). It bounds the memory
/// of a chain: two buffers of 2 octets per pixel are alive at once.
pub const MAX_PIXELS: usize = 36 * 1024 * 1024;

/// Why an [`Image`] could not be made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageError {
    /// A side is zero, the bit depth is not 1 to 16, or the number of samples is not
    /// `width x height`.
    Shape,
    /// A sample is larger than the bit depth can hold.
    Range,
    /// More than [`MAX_PIXELS`] pixels.
    TooLarge,
}

/// A grayscale image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    bits: u8,
    samples: Vec<u16>,
}

impl Image {
    /// Makes an image of `width` by `height` pixels with `bits` significant bits.
    ///
    /// # Errors
    ///
    /// [`ImageError`]: the shape does not match, a sample does not fit in `bits`, or the image is
    /// larger than [`MAX_PIXELS`].
    pub fn new(width: u32, height: u32, bits: u8, samples: Vec<u16>) -> Result<Self, ImageError> {
        let pixels = (width as usize).checked_mul(height as usize);
        if width == 0 || height == 0 || !(1..=16).contains(&bits) || pixels != Some(samples.len()) {
            return Err(ImageError::Shape);
        }
        if samples.len() > MAX_PIXELS {
            return Err(ImageError::TooLarge);
        }
        let max = max_of(bits);
        if samples.iter().any(|&s| s > max) {
            return Err(ImageError::Range);
        }
        Ok(Self {
            width,
            height,
            bits,
            samples,
        })
    }

    /// Width in pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height in pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Significant bits of a sample (1 to 16).
    #[must_use]
    pub fn bits(&self) -> u8 {
        self.bits
    }

    /// The largest sample value the bit depth can hold.
    #[must_use]
    pub fn max_value(&self) -> u16 {
        max_of(self.bits)
    }

    /// The samples, row by row.
    #[must_use]
    pub fn samples(&self) -> &[u16] {
        &self.samples
    }

    /// Takes the samples out of the image.
    #[must_use]
    pub fn into_samples(self) -> Vec<u16> {
        self.samples
    }

    /// The 8-bit values a screen shows: with more than 8 significant bits the most significant
    /// 8 (`value >> (bits - 8)`), 8 bits unchanged, fewer spread over 0 to 255. The same mapping as
    /// the renditions of the Image Manager, so a preview and the viewer agree.
    #[must_use]
    pub fn display_samples(&self) -> Vec<u8> {
        let bits = u32::from(self.bits);
        let full = u32::from(self.max_value());
        self.samples
            .iter()
            .map(|&s| {
                let value = u32::from(s);
                let mapped = match bits {
                    9..=16 => value >> (bits - 8),
                    8 => value,
                    _ => (value.min(full) * 255 + full / 2) / full,
                };
                u8::try_from(mapped.min(255)).unwrap_or(u8::MAX)
            })
            .collect()
    }

    /// The same image reduced to at most `side` pixels on its longer side by an area average (the
    /// edge of an odd size averages the pixels that exist); never enlarged. The bit depth is kept.
    /// Used for the preview, so a reduced chain is made on the reduced image.
    #[must_use]
    pub fn reduced(&self, side: u32) -> Self {
        let longer = self.width.max(self.height);
        if side == 0 || longer <= side {
            return self.clone();
        }
        let scale = |n: u32| -> u32 {
            let value =
                (u64::from(n) * u64::from(side) + u64::from(longer) / 2) / u64::from(longer);
            u32::try_from(value).unwrap_or(1).max(1)
        };
        let (new_width, new_height) = (scale(self.width), scale(self.height));
        let (w, h) = (self.width as usize, self.height as usize);
        let (nw, nh) = (new_width as usize, new_height as usize);
        let mut out = Vec::with_capacity(nw * nh);
        for y in 0..nh {
            let (y0, y1) = (
                y * h / nh,
                ((y + 1) * h).div_ceil(nh).min(h).max(y * h / nh + 1),
            );
            for x in 0..nw {
                let (x0, x1) = (
                    x * w / nw,
                    ((x + 1) * w).div_ceil(nw).min(w).max(x * w / nw + 1),
                );
                let mut sum = 0_u64;
                for row in y0..y1 {
                    sum += self.samples[row * w + x0..row * w + x1]
                        .iter()
                        .map(|&s| u64::from(s))
                        .sum::<u64>();
                }
                let count = ((y1 - y0) * (x1 - x0)) as u64;
                out.push(u16::try_from((sum + count / 2) / count).unwrap_or(u16::MAX));
            }
        }
        Self {
            width: new_width,
            height: new_height,
            bits: self.bits,
            samples: out,
        }
    }

    pub(crate) fn from_parts(width: u32, height: u32, bits: u8, samples: Vec<u16>) -> Self {
        debug_assert_eq!(samples.len(), width as usize * height as usize);
        Self {
            width,
            height,
            bits,
            samples,
        }
    }

    pub(crate) fn samples_mut(&mut self) -> &mut [u16] {
        &mut self.samples
    }
}

fn max_of(bits: u8) -> u16 {
    u16::try_from((1_u32 << u32::from(bits.clamp(1, 16))) - 1).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_that_does_not_match_is_refused() {
        assert_eq!(Image::new(0, 2, 8, vec![]), Err(ImageError::Shape));
        assert_eq!(Image::new(2, 2, 8, vec![0; 3]), Err(ImageError::Shape));
        assert_eq!(Image::new(2, 2, 0, vec![0; 4]), Err(ImageError::Shape));
        assert_eq!(Image::new(2, 2, 17, vec![0; 4]), Err(ImageError::Shape));
        assert_eq!(Image::new(1, 2, 8, vec![0, 256]), Err(ImageError::Range));
        assert!(Image::new(1, 2, 10, vec![0, 1023]).is_ok());
    }

    #[test]
    fn the_display_mapping_is_the_one_of_the_renditions() {
        let ten = Image::new(4, 1, 10, vec![0, 3, 512, 1023]).unwrap();
        assert_eq!(ten.display_samples(), [0, 0, 128, 255]);
        let eight = Image::new(2, 1, 8, vec![7, 200]).unwrap();
        assert_eq!(eight.display_samples(), [7, 200]);
        let two = Image::new(4, 1, 2, vec![0, 1, 2, 3]).unwrap();
        assert_eq!(two.display_samples(), [0, 85, 170, 255]);
    }

    #[test]
    fn reducing_averages_the_area_and_never_enlarges() {
        let image = Image::new(
            4,
            4,
            8,
            vec![
                0, 0, 100, 100, 0, 0, 100, 100, 50, 50, 200, 200, 50, 50, 200, 200,
            ],
        )
        .unwrap();
        let small = image.reduced(2);
        assert_eq!((small.width(), small.height()), (2, 2));
        assert_eq!(small.samples(), [0, 100, 50, 200]);
        assert_eq!(image.reduced(100), image);
        assert_eq!(image.reduced(0), image);
        // An odd size keeps the proportion and uses every pixel that exists.
        let odd = Image::new(5, 3, 8, vec![10; 15]).unwrap().reduced(2);
        assert_eq!((odd.width(), odd.height()), (2, 1));
        assert_eq!(odd.samples(), [10, 10]);
    }
}
