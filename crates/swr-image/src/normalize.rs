// SPDX-License-Identifier: GPL-3.0-or-later

//! Sources the thumbnailer does not read itself (task 308), written as an 8-bit PNG in memory, which
//! it then reduces like any other: the PNGs it refuses (palette, interlaced with Adam7, 16-bit colour,
//! 16-bit or sub-byte grayscale already handled elsewhere is left alone) and JPEG. The stored original
//! is untouched.

use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

use crate::thumbnail::{
    MAX_RAW_BYTES, MAX_SIDE, ThumbnailError, chunks, encode_png, header, unfilter,
};

/// Whether `bytes` start like a JPEG file.
#[must_use]
pub fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xFF, 0xD8, 0xFF])
}

/// A JPEG (grayscale or colour) as an 8-bit PNG.
///
/// # Errors
///
/// [`ThumbnailError::Corrupt`] or [`ThumbnailError::TooLarge`].
pub fn jpeg_to_png(bytes: Vec<u8>) -> Result<Vec<u8>, ThumbnailError> {
    let image = crate::animation::frames::decode_preview(bytes).map_err(|error| match error {
        crate::animation::frames::FrameError::TooLarge => ThumbnailError::TooLarge,
        crate::animation::frames::FrameError::Corrupt => ThumbnailError::Corrupt,
    })?;
    let channels = usize::from(image.channels);
    let colour_type = match channels {
        1 => 0,
        3 => 2,
        4 => 6,
        _ => return Err(ThumbnailError::Corrupt),
    };
    let row = image.width as usize * channels;
    let mut scanlines = Vec::with_capacity((row + 1) * image.height as usize);
    for line in image.pixels.chunks_exact(row) {
        scanlines.push(0);
        scanlines.extend_from_slice(line);
    }
    Ok(encode_png(
        image.width,
        image.height,
        &scanlines,
        colour_type,
    ))
}

/// The original `bytes` as a PNG the renditions read: a GIF, a JPEG or a PNG the thumbnailer refuses
/// (palette, interlaced, 16-bit colour) is written as an 8-bit PNG in memory; anything else is
/// returned as it is.
///
/// # Errors
///
/// [`ThumbnailError`] when the conversion fails.
pub fn readable(bytes: Vec<u8>) -> Result<Vec<u8>, ThumbnailError> {
    if crate::gif_source::is_gif(&bytes) {
        return crate::gif_source::first_frame_png(&bytes);
    }
    if is_jpeg(&bytes) {
        return jpeg_to_png(bytes);
    }
    let unsupported = chunks(&bytes)
        .ok()
        .and_then(|parts| parts.into_iter().find(|(kind, _)| kind == b"IHDR"))
        .is_some_and(|(_, ihdr)| matches!(header(ihdr), Err(ThumbnailError::Unsupported)));
    if unsupported {
        return png_to_octets(&bytes);
    }
    Ok(bytes)
}

/// The passes of the Adam7 interlacing: first column, first row, column step, row step.
const ADAM7: [(usize, usize, usize, usize); 7] = [
    (0, 0, 8, 8),
    (4, 0, 8, 8),
    (0, 4, 4, 8),
    (2, 0, 4, 4),
    (0, 2, 2, 4),
    (1, 0, 2, 2),
    (0, 1, 1, 2),
];
/// The single pass of a PNG that is not interlaced.
const PLAIN: [(usize, usize, usize, usize); 1] = [(0, 0, 1, 1)];

/// Sample `index` of an unfiltered row, of `depth` bits.
fn sample_at(row: &[u8], index: usize, depth: u8) -> u16 {
    match depth {
        16 => u16::from_be_bytes([row[index * 2], row[index * 2 + 1]]),
        8 => u16::from(row[index]),
        _ => {
            let per_byte = 8 / usize::from(depth);
            let shift = 8 - usize::from(depth) * (index % per_byte + 1);
            u16::from(row[index / per_byte] >> shift) & ((1 << depth) - 1)
        }
    }
}

