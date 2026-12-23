// SPDX-License-Identifier: GPL-3.0-or-later

//! JPEG encoding of a rendition (task 219) with the `jpeg-encoder` crate: a grayscale image is one
//! component, baseline, with the standard Huffman tables. A colour image (task 251) is three
//! components (YCbCr) without chroma subsampling, so the edges of a colour map stay sharp. Everything
//! but the quality is fixed here, so the same image and quality always give the same octets (a
//! rendition deleted from the cache is rebuilt identically). An image with an alpha channel is not
//! a JPEG: its previews and tiles are PNG ([`preview`], [`tile`]).

use jpeg_encoder::{ColorType, Encoder, SamplingFactor};

use super::Image;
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
    jpeg_channels(pixels, width, height, 1, quality)
}

/// The JPEG of the 8-bit `pixels` (`width` by `height`, row by row) of `channels` samples (1:
/// grayscale, 3: RGB) at `quality` (1 to 100).
///
/// # Errors
///
/// [`RenditionError::TooLarge`] for a side over [`MAX_SIDE`]; [`RenditionError::Encode`] when the
/// pixels do not match the size, the channels are not 1 or 3 (a JPEG has no alpha), or the encoder
/// refuses them.
pub fn jpeg_channels(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: u8,
    quality: u8,
) -> Result<Vec<u8>, RenditionError> {
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(RenditionError::TooLarge);
    }
    let (Ok(w), Ok(h)) = (u16::try_from(width), u16::try_from(height)) else {
        return Err(RenditionError::TooLarge);
    };
    let color_type = match channels {
        1 => ColorType::Luma,
        3 => ColorType::Rgb,
        _ => return Err(RenditionError::Encode),
    };
    if w == 0 || h == 0 || pixels.len() != width as usize * height as usize * usize::from(channels)
    {
        return Err(RenditionError::Encode);
    }
    let mut out = Vec::with_capacity(pixels.len() / 4 + 1024);
    let mut encoder = Encoder::new(&mut out, quality.clamp(1, 100));
    encoder.set_progressive(PROGRESSIVE);
    encoder.set_optimized_huffman_tables(OPTIMIZED_HUFFMAN_TABLES);
    if channels == 3 {
        encoder.set_sampling_factor(SamplingFactor::F_1_1);
    }
    encoder
        .encode(pixels, w, h, color_type)
        .map_err(|_| RenditionError::Encode)?;
    Ok(out)
}

/// The file of a preview or a tile of 8-bit `pixels` of `channels` samples: a JPEG, or a PNG when
/// the image has an alpha channel (a JPEG cannot carry one).
///
/// # Errors
///
/// As [`jpeg_channels`] and [`png_channels`].
pub fn tile(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: u8,
    quality: u8,
) -> Result<Vec<u8>, RenditionError> {
    if channels == 4 {
        png_channels(pixels, width, height, channels)
    } else {
        jpeg_channels(pixels, width, height, channels, quality)
    }
}

/// The preview of `image` at `quality`: see [`tile`].
///
/// # Errors
///
/// As [`tile`].
pub fn preview(image: &Image, quality: u8) -> Result<Vec<u8>, RenditionError> {
    tile(
        &image.pixels,
        image.width,
        image.height,
        image.channels,
        quality,
    )
}

/// The 8-bit grayscale PNG of `pixels` (`width` by `height`, row by row), for a display rendition
/// that keeps every pixel of the image it was made from.
///
/// # Errors
///
/// [`RenditionError::Encode`] when the pixels do not match the size.
pub fn png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, RenditionError> {
    png_channels(pixels, width, height, 1)
}

