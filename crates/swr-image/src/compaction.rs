// SPDX-License-Identifier: GPL-3.0-or-later

//! Lossless compaction of an image original (task 223, ADR-021 item 3): the stored grayscale PNG
//! of 8 bits or fewer is read into its samples, written again as lossless WebP (`image-webp`, pure
//! Rust), and the new file is **decoded again and compared with the samples, one by one**, before
//! anything is replaced. A single difference refuses the compaction ([`CompactionError::VerifyFailed`]).
//!
//! WebP has no gray mode: the encoder writes the three colour channels equal (its colour transform
//! makes that cost almost nothing). The value stored is the **display value** of the sample (the
//! mapping of [`crate::rendition::display`]): for 8 bits it is the sample itself, for fewer bits the
//! sample spread over 0 to 255, which is one to one, so the sample is recovered exactly from the
//! depth the index keeps. That makes the compacted file show correctly in any viewer and lets the
//! renditions read it without knowing the depth.
//!
//! The **pixel checksum** is SHA-256 of the width, the height and the depth (big-endian 32, 32 and
//! 8 bits) followed by the samples, one octet each, row by row; it is the same for the PNG that was
//! received and for the WebP that replaces it, so it proves the pixels did not change.
//!
//! Only what carries nothing else is compacted: one gray channel, no interlacing, no chunk besides
//! `IHDR`, `IDAT`, `IEND` and an `sBIT` equal to the depth. Anything else is
//! [`CompactionError::Unsupported`] and stays as received.

use std::io::{Cursor, Read};

use image_webp::{ColorType, WebPDecoder, WebPEncoder};
use swr_storage::files::checksum_of_reader;

use crate::rendition::display::to_eight_bits;
use crate::thumbnail::{self, ThumbnailError};

/// Most pixels of an image the compaction reads: the memory it needs is about nine octets for each.
/// A full disk of the GOES ABI (5424 by 5424) is under it.
pub const MAX_PIXELS: u64 = 36 * 1024 * 1024;
/// Octets of a file the compaction decodes at most.
pub const MAX_FILE_BYTES: u64 = 96 * 1024 * 1024;
/// The least a compacted file must save, per cent of the original; below it the file is kept as
/// received and marked as not worth compacting.
pub const MIN_SAVING_PERCENT: u64 = 2;

/// Why an original was not compacted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompactionError {
    /// A valid file this compaction does not take (colour, more than 8 bits, interlaced, extra
    /// chunks, too large): it stays as received.
    Unsupported,
    /// The file is not a PNG this reads, or is damaged.
    Corrupt,
    /// The encoder refused the image.
    Encode,
    /// The new file does not decode to the pixels of the original: it is discarded.
    VerifyFailed,
}

impl CompactionError {
    /// A stable reason, safe to record and to show.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::Unsupported => "unsupported_image",
            Self::Corrupt => "corrupt_original",
            Self::Encode => "encode_failed",
            Self::VerifyFailed => "verify_failed",
        }
    }
}

impl From<CompactionError> for crate::rendition::RenditionError {
    fn from(error: CompactionError) -> Self {
        match error {
            CompactionError::Unsupported => Self::Unsupported,
            CompactionError::Corrupt | CompactionError::VerifyFailed => Self::Corrupt,
            CompactionError::Encode => Self::Encode,
        }
    }
}

impl From<ThumbnailError> for CompactionError {
    fn from(error: ThumbnailError) -> Self {
        match error {
            ThumbnailError::Corrupt => Self::Corrupt,
            ThumbnailError::Unsupported | ThumbnailError::TooLarge => Self::Unsupported,
        }
    }
}

/// The samples of a grayscale image: one octet each, row by row, at most 8 bits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Samples {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Bits of each sample as transmitted (1, 2, 4 or 8).
    pub depth: u8,
    /// `width * height` samples, each below `2^depth`.
    pub samples: Vec<u8>,
}

