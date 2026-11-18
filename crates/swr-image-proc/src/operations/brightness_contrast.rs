// SPDX-License-Identifier: GPL-3.0-or-later

//! Brightness and contrast, two operations that map every sample on its own through a table built
//! for the bit depth of the image (nothing is reduced to 8 bits; an alpha channel is untouched).
//!
//! - **Brightness**: `out = clamp(in + offset)`, where `offset` is the parameter, a fraction of the
//!   full scale (hundredths of a percent, -100 % to +100 %), turned into counts with
//!   `round(offset * max / 10 000)` (half away from zero). 0 changes nothing.
//! - **Contrast**: `out = clamp(pivot + (in - pivot) * gain)`, where `gain` is in hundredths (0.00
//!   to 4.00; 1.00 changes nothing, below 1 flattens towards the pivot, above 1 spreads away from
//!   it) and `pivot` is a fraction of the full scale (default 50 %, the middle of the range), in
//!   counts `round(pivot * max / 10 000)`. The product is rounded to the nearest count (half away
//!   from zero) in 128-bit integer arithmetic, so the result is the same on every platform.
//!
//! Both are monotonic and keep the order of the samples; neither is a calibrated measurement.

use super::lut::{apply_lut, build_lut};
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

/// Hundredths of a unit of gain.
const GAIN_SCALE: u32 = 100;

/// `value * numerator / denominator` rounded to the nearest integer, halves away from zero.
fn mul_div_round(value: i128, numerator: i128, denominator: i128) -> i128 {
    let product = value * numerator;
    let half = denominator / 2;
    if product >= 0 {
        (product + half) / denominator
    } else {
        -((-product + half) / denominator)
    }
}

/// Counts of a fraction of the full scale given in hundredths of a percent.
fn counts(hundredths: i64, max: u16) -> i64 {
    i64::try_from(mul_div_round(
        i128::from(hundredths),
        i128::from(max),
        10_000,
    ))
    .unwrap_or(0)
}

fn clamp(value: i64, max: u16) -> u16 {
    u16::try_from(value.clamp(0, i64::from(max))).unwrap_or(max)
}

/// The brightness operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Brightness;

impl Operation for Brightness {
    fn id(&self) -> &'static str {
        "brightness"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "offset",
            kind: ParamKind::Integer {
                min: -SCALE_PERCENT_MAX,
                max: SCALE_PERCENT_MAX,
                default: 0,
                scale: SCALE_PERCENT,
            },
            unit: "%",
        }]
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        let offset = params.integer("offset");
        if offset == 0 {
            return Ok(image);
        }
        let max = image.max_value();
        let shift = counts(offset, max);
        let lut = build_lut(max, |v| clamp(i64::from(v) + shift, max));
        apply_lut(&mut image, &lut);
        Ok(image)
    }
}

/// The contrast operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contrast;

