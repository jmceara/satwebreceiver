// SPDX-License-Identifier: GPL-3.0-or-later

//! The partial display rendition of an image some of whose lines were never received (task 094):
//! every output pixel is the rounded mean of the **received** pixels it covers, and an output line
//! that covers no received line has no data and is transparent. The fill the producer put in the
//! missing lines never reaches a pixel of the rendition; nothing is interpolated.
//!
//! A colour image (task 251) is handled the same way: its output is RGBA (a filter octet `0`, then
//! red, green, blue and alpha per pixel), each colour channel is the mean of the received pixels
//! weighted by their own alpha ([`crate::colour`]), so neither a missing line nor a transparent pixel
//! leaves a dark fringe, and the alpha is the mean of the received pixels' alphas.

use super::{Image, RenditionError};
use crate::colour::ColourSum;
use crate::coverage::RowMask;

/// The grayscale-with-alpha scanlines (a filter octet `0`, then a gray and an alpha octet per
/// pixel) of `image`, or the RGBA scanlines of a colour image, reduced to `out_width` by `out_height` (each at least 1 and at most the
/// image's own), without the lines `mask` marks as missing.
///
/// # Errors
///
/// [`RenditionError::Encode`] when the mask does not cover the lines of the image.
pub fn scanlines(
    image: &Image,
    mask: &RowMask,
    out_width: u32,
    out_height: u32,
) -> Result<Vec<u8>, RenditionError> {
    let (width, height) = (image.width as usize, image.height as usize);
    if width == 0
        || height == 0
        || mask.len() != height
        || image.pixels.len() != width * height * usize::from(image.channels)
    {
        return Err(RenditionError::Encode);
    }
    let out_w = (out_width as usize).clamp(1, width);
    let out_h = (out_height as usize).clamp(1, height);
    if image.is_colour() {
        return Ok(colour_scanlines(image, mask, (out_w, out_h)));
    }
    let column_of = |x: usize| x * out_w / width;
    let mut column_count = vec![0_u64; out_w];
    for x in 0..width {
        column_count[column_of(x)] += 1;
    }
    let mut output = Vec::with_capacity(out_h * (2 * out_w + 1));
    let mut sums = vec![0_u64; out_w];
    let mut received = 0_u64;
    let mut current = 0_usize;
    let flush = |sums: &mut Vec<u64>, received: u64, output: &mut Vec<u8>| {
        output.push(0);
        for (sum, columns) in sums.iter_mut().zip(&column_count) {
            if received == 0 {
                output.extend_from_slice(&[0, 0]);
            } else {
                let count = received * columns;
                output.push(u8::try_from((*sum + count / 2) / count).unwrap_or(u8::MAX));
                output.push(u8::MAX);
            }
            *sum = 0;
        }
    };
    for y in 0..height {
        let target = y * out_h / height;
        if target != current {
            flush(&mut sums, received, &mut output);
            received = 0;
            current = target;
        }
        if mask.is_missing(y) {
            continue;
        }
        received += 1;
        let row = &image.pixels[y * width..(y + 1) * width];
        for (x, value) in row.iter().enumerate() {
            sums[column_of(x)] += u64::from(*value);
        }
    }
    flush(&mut sums, received, &mut output);
    Ok(output)
}

/// The RGBA scanlines of the colour `image` reduced to `out_w` by `out_h` (already within the
/// image), without the lines `mask` marks as missing.
fn colour_scanlines(image: &Image, mask: &RowMask, (out_w, out_h): (usize, usize)) -> Vec<u8> {
    let (width, height) = (image.width as usize, image.height as usize);
    let channels = usize::from(image.channels);
    let column_of = |x: usize| x * out_w / width;
    let mut output = Vec::with_capacity(out_h * (4 * out_w + 1));
    let mut sums = vec![ColourSum::default(); out_w];
    let mut current = 0_usize;
    let flush = |sums: &mut [ColourSum], output: &mut Vec<u8>| {
        output.push(0);
        for sum in sums.iter_mut() {
            // A box with no received pixel is transparent.
            sum.write(true, output);
            sum.clear();
        }
    };
    for y in 0..height {
        let target = y * out_h / height;
        if target != current {
            flush(&mut sums, &mut output);
            current = target;
        }
        if mask.is_missing(y) {
            continue;
        }
        for (x, pixel) in image.row(y).chunks_exact(channels).enumerate() {
            sums[column_of(x)].add(pixel);
        }
    }
    flush(&mut sums, &mut output);
    output
}