/// A compacted original.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compacted {
    /// The WebP file, already verified against the samples.
    pub webp: Vec<u8>,
    /// The pixel checksum of the original (and of the WebP, which was verified to match it).
    pub pixel_checksum: String,
    /// Bits of each sample of the original.
    pub depth: u8,
}

/// Whether `bytes` start like a WebP file.
#[must_use]
pub fn is_webp(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// The width and height of a lossless WebP of the simple layout whose first octets are `head`
/// (at least 25): the layout this module writes.
#[must_use]
pub fn webp_dimensions(head: &[u8]) -> Option<(u32, u32)> {
    if head.len() < 25 || !is_webp(head) || &head[12..16] != b"VP8L" || head[20] != 0x2f {
        return None;
    }
    let bits = u32::from_le_bytes([head[21], head[22], head[23], head[24]]);
    Some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
}

/// The display value each sample of `depth` bits is written as; one to one for 1 to 8 bits.
fn forward_table(depth: u8) -> Vec<u8> {
    (0..1_u32 << depth)
        .map(|v| to_eight_bits(v, depth))
        .collect()
}

/// The sample each display value stands for, `None` for a value no sample maps to.
fn inverse_table(depth: u8) -> [Option<u8>; 256] {
    let mut table = [None; 256];
    for sample in 0..1_u32 << depth {
        let shown = usize::from(to_eight_bits(sample, depth));
        table[shown] = u8::try_from(sample).ok();
    }
    table
}

/// The samples of the PNG `file`, which is consumed.
///
/// # Errors
///
/// [`CompactionError::Unsupported`] for anything this does not compact, [`CompactionError::Corrupt`]
/// for a file that is not a readable PNG.
pub fn decode_samples(file: Vec<u8>) -> Result<Samples, CompactionError> {
    let parts = thumbnail::chunks(&file)?;
    let ihdr = parts
        .iter()
        .find(|(kind, _)| kind == b"IHDR")
        .ok_or(CompactionError::Corrupt)?;
    let head = thumbnail::header(ihdr.1)?;
    let bits = thumbnail::significant_bits(&parts, head.depth);
    let only_the_image = parts.iter().all(|(kind, data)| {
        matches!(kind, b"IHDR" | b"IDAT" | b"IEND")
            || (kind == b"sBIT" && data.len() == 1 && data[0] == head.depth)
    });
    if head.channels != 1
        || head.depth > 8
        || bits != head.depth
        || !only_the_image
        || u64::from(head.width) * u64::from(head.height) > MAX_PIXELS
    {
        return Err(CompactionError::Unsupported);
    }
    let mut compressed = Vec::new();
    for (kind, data) in &parts {
        if kind == b"IDAT" {
            compressed.extend_from_slice(data);
        }
    }
    drop(parts);
    drop(file);
    let (width, height) = (head.width as usize, head.height as usize);
    let row_bytes = (width * usize::from(head.depth)).div_ceil(8);
    let raw_len = height
        .checked_mul(row_bytes + 1)
        .filter(|len| *len <= thumbnail::MAX_RAW_BYTES)
        .ok_or(CompactionError::Unsupported)?;
    let mut raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&compressed, raw_len)
        .map_err(|_| CompactionError::Corrupt)?;
    drop(compressed);
    if raw.len() != raw_len {
        return Err(CompactionError::Corrupt);
    }
    let mut samples = Vec::new();
    samples
        .try_reserve_exact(width * height)
        .map_err(|_| CompactionError::Unsupported)?;
    let zeros = vec![0_u8; row_bytes];
    for y in 0..height {
        let (before, rest) = raw.split_at_mut(y * (row_bytes + 1));
        let line = &mut rest[..=row_bytes];
        let (filter, row) = line.split_first_mut().ok_or(CompactionError::Corrupt)?;
        let previous: &[u8] = if y == 0 {
            &zeros
        } else {
            &before[before.len() - row_bytes..]
        };
        thumbnail::unfilter(*filter, row, previous, 1)?;
        samples
            .extend((0..width).map(|x| {
                u8::try_from(thumbnail::sample(row, x, head.depth, 1)).unwrap_or(u8::MAX)
            }));
    }
    Ok(Samples {
        width: head.width,
        height: head.height,
        depth: head.depth,
        samples,
    })
}

