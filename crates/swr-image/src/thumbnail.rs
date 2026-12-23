// SPDX-License-Identifier: GPL-3.0-or-later

//! Thumbnails (task 089): a PNG is decoded, reduced with a box filter to a thumbnail of at most
//! `size` pixels on its longer side, and encoded as an 8-bit PNG: grayscale for a grayscale image, RGB
//! for a colour one (task 251). Written from the PNG specification (W3C, PNG Third Edition) over the
//! DEFLATE of `miniz_oxide`, already a dependency of the workspace (task 084); no image library is
//! added.
//!
//! Supported: non-interlaced grayscale PNGs (colour type 0 or 4) of 1, 2, 4, 8 or 16 bits — what the
//! image handler writes (task 085) — and, since task 251, non-interlaced 8-bit RGB and RGBA PNGs
//! (colour type 2 and 6), the derived versions of a colour operation. A palette, interlaced or 16-bit
//! colour PNG is `Unsupported`: the gallery shows its placeholder, never a wrong picture. The values
//! are scaled by the bit depth of the data (`sBIT` when the PNG has it: an image of 10 significant
//! bits in a 16-bit PNG fills the range with 1023, not 65535); the thumbnail is a reduction, so the
//! contrast is the original's. A colour thumbnail is the mean of each channel weighted by the alpha
//! ([`crate::colour`]) and has an alpha channel only when the image has one or lines are missing.
//!
//! The image is reduced row by row while it is unfiltered, so the memory is the decompressed image
//! (bounded by [`MAX_RAW_BYTES`]) plus a few rows.

use crate::colour::ColourSum;
use crate::coverage::RowMask;
use miniz_oxide::deflate::compress_to_vec_zlib;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;

pub(crate) const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// Largest decompressed image the thumbnailer takes, in octets (a 8 000 x 8 000 16-bit image).
pub const MAX_RAW_BYTES: usize = 128 * 1024 * 1024;
/// Largest side of an image it accepts, in pixels.
pub const MAX_SIDE: u32 = 1 << 16;
/// DEFLATE level of the thumbnail (0 to 10).
const LEVEL: u8 = 6;

/// A thumbnail: an 8-bit PNG (grayscale, or RGB for a colour image).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thumbnail {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The PNG file.
    pub png: Vec<u8>,
}

/// Why a thumbnail was not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThumbnailError {
    /// Not a PNG, or its chunks are broken or its data is shorter than its header says.
    Corrupt,
    /// A valid PNG this thumbnailer does not read (palette, interlaced, 16-bit colour).
    Unsupported,
    /// Over the dimension or memory bound.
    TooLarge,
}

impl ThumbnailError {
    /// Stable reason text.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Corrupt => "the PNG is corrupt",
            Self::Unsupported => {
                "the PNG is not a non-interlaced grayscale, 8-bit RGB or 8-bit RGBA image"
            }
            Self::TooLarge => "the image is over the thumbnail limits",
        }
    }
}

pub(crate) struct Header {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) depth: u8,
    /// Samples per pixel in the file: 1 (gray), 2 (gray and alpha), 3 (RGB) or 4 (RGBA).
    pub(crate) channels: usize,
}

impl Header {
    /// Whether the image is colour (RGB or RGBA).
    pub(crate) fn is_colour(&self) -> bool {
        self.channels >= 3
    }
}

pub(crate) fn crc32_table() -> [u32; 256] {
    let mut table = [0_u32; 256];
    for (n, slot) in table.iter_mut().enumerate() {
        let mut c = u32::try_from(n).unwrap_or(0);
        for _ in 0..8 {
            c = if c & 1 == 1 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *slot = c;
    }
    table
}

pub(crate) fn crc32(table: &[u32; 256], parts: &[&[u8]]) -> u32 {
    let mut c = 0xFFFF_FFFF_u32;
    for part in parts {
        for &byte in *part {
            c = table[usize::from((c ^ u32::from(byte)).to_le_bytes()[0])] ^ (c >> 8);
        }
    }
    c ^ 0xFFFF_FFFF
}

/// A chunk of a PNG: its type and its data.
pub(crate) type Chunk<'a> = ([u8; 4], &'a [u8]);

/// The chunks of a PNG: type and data, in order. The checksums are not verified: a damaged data
/// chunk shows as a decompression failure, and the thumbnail of a damaged image is refused whole.
pub(crate) fn chunks(png: &[u8]) -> Result<Vec<Chunk<'_>>, ThumbnailError> {
    if png.len() < 8 || png[..8] != SIGNATURE {
        return Err(ThumbnailError::Corrupt);
    }
    let mut found = Vec::new();
    let mut at = 8;
    while at + 12 <= png.len() {
        let length = u32::from_be_bytes([png[at], png[at + 1], png[at + 2], png[at + 3]]) as usize;
        let kind = [png[at + 4], png[at + 5], png[at + 6], png[at + 7]];
        let end = at
            .checked_add(8 + length)
            .filter(|end| end + 4 <= png.len())
            .ok_or(ThumbnailError::Corrupt)?;
        found.push((kind, &png[at + 8..end]));
        at = end + 4;
        if kind == *b"IEND" {
            return Ok(found);
        }
    }
    Err(ThumbnailError::Corrupt)
}

