// SPDX-License-Identifier: GPL-3.0-or-later

//! A separable Gaussian blur that works in strips of rows, so the memory it needs is bounded by the
//! strip and not by the image.
//!
//! - **Kernel.** Weights `exp(-x^2 / (2 sigma^2))` for `x` in `-r..=r`, with `r = ceil(3 sigma)`,
//!   normalised to a sum of 1. The same kernel is applied along rows and then along columns.
//! - **Edges.** The image is extended by repeating its outermost row and column (clamp to edge), so a
//!   constant image stays constant up to its border.
//! - **Strips.** The horizontal pass is done for the `strip + 2r` rows a strip of output rows needs
//!   and the vertical pass reads them, so the result does not depend on the strip height.
//!
//! The blur is calculated in `f32` and is a visual operation, not a calibrated one.

/// The normalised one-dimensional kernel of a Gaussian of standard deviation `sigma` (pixels).
pub(crate) fn kernel(sigma: f32) -> Vec<f32> {
    // The radius is small and positive; the cast cannot truncate.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let radius = (3.0 * sigma).ceil().max(1.0) as i32;
    let mut weights: Vec<f32> = (-radius..=radius)
        .map(|x| {
            #[allow(clippy::cast_precision_loss)]
            let x = x as f32;
            (-(x * x) / (2.0 * sigma * sigma)).exp()
        })
        .collect();
    let sum: f32 = weights.iter().sum();
    for w in &mut weights {
        *w /= sum;
    }
    weights
}

/// Blurs the `channels`-interleaved `samples` of an image `width` by `height` and calls `sink` for
/// every strip of at most `strip_rows` output rows with `(first_row, rows, blurred)`, where
/// `blurred` holds the strip as `f32`, rows of `width * channels` values.
pub(crate) fn blur_strips(
    samples: &[u16],
    width: usize,
    height: usize,
    channels: usize,
    sigma: f32,
    strip_rows: usize,
    mut sink: impl FnMut(usize, usize, &[f32]),
) {
    blur_strips_while(
        samples,
        width,
        height,
        channels,
        sigma,
        strip_rows,
        |a, b, c| {
            sink(a, b, c);
            true
        },
    );
}

