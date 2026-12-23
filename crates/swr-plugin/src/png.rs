// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless PNG encoding of the grayscale images the protocol plugins deliver (written for the
//! GOES-R HRIT image handler, task 085; moved here by task 302 so the Meteor LRPT plugin uses the
//! same encoder), written from the PNG specification (W3C, PNG Third Edition: chunk layout, IHDR,
//! sBIT, IDAT, IEND, the five filter types and the zlib stream) over the DEFLATE of `miniz_oxide`
//! and the CRC-32 of the PNG chunks ([`crc32`]).
//!
//! Sample values are written exactly as given: an image of 1, 2 or 4 bits per pixel is a PNG of that
//! bit depth, one of 3, 5, 6, 7 or 8 bits an 8-bit PNG, one of 9 to 16 bits a 16-bit PNG; the bit
//! depth transmitted is kept in an `sBIT` chunk when it is not a PNG depth. Values are never scaled.
//!
//! The image is compressed row by row into the output: no filtered copy of the image is made, and
//! the encoding stops as soon as the output passes the limit given, so memory stays at the image
//! plus at most the limit.

use miniz_oxide::deflate::core::{
    CompressorOxide, TDEFLFlush, TDEFLStatus, compress, create_comp_flags_from_zip_params,
};

/// The PNG signature.
pub const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// DEFLATE level (`miniz_oxide`, 0–10): 6 is zlib's default balance of size and time.
pub const LEVEL: i32 = 6;
/// Window of the zlib stream: 2^15 octets, the largest PNG allows.
const WINDOW_BITS: i32 = 15;
/// Room added to the output before each call of the compressor.
const OUTPUT_STEP: usize = 1 << 16;

/// Why an image was not encoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PngError {
    /// Width or height 0, above 2^31 − 1, or a sample buffer of the wrong size.
    Dimensions,
    /// Bits per pixel outside 1–16.
    Depth,
    /// The PNG would exceed the limit given.
    TooLarge,
    /// The compressor reported an error.
    Deflate,
}

impl PngError {
    /// Stable reason text.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Dimensions => "image dimensions not encodable",
            Self::Depth => "bit depth not encodable",
            Self::TooLarge => "encoded image over the unit limit",
            Self::Deflate => "compression failed",
        }
    }
}

/// Reflected polynomial of the CRC-32 of PNG chunks (ISO 3309 / ITU-T V.42, the CRC of ZIP too).
pub const CRC32_POLYNOMIAL: u32 = 0xEDB8_8320;

/// CRC-32 of `data`: initial value and final complement all ones, reflected ([`CRC32_POLYNOMIAL`]).
#[must_use]
pub fn crc32(data: &[u8]) -> u32 {
    const fn table() -> [u32; 256] {
        let mut t = [0u32; 256];
        let mut i: u32 = 0;
        while i < 256 {
            let mut c = i;
            let mut k = 0;
            while k < 8 {
                c = if c & 1 == 1 {
                    CRC32_POLYNOMIAL ^ (c >> 1)
                } else {
                    c >> 1
                };
                k += 1;
            }
            t[i as usize] = c;
            i += 1;
        }
        t
    }
    static TABLE: [u32; 256] = table();
    !data.iter().fold(!0u32, |c, &b| {
        TABLE[usize::from(c.to_le_bytes()[0] ^ b)] ^ (c >> 8)
    })
}

/// The PNG bit depth that holds `bits` bits per pixel without changing a value.
#[must_use]
pub fn png_depth(bits: u8) -> Option<u8> {
    match bits {
        1 | 2 | 4 => Some(bits),
        3 | 5..=8 => Some(8),
        9..=16 => Some(16),
        _ => None,
    }
}

/// Octets of one sample in the buffers the encoder reads: 1 up to 8 bits per pixel, 2 (most
/// significant first) above.
#[must_use]
pub fn sample_octets(bits: u8) -> usize {
    if bits > 8 { 2 } else { 1 }
}