/// The pixel checksum of `samples` (see the module documentation).
#[must_use]
pub fn pixel_checksum(width: u32, height: u32, depth: u8, samples: &[u8]) -> String {
    let mut head = Vec::with_capacity(9);
    head.extend_from_slice(&width.to_be_bytes());
    head.extend_from_slice(&height.to_be_bytes());
    head.push(depth);
    // Reading from memory cannot fail.
    checksum_of_reader(&mut Cursor::new(head).chain(Cursor::new(samples))).unwrap_or_default()
}

/// The display values of a lossless WebP made by this module: one octet each, row by row.
///
/// # Errors
///
/// [`CompactionError::Corrupt`] when the file is not a still lossless WebP without alpha, or its
/// three channels are not equal, or it is over the bounds.
pub fn decode_display(webp: &[u8]) -> Result<(u32, u32, Vec<u8>), CompactionError> {
    let mut decoder = WebPDecoder::new(Cursor::new(webp)).map_err(|_| CompactionError::Corrupt)?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS
        || decoder.is_animated()
        || decoder.has_alpha()
        || decoder.is_lossy()
    {
        return Err(CompactionError::Corrupt);
    }
    let size = decoder
        .output_buffer_size()
        .ok_or(CompactionError::Corrupt)?;
    let mut rgb = vec![0_u8; size];
    decoder
        .read_image(&mut rgb)
        .map_err(|_| CompactionError::Corrupt)?;
    drop(decoder);
    // Gray is written as three equal channels; one that differs is a damaged file.
    let pixels = (width as usize) * (height as usize);
    for i in 0..pixels {
        let (r, g, b) = (rgb[3 * i], rgb[3 * i + 1], rgb[3 * i + 2]);
        if r != g || r != b {
            return Err(CompactionError::Corrupt);
        }
        rgb[i] = r;
    }
    rgb.truncate(pixels);
    Ok((width, height, rgb))
}

/// The pixel checksum of the stored file `bytes`, a PNG or a WebP of this module, for an image of
/// `depth` bits: the checksum that proves two files hold the same pixels.
///
/// # Errors
///
/// As [`decode_samples`] and [`decode_display`]; [`CompactionError::VerifyFailed`] for a WebP value
/// no sample of `depth` bits maps to.
pub fn pixel_checksum_of(bytes: Vec<u8>, depth: u8) -> Result<String, CompactionError> {
    if is_webp(&bytes) {
        if !(1..=8).contains(&depth) {
            return Err(CompactionError::Unsupported);
        }
        let (width, height, mut shown) = decode_display(&bytes)?;
        drop(bytes);
        let inverse = inverse_table(depth);
        for value in &mut shown {
            *value = inverse[usize::from(*value)].ok_or(CompactionError::VerifyFailed)?;
        }
        Ok(pixel_checksum(width, height, depth, &shown))
    } else {
        let image = decode_samples(bytes)?;
        Ok(pixel_checksum(
            image.width,
            image.height,
            image.depth,
            &image.samples,
        ))
    }
}

pub(crate) fn encode_gray(
    shown: &[u8],
    width: u32,
    height: u32,
) -> Result<Vec<u8>, CompactionError> {
    let mut out = Vec::new();
    WebPEncoder::new(&mut out)
        .encode(shown, width, height, ColorType::L8)
        .map_err(|_| CompactionError::Encode)?;
    Ok(out)
}

/// An encoder of display values: the octets, the width and the height, the WebP file.
type Encoder<'a> = &'a dyn Fn(&[u8], u32, u32) -> Result<Vec<u8>, CompactionError>;