/// Scales a sample of `depth` bits to 8 bits.
fn to_octet(value: u16, depth: u8) -> u8 {
    match depth {
        16 => value.to_be_bytes()[0],
        8 => u8::try_from(value).unwrap_or(u8::MAX),
        _ => {
            let top = (1_u32 << depth) - 1;
            u8::try_from(u32::from(value) * 255 / top).unwrap_or(u8::MAX)
        }
    }
}

/// A PNG the thumbnailer refuses, as an 8-bit grayscale, gray with alpha, RGB or RGBA PNG: the
/// palette is expanded (RGBA when the PNG has a `tRNS` chunk), the Adam7 passes are put back in
/// place and 16-bit and sub-byte samples are scaled to 8 bits. A `tRNS` colour key of a grayscale
/// or RGB image is not applied.
///
/// # Errors
///
/// [`ThumbnailError::Corrupt`] for a damaged file, [`ThumbnailError::TooLarge`] over the bounds.
#[allow(clippy::too_many_lines)]
pub fn png_to_octets(png: &[u8]) -> Result<Vec<u8>, ThumbnailError> {
    let parts = chunks(png)?;
    let ihdr = parts
        .iter()
        .find(|(kind, _)| kind == b"IHDR")
        .map(|(_, data)| *data)
        .filter(|data| data.len() == 13)
        .ok_or(ThumbnailError::Corrupt)?;
    let width = u32::from_be_bytes([ihdr[0], ihdr[1], ihdr[2], ihdr[3]]);
    let height = u32::from_be_bytes([ihdr[4], ihdr[5], ihdr[6], ihdr[7]]);
    let (depth, colour, interlace) = (ihdr[8], ihdr[9], ihdr[12]);
    if width == 0 || height == 0 || ihdr[10] != 0 || ihdr[11] != 0 || interlace > 1 {
        return Err(ThumbnailError::Corrupt);
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(ThumbnailError::TooLarge);
    }
    let channels: usize = match (colour, depth) {
        (0, 1 | 2 | 4 | 8 | 16) | (3, 1 | 2 | 4 | 8) => 1,
        (4, 8 | 16) => 2,
        (2, 8 | 16) => 3,
        (6, 8 | 16) => 4,
        _ => return Err(ThumbnailError::Corrupt),
    };
    let palette = parts
        .iter()
        .find(|(kind, _)| kind == b"PLTE")
        .map(|(_, data)| *data);
    let transparency = parts
        .iter()
        .find(|(kind, _)| kind == b"tRNS")
        .map(|(_, data)| *data);
    if colour == 3 && palette.is_none() {
        return Err(ThumbnailError::Corrupt);
    }
    // Samples per pixel of the output and its PNG colour type.
    let (out_channels, out_type) = match colour {
        3 if transparency.is_some() => (4, 6_u8),
        3 | 2 => (3, 2),
        0 => (1, 0),
        4 => (2, 4),
        _ => (4, 6),
    };
    let (w, h) = (width as usize, height as usize);
    let out_row = w * out_channels + 1;
    if out_row.checked_mul(h).is_none_or(|len| len > MAX_RAW_BYTES) {
        return Err(ThumbnailError::TooLarge);
    }
    let bits = channels * usize::from(depth);
    let bpp = bits.div_ceil(8).max(1);
    let passes: &[(usize, usize, usize, usize)] = if interlace == 1 { &ADAM7 } else { &PLAIN };
    // The inflated size: every pass is `rows` lines of a filter octet and `row_bytes` octets.
    let mut raw_len = 0_usize;
    for &(xs, ys, dx, dy) in passes {
        let (pw, ph) = (
            w.saturating_sub(xs).div_ceil(dx),
            h.saturating_sub(ys).div_ceil(dy),
        );
        if pw > 0 && ph > 0 {
            raw_len += ph * ((pw * bits).div_ceil(8) + 1);
        }
    }
    if raw_len > MAX_RAW_BYTES {
        return Err(ThumbnailError::TooLarge);
    }
    let mut compressed = Vec::new();
    for (kind, data) in &parts {
        if kind == b"IDAT" {
            compressed.extend_from_slice(data);
        }
    }
    let raw = decompress_to_vec_zlib_with_limit(&compressed, raw_len)
        .map_err(|_| ThumbnailError::Corrupt)?;
    drop(compressed);
    if raw.len() != raw_len {
        return Err(ThumbnailError::Corrupt);
    }
    let mut raw = raw;
    let mut out = vec![0_u8; out_row * h];
    let mut at = 0_usize;
    for &(xs, ys, dx, dy) in passes {
        let (pw, ph) = (
            w.saturating_sub(xs).div_ceil(dx),
            h.saturating_sub(ys).div_ceil(dy),
        );
        if pw == 0 || ph == 0 {
            continue;
        }
        let row_bytes = (pw * bits).div_ceil(8);
        let mut previous = vec![0_u8; row_bytes];
        for y in 0..ph {
            let line = &mut raw[at..=at + row_bytes];
            at += row_bytes + 1;
            let (filter, row) = line.split_first_mut().ok_or(ThumbnailError::Corrupt)?;
            unfilter(*filter, row, &previous, bpp)?;
            for x in 0..pw {
                let target = (ys + y * dy) * out_row + 1 + (xs + x * dx) * out_channels;
                let pixel = &mut out[target..target + out_channels];
                if colour == 3 {
                    let index = usize::from(sample_at(row, x, depth));
                    let table = palette.unwrap_or(&[]);
                    let entry = table.get(index * 3..index * 3 + 3).unwrap_or(&[0, 0, 0]);
                    pixel[..3].copy_from_slice(entry);
                    if out_channels == 4 {
                        pixel[3] = transparency
                            .and_then(|alpha| alpha.get(index))
                            .copied()
                            .unwrap_or(255);
                    }
                } else {
                    for (c, cell) in pixel.iter_mut().enumerate() {
                        *cell = to_octet(sample_at(row, x * channels + c, depth), depth);
                    }
                }
            }
            previous.copy_from_slice(row);
        }
    }
    Ok(encode_png(width, height, &out, out_type))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail;

    fn zlib(data: &[u8]) -> Vec<u8> {
        miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
    }

    /// A PNG file from `colour`, `depth`, `interlace`, extra chunks and inflated `scanlines`.
    fn png(
        (w, h): (u32, u32),
        (depth, colour, interlace): (u8, u8, u8),
        extra: &[(&[u8; 4], Vec<u8>)],
        scanlines: &[u8],
    ) -> Vec<u8> {
        let table = thumbnail::crc32_table();
        let mut out = thumbnail::SIGNATURE.to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            out.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(data);
            out.extend_from_slice(&thumbnail::crc32(&table, &[kind, data]).to_be_bytes());
        };
        let mut head = Vec::new();
        head.extend_from_slice(&w.to_be_bytes());
        head.extend_from_slice(&h.to_be_bytes());
        head.extend_from_slice(&[depth, colour, 0, 0, interlace]);
        chunk(b"IHDR", &head);
        for (kind, data) in extra {
            chunk(kind, data);
        }
        chunk(b"IDAT", &zlib(scanlines));
        chunk(b"IEND", &[]);
        out
    }

    /// The scanlines (a filter octet `0` and the samples) of the PNG made by `png_to_octets`.
    fn scanlines_of(made: &[u8]) -> (Vec<u8>, u8) {
        let parts = chunks(made).unwrap();
        let colour = parts[0].1[9];
        let data: Vec<u8> = parts
            .iter()
            .filter(|(kind, _)| kind == b"IDAT")
            .flat_map(|(_, data)| data.iter().copied())
            .collect();
        (
            miniz_oxide::inflate::decompress_to_vec_zlib(&data).unwrap(),
            colour,
        )
    }

    #[test]
    fn a_palette_png_is_expanded_to_rgb_and_rgba_with_transparency() {
        // 2 x 1, 2 bits: indices 1 and 2 -> 0b0110_0000.
        let palette = vec![0, 0, 0, 255, 0, 0, 0, 255, 0];
        let plain = png(
            (2, 1),
            (2, 3, 0),
            &[(b"PLTE", palette.clone())],
            &[0, 0b0110_0000],
        );
        let (lines, colour) = scanlines_of(&png_to_octets(&plain).unwrap());
        assert_eq!((colour, lines), (2, vec![0, 255, 0, 0, 0, 255, 0]));
        let alpha = png(
            (2, 1),
            (2, 3, 0),
            &[(b"PLTE", palette), (b"tRNS", vec![255, 10])],
            &[0, 0b0110_0000],
        );
        let (lines, colour) = scanlines_of(&png_to_octets(&alpha).unwrap());
        assert_eq!((colour, lines), (6, vec![0, 255, 0, 0, 10, 0, 255, 0, 255]));
    }

    #[test]
    fn sixteen_bit_colour_keeps_the_high_octets() {
        let line = [0, 0x12, 0x34, 0x56, 0x78, 0x9A, 0xBC];
        let (lines, colour) =
            scanlines_of(&png_to_octets(&png((1, 1), (16, 2, 0), &[], &line)).unwrap());
        assert_eq!((colour, lines), (2, vec![0, 0x12, 0x56, 0x9A]));
    }

    #[test]
    fn an_interlaced_image_is_put_back_in_place() {
        // 3 x 3 grayscale: pass 1 (0,0) one pixel; passes 2 and 3 are empty; pass 4: (2,0);
        // pass 5: y 2, x 0 and 2; pass 6: x 1, y 0 and 2; pass 7: y 1, x 0..3.
        // The pixel value is its index + 1.
        let pixel = |x: usize, y: usize| u8::try_from(y * 3 + x + 1).unwrap();
        let mut data = vec![0, pixel(0, 0)];
        data.extend_from_slice(&[0, pixel(2, 0)]);
        // Pass 5: row y 2, columns 0 and 2.
        data.extend_from_slice(&[0, pixel(0, 2), pixel(2, 2)]);
        // Pass 6: columns 1, rows 0 and 2.
        data.extend_from_slice(&[0, pixel(1, 0), 0, pixel(1, 2)]);
        // Pass 7: row 1.
        data.extend_from_slice(&[0, pixel(0, 1), pixel(1, 1), pixel(2, 1)]);
        let (lines, colour) =
            scanlines_of(&png_to_octets(&png((3, 3), (8, 0, 1), &[], &data)).unwrap());
        assert_eq!(colour, 0);
        assert_eq!(lines, vec![0, 1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9]);
    }

    #[test]
    fn a_damaged_png_is_refused() {
        let bad = png((2, 2), (8, 3, 0), &[], &[0, 1, 2]);
        assert_eq!(png_to_octets(&bad), Err(ThumbnailError::Corrupt));
        assert_eq!(png_to_octets(b"not a png"), Err(ThumbnailError::Corrupt));
    }

    #[test]
    fn a_real_jpeg_gets_a_thumbnail_in_colour_and_in_gray() {
        for (colour, channels) in [
            (jpeg_encoder::ColorType::Rgb, 3_usize),
            (jpeg_encoder::ColorType::Luma, 1),
        ] {
            let mut jpeg = Vec::new();
            let pixels = vec![120_u8; 16 * 8 * channels];
            jpeg_encoder::Encoder::new(&mut jpeg, 90)
                .encode(&pixels, 16, 8, colour)
                .unwrap();
            let png = jpeg_to_png(jpeg).unwrap();
            let made = thumbnail::make(&png, 8).unwrap();
            assert_eq!((made.width, made.height), (8, 4));
        }
    }

    #[test]
    fn a_jpeg_is_a_png_and_a_damaged_one_is_refused() {
        assert!(is_jpeg(&[0xFF, 0xD8, 0xFF, 0xE0]));
        assert!(!is_jpeg(b"GIF89a"));
        assert_eq!(
            jpeg_to_png(vec![0xFF, 0xD8, 0xFF, 0x00]),
            Err(ThumbnailError::Corrupt)
        );
    }
}
