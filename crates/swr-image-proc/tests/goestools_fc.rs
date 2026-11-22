// SPDX-License-Identifier: GPL-3.0-or-later

//! The false colour of task 105 against the real `fc` output of the owner's Goestools for one GOES-19
//! mesoscale scan (M1, 2026-11-13 23:07:25 UTC): three windows of 64 x 64 pixels of channel 02, the
//! matching 16 x 16 windows of channel 13 (the source files differ in size, 2000 and 500 pixels, as in a
//! real scan) and Goestools' false colour. All three files are JPEG, so the comparison is over 8 x 8
//! block means. The scan is **night**: channel 02 is dark (under 1 % of its pixels are above 3), so the
//! test checks the axes of the table, the use of channel 13, the enlargement and the side fill, and
//! does **not** exercise the daylight rows of the table nor the channel 02 curve (recorded in the task).

#![allow(clippy::unwrap_used, clippy::cast_precision_loss)]

use swr_image_proc::Image;
use swr_image_proc::false_colour::{curve, entry, lookup};

const SIDE: usize = 64;
const SMALL: usize = 16;
const WINDOW: usize = SIDE * SIDE + SMALL * SMALL + SIDE * SIDE * 3;

fn block_means(pixels: &[u16]) -> Vec<[i64; 3]> {
    let blocks = SIDE / 8;
    let mut out = Vec::with_capacity(blocks * blocks);
    for by in 0..blocks {
        for bx in 0..blocks {
            let mut sum = [0_i64; 3];
            for y in by * 8..by * 8 + 8 {
                for x in bx * 8..bx * 8 + 8 {
                    for (c, s) in sum.iter_mut().enumerate() {
                        *s += i64::from(pixels[(y * SIDE + x) * 3 + c]);
                    }
                }
            }
            out.push(sum.map(|s| s / 64));
        }
    }
    out
}

fn compare(table_id: &str, with_curve: bool, swapped: bool) -> (f64, i64) {
    let data = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/goestools_fc_crops.bin"
    ))
    .unwrap();
    assert_eq!(data.len(), 3 * WINDOW);
    let table = entry(table_id).unwrap().table().unwrap();
    let (remap, _) = curve("wxstar").unwrap();
    let (mut within, mut total, mut worst) = (0_usize, 0_usize, 0_i64);
    for window in data.chunks(WINDOW) {
        let side = u32::try_from(SIDE).unwrap();
        let small = u32::try_from(SMALL).unwrap();
        let ch02 = Image::new(
            side,
            side,
            8,
            window[..SIDE * SIDE]
                .iter()
                .map(|&v| u16::from(v))
                .collect(),
        )
        .unwrap();
        let ch13 = Image::new(
            small,
            small,
            8,
            window[SIDE * SIDE..SIDE * SIDE + SMALL * SMALL]
                .iter()
                .map(|&v| u16::from(v))
                .collect(),
        )
        .unwrap();
        let fc: Vec<u16> = window[SIDE * SIDE + SMALL * SMALL..]
            .iter()
            .map(|&v| u16::from(v))
            .collect();
        let curve = with_curve.then_some(&remap);
        let ours = if swapped {
            lookup(&ch13, &ch02, curve, &table, &|| false)
        } else {
            lookup(&ch02, &ch13, curve, &table, &|| false)
        }
        .unwrap();
        for (a, b) in block_means(ours.samples()).iter().zip(block_means(&fc)) {
            let d = (0..3).map(|c| (a[c] - b[c]).abs()).max().unwrap();
            worst = worst.max(d);
            within += usize::from(d <= 10);
            total += 1;
        }
    }
    (within as f64 / total as f64, worst)
}

#[test]
fn the_false_colour_matches_the_goestools_fc_output_on_a_real_scan() {
    let (fraction, worst) = compare("wxstar", true, false);
    // Measured: see the execution log of task 105. The same tolerances as the gradient of task 103.
    assert!(fraction >= 0.98, "{fraction} of the blocks within 10");
    assert!(worst <= 24, "worst block difference {worst}");
}

#[test]
fn swapped_axes_do_not_pass_the_same_check() {
    let (fraction, _) = compare("wxstar", true, true);
    assert!(
        fraction < 0.9,
        "{fraction}: the check cannot tell the axes apart"
    );
}
