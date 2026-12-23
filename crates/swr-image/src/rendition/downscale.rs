// SPDX-License-Identifier: GPL-3.0-or-later

//! Reduction of an 8-bit image (task 219), in integer arithmetic: the factor-2 box filter that
//! makes each level of the tile pyramid from the one above it, and the area average to an
//! arbitrary smaller size that makes the preview. Every output pixel is the rounded mean of the
//! source pixels it covers; nothing is ever enlarged.
//!
//! A colour image (task 251) is reduced the same way, per channel, with the alpha as the weight of
//! the colour of an RGBA image ([`crate::colour`]); the grayscale code is the one of task 219,
//! unchanged.

use super::Image;
use crate::colour::ColourSum;

/// Half of `image` on each side (rounded up): each pixel is the mean of the two by two block it
/// covers, or of the one or two pixels that exist at an odd edge.
#[must_use]
pub fn halve(image: &Image) -> Image {
    if image.is_colour() {
        return halve_colour(image);
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let (out_w, out_h) = (width.div_ceil(2), height.div_ceil(2));
    let mut pixels = Vec::with_capacity(out_w * out_h);
    for oy in 0..out_h {
        let top = &image.pixels[2 * oy * width..(2 * oy + 1) * width];
        let bottom = (2 * oy + 1 < height)
            .then(|| &image.pixels[(2 * oy + 1) * width..(2 * oy + 2) * width]);
        for ox in 0..out_w {
            let x = 2 * ox;
            let pair = x + 1 < width;
            let mut sum = u32::from(top[x]);
            let mut count = 1;
            if pair {
                sum += u32::from(top[x + 1]);
                count += 1;
            }
            if let Some(bottom) = bottom {
                sum += u32::from(bottom[x]);
                count += 1;
                if pair {
                    sum += u32::from(bottom[x + 1]);
                    count += 1;
                }
            }
            pixels.push(u8::try_from((sum + count / 2) / count).unwrap_or(u8::MAX));
        }
    }
    Image::gray(
        u32::try_from(out_w).unwrap_or(u32::MAX),
        u32::try_from(out_h).unwrap_or(u32::MAX),
        pixels,
    )
}

/// [`halve`] for an RGB or RGBA image.
fn halve_colour(image: &Image) -> Image {
    let (width, height) = (image.width as usize, image.height as usize);
    let channels = usize::from(image.channels);
    let (out_w, out_h) = (width.div_ceil(2), height.div_ceil(2));
    let mut pixels = Vec::with_capacity(out_w * out_h * channels);
    for oy in 0..out_h {
        let top = image.row(2 * oy);
        let bottom = (2 * oy + 1 < height).then(|| image.row(2 * oy + 1));
        for ox in 0..out_w {
            let x = 2 * ox;
            let mut sum = ColourSum::default();
            for row in [Some(top), bottom].into_iter().flatten() {
                for column in x..(x + 2).min(width) {
                    sum.add(&row[column * channels..(column + 1) * channels]);
                }
            }
            sum.write(channels == 4, &mut pixels);
        }
    }
    Image {
        width: u32::try_from(out_w).unwrap_or(u32::MAX),
        height: u32::try_from(out_h).unwrap_or(u32::MAX),
        channels: image.channels,
        pixels,
    }
}

/// `image` reduced to `out_width` by `out_height` (each at least 1 and at most the image's own):
/// source column `x` falls in output column `x * out_width / width`, rows likewise, and each
/// output pixel is the rounded mean of the pixels that fall in it.
#[must_use]
pub fn resize(image: &Image, out_width: u32, out_height: u32) -> Image {
    if image.is_colour() {
        return resize_colour(image, out_width, out_height);
    }
    let (width, height) = (image.width as usize, image.height as usize);
    let out_w = (out_width as usize).clamp(1, width.max(1));
    let out_h = (out_height as usize).clamp(1, height.max(1));
    let column_of = |x: usize| x * out_w / width;
    let mut column_count = vec![0_u64; out_w];
    for x in 0..width {
        column_count[column_of(x)] += 1;
    }
    let mut pixels = Vec::with_capacity(out_w * out_h);
    let mut sums = vec![0_u64; out_w];
    let mut rows = 0_u64;
    let mut current = 0_usize;
    let mut flush = |sums: &mut Vec<u64>, rows: u64| {
        for (sum, columns) in sums.iter_mut().zip(&column_count) {
            let count = (rows * columns).max(1);
            pixels.push(u8::try_from((*sum + count / 2) / count).unwrap_or(u8::MAX));
            *sum = 0;
        }
    };
    for y in 0..height {
        let target = y * out_h / height;
        if target != current {
            flush(&mut sums, rows);
            rows = 0;
            current = target;
        }
        rows += 1;
        let row = &image.pixels[y * width..(y + 1) * width];
        for (x, value) in row.iter().enumerate() {
            sums[column_of(x)] += u64::from(*value);
        }
    }
    flush(&mut sums, rows);
    Image::gray(
        u32::try_from(out_w).unwrap_or(u32::MAX),
        u32::try_from(out_h).unwrap_or(u32::MAX),
        pixels,
    )
}

/// [`resize`] for an RGB or RGBA image.
fn resize_colour(image: &Image, out_width: u32, out_height: u32) -> Image {
    let (width, height) = (image.width as usize, image.height as usize);
    let channels = usize::from(image.channels);
    let out_w = (out_width as usize).clamp(1, width.max(1));
    let out_h = (out_height as usize).clamp(1, height.max(1));
    let column_of = |x: usize| x * out_w / width;
    let mut pixels = Vec::with_capacity(out_w * out_h * channels);
    let mut sums = vec![ColourSum::default(); out_w];
    let mut current = 0_usize;
    let flush = |sums: &mut [ColourSum], pixels: &mut Vec<u8>| {
        for sum in sums.iter_mut() {
            sum.write(channels == 4, pixels);
            sum.clear();
        }
    };
    for y in 0..height {
        let target = y * out_h / height;
        if target != current {
            flush(&mut sums, &mut pixels);
            current = target;
        }
        for (x, pixel) in image.row(y).chunks_exact(channels).enumerate() {
            sums[column_of(x)].add(pixel);
        }
    }
    flush(&mut sums, &mut pixels);
    Image {
        width: u32::try_from(out_w).unwrap_or(u32::MAX),
        height: u32::try_from(out_h).unwrap_or(u32::MAX),
        channels: image.channels,
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, pixels: &[u8]) -> Image {
        assert_eq!(pixels.len(), (width * height) as usize);
        Image::gray(width, height, pixels.to_vec())
    }

    #[test]
    fn halving_a_four_by_four_image_averages_each_block() {
        #[rustfmt::skip]
        let source = image(4, 4, &[
            0,   0, 100, 200,
            0,   0, 100, 200,
           10,  20, 255, 255,
           30,  40, 255, 254,
        ]);
        let half = halve(&source);
        // 150 = (100 + 200 + 100 + 200) / 4; 25 = (10 + 20 + 30 + 40) / 4; 255 = round(1019 / 4).
        assert_eq!(half, image(2, 2, &[0, 150, 25, 255]));
    }

    #[test]
    fn halving_an_odd_sized_image_averages_only_the_pixels_that_exist() {
        #[rustfmt::skip]
        let source = image(3, 3, &[
            10, 20, 30,
            30, 40, 50,
            70, 90, 11,
        ]);
        // Block (10 20 30 40) = 25; the right edge (30 50) = 40; the bottom edge (70 90) = 80; the
        // corner is its single pixel.
        assert_eq!(halve(&source), image(2, 2, &[25, 40, 80, 11]));
        assert_eq!(halve(&image(1, 1, &[77])), image(1, 1, &[77]));
        assert_eq!(
            halve(&image(5, 1, &[0, 2, 4, 7, 9])),
            image(3, 1, &[1, 6, 9])
        );
        // Rounding is to the nearest: (0 + 1) / 2 rounds up.
        assert_eq!(halve(&image(2, 1, &[0, 1])), image(1, 1, &[1]));
    }

    #[test]
    fn halving_twice_gives_the_sizes_of_the_pyramid() {
        let source = Image::gray(5, 9, vec![128; 45]);
        let half = halve(&source);
        assert_eq!((half.width, half.height), (3, 5));
        let quarter = halve(&half);
        assert_eq!((quarter.width, quarter.height), (2, 3));
        assert!(quarter.pixels.iter().all(|p| *p == 128));
    }

    #[test]
    fn the_area_average_of_a_gradient_is_the_mean_of_each_box() {
        // A horizontal gradient 0..=15 repeated on four rows, reduced to four columns and two
        // rows: each box holds four columns, whose mean is 1.5, 5.5, 9.5, 13.5 (rounded up).
        let pixels: Vec<u8> = (0..4).flat_map(|_| 0..16_u8).collect();
        let reduced = resize(&image(16, 4, &pixels), 4, 2);
        assert_eq!(reduced, image(4, 2, &[2, 6, 10, 14, 2, 6, 10, 14]));
        // A vertical gradient to one column: the mean of each pair of rows.
        let reduced = resize(&image(1, 6, &[0, 10, 20, 30, 40, 50]), 1, 3);
        assert_eq!(reduced, image(1, 3, &[5, 25, 45]));
    }

    #[test]
    fn a_size_that_does_not_divide_the_image_covers_every_source_pixel_once() {
        // Seven columns into three: the boxes hold 3, 2 and 2 columns.
        let reduced = resize(&image(7, 1, &[30, 30, 30, 60, 60, 90, 90]), 3, 1);
        assert_eq!(reduced, image(3, 1, &[30, 60, 90]));
        // The same size is the same image, and a larger size never enlarges.
        let source = image(2, 2, &[1, 2, 3, 4]);
        assert_eq!(resize(&source, 2, 2), source);
        assert_eq!(resize(&source, 9, 9), source);
    }

    fn colour(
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

    /// One channel of a colour image as a grayscale image.
    fn channel(image: &Image, k: usize) -> Image {
        let step = usize::from(image.channels);
        Image::gray(
            image.width,
            image.height,
            image
                .pixels
                .chunks_exact(step)
                .map(|pixel| pixel[k])
                .collect(),
        )
    }

    #[test]
    fn halving_an_rgb_image_averages_each_channel_like_the_grayscale_code() {
        let pixel = |x: usize, y: usize| {
            [
                u8::try_from((x * 37 + y * 11) % 256).unwrap(),
                u8::try_from((x * 5 + y * 71) % 256).unwrap(),
                u8::try_from((x * y * 3) % 256).unwrap(),
                255,
            ]
        };
        // Even, odd and one-pixel sizes: each channel equals the halving of that channel alone.
        for (w, h) in [(8, 6), (7, 5), (1, 1), (5, 1), (1, 6)] {
            let source = colour(w, h, 3, pixel);
            let half = halve(&source);
            assert_eq!(
                (half.channels, half.pixels.len()),
                (3, half.width as usize * half.height as usize * 3)
            );
            for k in 0..3 {
                assert_eq!(
                    channel(&half, k),
                    halve(&channel(&source, k)),
                    "{w}x{h} channel {k}"
                );
            }
        }
        // The levels of the pyramid keep the sizes of the grayscale ones.
        let half = halve(&colour(5, 9, 3, |_, _| [128, 64, 32, 255]));
        assert_eq!((half.width, half.height), (3, 5));
        assert!(half.pixels.chunks(3).all(|p| p == [128, 64, 32]));
    }

    #[test]
    fn resizing_an_rgb_image_averages_each_channel_like_the_grayscale_code() {
        let pixel = |x: usize, y: usize| {
            [
                u8::try_from((x * 17) % 256).unwrap(),
                u8::try_from((y * 40) % 256).unwrap(),
                u8::try_from((x + y) % 256).unwrap(),
                255,
            ]
        };
        let source = colour(16, 9, 3, pixel);
        for (w, h) in [(4, 3), (5, 2), (16, 9), (1, 1), (40, 40)] {
            let reduced = resize(&source, w, h);
            for k in 0..3 {
                assert_eq!(
                    channel(&reduced, k),
                    resize(&channel(&source, k), w, h),
                    "{w}x{h} channel {k}"
                );
            }
        }
        assert_eq!(
            resize(&source, 16, 9),
            source,
            "the same size is the same image"
        );
    }

    #[test]
    fn rgba_is_averaged_with_the_alpha_as_the_weight_and_is_not_darkened_by_transparency() {
        // Opaque (200, 100, 50) beside a transparent pixel stored black.
        let source = colour(2, 1, 4, |x, _| {
            if x == 0 {
                [200, 100, 50, 255]
            } else {
                [0, 0, 0, 0]
            }
        });
        let half = halve(&source);
        assert_eq!(half.pixels, [200, 100, 50, 128]);
        assert_eq!(resize(&source, 1, 1).pixels, [200, 100, 50, 128]);
        // A fully opaque RGBA image reduces to the colours of the RGB image with alpha 255.
        let rgb = colour(7, 5, 3, |x, y| {
            [
                u8::try_from(x * 30).unwrap(),
                u8::try_from(y * 50).unwrap(),
                9,
                255,
            ]
        });
        let rgba = colour(7, 5, 4, |x, y| {
            [
                u8::try_from(x * 30).unwrap(),
                u8::try_from(y * 50).unwrap(),
                9,
                255,
            ]
        });
        for (a, b) in [
            (halve(&rgb), halve(&rgba)),
            (resize(&rgb, 3, 2), resize(&rgba, 3, 2)),
        ] {
            assert_eq!((a.width, a.height), (b.width, b.height));
            for (rgb_pixel, rgba_pixel) in a.pixels.chunks(3).zip(b.pixels.chunks(4)) {
                assert_eq!(rgb_pixel, &rgba_pixel[..3]);
                assert_eq!(rgba_pixel[3], 255);
            }
        }
        // A box with nothing but transparent pixels is transparent.
        let clear = colour(2, 2, 4, |_, _| [90, 90, 90, 0]);
        assert_eq!(halve(&clear).pixels, [0, 0, 0, 0]);
    }
}