/// Encodes a grayscale image of `width` × `height` samples of `bits` bits each (`samples`: row by
/// row, [`sample_octets`] each, values in the low `bits` bits) as a PNG of at most `max_octets`.
///
/// # Errors
///
/// [`PngError`].
pub fn encode_gray(
    samples: &[u8],
    width: usize,
    height: usize,
    bits: u8,
    max_octets: usize,
) -> Result<Vec<u8>, PngError> {
    let depth = png_depth(bits).ok_or(PngError::Depth)?;
    let per = sample_octets(bits);
    let limit = u32::MAX as usize >> 1;
    if width == 0 || height == 0 || width > limit || height > limit {
        return Err(PngError::Dimensions);
    }
    if width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(per))
        .is_none_or(|n| n != samples.len())
    {
        return Err(PngError::Dimensions);
    }
    let row_octets = (width * usize::from(depth)).div_ceil(8);
    let filter_step = usize::from(depth).div_ceil(8);

    // Sized once for a compression to half the samples (imagery compresses better: the
    // channel 13 full disk of task 200 takes 29 %), so the buffer is not grown and copied while the image is held.
    let mut out = Vec::with_capacity((samples.len() / 2 + OUTPUT_STEP).min(max_octets));
    out.extend_from_slice(&SIGNATURE);
    let mut ihdr = [0u8; 13];
    let size = |n: usize| u32::try_from(n).map_err(|_| PngError::Dimensions);
    ihdr[..4].copy_from_slice(&size(width)?.to_be_bytes());
    ihdr[4..8].copy_from_slice(&size(height)?.to_be_bytes());
    ihdr[8] = depth;
    // Color type 0 (grayscale), compression 0, filter method 0, no interlace.
    chunk(&mut out, *b"IHDR", &ihdr);
    if bits != depth {
        chunk(&mut out, *b"sBIT", &[bits]);
    }
    // IDAT: its length is written once the zlib stream is complete.
    let idat_at = out.len();
    out.extend_from_slice(&[0, 0, 0, 0]);
    out.extend_from_slice(b"IDAT");

    let mut deflate = Deflate {
        compressor: CompressorOxide::new(create_comp_flags_from_zip_params(LEVEL, WINDOW_BITS, 0)),
        out,
        // The IEND chunk (12 octets) and the IDAT CRC (4) must still fit.
        max_octets: max_octets.saturating_sub(16),
    };
    let mut raw = vec![0u8; row_octets];
    let mut previous = vec![0u8; row_octets];
    let mut candidates = vec![0u8; 5 * (row_octets + 1)];
    for y in 0..height {
        let row = &samples[y * width * per..(y + 1) * width * per];
        pack_row(row, bits, depth, &mut raw);
        let best = filter_row(&raw, &previous, filter_step, &mut candidates);
        deflate.feed(best, TDEFLFlush::None)?;
        std::mem::swap(&mut raw, &mut previous);
    }
    deflate.feed(&[], TDEFLFlush::Finish)?;
    let mut out = deflate.out;
    let length = out.len() - idat_at - 8;
    let length32 = u32::try_from(length).map_err(|_| PngError::TooLarge)?;
    out[idat_at..idat_at + 4].copy_from_slice(&length32.to_be_bytes());
    let crc = crc32(&out[idat_at + 4..]);
    out.extend_from_slice(&crc.to_be_bytes());
    chunk(&mut out, *b"IEND", &[]);
    if out.len() > max_octets {
        return Err(PngError::TooLarge);
    }
    // Not shrunk here: a reallocation would copy it while the caller still holds the image; the
    // product is copied into a unit of its exact size once the image is freed.
    Ok(out)
}

/// One chunk: length, type, data, CRC-32 of type and data.
fn chunk(out: &mut Vec<u8>, kind: [u8; 4], data: &[u8]) {
    // Chunks written here are at most 13 octets; IDAT writes its length itself.
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(u32::MAX).to_be_bytes());
    let start = out.len();
    out.extend_from_slice(&kind);
    out.extend_from_slice(data);
    let crc = crc32(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
}

