// SPDX-License-Identifier: GPL-3.0-or-later

//! Decoding of an original for its renditions (task 219): the grayscale PNG the image handler
//! writes (task 085) becomes an 8-bit image in memory, through the PNG reader of the thumbnails
//! ([`crate::thumbnail`], the project's own code over `miniz_oxide`) and the display mapping
//! ([`super::display`]). The dimensions are checked against the bounds of that reader before
//! anything is allocated.
//!
//! A product the lossless compaction (task 223) stored again as WebP is read through
//! [`crate::compaction`]: the same picture.
//!
//! What it reads is what the thumbnailer reads: non-interlaced grayscale PNGs of 1 to 16 bits. A
//! colour, palette or interlaced PNG, and the GIF and JPEG graphics of EMWIN, are `Unsupported`:
//! the product has no rendition, never a wrong picture.

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use super::display::to_eight_bits;
use super::{Image, RenditionError};
use crate::thumbnail::{self, ThumbnailError};

impl From<ThumbnailError> for RenditionError {
    fn from(error: ThumbnailError) -> Self {
        match error {
            ThumbnailError::Corrupt => Self::Corrupt,
            ThumbnailError::Unsupported => Self::Unsupported,
            ThumbnailError::TooLarge => Self::TooLarge,
        }
    }
}

/// Decodes the PNG `file` into an 8-bit grayscale image. The file is consumed: its memory is
/// released as soon as the compressed data is taken out of it.
///
/// # Errors
///
/// [`RenditionError`]: the file is not a PNG this reads, is damaged, or is over the bounds.
pub fn decode(file: Vec<u8>) -> Result<Image, RenditionError> {
    // A product the lossless compaction (task 223) stored again as WebP: its pixels are already the
    // display values.
    if crate::compaction::is_webp(&file) {
        let (width, height, pixels) =
            crate::compaction::decode_display(&file).map_err(|_| RenditionError::Corrupt)?;
        return Ok(Image {
            width,
            height,
            pixels,
        });
    }
    let (head, bits, compressed) = {
        let parts = thumbnail::chunks(&file)?;
        let ihdr = parts
            .iter()
            .find(|(kind, _)| kind == b"IHDR")
            .ok_or(RenditionError::Corrupt)?;
        let head = thumbnail::header(ihdr.1)?;
        let bits = thumbnail::significant_bits(&parts, head.depth);
        let mut compressed = Vec::new();
        for (kind, data) in &parts {
            if kind == b"IDAT" {
                compressed.extend_from_slice(data);
            }
        }
        (head, bits, compressed)
    };
    drop(file);
    let (width, height) = (head.width as usize, head.height as usize);
    let row_bytes = (width * head.channels * usize::from(head.depth)).div_ceil(8);
    let raw_len = height
        .checked_mul(row_bytes + 1)
        .filter(|len| *len <= thumbnail::MAX_RAW_BYTES)
        .ok_or(RenditionError::TooLarge)?;
    let mut raw = decompress_to_vec_zlib_with_limit(&compressed, raw_len)
        .map_err(|_| RenditionError::Corrupt)?;
    drop(compressed);
    if raw.len() != raw_len {
        return Err(RenditionError::Corrupt);
    }

    let bpp = (usize::from(head.depth) * head.channels).div_ceil(8).max(1);
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(width * height)
        .map_err(|_| RenditionError::TooLarge)?;
    let zeros = vec![0_u8; row_bytes];
    for y in 0..height {
        let (before, rest) = raw.split_at_mut(y * (row_bytes + 1));
        let line = &mut rest[..=row_bytes];
        let (filter, row) = line.split_first_mut().ok_or(RenditionError::Corrupt)?;
        let previous: &[u8] = if y == 0 {
            &zeros
        } else {
            &before[before.len() - row_bytes..]
        };
        thumbnail::unfilter(*filter, row, previous, bpp)?;
        pixels
            .extend((0..width).map(|x| {
                to_eight_bits(thumbnail::sample(row, x, head.depth, head.channels), bits)
            }));
    }
    Ok(Image {
        width: head.width,
        height: head.height,
        pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail::tests::encode_test_png;

    #[test]
    fn every_depth_and_filter_decodes_to_the_display_values() {
        for depth in [1_u8, 2, 4, 8, 16] {
            let max = (1_u32 << depth) - 1;
            let value = |x: usize, y: usize| u32::try_from(x * 7 + y * 13).unwrap() % (max + 1);
            for filter in 0..=4_u8 {
                let png = encode_test_png(19, 11, depth, 0, 0, value, |_| filter);
                let image = decode(png).unwrap();
                assert_eq!((image.width, image.height), (19, 11));
                for y in 0..11 {
                    for x in 0..19 {
                        assert_eq!(
                            image.pixels[y * 19 + x],
                            to_eight_bits(value(x, y), depth),
                            "depth {depth} filter {filter} at {x},{y}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn what_is_not_a_readable_grayscale_png_is_refused_before_any_picture() {
        assert_eq!(decode(Vec::new()), Err(RenditionError::Corrupt));
        assert_eq!(decode(b"GIF89a".to_vec()), Err(RenditionError::Corrupt));
        let good = encode_test_png(8, 8, 8, 0, 0, |x, y| u32::try_from(x * y).unwrap(), |_| 0);
        assert_eq!(
            decode(good[..good.len() - 30].to_vec()),
            Err(RenditionError::Corrupt)
        );
        let mut colour = good.clone();
        colour[25] = 2;
        assert_eq!(decode(colour), Err(RenditionError::Unsupported));
        // An absurd header is bounded before anything is allocated.
        let mut huge = good;
        huge[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        huge[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
        assert_eq!(decode(huge), Err(RenditionError::TooLarge));
    }
}
