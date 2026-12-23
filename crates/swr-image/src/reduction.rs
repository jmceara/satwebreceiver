// SPDX-License-Identifier: GPL-3.0-or-later

//! Reduced-fidelity archival of an image original (task 224, ADR-021 item 4): the encoding half of
//! the `reduce` action of the retention. `swr-storage` replaces the file and keeps the record; this
//! module turns the original into the reduced file.
//!
//! The steps are fixed. The original (a PNG, or the WebP of the lossless compaction) is decoded to
//! its samples. For a JPEG the samples go through the display mapping of the renditions
//! ([`crate::rendition::display`]) when the original has more than 8 bits (fewer than 8 bits are
//! spread over the range for the same reason): the result is recorded as `toneMapped`. The image is
//! divided by `scaleDivisor` with the block mean of [`crate::rendition::downscale`] (a side never
//! goes below 1 pixel) and encoded by [`crate::rendition::encode`] (JPEG, grayscale or RGB) or as
//! lossless WebP of the display values (grayscale of 8 bits or fewer only: the container holds 8
//! bits). The pixels are **not** compared with the original: the operation is lossy by design. The
//! result is decoded once, to check that it is readable and has the size computed.

use swr_config::{ReduceEncoding, ReduceParams};
use swr_storage::retention::{CompactRefusal, Reduced};

use crate::compaction::{self, CompactionError};
use crate::rendition::decode::decode_samples_any;
use crate::rendition::display::to_eight_bits;
use crate::rendition::{Image, RenditionError, downscale, encode};

/// Why an original was not reduced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReductionError {
    /// The file is not an image this reads (a stable reason).
    Unsupported(&'static str),
    /// The result did not decode to the expected size.
    Unreadable,
    /// The encoder refused the image.
    Encode,
}

impl From<RenditionError> for ReductionError {
    fn from(error: RenditionError) -> Self {
        match error {
            RenditionError::Corrupt => Self::Unsupported("corrupt_original"),
            RenditionError::Unsupported => Self::Unsupported("unsupported_original"),
            RenditionError::TooLarge => Self::Unsupported("too_large"),
            RenditionError::Encode => Self::Encode,
        }
    }
}

impl From<CompactionError> for ReductionError {
    fn from(error: CompactionError) -> Self {
        match error {
            CompactionError::Unsupported | CompactionError::Corrupt => {
                Self::Unsupported("unsupported_original")
            }
            CompactionError::Encode => Self::Encode,
            CompactionError::VerifyFailed => Self::Unreadable,
        }
    }
}

/// The dimensions after dividing a side of `side` pixels by `divisor` (at least 1).
#[must_use]
pub fn reduced_side(side: u32, divisor: u8) -> u32 {
    (side / u32::from(divisor.max(1))).max(1)
}

/// The original `original` reduced as `params` says.
///
/// # Errors
///
/// [`ReductionError`]: the file is not taken, the encoder failed, or the result is not readable.
pub fn reduce(original: Vec<u8>, params: ReduceParams) -> Result<Reduced, ReductionError> {
    let samples = decode_samples_any(original)?;
    let jpeg = matches!(params.encoding, ReduceEncoding::Jpeg(_));
    // The container of the lossless encoding holds 8-bit grayscale; a JPEG has no alpha.
    if samples.channels == 4 || (!jpeg && (samples.channels != 1 || samples.bits > 8)) {
        return Err(ReductionError::Unsupported("unsupported_original"));
    }
    let tone_mapped = samples.bits != 8 && samples.channels == 1;
    let bits = samples.bits;
    let pixels: Vec<u8> = if samples.channels == 1 {
        samples
            .samples
            .iter()
            .map(|value| to_eight_bits(u32::from(*value), bits))
            .collect()
    } else {
        samples
            .samples
            .iter()
            .map(|value| u8::try_from(*value).unwrap_or(u8::MAX))
            .collect()
    };
    let (width, height) = (samples.width, samples.height);
    let depth = samples.bits;
    let channels = samples.channels;
    drop(samples);
    let image = Image {
        width,
        height,
        channels,
        pixels,
    };
    let image = if params.scale_divisor > 1 {
        downscale::resize(
            &image,
            reduced_side(width, params.scale_divisor),
            reduced_side(height, params.scale_divisor),
        )
    } else {
        image
    };
    let (bytes, format) = match params.encoding {
        ReduceEncoding::Jpeg(quality) => (
            encode::jpeg_channels(&image.pixels, image.width, image.height, channels, quality)?,
            "jpeg",
        ),
        ReduceEncoding::WebpLossless => (
            compaction::encode_gray(&image.pixels, image.width, image.height)?,
            "webp",
        ),
    };
    // Decoded once: readable, and the size that was computed.
    let (out_width, out_height) = if format == "jpeg" {
        let decoded = crate::animation::frames::decode_preview(bytes.clone())
            .map_err(|_| ReductionError::Unreadable)?;
        (decoded.width, decoded.height)
    } else {
        let (w, h, _) =
            compaction::decode_display(&bytes).map_err(|_| ReductionError::Unreadable)?;
        (w, h)
    };
    if (out_width, out_height) != (image.width, image.height) {
        return Err(ReductionError::Unreadable);
    }
    Ok(Reduced {
        bytes,
        format,
        width: image.width,
        height: image.height,
        previous_width: width,
        previous_height: height,
        depth,
        tone_mapped,
    })
}