/// Compacts the PNG `original`: reads its samples, writes them as lossless WebP, decodes the
/// result and compares it with the samples. The original is consumed.
///
/// # Errors
///
/// [`CompactionError`]: the file is not compacted, or the new file did not verify.
pub fn compact(original: Vec<u8>) -> Result<Compacted, CompactionError> {
    compact_with(original, &encode_gray)
}

/// [`compact`] with the encoder given (tests inject a faulty one).
pub(crate) fn compact_with(
    original: Vec<u8>,
    encode: Encoder<'_>,
) -> Result<Compacted, CompactionError> {
    let Samples {
        width,
        height,
        depth,
        mut samples,
    } = decode_samples(original)?;
    let checksum = pixel_checksum(width, height, depth, &samples);
    // The display values, in place: the mapping is one to one and undone below.
    let forward = forward_table(depth);
    for value in &mut samples {
        *value = forward[usize::from(*value)];
    }
    let webp = encode(&samples, width, height)?;
    let (decoded_width, decoded_height, decoded) = decode_display(&webp).map_err(|error| {
        if error == CompactionError::Corrupt {
            CompactionError::VerifyFailed
        } else {
            error
        }
    })?;
    // Every pixel of the new file against the pixel of the original.
    if (decoded_width, decoded_height) != (width, height) || decoded != samples {
        return Err(CompactionError::VerifyFailed);
    }
    Ok(Compacted {
        webp,
        pixel_checksum: checksum,
        depth,
    })
}

/// The 8-bit grayscale PNG of a compacted file, for the readers of originals that read PNG (the
/// thumbnail): the display values, in a PNG made in memory.
///
/// # Errors
///
/// [`CompactionError::Corrupt`] for a file that is not one of this module.
pub fn display_png(webp: &[u8]) -> Result<Vec<u8>, CompactionError> {
    let (width, height, shown) = decode_display(webp)?;
    let row = width as usize;
    let mut scanlines = Vec::with_capacity((row + 1) * height as usize);
    for line in shown.chunks_exact(row) {
        scanlines.push(0);
        scanlines.extend_from_slice(line);
    }
    Ok(thumbnail::encode(width, height, &scanlines))
}

/// The compactor the retention of `swr-storage` runs (`swr_storage::retention::Compactor`).
#[derive(Clone, Copy, Debug, Default)]
pub struct ImageCompactor;

impl swr_storage::retention::Compactor for ImageCompactor {
    fn compact(
        &self,
        original: Vec<u8>,
    ) -> Result<swr_storage::retention::Compacted, swr_storage::retention::CompactRefusal> {
        use swr_storage::retention::{CompactRefusal, Compacted};
        match compact(original) {
            Ok(done) => Ok(Compacted {
                bytes: done.webp,
                pixel_checksum: done.pixel_checksum,
                depth: done.depth,
                format: "webp",
            }),
            Err(CompactionError::VerifyFailed) => Err(CompactRefusal::VerifyFailed),
            Err(error @ (CompactionError::Unsupported | CompactionError::Corrupt)) => {
                Err(CompactRefusal::Unsupported(error.reason()))
            }
            Err(error @ CompactionError::Encode) => Err(CompactRefusal::Failed(error.reason())),
        }
    }

    fn reduce(
        &self,
        original: Vec<u8>,
        params: swr_config::ReduceParams,
    ) -> Result<swr_storage::retention::Reduced, swr_storage::retention::CompactRefusal> {
        crate::reduction::reduce(original, params).map_err(crate::reduction::refusal)
    }