/// Like [`blur_strips`], but `sink` returns whether to go on: a `false` stops the blur after that
/// strip (a cancelled operation does not blur the rest of the image).
pub(crate) fn blur_strips_while(
    samples: &[u16],
    width: usize,
    height: usize,
    channels: usize,
    sigma: f32,
    strip_rows: usize,
    mut sink: impl FnMut(usize, usize, &[f32]) -> bool,
) {
    let weights = kernel(sigma);
    let radius = weights.len() / 2;
    let row_len = width * channels;
    let strip_rows = strip_rows.max(1);
    let mut horizontal: Vec<f32> = Vec::new();
    let mut out: Vec<f32> = Vec::new();
    let mut first = 0;
    while first < height {
        let rows = strip_rows.min(height - first);
        // Rows `first - radius ..= first + rows - 1 + radius`, clamped to the image.
        let top = first.saturating_sub(radius);
        let bottom = (first + rows - 1 + radius).min(height - 1);
        let needed = bottom - top + 1;
        horizontal.clear();
        horizontal.resize(needed * row_len, 0.0);
        for (i, row) in (top..=bottom).enumerate() {
            let source = &samples[row * row_len..(row + 1) * row_len];
            let target = &mut horizontal[i * row_len..(i + 1) * row_len];
            for x in 0..width {
                for c in 0..channels {
                    let mut acc = 0.0_f32;
                    for (k, w) in weights.iter().enumerate() {
                        let at = (x + k).saturating_sub(radius).min(width - 1);
                        acc += w * f32::from(source[at * channels + c]);
                    }
                    target[x * channels + c] = acc;
                }
            }
        }
        out.clear();
        out.resize(rows * row_len, 0.0);
        for r in 0..rows {
            let row = first + r;
            let dst = &mut out[r * row_len..(r + 1) * row_len];
            for (k, w) in weights.iter().enumerate() {
                let at = (row + k).saturating_sub(radius).min(height - 1);
                let src = &horizontal[(at - top) * row_len..(at - top + 1) * row_len];
                for (d, s) in dst.iter_mut().zip(src) {
                    *d += w * s;
                }
            }
        }
        if !sink(first, rows, &out) {
            return;
        }
        first += rows;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blur_all(
        samples: &[u16],
        w: usize,
        h: usize,
        c: usize,
        sigma: f32,
        strip: usize,
    ) -> Vec<f32> {
        let mut all = vec![0.0; w * h * c];
        blur_strips(samples, w, h, c, sigma, strip, |first, rows, data| {
            let at = first * w * c;
            all[at..at + rows * w * c].copy_from_slice(data);
        });
        all
    }

    #[test]
    fn the_kernel_is_normalised_symmetric_and_matches_the_reference_weights() {
        let k = kernel(1.0);
        assert_eq!(k.len(), 7);
        assert!((k.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        for i in 0..3 {
            assert!((k[i] - k[6 - i]).abs() < 1e-7);
        }
        // Weights exp(-x^2 / 2) for x = -3..=3 over their sum 2.506 62 (reference values).
        let reference = [
            0.004_432_f32,
            0.053_991,
            0.241_971,
            0.398_942,
            0.241_971,
            0.053_991,
            0.004_432,
        ];
        for (got, want) in k.iter().zip(reference) {
            assert!((got - want).abs() < 2e-3, "{got} vs {want}");
        }
    }

    #[test]
    fn a_constant_image_stays_constant_up_to_the_border() {
        let image = vec![100_u16; 9 * 7];
        let out = blur_all(&image, 9, 7, 1, 2.0, 3);
        assert!(out.iter().all(|v| (v - 100.0).abs() < 1e-3));
    }

    #[test]
    fn an_impulse_becomes_the_kernel_in_both_directions() {
        let (w, h) = (15, 15);
        let mut image = vec![0_u16; w * h];
        image[7 * w + 7] = 1000;
        let k = kernel(1.0);
        let out = blur_all(&image, w, h, 1, 1.0, 4);
        for dy in 0..7 {
            for dx in 0..7 {
                let want = 1000.0 * k[dx] * k[dy];
                let got = out[(4 + dy) * w + 4 + dx];
                assert!((got - want).abs() < 0.01, "({dx},{dy}): {got} vs {want}");
            }
        }
    }

    #[test]
    fn the_strip_height_does_not_change_the_result() {
        let (w, h) = (13, 11);
        let image: Vec<u16> = (0..w * h)
            .map(|i| u16::try_from((i * 37) % 251).unwrap())
            .collect();
        let whole = blur_all(&image, w, h, 1, 1.5, h);
        for strip in [1, 2, 5, 100] {
            assert_eq!(
                blur_all(&image, w, h, 1, 1.5, strip),
                whole,
                "strip {strip}"
            );
        }
    }

    #[test]
    fn the_edge_repeats_the_outermost_pixel() {
        // A step: left half 0, right half 100. The clamped extension keeps the ends at their values
        // and the blur is antisymmetric around the step.
        let (w, h) = (20, 1);
        let image: Vec<u16> = (0..w).map(|x| if x < 10 { 0 } else { 100 }).collect();
        let out = blur_all(&image, w, h, 1, 1.0, 1);
        assert!(out[0].abs() < 1e-3);
        assert!((out[w - 1] - 100.0).abs() < 1e-3);
        assert!((out[9] + out[10] - 100.0).abs() < 1e-3);
    }

    #[test]
    fn channels_are_blurred_independently() {
        let (w, h) = (5, 5);
        let mut image = vec![0_u16; w * h * 3];
        for p in 0..w * h {
            image[p * 3] = 200;
        }
        let out = blur_all(&image, w, h, 3, 1.0, 2);
        for p in 0..w * h {
            assert!((out[p * 3] - 200.0).abs() < 1e-3);
            assert!(out[p * 3 + 1].abs() < 1e-3 && out[p * 3 + 2].abs() < 1e-3);
        }
    }
}