/// The 8-bit PNG of `pixels` (`width` by `height`, row by row) of `channels` samples: 1 grayscale,
/// 3 RGB, 4 RGBA.
///
/// # Errors
///
/// [`RenditionError::Encode`] when the pixels do not match the size or the channels are not 1, 3 or
/// 4.
pub fn png_channels(
    pixels: &[u8],
    width: u32,
    height: u32,
    channels: u8,
) -> Result<Vec<u8>, RenditionError> {
    let colour_type = match channels {
        1 => 0,
        3 => 2,
        4 => 6,
        _ => return Err(RenditionError::Encode),
    };
    let (w, h) = (width as usize * usize::from(channels), height as usize);
    if w == 0 || h == 0 || pixels.len() != w * h {
        return Err(RenditionError::Encode);
    }
    let mut scanlines = Vec::with_capacity(h * (w + 1));
    for row in pixels.chunks_exact(w) {
        scanlines.push(0);
        scanlines.extend_from_slice(row);
    }
    Ok(crate::thumbnail::encode_png(
        width,
        height,
        &scanlines,
        colour_type,
    ))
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

    /// The sampling factors (horizontal and vertical, in one octet) of each component of a JPEG.
    fn sampling_of(jpeg: &[u8]) -> Vec<u8> {
        let mut at = 2;
        loop {
            let marker = jpeg[at + 1];
            let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
            if marker == 0xC0 {
                let components = usize::from(jpeg[at + 9]);
                return (0..components).map(|n| jpeg[at + 11 + 3 * n]).collect();
            }
            at += 2 + length;
        }
    }

    #[test]
    fn an_rgb_image_is_a_three_component_jpeg_without_chroma_subsampling() {
        let pixels: Vec<u8> = (0..40 * 24 * 3)
            .map(|n| u8::try_from(n % 251).unwrap())
            .collect();
        let encoded = jpeg_channels(&pixels, 40, 24, 3, 85).unwrap();
        assert_eq!(frame_of(&encoded), (40, 24, 3));
        assert_eq!(sampling_of(&encoded), [0x11, 0x11, 0x11]);
        assert_eq!(jpeg_channels(&pixels, 40, 24, 3, 85).unwrap(), encoded);
        // The grayscale function is the one-channel case, to the octet.
        let gray: Vec<u8> = (0..40 * 24)
            .map(|n| u8::try_from(n % 251).unwrap())
            .collect();
        assert_eq!(
            jpeg(&gray, 40, 24, 85).unwrap(),
            jpeg_channels(&gray, 40, 24, 1, 85).unwrap()
        );
        // A JPEG has no alpha and the pixels must match the size.
        assert_eq!(
            jpeg_channels(&pixels, 40, 24, 4, 85),
            Err(RenditionError::Encode)
        );
        assert_eq!(
            jpeg_channels(&pixels, 40, 24, 1, 85),
            Err(RenditionError::Encode)
        );
        assert_eq!(
            jpeg_channels(&pixels[..10], 40, 24, 3, 85),
            Err(RenditionError::Encode)
        );
    }

    #[test]
    fn a_preview_or_tile_is_a_jpeg_unless_the_image_has_alpha_and_then_a_png() {
        let rgb: Vec<u8> = vec![10; 8 * 8 * 3];
        let rgba: Vec<u8> = vec![10; 8 * 8 * 4];
        assert_eq!(&tile(&rgb, 8, 8, 3, 85).unwrap()[..2], &[0xFF, 0xD8]);
        assert_eq!(&tile(&[1; 64], 8, 8, 1, 85).unwrap()[..2], &[0xFF, 0xD8]);
        let alpha_png = tile(&rgba, 8, 8, 4, 85).unwrap();
        assert_eq!(&alpha_png[..8], &crate::thumbnail::SIGNATURE);
        assert_eq!(alpha_png[25], 6, "colour type RGBA");
        assert_eq!(
            png_channels(&rgb, 8, 8, 3).unwrap()[25],
            2,
            "colour type RGB"
        );
        assert_eq!(
            png_channels(&[1; 64], 8, 8, 1).unwrap()[25],
            0,
            "colour type gray"
        );
        assert_eq!(
            png(&[1; 64], 8, 8).unwrap(),
            png_channels(&[1; 64], 8, 8, 1).unwrap()
        );
        assert_eq!(png_channels(&rgb, 8, 8, 4), Err(RenditionError::Encode));
        assert_eq!(png_channels(&rgb, 8, 8, 2), Err(RenditionError::Encode));
        assert_eq!(png_channels(&[], 0, 0, 3), Err(RenditionError::Encode));
    }

    #[test]
    fn a_png_made_here_is_read_back_by_the_decoder_of_the_project() {
        let pixels: Vec<u8> = (0..11 * 7 * 4)
            .map(|n| u8::try_from(n % 253).unwrap())
            .collect();
        for channels in [3_u8, 4] {
            let samples = &pixels[..11 * 7 * usize::from(channels)];
            let png = png_channels(samples, 11, 7, channels).unwrap();
            let back = crate::rendition::decode::decode(png).unwrap();
            assert_eq!((back.width, back.height, back.channels), (11, 7, channels));
            assert_eq!(back.pixels, samples);
        }
    }
}
