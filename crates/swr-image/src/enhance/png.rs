// SPDX-License-Identifier: GPL-3.0-or-later

//! The PNG of a derived version (task 096): a grayscale PNG at the bit depth the image was
//! transmitted with (an 8-bit RGB or RGBA PNG for the colour result of a colour operation, task 103,
//! which the preview of the enhancement screen shows). Up to 8 significant bits the samples are 8-bit, above 8 they are 16-bit
//! big-endian; an image with fewer significant bits than its container carries an `sBIT` chunk, so the
//! readers of the project (the renditions, the pixel readout) and any viewer scale it as the original
//! was. The chain that made the image is written in a `tEXt` chunk, so the file says how it was made
//! even without the database. Each row is filtered with the best of none, sub and up (the least
//! sum of absolute values, the usual heuristic), which keeps a smooth image of the sky small.

use miniz_oxide::deflate::compress_to_vec_zlib;
use swr_image_proc::Image;

use crate::thumbnail::{SIGNATURE, crc32, crc32_table};

/// The deflate level of the written PNG, the one of the thumbnails.
const LEVEL: u8 = 6;
/// The keyword of the `tEXt` chunk that carries the chain.
pub const CHAIN_KEYWORD: &str = "SWR-Chain";

/// The keyword of the `tEXt` chunk that carries the recipe of an RGB composition (task 104).
pub const RECIPE_KEYWORD: &str = "SWR-Recipe";

/// The PNG of `image`. `chain` (JSON text) goes into a `tEXt` chunk when it is ASCII and short.
#[must_use]
pub fn encode(image: &Image, chain: Option<&str>) -> Vec<u8> {
    encode_with(image, CHAIN_KEYWORD, chain)
}

/// Like [`encode`], with the text of the `tEXt` chunk under `keyword`.
#[must_use]
pub fn encode_with(image: &Image, keyword: &str, text: Option<&str>) -> Vec<u8> {
    let bits = image.bits();
    let channels = usize::from(image.channels());
    let depth: u8 = if bits <= 8 { 8 } else { 16 };
    let colour_type: u8 = match channels {
        1 => 0,
        3 => 2,
        _ => 6,
    };
    let (width, height) = (image.width() as usize, image.height() as usize);
    let bytes_per_sample = usize::from(depth / 8);
    let bytes_per_pixel = bytes_per_sample * channels;
    let row_bytes = width * bytes_per_pixel;
    let mut raw = Vec::with_capacity(height * (row_bytes + 1));
    let mut previous = vec![0_u8; row_bytes];
    let mut line = vec![0_u8; row_bytes];
    for row in image.samples().chunks_exact(width * channels) {
        for (x, sample) in row.iter().enumerate() {
            if depth == 8 {
                line[x] = u8::try_from(*sample).unwrap_or(u8::MAX);
            } else {
                line[x * 2..x * 2 + 2].copy_from_slice(&sample.to_be_bytes());
            }
        }
        push_filtered(&mut raw, &line, &previous, bytes_per_pixel);
        std::mem::swap(&mut previous, &mut line);
    }

    let table = crc32_table();
    let mut png = SIGNATURE.to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&crc32(&table, &[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&image.width().to_be_bytes());
    ihdr.extend_from_slice(&image.height().to_be_bytes());
    ihdr.extend_from_slice(&[depth, colour_type, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    if bits != depth && channels == 1 {
        chunk(b"sBIT", &[bits]);
    }
    if let Some(text) = text.filter(|t| t.is_ascii() && t.len() <= 16 * 1024 && !t.contains('\0'))
    {
        let mut data = keyword.as_bytes().to_vec();
        data.push(0);
        data.extend_from_slice(text.as_bytes());
        chunk(b"tEXt", &data);
    }
    chunk(b"IDAT", &compress_to_vec_zlib(&raw, LEVEL));
    chunk(b"IEND", &[]);
    png
}

/// Appends `line` to `raw` preceded by the filter byte that makes it cheapest to compress.
fn push_filtered(raw: &mut Vec<u8>, line: &[u8], previous: &[u8], bpp: usize) {
    let cost = |filtered: &mut dyn FnMut(usize) -> u8| -> u64 {
        (0..line.len())
            .map(|i| u64::from(filtered(i).cast_signed().unsigned_abs()))
            .sum()
    };
    let none = cost(&mut |i| line[i]);
    let sub = cost(&mut |i| line[i].wrapping_sub(if i >= bpp { line[i - bpp] } else { 0 }));
    let up = cost(&mut |i| line[i].wrapping_sub(previous[i]));
    if sub < none && sub <= up {
        raw.push(1);
        raw.extend(
            (0..line.len()).map(|i| line[i].wrapping_sub(if i >= bpp { line[i - bpp] } else { 0 })),
        );
    } else if up < none {
        raw.push(2);
        raw.extend((0..line.len()).map(|i| line[i].wrapping_sub(previous[i])));
    } else {
        raw.push(0);
        raw.extend_from_slice(line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rendition::decode::decode_samples;

    fn image(w: u32, h: u32, bits: u8, f: impl Fn(u32, u32) -> u16) -> Image {
        let samples = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .map(|(x, y)| f(x, y))
            .collect();
        Image::new(w, h, bits, samples).unwrap()
    }

    #[test]
    fn every_depth_comes_back_from_the_readers_of_the_project_unchanged() {
        for bits in [2_u8, 4, 8, 10, 12, 16] {
            let max = u32::from(u16::try_from((1_u32 << bits) - 1).unwrap());
            let original = image(37, 23, bits, |x, y| {
                u16::try_from((x * 31 + y * 17 + x * y) % (max + 1)).unwrap()
            });
            let png = encode(&original, None);
            let back = decode_samples(png).unwrap();
            assert_eq!(
                (back.width, back.height, back.bits),
                (37, 23, bits),
                "{bits} bits"
            );
            assert_eq!(back.samples, original.samples(), "{bits} bits");
        }
    }

    #[test]
    fn a_smooth_image_is_smaller_than_the_same_image_unfiltered() {
        let smooth = image(256, 256, 8, |x, y| u16::try_from(x.midpoint(y)).unwrap());
        let png = encode(&smooth, None);
        // 65 536 samples of a gradient: far below one octet per sample.
        assert!(png.len() < 8_000, "{}", png.len());
    }

    #[test]
    fn the_chain_is_written_in_a_text_chunk_the_readers_skip() {
        let original = image(4, 4, 8, |x, y| u16::try_from(x + y).unwrap());
        let png = encode(&original, Some("[{\"id\":\"invert\"}]"));
        let parts = crate::thumbnail::chunks(&png).unwrap();
        let text = parts.iter().find(|(kind, _)| kind == b"tEXt").unwrap().1;
        assert_eq!(text, b"SWR-Chain\0[{\"id\":\"invert\"}]");
        assert_eq!(decode_samples(png).unwrap().samples, original.samples());
        // Text that is not ASCII is not written.
        let none = encode(&original, Some("é"));
        assert!(
            !crate::thumbnail::chunks(&none)
                .unwrap()
                .iter()
                .any(|(k, _)| k == b"tEXt")
        );
    }
}
