// SPDX-License-Identifier: GPL-3.0-or-later

//! Reduction of an 8-bit image (task 219), in integer arithmetic: the factor-2 box filter that
//! makes each level of the tile pyramid from the one above it, and the area average to an
//! arbitrary smaller size that makes the preview. Every output pixel is the rounded mean of the
//! source pixels it covers; nothing is ever enlarged.

use super::Image;

/// Half of `image` on each side (rounded up): each pixel is the mean of the two by two block it
/// covers, or of the one or two pixels that exist at an odd edge.
#[must_use]
pub fn halve(image: &Image) -> Image {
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
    Image {
        width: u32::try_from(out_w).unwrap_or(u32::MAX),
        height: u32::try_from(out_h).unwrap_or(u32::MAX),
        pixels,
    }
}

/// `image` reduced to `out_width` by `out_height` (each at least 1 and at most the image's own):
/// source column `x` falls in output column `x * out_width / width`, rows likewise, and each
/// output pixel is the rounded mean of the pixels that fall in it.
#[must_use]
pub fn resize(image: &Image, out_width: u32, out_height: u32) -> Image {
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
    Image {
        width: u32::try_from(out_w).unwrap_or(u32::MAX),
        height: u32::try_from(out_h).unwrap_or(u32::MAX),
        pixels,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32, pixels: &[u8]) -> Image {
        assert_eq!(pixels.len(), (width * height) as usize);
        Image {
            width,
            height,
            pixels: pixels.to_vec(),
        }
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
        let source = Image {
            width: 5,
            height: 9,
            pixels: vec![128; 45],
        };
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
}