    fn pixel_checksum(
        &self,
        stored: Vec<u8>,
        depth: u8,
    ) -> Result<String, swr_storage::retention::CompactRefusal> {
        use swr_storage::retention::CompactRefusal;
        pixel_checksum_of(stored, depth).map_err(|error| match error {
            CompactionError::VerifyFailed => CompactRefusal::VerifyFailed,
            CompactionError::Unsupported | CompactionError::Corrupt => {
                CompactRefusal::Unsupported(error.reason())
            }
            CompactionError::Encode => CompactRefusal::Failed(error.reason()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail::tests::encode_test_png;

    fn value(x: usize, y: usize, depth: u8) -> u32 {
        let max = (1_u32 << depth) - 1;
        (u32::try_from(x * 7 + y * 13 + (x * y) % 11).unwrap()) % (max + 1)
    }

    fn png(width: u32, height: u32, depth: u8, filter: u8) -> Vec<u8> {
        encode_test_png(
            width,
            height,
            depth,
            0,
            0,
            |x, y| value(x, y, depth),
            |_| filter,
        )
    }

    #[test]
    fn every_depth_round_trips_to_identical_pixels() {
        for depth in [1_u8, 2, 4, 8] {
            for filter in 0..=4_u8 {
                let original = png(37, 23, depth, filter);
                let reference = decode_samples(original.clone()).unwrap();
                assert_eq!(reference.depth, depth);
                let done = compact(original.clone()).unwrap();
                assert!(is_webp(&done.webp));
                // The WebP decodes to the samples of the PNG, one by one.
                let again = pixel_checksum_of(done.webp.clone(), depth).unwrap();
                assert_eq!(again, done.pixel_checksum, "depth {depth} filter {filter}");
                assert_eq!(
                    done.pixel_checksum,
                    pixel_checksum_of(original, depth).unwrap()
                );
                let (w, h, shown) = decode_display(&done.webp).unwrap();
                assert_eq!((w, h), (37, 23));
                for y in 0..23 {
                    for x in 0..37 {
                        assert_eq!(
                            u32::from(shown[y * 37 + x]),
                            u32::from(to_eight_bits(value(x, y, depth), depth)),
                            "depth {depth} at {x},{y}"
                        );
                    }
                }
                assert_eq!(webp_dimensions(&done.webp[..25]), Some((37, 23)));
            }
        }
    }

    #[test]
    fn a_gray_gradient_with_a_flat_sky_gets_smaller() {
        // 256 by 256 with large flat areas, as a cloud-top image: lossless WebP wins.
        let original = encode_test_png(
            256,
            256,
            8,
            0,
            0,
            |x, y| u32::try_from(if x < 128 { 40 } else { (x + y) % 200 }).unwrap(),
            |_| 1,
        );
        let done = compact(original.clone()).unwrap();
        assert!(
            done.webp.len() < original.len(),
            "{} < {}",
            done.webp.len(),
            original.len()
        );
    }

    #[test]
    fn an_image_that_carries_more_than_pixels_or_more_than_eight_bits_is_not_compacted() {
        // 16 bits, colour, interlaced.
        assert_eq!(
            compact(png(8, 8, 16, 0)).unwrap_err(),
            CompactionError::Unsupported
        );
        let mut colour = png(8, 8, 8, 0);
        colour[25] = 2;
        assert_eq!(compact(colour).unwrap_err(), CompactionError::Unsupported);
        let interlaced =
            encode_test_png(8, 8, 8, 0, 1, |x, y| u32::try_from(x + y).unwrap(), |_| 0);
        assert_eq!(
            compact(interlaced).unwrap_err(),
            CompactionError::Unsupported
        );
        // An extra chunk (a text chunk) would be lost.
        let mut extra = png(8, 8, 8, 0);
        let at = extra.len() - 12;
        let text = [
            0, 0, 0, 3, b't', b'E', b'X', b't', b'a', b'=', b'b', 0, 0, 0, 0,
        ];
        extra.splice(at..at, text);
        assert_eq!(compact(extra).unwrap_err(), CompactionError::Unsupported);
        // Damage.
        assert_eq!(compact(Vec::new()).unwrap_err(), CompactionError::Corrupt);
        let good = png(8, 8, 8, 0);
        assert_eq!(
            compact(good[..good.len() - 30].to_vec()).unwrap_err(),
            CompactionError::Corrupt
        );
    }

    #[test]
    fn an_encoder_that_changes_one_pixel_is_caught_by_the_verification() {
        let original = png(40, 30, 8, 0);
        // One pixel off by one: the new file is valid but its pixels differ.
        let flipped = |shown: &[u8], w: u32, h: u32| {
            let mut copy = shown.to_vec();
            copy[17] = copy[17].wrapping_add(1);
            encode_gray(&copy, w, h)
        };
        assert_eq!(
            compact_with(original.clone(), &flipped).unwrap_err(),
            CompactionError::VerifyFailed
        );
        // Octets that are not a WebP at all.
        let garbage = |_: &[u8], _: u32, _: u32| Ok(b"RIFFxxxxWEBPnope".to_vec());
        assert_eq!(
            compact_with(original.clone(), &garbage).unwrap_err(),
            CompactionError::VerifyFailed
        );
        // The right pixels but another size.
        let other_size =
            |shown: &[u8], w: u32, h: u32| encode_gray(&shown[..(w * (h - 1)) as usize], w, h - 1);
        assert_eq!(
            compact_with(original, &other_size).unwrap_err(),
            CompactionError::VerifyFailed
        );
    }

    #[test]
    fn a_stored_file_is_checked_by_its_pixels_whatever_its_format() {
        let original = png(33, 21, 4, 2);
        let done = compact(original.clone()).unwrap();
        assert_eq!(
            pixel_checksum_of(done.webp.clone(), 4).unwrap(),
            pixel_checksum_of(original, 4).unwrap()
        );
        // Another depth reads other samples (or none): never the same checksum.
        assert_ne!(
            pixel_checksum_of(done.webp.clone(), 8).ok(),
            Some(done.pixel_checksum.clone())
        );
        // A damaged file does not give a checksum.
        let mut damaged = done.webp.clone();
        let last = damaged.len() - 5;
        damaged[last] ^= 0x55;
        assert_ne!(
            pixel_checksum_of(damaged, 4).ok(),
            Some(done.pixel_checksum)
        );
    }

    #[test]
    fn the_display_png_of_a_compacted_file_is_the_picture_the_renditions_read() {
        let original = png(19, 11, 8, 3);
        let done = compact(original.clone()).unwrap();
        let shown = display_png(&done.webp).unwrap();
        let back = crate::rendition::decode::decode(shown).unwrap();
        let reference = crate::rendition::decode::decode(original).unwrap();
        assert_eq!(back, reference);
        // The renditions read the WebP directly too.
        assert_eq!(
            crate::rendition::decode::decode(done.webp).unwrap(),
            reference
        );
    }

    /// The dependency itself: what the encoder is given is what the decoder gives back, for gray
    /// (written as three equal channels) and for colour.
    #[test]
    fn the_encoder_and_the_decoder_of_the_dependency_agree_on_gray_and_colour() {
        let (w, h) = (37_u32, 19_u32);
        let gray: Vec<u8> = (0..w * h)
            .map(|i| u8::try_from((i * 11) % 256).unwrap())
            .collect();
        let mut out = Vec::new();
        WebPEncoder::new(&mut out)
            .encode(&gray, w, h, ColorType::L8)
            .unwrap();
        let (dw, dh, back) = decode_display(&out).unwrap();
        assert_eq!((dw, dh), (w, h));
        assert_eq!(back, gray);
        let colour: Vec<u8> = (0..w * h * 3)
            .map(|i| u8::try_from((i * 5 + i / 7) % 256).unwrap())
            .collect();
        let mut out = Vec::new();
        WebPEncoder::new(&mut out)
            .encode(&colour, w, h, ColorType::Rgb8)
            .unwrap();
        let mut decoder = WebPDecoder::new(Cursor::new(&out)).unwrap();
        let mut rgb = vec![0_u8; decoder.output_buffer_size().unwrap()];
        decoder.read_image(&mut rgb).unwrap();
        assert_eq!(rgb, colour);
        // A colour image is not one of this module's: its channels differ.
        assert_eq!(decode_display(&out).unwrap_err(), CompactionError::Corrupt);
    }
}