/// The refusal `swr-storage` understands.
pub(crate) fn refusal(error: ReductionError) -> CompactRefusal {
    match error {
        ReductionError::Unsupported(reason) => CompactRefusal::Unsupported(reason),
        ReductionError::Unreadable => CompactRefusal::VerifyFailed,
        ReductionError::Encode => CompactRefusal::Failed("encode_failed"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::thumbnail::tests::encode_test_png;

    fn png(width: u32, height: u32, depth: u8) -> Vec<u8> {
        let max = (1_u32 << depth) - 1;
        encode_test_png(
            width,
            height,
            depth,
            0,
            0,
            |x, y| u32::try_from((x * 5 + y * 3) % 256).unwrap() % (max + 1),
            |_| 0,
        )
    }

    fn params(scale_divisor: u8, encoding: ReduceEncoding) -> ReduceParams {
        ReduceParams {
            scale_divisor,
            encoding,
        }
    }

    #[test]
    fn every_combination_gives_the_dimensions_the_format_and_a_readable_file() {
        for (divisor, expected) in [(1_u8, (64_u32, 48_u32)), (2, (32, 24)), (4, (16, 12))] {
            for encoding in [
                ReduceEncoding::Jpeg(60),
                ReduceEncoding::Jpeg(85),
                ReduceEncoding::Jpeg(95),
                ReduceEncoding::WebpLossless,
            ] {
                if divisor == 1 && encoding == ReduceEncoding::WebpLossless {
                    continue;
                }
                let done = reduce(png(64, 48, 8), params(divisor, encoding)).unwrap();
                assert_eq!(
                    (done.width, done.height),
                    expected,
                    "{divisor} {encoding:?}"
                );
                assert_eq!((done.previous_width, done.previous_height), (64, 48));
                let jpeg = !matches!(encoding, ReduceEncoding::WebpLossless);
                assert_eq!(done.format, if jpeg { "jpeg" } else { "webp" });
                assert_eq!(
                    done.bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
                    jpeg,
                    "{divisor} {encoding:?}"
                );
                assert_eq!(compaction::is_webp(&done.bytes), !jpeg);
                // Readable by the readers of originals.
                let readable = crate::normalize::readable(done.bytes.clone()).unwrap();
                let shown = crate::rendition::decode::decode(readable).unwrap();
                assert_eq!((shown.width, shown.height), expected);
                assert!(!done.tone_mapped);
            }
        }
    }

    #[test]
    fn a_ten_bit_original_is_display_mapped_for_a_jpeg_and_refused_for_the_lossless_encoding() {
        let done = reduce(png(32, 32, 16), params(2, ReduceEncoding::Jpeg(85))).unwrap();
        assert!(done.tone_mapped);
        assert_eq!(done.depth, 16);
        assert_eq!(
            reduce(png(32, 32, 16), params(2, ReduceEncoding::WebpLossless)),
            Err(ReductionError::Unsupported("unsupported_original"))
        );
    }

    #[test]
    fn a_compacted_original_is_reduced_like_a_png() {
        let compacted = compaction::compact(png(40, 30, 8)).unwrap().webp;
        let done = reduce(compacted, params(2, ReduceEncoding::Jpeg(80))).unwrap();
        assert_eq!((done.width, done.height), (20, 15));
    }

    #[test]
    fn a_lossless_reduction_is_the_block_mean_of_the_display_values() {
        let original = png(8, 8, 8);
        let image = crate::rendition::decode::decode(original.clone()).unwrap();
        let expected = downscale::resize(&image, 4, 4);
        let done = reduce(original, params(2, ReduceEncoding::WebpLossless)).unwrap();
        let (width, height, shown) = compaction::decode_display(&done.bytes).unwrap();
        assert_eq!((width, height), (4, 4));
        assert_eq!(shown, expected.pixels);
    }

    #[test]
    fn a_tiny_image_never_goes_below_one_pixel_and_garbage_is_refused() {
        let done = reduce(png(3, 2, 8), params(4, ReduceEncoding::Jpeg(70))).unwrap();
        assert_eq!((done.width, done.height), (1, 1));
        assert_eq!(reduced_side(0, 4), 1);
        assert_eq!(
            reduce(
                b"not an image".to_vec(),
                params(2, ReduceEncoding::Jpeg(70))
            ),
            Err(ReductionError::Unsupported("corrupt_original"))
        );
    }
}
