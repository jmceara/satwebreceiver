// SPDX-License-Identifier: GPL-3.0-or-later

//! JPEG encoding of a rendition (task 219) with the `jpeg-encoder` crate: a grayscale image is one
//! component, baseline, with the standard Huffman tables. Everything but the quality is fixed here,
//! so the same image and quality always give the same octets (a rendition deleted from the cache is
//! rebuilt identically).

use jpeg_encoder::{ColorType, Encoder};

use super::RenditionError;

/// Whether the scan is progressive: baseline decodes with the least memory on a phone.
const PROGRESSIVE: bool = false;
/// Whether the Huffman tables are computed for each image: the standard tables keep the encoder to
/// one pass.
const OPTIMIZED_HUFFMAN_TABLES: bool = false;
/// Largest side a JPEG can have, in pixels.
pub const MAX_SIDE: u32 = 65_535;

/// The JPEG of the 8-bit grayscale `pixels` (`width` by `height`, row by row) at `quality` (1 to
/// 100).
///
/// # Errors
///
/// [`RenditionError::TooLarge`] for a side over [`MAX_SIDE`]; [`RenditionError::Encode`] when the
/// pixels do not match the size or the encoder refuses them.
pub fn jpeg(
    pixels: &[u8],
    width: u32,
    height: u32,
    quality: u8,
) -> Result<Vec<u8>, RenditionError> {
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(RenditionError::TooLarge);
    }
    let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(RenditionError::TooLarge);
    };
    if w == 0 || h == 0 || pixels.len() != width as usize * height as usize {
        return Err(RenditionError::Encode);
    }
    let mut out = Vec::with_capacity(pixels.len() / 4 + 1024);
    let mut encoder = Encoder::new(&mut out, quality.clamp(1, 100));
    encoder.set_progressive(PROGRESSIVE);
    encoder.set_optimized_huffman_tables(OPTIMIZED_HUFFMAN_TABLES);
    encoder
        .encode(pixels, w, h, ColorType::Luma)
        .map_err(|_| RenditionError::Encode)?;
    Ok(out)
}

/// The 8-bit grayscale PNG of `pixels` (`width` by `height`, row by row), for a display rendition
/// that keeps every pixel of the image it was made from.
///
/// # Errors
///
/// [`RenditionError::Encode`] when the pixels do not match the size.
pub fn png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, RenditionError> {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || pixels.len() != w * h {
        return Err(RenditionError::Encode);
    }
    let mut scanlines = Vec::with_capacity(h * (w + 1));
    for row in pixels.chunks_exact(w) {
        scanlines.push(0);
        scanlines.extend_from_slice(row);
    }
    Ok(crate::thumbnail::encode(width, height, &scanlines))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The size and the number of components a JPEG declares in its frame header.
    pub(crate) fn frame_of(jpeg: &[u8]) -> (u32, u32, u8) {
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8], "start of image");
        let mut at = 2;
        loop {
            assert_eq!(jpeg[at], 0xFF);
            let marker = jpeg[at + 1];
            let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            if matches!(marker, 0xC0..=0xC2) {
                let height = u32::from(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]]));
                let width = u32::from(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]]));
                assert_eq!(marker, 0xC0, "baseline");
                return (width, height, jpeg[at + 9]);
            }
            at += 2 + length;
        }
    }

    #[test]
    fn a_grayscale_image_is_a_one_component_baseline_jpeg_of_its_size() {
        let pixels: Vec<u8> = (0..40 * 24)
            .map(|n| u8::try_from(n % 251).unwrap())
            .collect();
        let encoded = jpeg(&pixels, 40, 24, 85).unwrap();
        assert_eq!(frame_of(&encoded), (40, 24, 1));
        assert_eq!(&encoded[encoded.len() - 2..], &[0xFF, 0xD9], "end of image");
        // The same input gives the same octets; another quality gives others.
        assert_eq!(jpeg(&pixels, 40, 24, 85).unwrap(), encoded);
        assert_ne!(jpeg(&pixels, 40, 24, 50).unwrap(), encoded);
    }

    #[test]
    fn pixels_that_do_not_match_the_size_are_refused() {
        assert_eq!(jpeg(&[0; 10], 4, 4, 85), Err(RenditionError::Encode));
        assert_eq!(jpeg(&[], 0, 0, 85), Err(RenditionError::Encode));
        assert_eq!(jpeg(&[0; 4], 70_000, 1, 85), Err(RenditionError::TooLarge));
    }
}
