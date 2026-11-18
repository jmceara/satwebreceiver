// SPDX-License-Identifier: GPL-3.0-or-later

//! Sharpen: an unsharp mask. The image is blurred with a Gaussian of standard deviation `radius`
//! (pixels, see [`crate::kernels::gaussian`]) and the difference between a sample and its blur is
//! added back, multiplied by `amount`:
//!
//! `out = clamp(round(in + amount * (in - blur)))`
//!
//! when `|in - blur|` is at least `threshold` counts, and `out = in` otherwise, so a flat or noisy
//! area below the threshold is left alone. `amount` 0 changes nothing. `threshold` is a fraction of
//! the full scale (hundredths of a percent), so a chain means the same at any bit depth. The edges of
//! the image are extended by repeating the outermost pixel. A colour image is sharpened per channel
//! and an alpha channel is untouched.
//!
//! The blur is done in strips of rows ([`STRIP_ROWS`]), so besides the result (one copy of the
//! image) the working memory is a strip and not a second image. The work is done at the transmitted
//! bit depth. The result is a visual enhancement: it adds contrast at edges and also at noise, it is
//! not a calibrated measurement.

use crate::image::Image;
use crate::kernels::gaussian::blur_strips;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

/// Output rows blurred at a time.
pub(crate) const STRIP_ROWS: usize = 64;
/// Tenths of a pixel per unit of radius.
const RADIUS_SCALE: u32 = 10;
/// Hundredths per unit of amount.
const AMOUNT_SCALE: u32 = 100;

/// The sharpen operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sharpen;

impl Operation for Sharpen {
    fn id(&self) -> &'static str {
        "sharpen"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "radius",
                kind: ParamKind::Integer {
                    min: 3,
                    max: 100,
                    default: 10,
                    scale: RADIUS_SCALE,
                },
                unit: "px",
            },
            ParamDescriptor {
                name: "amount",
                kind: ParamKind::Integer {
                    min: 0,
                    max: 500,
                    default: 100,
                    scale: AMOUNT_SCALE,
                },
                unit: "",
            },
            ParamDescriptor {
                name: "threshold",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: 0,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
        ]
    }

    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        let amount = params.integer("amount");
        if amount == 0 {
            return Ok(image);
        }
        let sigma = params.integer("radius") as f32 / 10.0;
        let gain = amount as f32 / 100.0;
        let max = image.max_value();
        let threshold = params.integer("threshold") as f32 * f32::from(max) / 10_000.0;
        let width = image.width() as usize;
        let height = image.height() as usize;
        let channels = usize::from(image.channels());
        let row_len = width * channels;
        let top = f32::from(max);
        let mut out = image.samples().to_vec();
        blur_strips(
            image.samples(),
            width,
            height,
            channels,
            sigma,
            STRIP_ROWS,
            |first, rows, blurred| {
                let source = &image.samples()[first * row_len..(first + rows) * row_len];
                let target = &mut out[first * row_len..(first + rows) * row_len];
                for (i, ((&s, &b), t)) in source.iter().zip(blurred).zip(target).enumerate() {
                    if channels == 4 && i % 4 == 3 {
                        continue;
                    }
                    let value = f32::from(s);
                    let difference = value - b;
                    if difference.abs() >= threshold {
                        // Rounded to the nearest count and clamped; the value is within 0..=max.
                        *t = gain.mul_add(difference, value).round().clamp(0.0, top) as u16;
                    }
                }
            },
        );
        Ok(rebuild(&image, out))
    }
}

