// SPDX-License-Identifier: GPL-3.0-or-later

//! `USRG GeoFusion` (task 381): the colours of an enhanced infrared image laid over a `GeoColor` one.
//!
//! What is grey in the enhancement (warm cloud, clear sky) is left out, so only the coloured cold cloud
//! tops show, and the picture under them still shows through. The idea and the constants are those of
//! the `USRadioguy` edition of Goestools (Carl Reinemann, over Goestools by Pieter Noordhuis,
//! BSD-2-Clause); the code is the project's own. The masks are one bit per pixel and every step
//! works on them in place or row by row, so a full disk of 29 Mpx takes under 15 MB beyond its planes.

// Pixel arithmetic: sizes are far under 2^24 and every value that becomes an octet is clamped first.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

/// The colourfulness (largest minus smallest component) at which a colour starts to count, and over
/// how many levels it comes to count fully.
const COLOURFUL: (f32, f32) = (28.0, 42.0);
/// A colour that counts for more than this is solid: gaps are closed and holes filled among these.
const SOLID: f32 = 0.5;
/// The image width the two sizes below are for; they scale with the image.
const REFERENCE_WIDTH: f64 = 5_424.0;
/// The diameter of the disc that closes the gaps, in pixels, and the least it gets.
const CLOSING: (f64, usize) = (5.0, 3);
/// A hole of fewer pixels than this is filled, and the least the limit gets.
const HOLE: (f64, usize) = (300.0, 20);
/// The 5 x 5 blur of the edge: the binomial weights, whose square sum is 256.
const BLUR: [u16; 5] = [1, 4, 6, 4, 1];

/// The work was asked to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cancelled;

/// How much a colour of the enhancement counts: 0 for a grey, 1 for a strong colour.
#[must_use]
pub fn colour_weight(colour: [u8; 3]) -> f32 {
    let [r, g, b] = colour;
    let chroma = r.max(g).max(b) - r.min(g).min(b);
    ((f32::from(chroma) - COLOURFUL.0) / COLOURFUL.1).clamp(0.0, 1.0)
}

/// One bit per pixel, rows starting at a whole word.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Bits {
    width: usize,
    height: usize,
    stride: usize,
    words: Vec<u64>,
}

impl Bits {
    fn new(width: usize, height: usize) -> Self {
        let stride = width.div_ceil(64);
        Self {
            width,
            height,
            stride,
            words: vec![0; stride * height],
        }
    }

    fn row(&self, y: usize) -> &[u64] {
        &self.words[y * self.stride..][..self.stride]
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.words[y * self.stride + x / 64] >> (x % 64) & 1 == 1
    }

    fn set(&mut self, x: usize, y: usize) {
        self.words[y * self.stride + x / 64] |= 1 << (x % 64);
    }

    /// Every pixel turned over; the bits past the end of a row stay 0.
    fn invert(&mut self) {
        let last = match self.width % 64 {
            0 => u64::MAX,
            n => (1 << n) - 1,
        };
        for row in self.words.chunks_exact_mut(self.stride) {
            for word in row.iter_mut() {
                *word = !*word;
            }
            if let Some(word) = row.last_mut() {
                *word &= last;
            }
        }
    }

    /// Every pixel within the disc of diameter `size` of a set one, set. What is outside the image does
    /// not count.
    fn dilated(&self, size: usize) -> Self {
        let mut out = Self::new(self.width, self.height);
        let reach = disc(size);
        let radius = size / 2;
        for y in 0..self.height {
            for (n, &half) in reach.iter().enumerate() {
                let Some(from) = (y + n).checked_sub(radius).filter(|&v| v < self.height) else {
                    continue;
                };
                let source = self.row(from);
                if source.iter().all(|&w| w == 0) {
                    continue;
                }
                let target = &mut out.words[y * self.stride..][..self.stride];
                for (x, to) in target.iter_mut().enumerate() {
                    let here = source[x];
                    let before = if x > 0 { source[x - 1] } else { 0 };
                    let after = source.get(x + 1).copied().unwrap_or(0);
                    let mut word = here;
                    for shift in 1..=half {
                        word |= here << shift | before >> (64 - shift);
                        word |= here >> shift | after << (64 - shift);
                    }
                    *to |= word;
                }
            }
        }
        // A shift may have set bits past the end of a row: turning over twice clears them.
        out.invert();
        out.invert();
        out
    }
}

