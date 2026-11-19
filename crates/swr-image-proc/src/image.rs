// SPDX-License-Identifier: GPL-3.0-or-later

//! The image an operation works on: a raster of samples of 1 to 16 significant bits, kept in 16-bit
//! cells, row by row. A grayscale image has one channel and the significant bits are the bit depth
//! the image was transmitted with (a 10-bit image of a 16-bit PNG has `bits == 10`): operations never
//! change them. The colour operations (task 103) make an 8-bit image of 3 (RGB) or 4 (RGBA)
//! interleaved channels; nothing but them takes one.
//!
//! A grayscale image may carry the [`ValueScale`] of its counts (task 244: count to physical value),
//! which the operations that are defined in physical units read. Only an operation that keeps every
//! count (the geometry) keeps the scale; any operation that changes a count drops it, so a scale is
//! never applied to counts it does not describe.

use std::sync::Arc;

use crate::georef::{GeoRef, Georeference};
use crate::legend::{Facts, Legend};
use crate::scale::ValueScale;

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

/// An image: grayscale, or colour with 3 or 4 channels.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    width: u32,
    height: u32,
    bits: u8,
    channels: u8,
    samples: Vec<u16>,
    scale: Option<Arc<ValueScale>>,
    fill: Option<u16>,
    georef: Option<GeoRef>,
    legend: Option<Arc<Legend>>,
    facts: Option<Arc<Facts>>,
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
            channels: 1,
            samples,
            scale: None,
            fill: None,
            georef: None,
            legend: None,
            facts: None,
        })
    }

    /// Makes an 8-bit colour image of `width` by `height` pixels with `channels` interleaved
    /// channels (3: red, green, blue; 4: and alpha, 255 opaque).
    ///
    /// # Errors
    ///
    /// [`ImageError`]: the channels are not 3 or 4, the shape does not match, a sample is over 255,
    /// or the image has more than [`MAX_PIXELS`] pixels.
    pub fn new_color(
        width: u32,
        height: u32,
        channels: u8,
        samples: Vec<u16>,
    ) -> Result<Self, ImageError> {
        let cells = (width as usize)
            .checked_mul(height as usize)
            .and_then(|pixels| pixels.checked_mul(usize::from(channels)));
        if width == 0 || height == 0 || !matches!(channels, 3 | 4) || cells != Some(samples.len()) {
            return Err(ImageError::Shape);
        }
        if samples.len() / usize::from(channels) > MAX_PIXELS {
            return Err(ImageError::TooLarge);
        }
        if samples.iter().any(|&s| s > 255) {
            return Err(ImageError::Range);
        }
        Ok(Self {
            width,
            height,
            bits: 8,
            channels,
            samples,
            scale: None,
            fill: None,
            georef: None,
            legend: None,
            facts: None,
        })
    }

    /// Channels per pixel: 1 for grayscale, 3 or 4 for colour.
    #[must_use]
    pub fn channels(&self) -> u8 {
        self.channels
    }

    /// Whether the image is a colour image.
    #[must_use]
    pub fn is_color(&self) -> bool {
        self.channels > 1
    }

    /// The scale of the counts of this image, when it has one and no operation changed a count.
    #[must_use]
    pub fn scale(&self) -> Option<&Arc<ValueScale>> {
        self.scale.as_ref()
    }

    /// The same image with `scale` as the scale of its counts.
    #[must_use]
    pub fn with_scale(mut self, scale: Option<Arc<ValueScale>>) -> Self {
        if !self.is_color() {
            self.scale = scale;
        }
        self
    }

    /// The count that stands for "no data" in this image: the fill of the lines of an incomplete
    /// image that were never received. `None` when the image is complete or the count is not known.
    /// The operations that take statistics of the image (equalization, percentile stretch) leave
    /// these samples out of the statistics and out of the result.
    #[must_use]
    pub fn fill(&self) -> Option<u16> {
        self.fill
    }

    /// The same image with `fill` as its no-data count. Ignored for a colour image or a count the
    /// bit depth cannot hold.
    #[must_use]
    pub fn with_fill(mut self, fill: Option<u16>) -> Self {
        self.fill = fill.filter(|f| !self.is_color() && *f <= self.max_value());
        self
    }

    /// Where the pixels of this image are on the Earth (task 246), when it is known and no operation moved
    /// a pixel since. See [`Georeference`]: its pixels are those of the full-size original.
    #[must_use]
    pub fn georeference(&self) -> Option<&Arc<dyn Georeference>> {
        self.georef.as_ref().map(GeoRef::get)
    }

    /// The same image with `georeference` as its georeference. A colour image made pixel for pixel
    /// from a georeferenced one (a gradient, a colour map, a composition of one scan) keeps it (task
    /// 249), so the map overlay can follow a colour step.
    #[must_use]
    pub fn with_georeference(mut self, georeference: Option<Arc<dyn Georeference>>) -> Self {
        self.georef = georeference.map(GeoRef::new);
        self
    }

    /// Keeps the scale and the no-data count of `source` on a result whose counts are those of
    /// `source` (geometry).
    #[must_use]
    pub(crate) fn with_scale_of(self, source: &Image) -> Self {
        self.with_scale(source.scale.clone())
            .with_fill(source.fill)
            .with_facts(source.facts.clone())
    }

    /// The legend of the colours of this image (task 248), when a gradient or a colour map made it.
    #[must_use]
    pub fn legend(&self) -> Option<&Arc<Legend>> {
        self.legend.as_ref()
    }

    /// The same image with `legend` as its legend. Ignored for a grayscale image.
    #[must_use]
    pub fn with_legend(mut self, legend: Option<Arc<Legend>>) -> Self {
        if self.is_color() {
            self.legend = legend;
        }
        self
    }

    /// The values a caption can use (task 248): the satellite, the product, the time...
    #[must_use]
    pub fn facts(&self) -> Option<&Arc<Facts>> {
        self.facts.as_ref()
    }

    /// The same image with `facts` as its caption facts.
    #[must_use]
    pub fn with_facts(mut self, facts: Option<Arc<Facts>>) -> Self {
        self.facts = facts;
        self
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
        if self.is_color() {
            return self
                .samples
                .iter()
                .map(|&s| u8::try_from(s.min(255)).unwrap_or(u8::MAX))
                .collect();
        }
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
        let c = usize::from(self.channels);
        let mut out = Vec::with_capacity(nw * nh * c);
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
                let count = ((y1 - y0) * (x1 - x0)) as u64;
                for k in 0..c {
                    let mut sum = 0_u64;
                    for row in y0..y1 {
                        sum += (x0..x1)
                            .map(|col| u64::from(self.samples[(row * w + col) * c + k]))
                            .sum::<u64>();
                    }
                    out.push(u16::try_from((sum + count / 2) / count).unwrap_or(u16::MAX));
                }
            }
        }
        Self {
            width: new_width,
            height: new_height,
            bits: self.bits,
            channels: self.channels,
            samples: out,
            scale: self.scale.clone(),
            fill: self.fill,
            georef: self.georef.clone(),
            legend: self.legend.clone(),
            facts: self.facts.clone(),
        }
    }

    pub(crate) fn from_parts(width: u32, height: u32, bits: u8, samples: Vec<u16>) -> Self {
        debug_assert_eq!(samples.len(), width as usize * height as usize);
        Self {
            width,
            height,
            bits,
            channels: 1,
            samples,
            scale: None,
            fill: None,
            georef: None,
            legend: None,
            facts: None,
        }
    }

    /// The samples for an operation that changes counts: the scale of the counts no longer
    /// describes them, so it is dropped.
    pub(crate) fn samples_mut(&mut self) -> &mut [u16] {
        self.scale = None;
        self.fill = None;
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
