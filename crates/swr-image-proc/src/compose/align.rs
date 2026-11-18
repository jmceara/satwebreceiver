// SPDX-License-Identifier: GPL-3.0-or-later

//! Alignment of the planes of a composition to a common grid.
//!
//! The grid is the size of the plane with the most pixels (a tie goes to the first of red, green,
//! blue). A plane of another size is enlarged to it by **bilinear interpolation**, in exact integer
//! arithmetic with no floating point, so every platform gives the same octets:
//!
//! - source `w x h`, grid `W x H`; each axis is treated alone, `s` the source size and `g` the grid
//!   size on that axis;
//! - the pixel `x` of the grid has its centre at `(x + 1/2) / g` of the width, which is the source
//!   coordinate `u = (x + 1/2) * s / g - 1/2 = ((2x + 1) * s - g) / (2g)` in pixel indexes (the centre
//!   of the first source pixel is 0);
//! - with `n = (2x + 1) * s - g` and `d = 2g`: when `n <= 0` the pixel takes source pixel 0 (edge
//!   clamp); otherwise `i = n / d` (integer division), `r = n % d`, and when `i >= s - 1` it takes
//!   the last source pixel (edge clamp); otherwise the weights are `(d - r) / d` for source pixel `i`
//!   and `r / d` for `i + 1`;
//! - the value is `sum(v_ij * wx_i * wy_j)` over the four source pixels with the integer numerators
//!   of both axes, divided by `dx * dy` and **rounded to the nearest, half up**:
//!   `(total + dx*dy/2) / (dx*dy)`. The rounding happens once, so no error accumulates;
//! - a source that has the size of the grid is returned unchanged: with `s == g`, `n = 2xg` and `r = 0`,
//!   so equal sizes are the identity, and so are the reduced images of a preview when their sizes are
//!   equal.
//!
//! The same formula serves a source that is one pixel larger than the grid on an axis (the check of
//! [`compatible`] accepts a difference of one pixel in the shape); it then samples, it does not average.

/// Whether a plane `sw x sh` can be put on the grid `gw x gh` without stretching it: after the
/// longer side of the plane is scaled to the grid, its shorter side is within one pixel of the grid's
/// (`|sh * gw - gh * sw| <= sw` when the plane is wider than tall, `<= sh` otherwise). A plane that is
/// larger on one axis and smaller on the other, or whose orientation differs, is refused.
pub(crate) fn compatible(sw: u32, sh: u32, gw: u32, gh: u32) -> bool {
    let (sw, sh, gw, gh) = (i64::from(sw), i64::from(sh), i64::from(gw), i64::from(gh));
    (sh * gw - gh * sw).abs() <= sw.max(sh)
}

/// One axis of the resampling: for every output index the two source indexes and the numerator of
/// the weight of the second (the weight of the first is `den - weight`); `den` is `2 * dst`.
fn axis(src: usize, dst: usize) -> Vec<(usize, usize, u64)> {
    let den = 2 * dst;
    (0..dst)
        .map(|x| {
            let n = (2 * x + 1) * src;
            if n <= dst {
                return (0, 0, 0);
            }
            let n = n - dst;
            let (i, r) = (n / den, n % den);
            if i + 1 >= src {
                (src - 1, src - 1, 0)
            } else {
                (i, i + 1, r as u64)
            }
        })
        .collect()
}