/// The half width of each row of a disc `size` pixels across (an odd number).
fn disc(size: usize) -> Vec<usize> {
    let radius = (size / 2) as f64;
    (0..size)
        .map(|n| {
            let dy = n as f64 - radius;
            (radius * ((radius * radius - dy * dy) / (radius * radius)).sqrt()).round() as usize
        })
        .collect()
}

/// Closes the gaps of `mask` narrower than the disc of diameter `size`.
fn close(mask: &Bits, size: usize) -> Bits {
    let mut out = mask.dilated(size);
    // Eroding is dilating the background.
    out.invert();
    let mut out = out.dilated(size);
    out.invert();
    out
}

/// Sets the holes of `mask` (clear pixels joined by a side or a corner) of fewer than `limit` pixels.
///
/// A clear region is walked only until it is known to be large: from then on its pixels are marked,
/// and a walk that meets a mark is in the same region. So the work holds at most `limit` pixels and
/// one more bit per pixel.
fn fill_holes(mask: &mut Bits, limit: usize) {
    let (width, height) = (mask.width, mask.height);
    let mut large = Bits::new(width, height);
    let mut region: Vec<(usize, usize)> = Vec::with_capacity(limit);
    for y in 0..height {
        let mut x = 0;
        while x < width {
            // A whole word that is full, or clear beside a large region, needs no walk.
            if x % 64 == 0 && x + 64 <= width {
                let n = y * mask.stride + x / 64;
                if mask.words[n] == u64::MAX {
                    x += 64;
                    continue;
                }
                let beside = (x > 0 && large.get(x - 1, y)) || (y > 0 && large.get(x, y - 1));
                if mask.words[n] == 0 && beside {
                    large.words[n] = u64::MAX;
                    x += 64;
                    continue;
                }
            }
            if !mask.get(x, y) && !large.get(x, y) {
                region.clear();
                region.push((x, y));
                // The pixels of this walk are marked at once so that none is taken twice.
                large.set(x, y);
                let (mut next, mut is_large) = (0, limit <= 1);
                'walk: while next < region.len() && !is_large {
                    let (cx, cy) = region[next];
                    next += 1;
                    for ny in cy.saturating_sub(1)..(cy + 2).min(height) {
                        for nx in cx.saturating_sub(1)..(cx + 2).min(width) {
                            if mask.get(nx, ny) {
                                continue;
                            }
                            if large.get(nx, ny) {
                                if region.contains(&(nx, ny)) {
                                    continue;
                                }
                                is_large = true;
                                break 'walk;
                            }
                            large.set(nx, ny);
                            region.push((nx, ny));
                            if region.len() >= limit {
                                is_large = true;
                                break 'walk;
                            }
                        }
                    }
                }
                if !is_large {
                    for &(px, py) in &region {
                        mask.set(px, py);
                    }
                }
            }
            x += 1;
        }
    }
}

/// The mask blurred by 5 x 5 binomial weights at the row `y`, 0 to 256, edges reflected (the pixel
/// before the first one is the second one). `false` when the row is empty.
fn blurred_row(mask: &Bits, y: usize, columns: &mut [u16], out: &mut [u16]) -> bool {
    let reflect = |v: isize, size: usize| -> usize {
        let last = size as isize - 1;
        let v = v.abs();
        (if v > last { 2 * last - v } else { v }).clamp(0, last) as usize
    };
    columns.fill(0);
    let mut any = false;
    for (n, weight) in BLUR.into_iter().enumerate() {
        let from = reflect(y as isize + n as isize - 2, mask.height);
        for (w, &word) in mask.row(from).iter().enumerate() {
            let mut left = word;
            while left != 0 {
                columns[w * 64 + left.trailing_zeros() as usize] += weight;
                left &= left - 1;
                any = true;
            }
        }
    }
    if !any {
        return false;
    }
    for (x, to) in out.iter_mut().enumerate() {
        *to = if x >= 2 && x + 2 < mask.width {
            let c = &columns[x - 2..x + 3];
            c[0] + c[4] + 4 * (c[1] + c[3]) + 6 * c[2]
        } else {
            BLUR.into_iter()
                .enumerate()
                .map(|(n, weight)| {
                    weight * columns[reflect(x as isize + n as isize - 2, mask.width)]
                })
                .sum()
        };
    }
    true
}

