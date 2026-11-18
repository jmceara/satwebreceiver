// SPDX-License-Identifier: GPL-3.0-or-later

//! The gradient of the Goestools `ch13_enhanced` output against real data (task 103).
//!
//! `tests/fixtures/goestools_ch13_crops.bin` holds three 128 x 128 windows of a GOES-19 full disk
//! (2026-11-11 23:30 UTC) as `goesproc` wrote them for the project owner's station: the plain
//! `ch13` image (grey counts) and the `ch13_enhanced` image (colours made by the default gradient of
//! channels 13, 14 and 15). Both are JPEG files, so neither is bit-exact: the grey counts carry
//! compression noise and the colours are blurred at the edges of the colour scale (chroma
//! subsampling). The comparison therefore averages 8 x 8 blocks, which cancels that noise but not a
//! wrong table, a wrong calibration or an inverted scale (each of which moves a block by tens of
//! counts). The windows contain no map lines. Tolerance, measured on the three windows and on the
//! whole disk: every block within 24 of the colour of Goestools in every channel, 98 % within 10 (the
//! measured values are 98.4 % to 99.6 % within 10 and 100 % within 16 on the windows).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::Arc;

use serde_json::json;
use swr_image_proc::{Chain, Image, Registry, ValueScale};

const FIXTURE: &[u8] = include_bytes!("fixtures/goestools_ch13_crops.bin");
const BLOCK: usize = 8;

struct Crop {
    side: usize,
    grey: Vec<u8>,
    colour: Vec<u8>,
}

fn crops() -> Vec<Crop> {
    let word = |at: usize| u32::from_le_bytes(FIXTURE[at..at + 4].try_into().unwrap()) as usize;
    let count = word(0);
    let mut at = 4;
    let mut found = Vec::new();
    for _ in 0..count {
        let (width, height) = (word(at), word(at + 4));
        assert_eq!(width, height);
        at += 8;
        let pixels = width * height;
        found.push(Crop {
            side: width,
            grey: FIXTURE[at..at + pixels].to_vec(),
            colour: FIXTURE[at + pixels..at + pixels * 4].to_vec(),
        });
        at += pixels * 4;
    }
    assert_eq!(at, FIXTURE.len());
    found
}

/// The image data function of the channel 13 of the ABI as received in the recording of task 200
/// (count 0 is 340.35 K, count 255 is 89.62 K): the `count:=value` lines of the text.
fn scale() -> Arc<ValueScale> {
    const FUNCTION: &str = include_str!("../../swr-image/tests/data/data-functions/ch13.txt");
    let mut milli = vec![None; 256];
    for line in FUNCTION.lines() {
        if let Some((count, value)) = line.split_once(":=")
            && let (Ok(count), Ok(value)) =
                (count.trim().parse::<usize>(), value.trim().parse::<f64>())
        {
            milli[count] = swr_image_proc::to_milli(value);
        }
    }
    assert!(milli.iter().all(Option::is_some));
    Arc::new(ValueScale::new("K", milli))
}

fn render(crop: &Crop, preset: &str) -> Vec<u16> {
    let samples = crop.grey.iter().map(|&g| u16::from(g)).collect();
    let side = u32::try_from(crop.side).unwrap();
    let image = Image::new(side, side, 8, samples)
        .unwrap()
        .with_scale(Some(scale()));
    let chain = Chain::from_json(
        &json!([{"id": "gradient", "parameters": {"preset": preset}}]),
        &Registry::standard(),
    )
    .unwrap();
    let out = chain.apply(image).unwrap();
    assert_eq!(out.channels(), 3);
    out.into_samples()
}

/// The largest difference, over the three channels, between the mean colours of every block of
/// `ours` and of the Goestools image.
fn block_differences(crop: &Crop, ours: &[u16]) -> Vec<u32> {
    let blocks = crop.side / BLOCK;
    let mut found = Vec::with_capacity(blocks * blocks);
    for by in 0..blocks {
        for bx in 0..blocks {
            let mut mine = [0_u32; 3];
            let mut theirs = [0_u32; 3];
            for y in by * BLOCK..(by + 1) * BLOCK {
                for x in bx * BLOCK..(bx + 1) * BLOCK {
                    for c in 0..3 {
                        mine[c] += u32::from(ours[(y * crop.side + x) * 3 + c]);
                        theirs[c] += u32::from(crop.colour[(y * crop.side + x) * 3 + c]);
                    }
                }
            }
            let area = u32::try_from(BLOCK * BLOCK).unwrap();
            found.push(
                (0..3)
                    .map(|c| (mine[c] / area).abs_diff(theirs[c] / area))
                    .max()
                    .unwrap(),
            );
        }
    }
    found
}

#[test]
fn the_gradient_matches_the_goestools_ch13_enhanced_output() {
    for (n, crop) in crops().iter().enumerate() {
        let ours = render(crop, "goestools-ir");
        let differences = block_differences(crop, &ours);
        let within = |limit: u32| {
            #[allow(clippy::cast_precision_loss)]
            let share = differences.iter().filter(|&&d| d <= limit).count() as f64
                / differences.len() as f64;
            share
        };
        assert!(
            differences.iter().all(|&d| d <= 24),
            "window {n}: the worst block is {} off",
            differences.iter().max().unwrap()
        );
        assert!(
            within(10) >= 0.98,
            "window {n}: {:.4} within 10",
            within(10)
        );
    }
}

#[test]
fn a_different_gradient_or_a_wrong_scale_does_not_pass_the_same_check() {
    // The check can fail: another gradient on the same counts is far from Goestools.
    let crop = &crops()[0];
    let other = render(crop, "satdump-ir");
    let differences = block_differences(crop, &other);
    assert!(differences.iter().any(|&d| d > 24));
    // And so is the right gradient on a scale that runs the wrong way.
    let inverted: Vec<Option<i64>> = (0_i64..256)
        .map(|n| Some(89_620 + (340_350 - 89_620) * n / 255))
        .collect();
    let side = u32::try_from(crop.side).unwrap();
    let image = Image::new(
        side,
        side,
        8,
        crop.grey.iter().map(|&g| u16::from(g)).collect(),
    )
    .unwrap()
    .with_scale(Some(Arc::new(ValueScale::new("K", inverted))));
    let chain = Chain::from_json(
        &json!([{"id": "gradient", "parameters": {"preset": "goestools-ir"}}]),
        &Registry::standard(),
    )
    .unwrap();
    let out = chain.apply(image).unwrap().into_samples();
    assert!(block_differences(crop, &out).iter().any(|&d| d > 24));
}
