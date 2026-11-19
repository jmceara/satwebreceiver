// SPDX-License-Identifier: GPL-3.0-or-later

//! The frames of an animation export (task 222): the **previews** of the products (task 219, never
//! the originals, so a frame costs a 2 048 pixel picture and not a full disk), decoded one at a time
//! and reduced to the size of the animation with the downscale of the renditions.
//!
//! The previews are JPEG (grayscale or RGB) or, for a colour image with an alpha channel, PNG. The
//! JPEG decoder is `zune-jpeg` (scalar code only, no `unsafe` of this project), the paired decoder of
//! the `jpeg-encoder` that makes them; the PNG goes through the reader of the renditions.

use zune_jpeg::JpegDecoder;
use zune_jpeg::zune_core::bytestream::ZCursor;
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;

use crate::rendition::downscale;
use crate::rendition::{Image, RenditionError};

/// Most pixels a preview that is decoded may have (the largest preview side is 4 096 pixels).
const MAX_PIXELS: usize = 4_096 * 4_096;

/// Why a preview could not be turned into a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// The preview is damaged or is not a picture this reads.
    Corrupt,
    /// The preview is too large to decode.
    TooLarge,
}

/// Decodes a preview: the JPEG or PNG `bytes` into an 8-bit image (1, 3 or 4 channels).
///
/// # Errors
///
/// [`FrameError`].
pub fn decode_preview(bytes: Vec<u8>) -> Result<Image, FrameError> {
    if bytes.starts_with(b"\x89PNG") {
        return crate::rendition::decode::decode(bytes).map_err(|error| match error {
            RenditionError::TooLarge => FrameError::TooLarge,
            _ => FrameError::Corrupt,
        });
    }
    let mut decoder = JpegDecoder::new(ZCursor::new(bytes));
    decoder.decode_headers().map_err(|_| FrameError::Corrupt)?;
    let info = decoder.info().ok_or(FrameError::Corrupt)?;
    let (width, height) = (usize::from(info.width), usize::from(info.height));
    if width == 0 || height == 0 {
        return Err(FrameError::Corrupt);
    }
    if width * height > MAX_PIXELS {
        return Err(FrameError::TooLarge);
    }
    let channels = match info.components {
        1 => 1,
        3 => 3,
        _ => return Err(FrameError::Corrupt),
    };
    // The decoder gives colour by default; a single-component picture is asked for as luma.
    let colourspace = if channels == 1 {
        ColorSpace::Luma
    } else {
        ColorSpace::RGB
    };
    decoder.set_options(DecoderOptions::default().jpeg_set_out_colorspace(colourspace));
    let pixels = decoder.decode().map_err(|_| FrameError::Corrupt)?;
    if pixels.len() != width * height * channels {
        return Err(FrameError::Corrupt);
    }
    Ok(Image {
        width: u32::from(info.width),
        height: u32::from(info.height),
        channels: u8::try_from(channels).unwrap_or(1),
        pixels,
    })
}

/// `image` reduced to `size` (`width`, `height`) with the downscale of the renditions; an image
/// that already has that size is returned as it is.
#[must_use]
pub fn fit(image: Image, size: (u32, u32)) -> Image {
    if (image.width, image.height) == size {
        return image;
    }
    downscale::resize(&image, size.0, size.1)
}

/// The samples of a frame as the animation wants them: one octet per pixel for a grayscale frame,
/// three (red, green, blue) for a colour one, the alpha channel dropped.
#[must_use]
pub fn samples(image: &Image) -> Vec<u8> {
    match image.channels {
        4 => image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
            .collect(),
        _ => image.pixels.clone(),
    }
}

/// Whether the frame is a colour picture.
#[must_use]
pub fn is_colour(image: &Image) -> bool {
    image.channels >= 3
}

#[cfg(test)]
mod tests {
    use jpeg_encoder::{ColorType, Encoder};

    use super::*;

    fn jpeg(width: u16, height: u16, colour: bool) -> (Vec<u8>, Vec<u8>) {
        let channels = if colour { 3 } else { 1 };
        let pixels: Vec<u8> = (0..usize::from(width) * usize::from(height) * channels)
            .map(|i| u8::try_from((i / channels) % 200 + 20).unwrap())
            .collect();
        let mut out = Vec::new();
        Encoder::new(&mut out, 95)
            .encode(
                &pixels,
                width,
                height,
                if colour {
                    ColorType::Rgb
                } else {
                    ColorType::Luma
                },
            )
            .unwrap();
        (out, pixels)
    }

    #[test]
    fn a_grayscale_preview_decodes_to_one_channel_close_to_what_was_encoded() {
        let (bytes, pixels) = jpeg(32, 16, false);
        let image = decode_preview(bytes).unwrap();
        assert_eq!((image.width, image.height, image.channels), (32, 16, 1));
        let worst = image
            .pixels
            .iter()
            .zip(&pixels)
            .map(|(a, b)| a.abs_diff(*b))
            .max()
            .unwrap();
        assert!(worst <= 12, "worst difference {worst}");
    }

    #[test]
    fn a_colour_preview_decodes_to_rgb() {
        let (bytes, _) = jpeg(16, 16, true);
        let image = decode_preview(bytes).unwrap();
        assert_eq!((image.width, image.height, image.channels), (16, 16, 3));
        assert_eq!(image.pixels.len(), 16 * 16 * 3);
        assert!(is_colour(&image));
        assert_eq!(samples(&image).len(), 16 * 16 * 3);
    }

    #[test]
    fn a_damaged_preview_is_corrupt_not_a_wrong_picture() {
        assert_eq!(decode_preview(vec![1, 2, 3, 4]), Err(FrameError::Corrupt));
        let (mut bytes, _) = jpeg(16, 16, false);
        bytes.truncate(40);
        assert!(decode_preview(bytes).is_err());
    }

    #[test]
    fn an_alpha_channel_is_dropped_and_a_frame_is_fitted_to_the_animation_size() {
        let image = Image {
            width: 2,
            height: 1,
            channels: 4,
            pixels: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        assert_eq!(samples(&image), [1, 2, 3, 4, 5, 6]);
        let gray = Image::gray(4, 4, vec![100; 16]);
        assert_eq!(fit(gray.clone(), (4, 4)), gray);
        let small = fit(gray, (2, 2));
        assert_eq!((small.width, small.height), (2, 2));
        assert_eq!(small.pixels, [100; 4]);
    }
}