/// The image with the same shape and depth as `like` and the samples `samples`.
fn rebuild(like: &Image, samples: Vec<u16>) -> Image {
    let rebuilt = if like.is_color() {
        Image::new_color(like.width(), like.height(), like.channels(), samples)
    } else {
        Image::new(like.width(), like.height(), like.bits(), samples)
    };
    // The samples are clamped to the depth of `like`, so the shape is always valid.
    rebuilt.unwrap_or_else(|_| like.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[allow(clippy::needless_pass_by_value)]
    fn run(image: Image, given: serde_json::Value) -> Image {
        let params = Params::resolve(&Sharpen.parameters(), &given).unwrap();
        Sharpen.apply(image, &params).unwrap()
    }

    fn step(bits: u8, low: u16, high: u16) -> Image {
        let samples = (0..8).flat_map(|_| (0..16).map(|x| if x < 8 { low } else { high }));
        Image::new(16, 8, bits, samples.collect()).unwrap()
    }

    #[test]
    fn amount_zero_is_the_identity() {
        let image = step(8, 50, 200);
        assert_eq!(run(image.clone(), json!({"amount": 0})), image);
    }

    #[test]
    fn a_flat_image_is_not_changed() {
        let image = Image::new(9, 9, 10, vec![400; 81]).unwrap();
        assert_eq!(run(image.clone(), json!({"amount": 300})), image);
    }

    #[test]
    fn an_edge_gets_an_overshoot_on_both_sides_and_the_far_pixels_stay() {
        let out = run(step(8, 100, 150), json!({"radius": 10, "amount": 200}));
        let row = &out.samples()[..16];
        // Dark side next to the edge goes darker, bright side goes brighter.
        assert!(row[7] < 100, "{row:?}");
        assert!(row[8] > 150, "{row:?}");
        // Far from the edge the blur equals the value, so nothing changes.
        assert_eq!((row[0], row[15]), (100, 150));
    }

    #[test]
    fn reference_output_of_a_unit_step() {
        // Row 100 100 ... 100 | 200 ... 200 with sigma 1 and amount 1: at the pixel before the step the
        // blur is 100 + 100 * (0.241971 + 0.053991 + 0.004432) = 130.04, so out = 100 - 30.04 = 69.96 -> 70;
        // at the pixel after it the blur is 200 - 30.04 = 169.96, so out = 200 + 30.04 = 230.04 -> 230.
        let out = run(step(8, 100, 200), json!({"radius": 10, "amount": 100}));
        let row = &out.samples()[..16];
        assert_eq!((row[7], row[8]), (70, 230));
        // Two pixels away: blur is 100 + 100 * (0.053991 + 0.004432) = 105.84 -> out = 100 - 5.84 = 94.16 -> 94.
        assert_eq!((row[6], row[9]), (94, 206));
    }

    #[test]
    fn the_threshold_leaves_small_differences_alone() {
        // The step of 100 to 150 differs from its blur by at most 50 * 0.5 = 25 counts, ~9.8 % of 255.
        let image = step(8, 100, 150);
        let kept = run(image.clone(), json!({"amount": 300, "threshold": 1500}));
        assert_eq!(kept, image);
        let changed = run(image, json!({"amount": 300, "threshold": 100}));
        assert_ne!(changed.samples()[..16], step(8, 100, 150).samples()[..16]);
    }

    #[test]
    fn the_result_is_clamped_at_every_bit_depth() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let out = run(step(bits, 0, max), json!({"amount": 500, "radius": 20}));
            assert!(out.samples().iter().all(|&s| s <= max), "bits {bits}");
            assert_eq!(out.bits(), bits);
            assert_eq!(out.samples()[..16][0], 0);
            assert_eq!(out.samples()[..16][15], max);
        }
    }

    #[test]
    fn colour_is_sharpened_per_channel_and_alpha_is_kept() {
        let mut samples = Vec::new();
        for _y in 0..4 {
            for x in 0..8 {
                let v = if x < 4 { 100 } else { 200 };
                samples.extend([v, 100, 100, 77]);
            }
        }
        let image = Image::new_color(8, 4, 4, samples).unwrap();
        let out = run(image, json!({"radius": 10, "amount": 100}));
        assert_eq!(out.channels(), 4);
        let pixel = |x: usize| &out.samples()[x * 4..x * 4 + 4];
        assert_eq!(pixel(3)[0], 70);
        assert_eq!(pixel(4)[0], 230);
        // The constant channels stay, alpha is untouched everywhere.
        assert!((0..8).all(|x| pixel(x)[1] == 100 && pixel(x)[3] == 77));
    }

    #[test]
    fn an_image_smaller_than_the_kernel_works() {
        let image = Image::new(2, 1, 8, vec![10, 200]).unwrap();
        let out = run(image, json!({"radius": 100, "amount": 100}));
        assert_eq!(out.samples().len(), 2);
    }

    #[test]
    fn an_image_taller_than_a_strip_equals_the_one_strip_result() {
        let (w, h) = (6_usize, STRIP_ROWS * 2 + 5);
        let samples: Vec<u16> = (0..w * h)
            .map(|i| u16::try_from((i * 53) % 256).unwrap())
            .collect();
        let image = Image::new(6, u32::try_from(h).unwrap(), 8, samples.clone()).unwrap();
        let out = run(image, json!({"radius": 15, "amount": 150}));
        // The same blur taken as a single strip.
        let mut blurred = vec![0.0_f32; w * h];
        blur_strips(&samples, w, h, 1, 1.5, h, |first, rows, data| {
            blurred[first * w..(first + rows) * w].copy_from_slice(data);
        });
        for ((&s, &b), &o) in samples.iter().zip(&blurred).zip(out.samples()) {
            let want = 1.5_f32
                .mul_add(f32::from(s) - b, f32::from(s))
                .round()
                .clamp(0.0, 255.0);
            assert_eq!(f32::from(o), want);
        }
    }

    #[test]
    fn the_ranges_are_refused_outside_their_limits() {
        let r = |name: &str, v: i64| Params::resolve(&Sharpen.parameters(), &json!({ name: v }));
        assert!(r("radius", 2).is_err() && r("radius", 101).is_err());
        assert!(r("amount", -1).is_err() && r("amount", 501).is_err());
        assert!(r("threshold", -1).is_err() && r("threshold", 10_001).is_err());
        assert!(r("radius", 3).is_ok() && r("amount", 500).is_ok());
    }
}