pub(crate) fn header(data: &[u8]) -> Result<Header, ThumbnailError> {
    if data.len() != 13 {
        return Err(ThumbnailError::Corrupt);
    }
    let width = u32::from_be_bytes([data[0], data[1], data[2], data[3]]);
    let height = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    let (depth, colour, interlace) = (data[8], data[9], data[12]);
    if width == 0 || height == 0 || data[10] != 0 || data[11] != 0 || interlace > 1 {
        return Err(ThumbnailError::Corrupt);
    }
    if width > MAX_SIDE || height > MAX_SIDE {
        return Err(ThumbnailError::TooLarge);
    }
    let channels = match (colour, depth) {
        (0, 1 | 2 | 4 | 8 | 16) => 1,
        (4, 8 | 16) => 2,
        (2, 8) => 3,
        (6, 8) => 4,
        // Valid PNGs this does not read: 16-bit colour and palettes.
        (2 | 6, 16) | (3, 1 | 2 | 4 | 8) => return Err(ThumbnailError::Unsupported),
        _ => return Err(ThumbnailError::Corrupt),
    };
    if interlace == 1 {
        return Err(ThumbnailError::Unsupported);
    }
    Ok(Header {
        width,
        height,
        depth,
        channels,
    })
}

/// The Paeth predictor of the PNG specification.
fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (ia, ib, ic) = (i32::from(a), i32::from(b), i32::from(c));
    let p = ia + ib - ic;
    let (pa, pb, pc) = ((p - ia).abs(), (p - ib).abs(), (p - ic).abs());
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

/// Undoes the filter of one row in place; `previous` is the unfiltered row above (zeros for the
/// first). `bpp` is the number of octets per complete pixel, at least 1.
pub(crate) fn unfilter(
    filter: u8,
    row: &mut [u8],
    previous: &[u8],
    bpp: usize,
) -> Result<(), ThumbnailError> {
    match filter {
        0 => {}
        1 => {
            for i in bpp..row.len() {
                row[i] = row[i].wrapping_add(row[i - bpp]);
            }
        }
        2 => {
            for (cell, up) in row.iter_mut().zip(previous) {
                *cell = cell.wrapping_add(*up);
            }
        }
        3 => {
            for i in 0..row.len() {
                let left = if i >= bpp { u16::from(row[i - bpp]) } else { 0 };
                let average =
                    u8::try_from(left.midpoint(u16::from(previous[i]))).unwrap_or(u8::MAX);
                row[i] = row[i].wrapping_add(average);
            }
        }
        4 => {
            for i in 0..row.len() {
                let left = if i >= bpp { row[i - bpp] } else { 0 };
                let corner = if i >= bpp { previous[i - bpp] } else { 0 };
                row[i] = row[i].wrapping_add(paeth(left, previous[i], corner));
            }
        }
        _ => return Err(ThumbnailError::Corrupt),
    }
    Ok(())
}

/// The sample `x` of an unfiltered row, as a number of the image's own scale.
pub(crate) fn sample(row: &[u8], x: usize, depth: u8, channels: usize) -> u32 {
    match depth {
        16 => {
            let at = x * channels * 2;
            u32::from(u16::from_be_bytes([row[at], row[at + 1]]))
        }
        8 => u32::from(row[x * channels]),
        _ => {
            let per_byte = 8 / usize::from(depth);
            let byte = row[x / per_byte];
            let shift = 8 - usize::from(depth) * (x % per_byte + 1);
            u32::from(byte >> shift) & ((1 << depth) - 1)
        }
    }
}