/// Lays the enhanced colours of the infrared over `planes` (red, green, blue). `infrared` is the 8-bit
/// infrared source, `colours` the enhanced colour of each of its levels, `width` the pixels in a row
/// and `strength` (0 to 1) how much of the picture under a solid colour is covered.
///
/// # Errors
///
/// [`Cancelled`]; the planes are then not to be used.
pub fn fuse(
    planes: &mut [Vec<u8>; 3],
    infrared: &[u8],
    colours: &[[u8; 3]; 256],
    width: usize,
    strength: f32,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), Cancelled> {
    let height = infrared.len() / width.max(1);
    if width == 0 || height == 0 {
        return Ok(());
    }
    let weights: [f32; 256] = std::array::from_fn(|n| colour_weight(colours[n]));
    let mut solid = Bits::new(width, height);
    for (y, row) in infrared.chunks_exact(width).enumerate() {
        for (x, &level) in row.iter().enumerate() {
            if weights[usize::from(level)] > SOLID {
                solid.set(x, y);
            }
        }
    }
    let stop = || if cancelled() { Err(Cancelled) } else { Ok(()) };
    stop()?;
    let scale = width as f64 / REFERENCE_WIDTH;
    let size = ((CLOSING.0 * scale).round() as usize | 1).max(CLOSING.1);
    let mut solid = close(&solid, size);
    stop()?;
    fill_holes(&mut solid, ((HOLE.0 * scale * scale) as usize).max(HOLE.1));
    stop()?;

    let mut columns = vec![0_u16; solid.stride * 64];
    let mut soft = vec![0_u16; width];
    for (y, row) in infrared.chunks_exact(width).enumerate() {
        if !blurred_row(&solid, y, &mut columns, &mut soft) {
            soft.fill(0);
        }
        for (x, &level) in row.iter().enumerate() {
            let weight = weights[usize::from(level)].max(f32::from(soft[x]) / 256.0) * strength;
            if weight <= 0.0 {
                continue;
            }
            let n = y * width + x;
            for (plane, colour) in planes.iter_mut().zip(colours[usize::from(level)]) {
                let mixed = f32::from(plane[n]) * (1.0 - weight) + f32::from(colour) * weight;
                plane[n] = (mixed + 0.5) as u8;
            }
        }
    }
    stop()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bits(rows: &[&str]) -> Bits {
        let mut out = Bits::new(rows[0].len(), rows.len());
        for (y, row) in rows.iter().enumerate() {
            for (x, c) in row.bytes().enumerate() {
                if c == b'#' {
                    out.set(x, y);
                }
            }
        }
        out
    }

    fn text(mask: &Bits) -> Vec<String> {
        (0..mask.height)
            .map(|y| {
                (0..mask.width)
                    .map(|x| if mask.get(x, y) { '#' } else { '.' })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn a_grey_does_not_count_and_a_colour_counts_from_28_to_70() {
        let at = |chroma: u8| colour_weight([100 + chroma, 100, 100]);
        assert!(at(0) <= 0.0 && at(28) <= 0.0);
        assert!((at(49) - 0.5).abs() < 1e-6);
        assert!(at(70) >= 1.0 && at(150) >= 1.0);
    }

    #[test]
    fn the_disc_of_five_is_a_square_without_its_corners() {
        assert_eq!(disc(5), [0, 2, 2, 2, 0]);
        assert_eq!(disc(3), [0, 1, 0]);
    }

    #[test]
    fn a_dilation_crosses_the_words_and_stays_in_the_image() {
        // 70 columns: bit 63 and 64 are in two words, and the second word is not full.
        let mut mask = Bits::new(70, 3);
        mask.set(63, 1);
        mask.set(69, 1);
        let out = mask.dilated(3);
        let set: Vec<(usize, usize)> = (0..3)
            .flat_map(|y| (0..70).map(move |x| (x, y)))
            .filter(|&(x, y)| out.get(x, y))
            .collect();
        assert_eq!(
            set,
            [
                (63, 0),
                (69, 0),
                (62, 1),
                (63, 1),
                (64, 1),
                (68, 1),
                (69, 1),
                (63, 2),
                (69, 2)
            ]
        );
        assert_eq!(out.words[3] >> 6, 0, "nothing past the end of a row");
    }

    #[test]
    fn a_narrow_gap_is_closed_and_a_wide_one_is_not() {
        let closed = close(&bits(&["###.###...###"; 5]), 3);
        assert_eq!(text(&closed), ["#######...###"; 5]);
        // The edge of the image does not eat what touches it, and nothing grows.
        let alone = bits(&["##...", "##...", ".....", "....."]);
        assert_eq!(close(&alone, 3), alone);
    }

    #[test]
    fn a_small_hole_is_filled_and_a_large_one_or_the_outside_is_not() {
        let rows = [
            "............",
            ".####.#####.",
            ".#..#.#...#.",
            ".#.#..#...#.",
            ".####.#...#.",
            "......#####.",
        ];
        // Holes are joined by their corners too: one of these reaches the outside that way.
        let mut mask = bits(&rows);
        fill_holes(&mut mask, 9);
        assert_eq!(
            text(&mask),
            rows,
            "the left one is joined to the outside at a corner"
        );
        let rows = [
            "#####.#####",
            "#..##.#...#",
            "#.###.#...#",
            "#####.#...#",
            ".....######",
        ];
        let mut mask = bits(&rows);
        fill_holes(&mut mask, 9);
        assert_eq!(
            text(&mask),
            [
                "#####.#####",
                "#####.#...#",
                "#####.#...#",
                "#####.#...#",
                ".....######"
            ]
        );
        let mut mask = bits(&rows);
        fill_holes(&mut mask, 11);
        assert_eq!(text(&mask)[2], "###########");
    }

    #[test]
    fn holes_are_found_the_same_way_in_rows_of_many_words() {
        // A ring 200 columns wide around a hole of 3, in a sea that is clear.
        let mut mask = Bits::new(300, 40);
        for y in 5..35 {
            for x in 50..250 {
                if !(y == 20 && (127..130).contains(&x)) {
                    mask.set(x, y);
                }
            }
        }
        fill_holes(&mut mask, 20);
        assert!((127..130).all(|x| mask.get(x, 20)));
        assert!(!mask.get(0, 0) && !mask.get(299, 39) && !mask.get(49, 20));
        assert_eq!(
            mask.words.iter().map(|w| w.count_ones()).sum::<u32>(),
            30 * 200
        );
    }

    #[test]
    fn the_blur_of_a_point_is_binomial_and_of_a_full_mask_is_full() {
        let mut point = Bits::new(9, 9);
        point.set(4, 4);
        let (mut columns, mut out) = (vec![0; 64], vec![0; 9]);
        assert!(blurred_row(&point, 4, &mut columns, &mut out));
        assert_eq!(out, [0, 0, 6, 24, 36, 24, 6, 0, 0]);
        assert!(!blurred_row(&point, 0, &mut columns, &mut out));
        let mut full = Bits::new(9, 9);
        full.invert();
        for y in 0..9 {
            assert!(blurred_row(&full, y, &mut columns, &mut out));
            assert_eq!(out, [256; 9], "row {y}");
        }
    }

    #[test]
    fn the_fusion_of_a_small_image_has_the_expected_values() {
        // Level 0 is a grey, level 1 a strong red (chroma 200), level 2 a weak colour (chroma 49: 0.5).
        let mut colours = [[90_u8; 3]; 256];
        colours[1] = [210, 10, 10];
        colours[2] = [100, 51, 51];
        let width = 40;
        let mut infrared = vec![0_u8; width * 20];
        infrared[3 * width + 30] = 2;
        for y in 8..20 {
            for x in 0..12 {
                infrared[y * width + x] = 1;
            }
        }
        // A grey line one pixel wide across the storm is closed.
        for x in 0..12 {
            infrared[14 * width + x] = 0;
        }
        let mut planes = [vec![100_u8; 800], vec![100; 800], vec![100; 800]];
        fuse(&mut planes, &infrared, &colours, width, 0.75, &|| false).unwrap();
        let at = |x: usize, y: usize| [0, 1, 2].map(|n: usize| planes[n][y * width + x]);
        assert_eq!(at(30, 15), [100; 3], "far from any colour");
        // 100 * 0.25 + (210, 10, 10) * 0.75.
        assert_eq!(at(4, 17), [183, 33, 33]);
        // 0.5 * 0.75 = 0.375: 62.5 + 37.5 = 100 and 62.5 + 19.125.
        assert_eq!(at(30, 3), [100, 82, 82]);
        // The closed line takes the grey of its own enhanced colour at the full weight.
        assert_eq!(at(4, 14), [93; 3]);
        // One pixel over the edge the blur gives 5 / 16: 100 - 10 * 0.234 = 97.66.
        assert_eq!(at(4, 7), [98; 3]);

        let mut untouched = [vec![100_u8; 800], vec![100; 800], vec![100; 800]];
        fuse(&mut untouched, &infrared, &colours, width, 0.0, &|| false).unwrap();
        assert!(untouched.iter().flatten().all(|&v| v == 100));
        assert_eq!(
            fuse(&mut untouched, &infrared, &colours, width, 0.75, &|| true),
            Err(Cancelled)
        );
    }
}
