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
//! What it reads is what the thumbnailer reads: non-interlaced grayscale PNGs of 1 to 16 bits and,
//! since task 251, non-interlaced 8-bit RGB and RGBA PNGs (the derived version of a colour operation:
//! the samples are the display values, the channels of a pixel one after the other). A palette,
//! interlaced or 16-bit colour PNG, and the GIF and JPEG graphics of EMWIN, are `Unsupported` here; the loader of the renditions converts them first (`crate::normalize::readable`): the
//! product has no rendition, never a wrong picture. The enhancement chain reads grayscale only
//! ([`decode_samples`]); the picture of a stored colour version is read by [`decode_samples_any`].
//! A colour image takes about twice its pixel count in octets while it is decoded (the inflated file
//! and the samples): 235 MB for a 5424 x 5424 RGBA full disk.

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

/// Decodes the PNG `file` into an 8-bit image: grayscale (the display values), or RGB or RGBA for a
/// colour PNG. The file is consumed: its memory is released as soon as the compressed data is taken
/// out of it.
///
/// # Errors
///
/// [`RenditionError`]: the file is not a PNG this reads, is damaged, or is over the bounds.
pub fn decode(file: Vec<u8>) -> Result<Image, RenditionError> {
    let decoded = decode_with(file, true, to_eight_bits)?;
    Ok(Image {
        width: decoded.width,
        height: decoded.height,
        channels: decoded.channels,
        pixels: decoded.samples,
    })
}

/// An original at the bit depth it was transmitted with (task 096): the samples, row by row, and
/// their significant bits (`sBIT`, else the depth of the PNG; 8 for a file the compaction stored
/// again as WebP, whose pixels are display values).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Samples {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Significant bits of a sample (1 to 16; 8 for a colour image).
    pub bits: u8,
    /// Samples per pixel: 1, or 3 (RGB) or 4 (RGBA) for a colour image.
    pub channels: u8,
    /// `width * height * channels` samples.
    pub samples: Vec<u16>,
}

/// Decodes the original `file` keeping every sample as transmitted, for the enhancement chain. A
/// colour image is [`RenditionError::Unsupported`]: the chain starts from a grayscale original.
///
/// # Errors
///
/// [`RenditionError`]: the file is not a PNG this reads, is damaged, or is over the bounds.
pub fn decode_samples(file: Vec<u8>) -> Result<Samples, RenditionError> {
    decode_samples_with(file, false)
}

/// Like [`decode_samples`], and a colour image is read too: the picture of a stored colour version.
///
/// # Errors
///
/// As [`decode_samples`].
pub fn decode_samples_any(file: Vec<u8>) -> Result<Samples, RenditionError> {
    decode_samples_with(file, true)
}

fn decode_samples_with(file: Vec<u8>, colour: bool) -> Result<Samples, RenditionError> {
    let decoded = decode_with(file, colour, |value, _| {
        u16::try_from(value).unwrap_or(u16::MAX)
    })?;
    Ok(Samples {
        width: decoded.width,
        height: decoded.height,
        bits: decoded.bits,
        channels: decoded.channels,
        samples: decoded.samples,
    })
}

/// What [`decode_with`] read.
struct Decoded<T> {
    width: u32,
    height: u32,
    bits: u8,
    channels: u8,
    samples: Vec<T>,
}

