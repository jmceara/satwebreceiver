// SPDX-License-Identifier: GPL-3.0-or-later

//! The pixel work of a mark: the distance of the outline, the blur of the shadow and the scaling of
//! the logo. Every function is linear in the pixels of the layer, whatever the radius.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)] // Coordinates and samples of a layer of at most `MAX_LAYER_PIXELS` pixels.

/// Far from every letter; larger than any squared distance of a layer.
const FAR: f32 = 1e12;
/// Least coverage that counts as part of a letter: the rasterizer sums areas in floating point and
/// leaves traces of a few millionths beside a large letter, which must not grow an outline.
pub(super) const LEAST_COVERAGE: f32 = 1.0 / 128.0;

/// The squared distances of one row or column (Felzenszwalb and Huttenlocher, "Distance Transforms
/// of Sampled Functions"): `line` is replaced by the lower envelope of the parabolas rooted at its
/// values. `hull` and `bounds` are scratch of the length of the line, and one more.
fn envelope(line: &mut [f32], source: &mut [f32], hull: &mut [usize], bounds: &mut [f32]) {
    source.copy_from_slice(line);
    let square = |q: usize| (q * q) as f32;
    let mut k = 0;
    hull[0] = 0;
    bounds[0] = f32::NEG_INFINITY;
    bounds[1] = f32::INFINITY;
    for q in 1..source.len() {
        loop {
            let v = hull[k];
            let meet = ((source[q] + square(q)) - (source[v] + square(v))) / (2 * (q - v)) as f32;
            if meet <= bounds[k] && k > 0 {
                k -= 1;
                continue;
            }
            k += usize::from(meet > bounds[k]);
            hull[k] = q;
            bounds[k] = if k == 0 { f32::NEG_INFINITY } else { meet };
            bounds[k + 1] = f32::INFINITY;
            break;
        }
    }
    k = 0;
    for (q, value) in line.iter_mut().enumerate() {
        while bounds[k + 1] < q as f32 {
            k += 1;
        }
        let away = q.abs_diff(hull[k]);
        *value = square(away) + source[hull[k]];
    }
}

/// The coverage of `mask` (0 to 1) grown by `radius` pixels in every direction.
pub(super) fn grow(mask: &[f32], width: usize, height: usize, radius: f32) -> Vec<f32> {
    // A pixel a letter covers partly is that much further away than one it covers whole.
    let mut field: Vec<f32> = mask
        .iter()
        .map(|&a| {
            if a >= LEAST_COVERAGE {
                (1.0 - a) * (1.0 - a)
            } else {
                FAR
            }
        })
        .collect();
    let longer = width.max(height);
    let (mut source, mut line) = (vec![0.0; longer], vec![0.0; longer]);
    let (mut hull, mut bounds) = (vec![0; longer], vec![0.0; longer + 1]);
    for x in 0..width {
        for y in 0..height {
            line[y] = field[y * width + x];
        }
        envelope(
            &mut line[..height],
            &mut source[..height],
            &mut hull,
            &mut bounds,
        );
        for y in 0..height {
            field[y * width + x] = line[y];
        }
    }
    for row in field.chunks_exact_mut(width) {
        envelope(row, &mut source[..width], &mut hull, &mut bounds);
    }
    for (value, &a) in field.iter_mut().zip(mask) {
        // One whole pixel is at distance 0 and reaches half a pixel beyond its centre.
        *value = (radius + 0.5 - value.sqrt()).clamp(0.0, 1.0).max(a);
    }
    field
}

/// Half the side of the box whose three passes blur like a Gaussian of `radius` (twice its standard
/// deviation, as in a style sheet).
fn box_radius(radius: f32) -> usize {
    (((radius * radius + 1.0).sqrt() - 1.0) / 2.0).round() as usize
}

/// Blurs `mask` by `radius` pixels: three passes of a box, exact integer sums.
pub(super) fn blur(mask: &mut [u16], width: usize, height: usize, radius: f32) {
    let r = box_radius(radius);
    if r == 0 {
        return;
    }
    let side = 2 * r as u64 + 1;
    let mut line = vec![0_u16; width.max(height)];
    let mut pass = |mask: &mut [u16], start: usize, step: usize, length: usize| {
        for (i, value) in line[..length].iter_mut().enumerate() {
            *value = mask[start + i * step];
        }
        let mut sum: u64 = line[..length.min(r)].iter().map(|&v| u64::from(v)).sum();
        for i in 0..length {
            if i + r < length {
                sum += u64::from(line[i + r]);
            }
            if i > r {
                sum -= u64::from(line[i - r - 1]);
            }
            mask[start + i * step] = ((sum + side / 2) / side) as u16;
        }
    };
    for _ in 0..3 {
        for y in 0..height {
            pass(mask, y * width, 1, width);
        }
        for x in 0..width {
            pass(mask, x, width, height);
        }
    }
}