/// One row of samples in PNG layout: depths 1, 2 and 4 packed from the most significant bit, depth
/// 8 one octet, depth 16 two octets (the buffer layout already).
fn pack_row(row: &[u8], bits: u8, depth: u8, raw: &mut [u8]) {
    match depth {
        8 | 16 => raw.copy_from_slice(row),
        _ => {
            raw.fill(0);
            let per_octet = 8 / usize::from(depth);
            let mask = (1u8 << bits) - 1;
            for (x, &v) in row.iter().enumerate() {
                let shift = 8 - usize::from(depth) * (x % per_octet + 1);
                raw[x / per_octet] |= (v & mask) << shift;
            }
        }
    }
}

/// Filters a row with the five PNG filter types and returns the one with the smallest sum of
/// absolute values (filter type octet first), the usual adaptive heuristic.
fn filter_row<'a>(raw: &[u8], previous: &[u8], step: usize, candidates: &'a mut [u8]) -> &'a [u8] {
    let width = raw.len() + 1;
    let mut best = 0;
    let mut best_score = u64::MAX;
    for (filter, out) in (0u8..).zip(candidates.chunks_exact_mut(width)) {
        out[0] = filter;
        let mut score = 0u64;
        for i in 0..raw.len() {
            let left = if i >= step { raw[i - step] } else { 0 };
            let up = previous[i];
            let upper_left = if i >= step { previous[i - step] } else { 0 };
            let predicted = match filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => left.midpoint(up),
                _ => paeth(left, up, upper_left),
            };
            let residual = raw[i].wrapping_sub(predicted);
            out[i + 1] = residual;
            // The residual read as a signed octet, by its magnitude.
            score += u64::from(residual.min(residual.wrapping_neg()));
        }
        if score < best_score {
            best_score = score;
            best = usize::from(filter);
        }
    }
    &candidates[best * width..(best + 1) * width]
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i16::from(a) + i16::from(b) - i16::from(c);
    let pa = (p - i16::from(a)).abs();
    let pb = (p - i16::from(b)).abs();
    let pc = (p - i16::from(c)).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

struct Deflate {
    compressor: CompressorOxide,
    out: Vec<u8>,
    max_octets: usize,
}

impl Deflate {
    /// Compresses `input` into the output, growing it in steps, never past the limit.
    fn feed(&mut self, mut input: &[u8], flush: TDEFLFlush) -> Result<(), PngError> {
        loop {
            let used = self.out.len();
            if used >= self.max_octets {
                return Err(PngError::TooLarge);
            }
            let room = OUTPUT_STEP.min(self.max_octets - used);
            self.out.resize(used + room, 0);
            let (status, consumed, written) =
                compress(&mut self.compressor, input, &mut self.out[used..], flush);
            self.out.truncate(used + written);
            input = &input[consumed..];
            match status {
                TDEFLStatus::Done => return Ok(()),
                TDEFLStatus::Okay => {
                    // More output may be pending when the room was used up.
                    if input.is_empty() && written < room && flush == TDEFLFlush::None {
                        return Ok(());
                    }
                }
                TDEFLStatus::BadParam | TDEFLStatus::PutBufFailed => {
                    return Err(PngError::Deflate);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_crc_is_the_crc_32_of_png_and_zip() {
        // The check value of CRC-32/ISO-HDLC, and the CRC of an IEND chunk (type, no data).
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b"IEND"), 0xAE42_6082);
    }

    #[test]
    fn a_gray_image_is_signed_sized_and_ends_with_iend() {
        let png = encode_gray(&[0, 64, 128, 255], 2, 2, 8, 1 << 16).expect("encoded");
        assert_eq!(png[..8], SIGNATURE);
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(png[16..20], 2u32.to_be_bytes());
        assert_eq!(png[20..24], 2u32.to_be_bytes());
        assert_eq!(png[24], 8);
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert_eq!(
            encode_gray(&[0; 3], 2, 2, 8, 1 << 16),
            Err(PngError::Dimensions)
        );
        assert_eq!(encode_gray(&[0; 4], 2, 2, 8, 20), Err(PngError::TooLarge));
    }
}