/// Reads the image and maps each sample (`value`, its significant `bits`) with `map`; returns the
/// size, the significant bits, the channels and the mapped samples. A colour image is refused with
/// [`RenditionError::Unsupported`] before anything is decoded unless `colour` is set.
fn decode_with<T>(
    file: Vec<u8>,
    colour: bool,
    map: impl Fn(u32, u8) -> T,
) -> Result<Decoded<T>, RenditionError> {
    // A product the lossless compaction (task 223) stored again as WebP: its pixels are already the
    // display values.
    if crate::compaction::is_webp(&file) {
        let (width, height, pixels) =
            crate::compaction::decode_display(&file).map_err(|_| RenditionError::Corrupt)?;
        let samples = pixels.into_iter().map(|v| map(u32::from(v), 8)).collect();
        return Ok(Decoded {
            width,
            height,
            bits: 8,
            channels: 1,
            samples,
        });
    }
    let (head, bits, compressed) = {
        let parts = thumbnail::chunks(&file)?;
        let ihdr = parts
            .iter()
            .find(|(kind, _)| kind == b"IHDR")
            .ok_or(RenditionError::Corrupt)?;
        let head = thumbnail::header(ihdr.1)?;
        if head.is_colour() && !colour {
            return Err(RenditionError::Unsupported);
        }
        // The sBIT chunk of a colour image has one number per channel: colour is always 8 bits.
        let bits = if head.is_colour() {
            8
        } else {
            thumbnail::significant_bits(&parts, head.depth)
        };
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
    // Samples per pixel in the result: every channel of a colour image, the gray of the others.
    let kept = if head.is_colour() { head.channels } else { 1 };
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(width * height * kept)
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
        if head.is_colour() {
            pixels.extend(row.iter().map(|&value| map(u32::from(value), 8)));
        } else {
            pixels.extend(
                (0..width).map(|x| map(thumbnail::sample(row, x, head.depth, head.channels), bits)),
            );
        }
    }
    Ok(Decoded {
        width: head.width,
        height: head.height,
        bits,
        channels: u8::try_from(kept).unwrap_or(1),
        samples: pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail::tests::{encode_colour_test_png, encode_test_png};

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
    fn rgb_and_rgba_png_decode_to_their_samples_with_every_filter() {
        let pixel = |x: usize, y: usize| {
            [
                u8::try_from((x * 13 + y) % 256).unwrap(),
                u8::try_from((x + y * 29) % 256).unwrap(),
                u8::try_from((x * y) % 256).unwrap(),
                u8::try_from(255 - (x + y) % 200).unwrap(),
            ]
        };
        for channels in [3_usize, 4] {
            for filter in 0..=4_u8 {
                let png = encode_colour_test_png(17, 9, channels, pixel, |_| filter);
                let image = decode(png.clone()).unwrap();
                assert_eq!(
                    (image.width, image.height, usize::from(image.channels)),
                    (17, 9, channels)
                );
                assert_eq!(image.pixels.len(), 17 * 9 * channels);
                assert!(image.is_colour());
                assert_eq!(image.has_alpha(), channels == 4);
                for y in 0..9 {
                    for x in 0..17 {
                        assert_eq!(
                            &image.pixels[(y * 17 + x) * channels..(y * 17 + x + 1) * channels],
                            &pixel(x, y)[..channels],
                            "{channels} channels, filter {filter} at {x},{y}"
                        );
                    }
                }
                // The samples keep the 8 bits of the file; the chain does not take a colour file.
                let samples = decode_samples_any(png.clone()).unwrap();
                assert_eq!(
                    (
                        samples.bits,
                        usize::from(samples.channels),
                        samples.samples.len()
                    ),
                    (8, channels, 17 * 9 * channels)
                );
                assert_eq!(decode_samples(png), Err(RenditionError::Unsupported));
            }
        }
        // A grayscale file is read the same way by both.
        let gray = encode_test_png(
            5,
            4,
            8,
            0,
            0,
            |x, y| u32::try_from(x * 9 + y).unwrap(),
            |_| 0,
        );
        assert_eq!(decode_samples_any(gray.clone()), decode_samples(gray));
    }

    #[test]
    fn the_samples_keep_the_depth_the_original_was_transmitted_with() {
        // 10 bits in a 16-bit PNG with an sBIT chunk: the counts are not reduced to 8 bits.
        let mut png = encode_test_png(
            5,
            3,
            16,
            0,
            0,
            |x, y| u32::try_from(x * 200 + y).unwrap(),
            |_| 0,
        );
        let table = crate::thumbnail::crc32_table();
        let mut sbit = Vec::new();
        sbit.extend_from_slice(&1_u32.to_be_bytes());
        sbit.extend_from_slice(b"sBIT");
        sbit.push(10);
        sbit.extend_from_slice(&crate::thumbnail::crc32(&table, &[b"sBIT", &[10]]).to_be_bytes());
        png.splice(33..33, sbit);
        let samples = decode_samples(png).unwrap();
        assert_eq!((samples.width, samples.height, samples.bits), (5, 3, 10));
        assert_eq!(samples.samples[0], 0);
        assert_eq!(samples.samples[4], 800);
        assert_eq!(samples.samples[14], 802);
        // 8 bits are the counts themselves.
        let eight = encode_test_png(
            3,
            2,
            8,
            0,
            0,
            |x, y| u32::try_from(x * 40 + y).unwrap(),
            |_| 1,
        );
        let eight = decode_samples(eight).unwrap();
        assert_eq!((eight.bits, eight.samples), (8, vec![0, 40, 80, 1, 41, 81]));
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
        // Palette, 16-bit colour and interlaced PNGs are valid but not read.
        for (depth, kind, interlace) in [
            (8_u8, 3_u8, 0_u8),
            (16, 2, 0),
            (16, 6, 0),
            (8, 2, 1),
            (8, 0, 1),
        ] {
            let mut other = good.clone();
            other[24] = depth;
            other[25] = kind;
            other[28] = interlace;
            assert_eq!(
                decode(other),
                Err(RenditionError::Unsupported),
                "{depth} {kind} {interlace}"
            );
        }
        // A gray file whose header was changed to RGB has too little data.
        let mut colour = good.clone();
        colour[25] = 2;
        assert_eq!(decode(colour), Err(RenditionError::Corrupt));
        // A truncated or oversized colour file is refused too.
        let rgba = encode_colour_test_png(
            8,
            8,
            4,
            |x, y| [1, 2, 3, u8::try_from(x + y).unwrap()],
            |_| 0,
        );
        assert!(decode(rgba.clone()).is_ok());
        assert_eq!(
            decode(rgba[..rgba.len() - 30].to_vec()),
            Err(RenditionError::Corrupt)
        );
        let mut bigger = rgba;
        bigger[16..20].copy_from_slice(&8_000_u32.to_be_bytes());
        bigger[20..24].copy_from_slice(&8_000_u32.to_be_bytes());
        assert_eq!(decode(bigger), Err(RenditionError::TooLarge));
        // An absurd header is bounded before anything is allocated.
        let mut huge = good;
        huge[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        huge[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
        assert_eq!(decode(huge), Err(RenditionError::TooLarge));
    }
}