/// The PNG (8-bit grayscale with alpha, or RGBA for a colour image) of the received data of
/// `image`, reduced to `out_width` by `out_height`.
///
/// # Errors
///
/// [`RenditionError::Encode`] when the mask does not fit the image.
pub fn png(
    image: &Image,
    mask: &RowMask,
    out_width: u32,
    out_height: u32,
) -> Result<Vec<u8>, RenditionError> {
    let lines = scanlines(image, mask, out_width, out_height)?;
    let width = out_width.clamp(1, image.width);
    let height = out_height.clamp(1, image.height);
    Ok(crate::thumbnail::encode_png(
        width,
        height,
        &lines,
        if image.is_colour() { 6 } else { 4 },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, value: impl Fn(usize, usize) -> u8) -> Image {
        let mut pixels = Vec::new();
        for y in 0..height as usize {
            for x in 0..width as usize {
                pixels.push(value(x, y));
            }
        }
        Image::gray(width, height, pixels)
    }

    #[test]
    fn missing_lines_are_transparent_and_received_ones_are_unchanged_at_full_size() {
        let source = image(3, 4, |x, y| u8::try_from(10 * y + x + 1).unwrap());
        let mask = RowMask::new(4, &[(1, 2)]);
        let lines = scanlines(&source, &mask, 3, 4).unwrap();
        let row = |n: usize| &lines[n * 7..(n + 1) * 7];
        assert_eq!(row(0), &[0, 1, 255, 2, 255, 3, 255]);
        assert_eq!(row(1), &[0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(row(2), &[0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(row(3), &[0, 31, 255, 32, 255, 33, 255]);
    }

    #[test]
    fn a_reduction_averages_only_received_lines_and_never_the_fill() {
        // Lines 0-1 received (100), lines 2-3 missing and filled with 0: the box of lines 0..2 is
        // 100 and the box of lines 2..4 has no data.
        let source = image(2, 4, |_, y| if y < 2 { 100 } else { 0 });
        let lines = scanlines(&source, &RowMask::new(4, &[(2, 3)]), 2, 2).unwrap();
        assert_eq!(lines, [0, 100, 255, 100, 255, 0, 0, 0, 0, 0]);
        // A box with a missing line is the mean of its received lines only: (100 + 0 + 0) / 3.
        let lines = scanlines(&source, &RowMask::new(4, &[(1, 1)]), 2, 1).unwrap();
        assert_eq!(&lines[1..3], &[33, 255]);
    }

    #[test]
    fn the_png_has_an_alpha_channel_and_a_mismatched_mask_is_refused() {
        let source = image(2, 2, |_, _| 7);
        let png = png(&source, &RowMask::new(2, &[(0, 0)]), 2, 2).unwrap();
        assert_eq!(png[25], 4, "colour type grayscale with alpha");
        assert_eq!(
            scanlines(&source, &RowMask::new(3, &[]), 2, 2),
            Err(RenditionError::Encode)
        );
    }

    fn colour_image(
        width: u32,
        height: u32,
        channels: u8,
        pixel: impl Fn(usize, usize) -> [u8; 4],
    ) -> Image {
        let mut pixels = Vec::new();
        for y in 0..height as usize {
            for x in 0..width as usize {
                pixels.extend_from_slice(&pixel(x, y)[..usize::from(channels)]);
            }
        }
        Image {
            width,
            height,
            channels,
            pixels,
        }
    }

    #[test]
    fn a_colour_image_has_transparent_missing_lines_and_unchanged_received_ones() {
        let source = colour_image(2, 3, 3, |x, y| {
            [u8::try_from(10 * y + x + 1).unwrap(), 50, 200, 0]
        });
        let mask = RowMask::new(3, &[(1, 1)]);
        let lines = scanlines(&source, &mask, 2, 3).unwrap();
        let row = |n: usize| &lines[n * 9..(n + 1) * 9];
        assert_eq!(row(0), &[0, 1, 50, 200, 255, 2, 50, 200, 255]);
        assert_eq!(row(1), &[0; 9]);
        assert_eq!(row(2), &[0, 21, 50, 200, 255, 22, 50, 200, 255]);
        // The PNG is RGBA.
        let png = png(&source, &mask, 2, 3).unwrap();
        assert_eq!(png[25], 6, "colour type RGBA");
        assert_eq!(&png[16..24], &[0, 0, 0, 2, 0, 0, 0, 3]);
    }

    #[test]
    fn a_colour_reduction_never_averages_the_fill_nor_a_transparent_pixel() {
        // Lines 0-1 received (red, one pixel of them transparent), lines 2-3 missing and blue.
        let source = colour_image(2, 4, 4, |x, y| {
            if y >= 2 {
                [0, 0, 255, 255]
            } else if x == 1 {
                [0, 0, 0, 0]
            } else {
                [200, 0, 0, 255]
            }
        });
        let lines = scanlines(&source, &RowMask::new(4, &[(2, 3)]), 1, 2).unwrap();
        // The top box: red weighted by the alpha, the alpha is the mean of the received pixels (half
        // of them transparent). The bottom box has no received line: transparent.
        assert_eq!(lines, [0, 200, 0, 0, 128, 0, 0, 0, 0, 0]);
        // A mask that does not fit the image is refused.
        assert_eq!(
            scanlines(&source, &RowMask::new(3, &[]), 1, 2),
            Err(RenditionError::Encode)
        );
    }
}
