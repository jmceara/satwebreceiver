// SPDX-License-Identifier: GPL-3.0-or-later

//! Benchmark and memory bound of CLAHE on a synthetic full disk (5424 x 5424, 29.4 Mpx).
//!
//! Run with `cargo bench -p swr-image-proc --bench clahe`. Plain timing loop (no benchmark
//! framework). The operation works in place: the memory it allocates beyond the image is
//! `Clahe::working_bytes` and does not grow with the number of pixels. Results, and the peak memory of
//! the whole process measured from outside, are recorded in `docs/modules/swr-image-proc.md`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation
)]

use std::time::Instant;

use serde_json::json;
use swr_image_proc::operations::Clahe;
use swr_image_proc::{Image, Operation, Params};

/// A deterministic image with large smooth structures and a little noise.
fn image(side: u32, bits: u8) -> Image {
    let max = (1_u32 << bits) - 1;
    let mut seed = 1_u64;
    let samples = (0..side * side)
        .map(|i| {
            let (x, y) = (i % side, i / side);
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let noise = (seed >> 60) as u32;
            let wave = ((x / 37 + y / 53) % 64) * max / 160;
            u16::try_from((wave + noise).min(max)).unwrap()
        })
        .collect();
    Image::new(side, side, bits, samples).unwrap()
}

fn measure(side: u32, bits: u8, grid: i64) {
    let params = Params::resolve(
        &Clahe.parameters(),
        &json!({"tilesX": grid, "tilesY": grid}),
    )
    .unwrap();
    let source = image(side, bits);
    let image_bytes = source.samples().len() * 2;
    let start = Instant::now();
    let out = Clahe.apply(source, &params).unwrap();
    let seconds = start.elapsed().as_secs_f64();
    println!(
        "{side} x {side}, {bits} bits, {grid} x {grid} tiles: {seconds:.2} s ({:.1} Mpx/s); the image is {} MiB and the operation allocates {} KiB beyond it",
        (f64::from(side) * f64::from(side)) / seconds / 1e6,
        image_bytes / (1024 * 1024),
        Clahe.working_bytes(side, side, bits, &params) / 1024
    );
    std::hint::black_box(out);
}

/// Without arguments: the timing table. With `<side> <bits> <grid>`: one run, for measuring the peak
/// memory of the whole process from outside (`baseline` as a fourth argument only makes the image).
fn main() {
    let args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| a != "--bench")
        .collect();
    if let [side, bits, grid, rest @ ..] = args.as_slice() {
        let (side, bits, grid) = (
            side.parse().unwrap(),
            bits.parse().unwrap(),
            grid.parse().unwrap(),
        );
        if rest.first().is_some_and(|m| m == "baseline") {
            std::hint::black_box(image(side, bits));
        } else {
            measure(side, bits, grid);
        }
        return;
    }
    for (side, bits, grid) in [
        (1_356, 10, 8),
        (2_712, 10, 8),
        (5_424, 10, 8),
        (5_424, 10, 32),
        (5_424, 8, 8),
    ] {
        measure(side, bits, grid);
    }
}