/// Resamples the 8-bit plane `src` (`sw x sh`) to `dw x dh` by the bilinear formula of this module.
/// The sizes are not zero and `src` holds `sw * sh` samples.
pub(crate) fn resample(src: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    if (sw, sh) == (dw, dh) {
        return src.to_vec();
    }
    let (sw, sh, dw, dh) = (sw as usize, sh as usize, dw as usize, dh as usize);
    let (cols, rows) = (axis(sw, dw), axis(sh, dh));
    let (den_x, den_y) = (2 * dw as u64, 2 * dh as u64);
    let den = den_x * den_y;
    let mut out = Vec::with_capacity(dw * dh);
    for &(y0, y1, ry) in &rows {
        let (upper, lower) = (&src[y0 * sw..(y0 + 1) * sw], &src[y1 * sw..(y1 + 1) * sw]);
        for &(x0, x1, rx) in &cols {
            let top = u64::from(upper[x0]) * (den_x - rx) + u64::from(upper[x1]) * rx;
            let bottom = u64::from(lower[x0]) * (den_x - rx) + u64::from(lower[x1]) * rx;
            let total = top * (den_y - ry) + bottom * ry;
            // The value is a weighted mean of octets, so it is at most 255.
            out.push(u8::try_from((total + den / 2) / den).unwrap_or(u8::MAX));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_axis_doubled_is_worked_out_by_hand() {
        // 2 -> 4: u = ((2x + 1) * 2 - 4) / 8 = -2/8, 2/8, 6/8, 10/8 -> clamp, 1/4, 3/4, clamp.
        assert_eq!(axis(2, 4), [(0, 0, 0), (0, 1, 2), (0, 1, 6), (1, 1, 0)]);
        // The weights are over 2 * 4 = 8: 2/8 = 1/4 of the second pixel.
        assert_eq!(resample(&[0, 100], 2, 1, 4, 1), [0, 25, 75, 100]);
        // 1 -> 3: every output pixel is the single source pixel.
        assert_eq!(resample(&[77], 1, 1, 3, 2), [77; 6]);
    }

    #[test]
    fn a_two_by_two_plane_doubled_is_worked_out_by_hand() {
        // Rows 0 100 / 200 40. Horizontally 0 25 75 100 and 200 160 80 40; vertically the rows
        // are mixed 3/4 + 1/4 and 1/4 + 3/4, rounded half up once:
        // 0.75 * 25 + 0.25 * 160 = 58.75 -> 59; 0.75 * 75 + 0.25 * 80 = 76.25 -> 76;
        // 0.25 * 25 + 0.75 * 160 = 126.25 -> 126; 0.25 * 75 + 0.75 * 80 = 78.75 -> 79.
        let out = resample(&[0, 100, 200, 40], 2, 2, 4, 4);
        assert_eq!(
            out,
            [
                0, 25, 75, 100, 50, 59, 76, 85, 150, 126, 79, 55, 200, 160, 80, 40
            ]
        );
    }

    #[test]
    fn odd_sizes_use_pixel_centres_and_clamp_at_the_edges() {
        // 3 -> 5: u = ((2x + 1) * 3 - 5) / 10 = -2/10, 4/10, 10/10, 16/10, 22/10.
        assert_eq!(
            axis(3, 5),
            [(0, 0, 0), (0, 1, 4), (1, 2, 0), (1, 2, 6), (2, 2, 0)]
        );
        // Values 0 100 200: 0, 40, 100, 160, 200.
        assert_eq!(resample(&[0, 100, 200], 3, 1, 5, 1), [0, 40, 100, 160, 200]);
        // 5 -> 3: u = ((2x + 1) * 5 - 3) / 6 = 2/6, 12/6, 22/6 -> weights 1/3, 0 (pixel 2), 2/3 of 3 and 4.
        assert_eq!(axis(5, 3), [(0, 1, 2), (2, 3, 0), (3, 4, 4)]);
        assert_eq!(resample(&[0, 30, 60, 90, 120], 5, 1, 3, 1), [10, 60, 110]);
    }

    #[test]
    fn equal_sizes_are_the_identity() {
        let src: Vec<u8> = (0..35).map(|n| u8::try_from(n * 7).unwrap()).collect();
        assert_eq!(resample(&src, 7, 5, 7, 5), src);
        // Also one axis alone: the weights on it are exactly 1 and 0.
        let wide = resample(&src, 7, 5, 7, 10);
        assert_eq!(wide.len(), 70);
        assert_eq!(&wide[..7], &src[..7]);
        assert_eq!(&wide[63..], &src[28..]);
    }

    #[test]
    fn a_constant_plane_stays_constant_and_the_range_is_kept() {
        assert!(resample(&[255; 9], 3, 3, 11, 7).iter().all(|&v| v == 255));
        assert!(resample(&[0; 9], 3, 3, 11, 7).iter().all(|&v| v == 0));
        let out = resample(&[0, 255, 255, 0], 2, 2, 9, 9);
        assert_eq!(out.len(), 81);
    }

    #[test]
    fn the_shape_rule_accepts_one_pixel_and_refuses_more() {
        assert!(compatible(100, 100, 100, 100));
        assert!(compatible(100, 50, 200, 100));
        assert!(compatible(2712, 2712, 5424, 5424));
        // One pixel of difference in the shorter side at the grid size.
        assert!(compatible(100, 100, 200, 201));
        assert!(compatible(100, 100, 200, 199));
        assert!(compatible(5424, 5423, 5424, 5424));
        // Two pixels, a different orientation, a different shape.
        assert!(!compatible(100, 100, 200, 202));
        assert!(!compatible(100, 50, 50, 100));
        assert!(!compatible(100, 50, 200, 120));
        assert!(!compatible(100, 100, 200, 100));
        // Taller than the grid on one axis and shorter on the other.
        assert!(!compatible(101, 99, 100, 100));
    }
}