/// For each of the `to` output positions: the first input position and the weights of a triangle
/// filter, as wide as one output pixel when the size is reduced.
fn weights(from: usize, to: usize) -> Vec<(usize, Vec<f32>)> {
    let ratio = from as f32 / to as f32;
    let support = ratio.max(1.0);
    (0..to)
        .map(|i| {
            let centre = (i as f32 + 0.5) * ratio;
            let first = (centre - support).floor().max(0.0) as usize;
            let last = ((centre + support).ceil() as usize).clamp(first + 1, from.max(first + 1));
            let mut row: Vec<f32> = (first..last)
                .map(|j| (1.0 - ((j as f32 + 0.5 - centre) / support).abs()).max(0.0))
                .collect();
            let sum: f32 = row.iter().sum();
            for value in &mut row {
                *value /= sum;
            }
            (first, row)
        })
        .collect()
}

/// `pixels` (premultiplied red, green, blue and alpha) of `from` pixels scaled to `to`.
pub(super) fn resize(
    pixels: &[[f32; 4]],
    from: (usize, usize),
    to: (usize, usize),
) -> Vec<[f32; 4]> {
    let columns = weights(from.0, to.0);
    let mut narrow = Vec::with_capacity(to.0 * from.1);
    for row in pixels.chunks_exact(from.0) {
        for (first, weights) in &columns {
            let mut sum = [0.0; 4];
            for (pixel, weight) in row[*first..].iter().zip(weights) {
                for (total, value) in sum.iter_mut().zip(pixel) {
                    *total += value * weight;
                }
            }
            narrow.push(sum);
        }
    }
    let mut out = Vec::with_capacity(to.0 * to.1);
    for (first, weights) in weights(from.1, to.1) {
        for x in 0..to.0 {
            let mut sum = [0.0; 4];
            for (j, weight) in weights.iter().enumerate() {
                for (total, value) in sum.iter_mut().zip(&narrow[(first + j) * to.0 + x]) {
                    *total += value * weight;
                }
            }
            out.push(sum);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn growing_a_dot_makes_a_disc_of_the_radius() {
        let (w, h) = (31, 25);
        let mut mask = vec![0.0; w * h];
        mask[12 * w + 15] = 1.0;
        let grown = grow(&mask, w, h, 6.0);
        for y in 0..h {
            for x in 0..w {
                let d = ((x as f32 - 15.0).powi(2) + (y as f32 - 12.0).powi(2)).sqrt();
                let expected = (6.5 - d).clamp(0.0, 1.0);
                assert!((grown[y * w + x] - expected).abs() < 1e-3, "{x},{y}");
            }
        }
        // Nothing grows out of nothing.
        assert!(grow(&vec![0.0; w * h], w, h, 6.0).iter().all(|&a| a == 0.0));
    }

    #[test]
    fn a_blur_keeps_the_weight_and_spreads_as_far_as_the_padding() {
        let (w, h) = (61, 61);
        let mut mask = vec![0_u16; w * h];
        for y in 28..33 {
            for x in 28..33 {
                mask[y * w + x] = u16::MAX;
            }
        }
        let before: u64 = mask.iter().map(|&v| u64::from(v)).sum();
        blur(&mut mask, w, h, 8.0);
        let after: u64 = mask.iter().map(|&v| u64::from(v)).sum();
        assert!(before.abs_diff(after) < before / 100);
        assert!(mask[30 * w + 30] < u16::MAX / 2);
        // Symmetric (to the rounding of the passes), and nothing further than one and a half times the radius.
        assert!(mask[30 * w + 22].abs_diff(mask[30 * w + 38]) <= 3);
        assert!(mask[22 * w + 30].abs_diff(mask[30 * w + 22]) <= 3);
        assert_eq!(mask[30 * w + 32 + 13], 0);
        let mut still = vec![7_u16; 9];
        blur(&mut still, 3, 3, 0.0);
        assert_eq!(still, [7; 9]);
    }

    #[test]
    fn a_flat_picture_stays_flat_at_any_size() {
        let flat = vec![[0.2, 0.4, 0.6, 0.8]; 12 * 7];
        for to in [(12, 7), (5, 3), (1, 1), (40, 23)] {
            let out = resize(&flat, (12, 7), to);
            assert_eq!(out.len(), to.0 * to.1);
            for pixel in out {
                for (a, b) in pixel.iter().zip([0.2, 0.4, 0.6, 0.8]) {
                    assert!((a - b).abs() < 1e-5);
                }
            }
        }
    }
}