impl Operation for Contrast {
    fn id(&self) -> &'static str {
        "contrast"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "gain",
                kind: ParamKind::Integer {
                    min: 0,
                    max: 400,
                    default: 100,
                    scale: GAIN_SCALE,
                },
                unit: "",
            },
            ParamDescriptor {
                name: "pivot",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: 5_000,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
        ]
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        let gain = params.integer("gain");
        if gain == 100 {
            return Ok(image);
        }
        let max = image.max_value();
        let pivot = counts(params.integer("pivot"), max);
        let lut = build_lut(max, |v| {
            let spread = mul_div_round(i128::from(i64::from(v) - pivot), i128::from(gain), 100);
            clamp(pivot + i64::try_from(spread).unwrap_or(0), max)
        });
        apply_lut(&mut image, &lut);
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;
    use serde_json::json;

    #[allow(clippy::needless_pass_by_value)]
    fn run<O: Operation>(op: &O, image: Image, given: serde_json::Value) -> Image {
        let params = Params::resolve(&op.parameters(), &given).unwrap();
        op.apply(image, &params).unwrap()
    }

    #[test]
    fn the_defaults_change_nothing_at_any_depth() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let image = Image::new(4, 1, bits, vec![0, 1, max / 2, max]).unwrap();
            assert_eq!(
                run(&Brightness, image.clone(), json!({})),
                image,
                "bits {bits}"
            );
            assert_eq!(
                run(&Contrast, image.clone(), json!({})),
                image,
                "bits {bits}"
            );
        }
    }

    #[test]
    fn brightness_reference_outputs_per_bit_depth() {
        // +10 % of 255 = 25.5 -> 26; of 1023 = 102.3 -> 102; of 65535 = 6553.5 -> 6554.
        let eight = Image::new(3, 1, 8, vec![0, 100, 250]).unwrap();
        assert_eq!(
            run(&Brightness, eight.clone(), json!({"offset": 1000})).samples(),
            [26, 126, 255]
        );
        assert_eq!(
            run(&Brightness, eight, json!({"offset": -1000})).samples(),
            [0, 74, 224]
        );
        let ten = Image::new(2, 1, 10, vec![0, 1000]).unwrap();
        assert_eq!(
            run(&Brightness, ten, json!({"offset": 1000})).samples(),
            [102, 1023]
        );
        let sixteen = Image::new(2, 1, 16, vec![10, 60_000]).unwrap();
        assert_eq!(
            run(&Brightness, sixteen, json!({"offset": 1000})).samples(),
            [6_564, 65_535]
        );
    }

    #[test]
    fn brightness_clamps_at_the_extremes() {
        let image = Image::new(3, 1, 8, vec![0, 128, 255]).unwrap();
        assert_eq!(
            run(&Brightness, image.clone(), json!({"offset": 10_000})).samples(),
            [255, 255, 255]
        );
        assert_eq!(
            run(&Brightness, image, json!({"offset": -10_000})).samples(),
            [0, 0, 0]
        );
    }

    #[test]
    fn contrast_reference_outputs_per_bit_depth() {
        // Pivot 50 % of 255 = 127.5 -> 128. Gain 2: 128 + 2 * (v - 128).
        let eight = Image::new(4, 1, 8, vec![0, 100, 128, 200]).unwrap();
        assert_eq!(
            run(&Contrast, eight.clone(), json!({"gain": 200})).samples(),
            [0, 72, 128, 255]
        );
        // Gain 0.5: 128 + (v - 128) / 2 with halves away from zero: -128/2 = -64, -28/2 = -14.
        assert_eq!(
            run(&Contrast, eight.clone(), json!({"gain": 50})).samples(),
            [64, 114, 128, 164]
        );
        // Gain 0 is flat at the pivot.
        assert_eq!(
            run(&Contrast, eight, json!({"gain": 0})).samples(),
            [128, 128, 128, 128]
        );
        // 10 bits: pivot 511.5 -> 512; gain 2 of 612 is 512 + 200 = 712.
        let ten = Image::new(2, 1, 10, vec![612, 1023]).unwrap();
        assert_eq!(
            run(&Contrast, ten, json!({"gain": 200})).samples(),
            [712, 1023]
        );
        // 16 bits: pivot 32 768; gain 1.5 of 40 000 is 32 768 + 10 848 = 43 616.
        let sixteen = Image::new(1, 1, 16, vec![40_000]).unwrap();
        assert_eq!(
            run(&Contrast, sixteen, json!({"gain": 150})).samples(),
            [43_616]
        );
    }

    #[test]
    fn a_different_pivot_moves_the_fixed_point() {
        let image = Image::new(2, 1, 8, vec![10, 60]).unwrap();
        let out = run(&Contrast, image, json!({"gain": 200, "pivot": 0}));
        assert_eq!(out.samples(), [20, 120]);
    }

    #[test]
    fn colour_channels_change_and_alpha_does_not() {
        let image = Image::new_color(1, 1, 4, vec![10, 20, 30, 200]).unwrap();
        let out = run(&Brightness, image, json!({"offset": 1000}));
        assert_eq!(out.samples(), [36, 46, 56, 200]);
        let rgb = Image::new_color(1, 1, 3, vec![10, 20, 30]).unwrap();
        let out = run(&Brightness, rgb, json!({"offset": -1000}));
        assert_eq!(out.samples(), [0, 0, 4]);
    }

    #[test]
    fn the_ranges_are_refused_outside_their_limits() {
        let b = |v: i64| Params::resolve(&Brightness.parameters(), &json!({ "offset": v }));
        assert!(b(-10_001).is_err() && b(10_001).is_err());
        assert!(b(-10_000).is_ok() && b(10_000).is_ok());
        let c = |v: i64| Params::resolve(&Contrast.parameters(), &json!({ "gain": v }));
        assert!(c(-1).is_err() && c(401).is_err());
        assert!(c(0).is_ok() && c(400).is_ok());
    }

    proptest! {
        #[test]
        fn both_are_monotonic_and_stay_in_range(
            bits in prop::sample::select(vec![8_u8, 10, 12, 16]),
            offset in -10_000_i64..=10_000,
            gain in 0_i64..=400,
            pivot in 0_i64..=10_000,
        ) {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let samples: Vec<u16> = (0..=255_u32)
                .map(|i| u16::try_from(i * u32::from(max) / 255).unwrap())
                .collect();
            let image = Image::new(256, 1, bits, samples).unwrap();
            for out in [
                run(&Brightness, image.clone(), json!({"offset": offset})),
                run(&Contrast, image.clone(), json!({"gain": gain, "pivot": pivot})),
            ] {
                prop_assert!(out.samples().windows(2).all(|w| w[0] <= w[1]));
                prop_assert!(out.samples().iter().all(|&s| s <= max));
            }
        }
    }
}