/// The number of significant bits the `sBIT` chunk gives for a grayscale image, within the depth.
pub(crate) fn significant_bits(chunks: &[Chunk<'_>], depth: u8) -> u8 {
    chunks
        .iter()
        .find(|(kind, _)| kind == b"sBIT")
        .and_then(|(_, data)| data.first().copied())
        .filter(|bits| (1..=depth).contains(bits))
        .unwrap_or(depth)
}

/// The size of the thumbnail of a `width` by `height` image: the longer side is `size` (never more
/// than the image has), the other keeps the proportion.
#[must_use]
pub fn thumbnail_size(width: u32, height: u32, size: u32) -> (u32, u32) {
    let size = size.max(1);
    let scaled = |short: u32, long: u32, out_long: u32| -> u32 {
        let value =
            (u64::from(short) * u64::from(out_long) + u64::from(long) / 2) / u64::from(long);
        u32::try_from(value).unwrap_or(1).max(1)
    };
    if width >= height {
        let out_w = width.min(size);
        (out_w, scaled(height, width, out_w))
    } else {
        let out_h = height.min(size);
        (scaled(width, height, out_h), out_h)
    }
}

/// Makes the thumbnail of `png` with the longer side of at most `size` pixels.
///
/// # Errors
///
/// [`ThumbnailError`]: the PNG is corrupt, is not a grayscale or 8-bit colour image this reads, or
/// is too large.
pub fn make(png: &[u8], size: u32) -> Result<Thumbnail, ThumbnailError> {
    make_masked(png, size, &RowMask::none())
}

/// Like [`make`], for an image some of whose lines were never received (task 094): those lines add
/// nothing to the mean, and an output line made only of them is transparent. The thumbnail then has
/// an alpha channel (grayscale with alpha); with no missing line it is the plain grayscale one.
///
/// # Errors
///
/// As [`make`].
pub fn make_masked(png: &[u8], size: u32, mask: &RowMask) -> Result<Thumbnail, ThumbnailError> {
    let parts = chunks(png)?;
    let ihdr = parts
        .iter()
        .find(|(kind, _)| kind == b"IHDR")
        .ok_or(ThumbnailError::Corrupt)?;
    let head = header(ihdr.1)?;
    let (width, height) = (head.width as usize, head.height as usize);
    let row_bits = width * head.channels * usize::from(head.depth);
    let row_bytes = row_bits.div_ceil(8);
    let raw_len = height
        .checked_mul(row_bytes + 1)
        .filter(|len| *len <= MAX_RAW_BYTES)
        .ok_or(ThumbnailError::TooLarge)?;
    let mut compressed = Vec::new();
    for (kind, data) in &parts {
        if kind == b"IDAT" {
            compressed.extend_from_slice(data);
        }
    }
    let mut raw = decompress_to_vec_zlib_with_limit(&compressed, raw_len)
        .map_err(|_| ThumbnailError::Corrupt)?;
    drop(compressed);
    if raw.len() != raw_len {
        return Err(ThumbnailError::Corrupt);
    }

    let (out_w, out_h) = thumbnail_size(head.width, head.height, size);
    if head.is_colour() {
        return colour_thumbnail(&head, raw, (out_w, out_h), mask);
    }
    let (columns_out, rows_out) = (out_w as usize, out_h as usize);
    let bpp = (usize::from(head.depth) * head.channels).div_ceil(8).max(1);
    let full_scale = (1_u64 << significant_bits(&parts, head.depth)) - 1;
    // How many source columns fall in each output column, and the sum of a row of them.
    let column_of = |x: usize| x * columns_out / width;
    let mut column_count = vec![0_u64; columns_out];
    for x in 0..width {
        column_count[column_of(x)] += 1;
    }
    let mut accumulator = vec![0_u64; columns_out];
    let mut rows_in_output = 0_u64;
    let mut current = 0_usize;
    let mut output =
        Vec::with_capacity(rows_out * (columns_out * (1 + usize::from(mask.any())) + 1));
    let zeros = vec![0_u8; row_bytes];
    let masked = mask.any();
    let flush = |accumulator: &mut Vec<u64>, rows: u64, output: &mut Vec<u8>| {
        output.push(0);
        for (sum, columns) in accumulator.iter_mut().zip(&column_count) {
            if masked && rows == 0 {
                // Every line of this box was missing: no data, transparent.
                output.extend_from_slice(&[0, 0]);
                continue;
            }
            let count = (rows * columns).max(1);
            // Mean over the box, as a fraction of the full scale, in 0..=255.
            let value = (*sum * 255 + count * full_scale / 2) / (count * full_scale);
            output.push(u8::try_from(value.min(255)).unwrap_or(255));
            if masked {
                output.push(255);
            }
            *sum = 0;
        }
    };
    // Rows are unfiltered in place, each against the one above it, which is the row before it in
    // the same buffer: split the buffer so both can be borrowed.
    for y in 0..height {
        let (before, rest) = raw.split_at_mut(y * (row_bytes + 1));
        let line = &mut rest[..=row_bytes];
        let (filter, row) = line.split_first_mut().ok_or(ThumbnailError::Corrupt)?;
        let previous: &[u8] = if y == 0 {
            &zeros
        } else {
            &before[before.len() - row_bytes..]
        };
        unfilter(*filter, row, previous, bpp)?;
        let target = y * rows_out / height;
        if target != current {
            flush(&mut accumulator, rows_in_output, &mut output);
            rows_in_output = 0;
            current = target;
        }
        if mask.is_missing(y) {
            continue;
        }
        rows_in_output += 1;
        for x in 0..width {
            accumulator[column_of(x)] += u64::from(sample(row, x, head.depth, head.channels));
        }
    }
    flush(&mut accumulator, rows_in_output, &mut output);
    drop(raw);

    Ok(Thumbnail {
        width: out_w,
        height: out_h,
        png: encode_channels(out_w, out_h, &output, mask.any()),
    })
}

/// The thumbnail of an 8-bit RGB or RGBA image whose inflated scanlines are `raw` (task 251): the
/// mean of each channel over the box of source pixels, weighted by the alpha, so a transparent pixel
/// darkens nothing. The result is RGB, or RGBA when the image has an alpha channel or `mask` marks
/// lines that were never received (a box of only those is transparent).
fn colour_thumbnail(
    head: &Header,
    mut raw: Vec<u8>,
    (out_w, out_h): (u32, u32),
    mask: &RowMask,
) -> Result<Thumbnail, ThumbnailError> {
    let (width, height) = (head.width as usize, head.height as usize);
    let channels = head.channels;
    let row_bytes = width * channels;
    let (columns_out, rows_out) = (out_w as usize, out_h as usize);
    let alpha = channels == 4 || mask.any();
    let column_of = |x: usize| x * columns_out / width;
    let mut sums = vec![ColourSum::default(); columns_out];
    let mut current = 0_usize;
    let mut output = Vec::with_capacity(rows_out * (columns_out * (3 + usize::from(alpha)) + 1));
    let flush = |sums: &mut [ColourSum], output: &mut Vec<u8>| {
        output.push(0);
        for sum in sums.iter_mut() {
            sum.write(alpha, output);
            sum.clear();
        }
    };
    let zeros = vec![0_u8; row_bytes];
    for y in 0..height {
        let (before, rest) = raw.split_at_mut(y * (row_bytes + 1));
        let line = &mut rest[..=row_bytes];
        let (filter, row) = line.split_first_mut().ok_or(ThumbnailError::Corrupt)?;
        let previous: &[u8] = if y == 0 {
            &zeros
        } else {
            &before[before.len() - row_bytes..]
        };
        unfilter(*filter, row, previous, channels)?;
        let target = y * rows_out / height;
        if target != current {
            flush(&mut sums, &mut output);
            current = target;
        }
        if mask.is_missing(y) {
            continue;
        }
        for (x, pixel) in row.chunks_exact(channels).enumerate() {
            sums[column_of(x)].add(pixel);
        }
    }
    flush(&mut sums, &mut output);
    drop(raw);
    Ok(Thumbnail {
        width: out_w,
        height: out_h,
        png: encode_png(out_w, out_h, &output, if alpha { 6 } else { 2 }),
    })
}

/// An 8-bit grayscale PNG from `scanlines` (a filter octet `0` and the samples, per row).
pub(crate) fn encode(width: u32, height: u32, scanlines: &[u8]) -> Vec<u8> {
    encode_channels(width, height, scanlines, false)
}

/// An 8-bit PNG, grayscale or (`alpha`) grayscale with alpha, from `scanlines` (a filter octet `0`
/// and the samples, per row).
pub(crate) fn encode_channels(width: u32, height: u32, scanlines: &[u8], alpha: bool) -> Vec<u8> {
    encode_png(width, height, scanlines, if alpha { 4 } else { 0 })
}

/// An 8-bit PNG of PNG colour type `colour_type` (0 gray, 2 RGB, 4 gray and alpha, 6 RGBA) from
/// `scanlines` (a filter octet `0` and the samples, per row).
pub(crate) fn encode_png(width: u32, height: u32, scanlines: &[u8], colour_type: u8) -> Vec<u8> {
    let table = crc32_table();
    let mut png = SIGNATURE.to_vec();
    let mut chunk = |kind: &[u8; 4], data: &[u8]| {
        png.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_be_bytes());
        png.extend_from_slice(kind);
        png.extend_from_slice(data);
        png.extend_from_slice(&crc32(&table, &[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, colour_type, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &compress_to_vec_zlib(scanlines, LEVEL));
    chunk(b"IEND", &[]);
    png
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A PNG of the given colour type and depth, rows filtered with `filter_of(row)`.
    pub(crate) fn encode_test_png(
        width: u32,
        height: u32,
        depth: u8,
        colour: u8,
        interlace: u8,
        samples: impl Fn(usize, usize) -> u32,
        filter_of: impl Fn(usize) -> u8,
    ) -> Vec<u8> {
        let channels = if colour == 4 { 2 } else { 1 };
        let row_bytes = (width as usize * channels * usize::from(depth)).div_ceil(8);
        let mut raw = Vec::new();
        let mut previous = vec![0_u8; row_bytes];
        for y in 0..height as usize {
            let mut row = vec![0_u8; row_bytes];
            for x in 0..width as usize {
                let v = samples(x, y);
                match depth {
                    16 => row[x * channels * 2..x * channels * 2 + 2]
                        .copy_from_slice(&u16::try_from(v).unwrap().to_be_bytes()),
                    8 => row[x * channels] = u8::try_from(v).unwrap(),
                    d => {
                        let per_byte = 8 / usize::from(d);
                        row[x / per_byte] |=
                            u8::try_from(v).unwrap() << (8 - usize::from(d) * (x % per_byte + 1));
                    }
                }
            }
            // Filter the row.
            let filter = filter_of(y);
            let bpp = (usize::from(depth) * channels).div_ceil(8).max(1);
            let mut out = vec![filter];
            for i in 0..row_bytes {
                let left = if i >= bpp { row[i - bpp] } else { 0 };
                let corner = if i >= bpp { previous[i - bpp] } else { 0 };
                let predicted = match filter {
                    0 => 0,
                    1 => left,
                    2 => previous[i],
                    3 => u8::try_from(u16::from(left).midpoint(u16::from(previous[i]))).unwrap(),
                    _ => paeth(left, previous[i], corner),
                };
                out.push(row[i].wrapping_sub(predicted));
            }
            raw.extend(out);
            previous = row;
        }
        let table = crc32_table();
        let mut png = SIGNATURE.to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(data);
            png.extend_from_slice(&crc32(&table, &[kind, data]).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[depth, colour, 0, 0, interlace]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", &compress_to_vec_zlib(&raw, 6));
        chunk(b"IEND", &[]);
        png
    }

    /// An 8-bit RGB (`channels` 3) or RGBA (4) PNG, rows filtered with `filter_of(row)`; `pixel`
    /// gives the samples of the pixel at a column and a line.
    pub(crate) fn encode_colour_test_png(
        width: u32,
        height: u32,
        channels: usize,
        pixel: impl Fn(usize, usize) -> [u8; 4],
        filter_of: impl Fn(usize) -> u8,
    ) -> Vec<u8> {
        let row_bytes = width as usize * channels;
        let mut raw = Vec::new();
        let mut previous = vec![0_u8; row_bytes];
        for y in 0..height as usize {
            let mut row = vec![0_u8; row_bytes];
            for x in 0..width as usize {
                row[x * channels..(x + 1) * channels].copy_from_slice(&pixel(x, y)[..channels]);
            }
            let filter = filter_of(y);
            let mut out = vec![filter];
            for i in 0..row_bytes {
                let left = if i >= channels { row[i - channels] } else { 0 };
                let corner = if i >= channels {
                    previous[i - channels]
                } else {
                    0
                };
                let predicted = match filter {
                    0 => 0,
                    1 => left,
                    2 => previous[i],
                    3 => u8::try_from(u16::from(left).midpoint(u16::from(previous[i]))).unwrap(),
                    _ => paeth(left, previous[i], corner),
                };
                out.push(row[i].wrapping_sub(predicted));
            }
            raw.extend(out);
            previous = row;
        }
        let table = crc32_table();
        let mut png = SIGNATURE.to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            png.extend_from_slice(&u32::try_from(data.len()).unwrap().to_be_bytes());
            png.extend_from_slice(kind);
            png.extend_from_slice(data);
            png.extend_from_slice(&crc32(&table, &[kind, data]).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend_from_slice(&width.to_be_bytes());
        ihdr.extend_from_slice(&height.to_be_bytes());
        ihdr.extend_from_slice(&[8, if channels == 4 { 6 } else { 2 }, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", &compress_to_vec_zlib(&raw, 6));
        chunk(b"IEND", &[]);
        png
    }

    /// Decodes a thumbnail's PNG (8-bit RGB or RGBA, filter 0) back into rows of samples.
    fn colour_rows_of(thumbnail: &Thumbnail, channels: usize) -> Vec<Vec<u8>> {
        let parts = chunks(&thumbnail.png).unwrap();
        let head = header(parts[0].1).unwrap();
        assert_eq!(
            (head.width, head.height, head.depth, head.channels),
            (thumbnail.width, thumbnail.height, 8, channels)
        );
        let idat: Vec<u8> = parts
            .iter()
            .filter(|(k, _)| k == b"IDAT")
            .flat_map(|(_, d)| d.iter().copied())
            .collect();
        let raw = decompress_to_vec_zlib_with_limit(&idat, MAX_RAW_BYTES).unwrap();
        raw.chunks(head.width as usize * channels + 1)
            .map(|line| {
                assert_eq!(line[0], 0);
                line[1..].to_vec()
            })
            .collect()
    }

    /// Decodes the thumbnail's own PNG (8-bit gray, filter 0) back into rows.
    fn rows_of(thumbnail: &Thumbnail) -> Vec<Vec<u8>> {
        let parts = chunks(&thumbnail.png).unwrap();
        let head = header(parts[0].1).unwrap();
        assert_eq!(
            (head.width, head.height, head.depth),
            (thumbnail.width, thumbnail.height, 8)
        );
        let idat: Vec<u8> = parts
            .iter()
            .filter(|(k, _)| k == b"IDAT")
            .flat_map(|(_, d)| d.iter().copied())
            .collect();
        let raw = decompress_to_vec_zlib_with_limit(&idat, MAX_RAW_BYTES).unwrap();
        raw.chunks(head.width as usize + 1)
            .map(|line| {
                assert_eq!(line[0], 0);
                line[1..].to_vec()
            })
            .collect()
    }

    #[test]
    fn the_crc_is_the_one_of_png_chunks() {
        // The CRC of the IEND chunk of every PNG.
        assert_eq!(crc32(&crc32_table(), &[b"IEND"]), 0xAE42_6082);
    }

    #[test]
    fn the_size_keeps_the_proportion_and_never_enlarges() {
        assert_eq!(thumbnail_size(5424, 5424, 256), (256, 256));
        assert_eq!(thumbnail_size(1000, 500, 100), (100, 50));
        assert_eq!(thumbnail_size(500, 1000, 100), (50, 100));
        assert_eq!(thumbnail_size(40, 30, 256), (40, 30));
        assert_eq!(thumbnail_size(10_000, 3, 64), (64, 1));
    }

    #[test]
    fn every_filter_and_depth_gives_the_same_thumbnail_as_the_plain_image() {
        // A gradient that every depth can hold (values 0..=3 for 2 bits, and so on).
        for depth in [1_u8, 2, 4, 8, 16] {
            let max = (1_u32 << depth) - 1;
            let value = |x: usize, y: usize| (u32::try_from(x + 3 * y).unwrap()) % (max + 1);
            let plain = encode_test_png(24, 16, depth, 0, 0, value, |_| 0);
            let reference = make(&plain, 8).unwrap();
            assert_eq!((reference.width, reference.height), (8, 5));
            for filter in 1..=4_u8 {
                let filtered = encode_test_png(24, 16, depth, 0, 0, value, |_| filter);
                assert_eq!(
                    make(&filtered, 8).unwrap(),
                    reference,
                    "depth {depth} filter {filter}"
                );
            }
            let mixed =
                encode_test_png(24, 16, depth, 0, 0, value, |y| u8::try_from(y % 5).unwrap());
            assert_eq!(make(&mixed, 8).unwrap(), reference, "depth {depth} mixed");
        }
    }

    #[test]
    fn the_thumbnail_is_the_mean_of_the_boxes_scaled_to_eight_bits() {
        // 4 x 4, 16 bits: the left half black, the right half full scale.
        let png = encode_test_png(4, 4, 16, 0, 0, |x, _| if x < 2 { 0 } else { 65_535 }, |_| 0);
        let thumbnail = make(&png, 2).unwrap();
        assert_eq!(rows_of(&thumbnail), [[0, 255], [0, 255]]);
        // 8 bits: a box of 0 and 100 averages to 50 of 255.
        let png = encode_test_png(2, 1, 8, 0, 0, |x, _| if x == 0 { 0 } else { 100 }, |_| 0);
        assert_eq!(rows_of(&make(&png, 1).unwrap()), [[50]]);
    }

    #[test]
    fn the_significant_bits_set_the_full_scale() {
        // A 10-bit image in a 16-bit PNG with an sBIT chunk: 1023 is white.
        let mut png = encode_test_png(2, 2, 16, 0, 0, |_, _| 1023, |_| 0);
        let table = crc32_table();
        let mut sbit = Vec::new();
        sbit.extend_from_slice(&1_u32.to_be_bytes());
        sbit.extend_from_slice(b"sBIT");
        sbit.push(10);
        sbit.extend_from_slice(&crc32(&table, &[b"sBIT", &[10]]).to_be_bytes());
        // Chunks go before IDAT: after the signature (8) and IHDR (25).
        png.splice(33..33, sbit);
        assert_eq!(rows_of(&make(&png, 2).unwrap()), [[255, 255], [255, 255]]);
        // Without it the same data is nearly black.
        let plain = encode_test_png(2, 2, 16, 0, 0, |_, _| 1023, |_| 0);
        assert_eq!(rows_of(&make(&plain, 2).unwrap())[0][0], 4);
    }

    #[test]
    fn gray_with_alpha_uses_the_gray_channel() {
        let png = encode_test_png(2, 2, 8, 4, 0, |_, _| 200, |_| 0);
        // The alpha bytes of the test encoder are 0; the thumbnail ignores them.
        let thumbnail = make(&png, 2).unwrap();
        assert_eq!(rows_of(&thumbnail)[0][0], 200);
    }

    #[test]
    fn what_is_not_a_readable_grayscale_png_is_refused_with_its_reason() {
        let good = encode_test_png(8, 8, 8, 0, 0, |x, y| u32::try_from(x * y).unwrap(), |_| 0);
        assert!(make(&good, 4).is_ok());
        assert_eq!(make(b"", 4), Err(ThumbnailError::Corrupt));
        assert_eq!(
            make(b"GIF89a not a png at all", 4),
            Err(ThumbnailError::Corrupt)
        );
        // Truncated anywhere: never a panic, never a picture.
        for cut in [9, 20, 33, 45, good.len() - 13, good.len() - 1] {
            assert_eq!(
                make(&good[..cut], 4),
                Err(ThumbnailError::Corrupt),
                "cut {cut}"
            );
        }
        // Damaged compressed data.
        let mut damaged = good.clone();
        let at = damaged.len() - 20;
        damaged[at] ^= 0xFF;
        damaged[at + 1] ^= 0xFF;
        assert!(make(&damaged, 4).is_err());
        // Palette, 16-bit colour and interlaced PNGs are valid but not read.
        for (depth, colour, interlace) in [
            (8_u8, 3_u8, 0_u8),
            (16, 2, 0),
            (16, 6, 0),
            (8, 0, 1),
            (8, 2, 1),
            (8, 6, 1),
        ] {
            let mut png = encode_test_png(8, 8, 8, 0, 0, |_, _| 1, |_| 0);
            png[24] = depth;
            png[25] = colour;
            png[28] = interlace;
            assert_eq!(
                make(&png, 4),
                Err(ThumbnailError::Unsupported),
                "{depth} {colour} {interlace}"
            );
        }
        // A colour type with a depth the specification does not allow is damaged, not unsupported.
        for (depth, colour) in [(4_u8, 2_u8), (2, 6), (8, 5), (16, 1)] {
            let mut png = encode_test_png(8, 8, 8, 0, 0, |_, _| 1, |_| 0);
            png[24] = depth;
            png[25] = colour;
            assert_eq!(
                make(&png, 4),
                Err(ThumbnailError::Corrupt),
                "{depth} {colour}"
            );
        }
        // The header of a gray image changed to RGB has too little data: damaged.
        let mut short = encode_test_png(8, 8, 8, 0, 0, |_, _| 1, |_| 0);
        short[25] = 2;
        assert_eq!(make(&short, 4), Err(ThumbnailError::Corrupt));
        // An absurd header is bounded before anything is allocated.
        let mut huge = good;
        huge[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(make(&huge, 4), Err(ThumbnailError::TooLarge));
        let mut wide = encode_test_png(8, 8, 16, 0, 0, |_, _| 1, |_| 0);
        wide[16..20].copy_from_slice(&60_000_u32.to_be_bytes());
        wide[20..24].copy_from_slice(&60_000_u32.to_be_bytes());
        assert_eq!(make(&wide, 4), Err(ThumbnailError::TooLarge));
        // The same bound holds for colour: four samples a pixel count against the memory limit.
        let mut colour = encode_colour_test_png(8, 8, 4, |_, _| [1, 2, 3, 4], |_| 0);
        colour[16..20].copy_from_slice(&8_000_u32.to_be_bytes());
        colour[20..24].copy_from_slice(&8_000_u32.to_be_bytes());
        assert_eq!(make(&colour, 4), Err(ThumbnailError::TooLarge));
        colour[16..20].copy_from_slice(&u32::MAX.to_be_bytes());
        assert_eq!(make(&colour, 4), Err(ThumbnailError::TooLarge));
    }

    #[test]
    fn an_rgb_thumbnail_is_the_mean_of_each_channel_of_its_boxes() {
        // 4 x 2: the left half is (10, 100, 200), the right half (30, 0, 255).
        let pixel = |x: usize, _| {
            if x < 2 {
                [10, 100, 200, 0]
            } else {
                [30, 0, 255, 0]
            }
        };
        for filter in 0..=4_u8 {
            let png = encode_colour_test_png(4, 2, 3, pixel, |_| filter);
            let thumbnail = make(&png, 2).unwrap();
            assert_eq!((thumbnail.width, thumbnail.height), (2, 1));
            assert_eq!(
                colour_rows_of(&thumbnail, 3),
                [[10, 100, 200, 30, 0, 255]],
                "filter {filter}"
            );
        }
        // A box of two different pixels is their mean, rounded to the nearest.
        let png = encode_colour_test_png(
            2,
            1,
            3,
            |x, _| {
                if x == 0 {
                    [0, 1, 255, 0]
                } else {
                    [1, 2, 254, 0]
                }
            },
            |_| 0,
        );
        assert_eq!(colour_rows_of(&make(&png, 1).unwrap(), 3), [[1, 2, 255]]);
        // Mixed filters per row.
        let mixed = encode_colour_test_png(
            9,
            7,
            3,
            |x, y| {
                [
                    u8::try_from(x * 20).unwrap(),
                    u8::try_from(y * 30).unwrap(),
                    77,
                    0,
                ]
            },
            |y| u8::try_from(y % 5).unwrap(),
        );
        let plain = encode_colour_test_png(
            9,
            7,
            3,
            |x, y| {
                [
                    u8::try_from(x * 20).unwrap(),
                    u8::try_from(y * 30).unwrap(),
                    77,
                    0,
                ]
            },
            |_| 0,
        );
        assert_eq!(make(&mixed, 4).unwrap(), make(&plain, 4).unwrap());
    }

    #[test]
    fn an_rgba_thumbnail_weights_the_colour_by_the_alpha_and_keeps_the_alpha() {
        // Left pixel opaque red, right pixel fully transparent (stored white): one box.
        let png = encode_colour_test_png(
            2,
            1,
            4,
            |x, _| {
                if x == 0 {
                    [200, 10, 20, 255]
                } else {
                    [255, 255, 255, 0]
                }
            },
            |_| 0,
        );
        // The colour is the red, not a mix with the white of the transparent pixel; alpha is half.
        assert_eq!(
            colour_rows_of(&make(&png, 1).unwrap(), 4),
            [[200, 10, 20, 128]]
        );
        // A box that is all transparent is transparent black.
        let clear = encode_colour_test_png(2, 2, 4, |_, _| [255, 255, 255, 0], |_| 0);
        assert_eq!(colour_rows_of(&make(&clear, 1).unwrap(), 4), [[0, 0, 0, 0]]);
        // A fully opaque RGBA image gives the same colours as the RGB one, with alpha 255.
        let pixel = |x: usize, y: usize| {
            [
                u8::try_from(x * 9).unwrap(),
                u8::try_from(y * 11).unwrap(),
                5,
                255,
            ]
        };
        let rgb = colour_rows_of(
            &make(&encode_colour_test_png(12, 10, 3, pixel, |_| 0), 5).unwrap(),
            3,
        );
        let rgba = colour_rows_of(
            &make(&encode_colour_test_png(12, 10, 4, pixel, |_| 0), 5).unwrap(),
            4,
        );
        for (a, b) in rgb.iter().zip(&rgba) {
            for (x, rgb_pixel) in a.chunks(3).enumerate() {
                assert_eq!(&b[x * 4..x * 4 + 3], rgb_pixel);
                assert_eq!(b[x * 4 + 3], 255);
            }
        }
    }

    #[test]
    fn missing_lines_of_a_colour_image_add_nothing_and_a_box_of_them_is_transparent() {
        // Lines 0-1 received (red), lines 2-3 missing and filled with blue.
        let png = encode_colour_test_png(
            2,
            4,
            3,
            |_, y| {
                if y < 2 {
                    [200, 0, 0, 0]
                } else {
                    [0, 0, 200, 0]
                }
            },
            |_| 0,
        );
        let mask = RowMask::new(4, &[(2, 3)]);
        let thumbnail = make_masked(&png, 2, &mask).unwrap();
        // RGBA with the fill nowhere: opaque red on top, transparent below.
        assert_eq!(
            colour_rows_of(&thumbnail, 4),
            [[200, 0, 0, 255], [0, 0, 0, 0]]
        );
        // With no missing line the thumbnail has no alpha channel.
        assert_eq!(colour_rows_of(&make(&png, 2).unwrap(), 3).len(), 2);
    }

    #[test]
    fn a_colour_thumbnail_of_an_image_with_its_own_alpha_keeps_an_alpha_channel() {
        let png = encode_colour_test_png(2, 2, 4, |_, _| [1, 2, 3, 255], |_| 0);
        let thumbnail = make(&png, 1).unwrap();
        assert_eq!(thumbnail.png[25], 6, "colour type RGBA");
        let rgb = make(
            &encode_colour_test_png(2, 2, 3, |_, _| [1, 2, 3, 0], |_| 0),
            1,
        )
        .unwrap();
        assert_eq!(rgb.png[25], 2, "colour type RGB");
    }
}
