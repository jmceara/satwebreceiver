// SPDX-License-Identifier: GPL-3.0-or-later

//! Gamma: every sample is mapped by `out = max * (in / max)^(1 / gamma)`, rounded to the nearest
//! count. A gamma above 1 brightens the mid-tones, one below 1 darkens them, 1 changes nothing,
//! and 0 and `max` are always kept. The table is built per call for the bit depth of the image, so
//! the work is done at the transmitted depth. The parameter is an integer count of hundredths
//! (no floating point in a chain).

use super::lut::{apply_lut, build_lut};
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// Hundredths per unit of gamma.
const SCALE: u32 = 100;

/// The gamma operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Gamma;

/// The table for `gamma_hundredths` (100 is 1.00) at the bit depth whose largest count is `max`.
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn table(max: u16, gamma_hundredths: i64) -> Vec<u16> {
    let exponent = 100.0 / gamma_hundredths as f64;
    let top = f64::from(max);
    build_lut(max, |v| {
        let mapped = top * (f64::from(v) / top).powf(exponent);
        // Rounded to the nearest; the value is within 0..=max.
        mapped.round() as u16
    })
}

impl Operation for Gamma {
    fn id(&self) -> &'static str {
        "gamma"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "gamma",
            kind: ParamKind::Integer {
                min: 10,
                max: 1_000,
                default: 100,
                scale: SCALE,
            },
            unit: "",
        }]
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        let gamma = params.integer("gamma");
        if gamma == 100 {
            return Ok(image);
        }
        let lut = table(image.max_value(), gamma);
        apply_lut(&mut image, &lut);
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(image: Image, gamma: i64) -> Image {
        let params = Params::resolve(&Gamma.parameters(), &json!({ "gamma": gamma })).unwrap();
        Gamma.apply(image, &params).unwrap()
    }

    #[test]
    fn one_is_the_identity_and_the_default() {
        let params = Params::resolve(&Gamma.parameters(), &serde_json::Value::Null).unwrap();
        assert_eq!(params.integer("gamma"), 100);
        let image = Image::new(4, 1, 8, vec![0, 7, 128, 255]).unwrap();
        assert_eq!(Gamma.apply(image.clone(), &params).unwrap(), image);
        // The table of 1.00 is the identity too.
        assert!(
            table(1023, 100)
                .iter()
                .enumerate()
                .all(|(i, v)| usize::from(*v) == i)
        );
    }

    #[test]
    fn reference_outputs_per_bit_depth() {
        // 255 * (64/255)^(1/2) = 127.75 -> 128; ^(1/0.5) = 255 * (64/255)^2 = 16.06 -> 16.
        let eight = Image::new(3, 1, 8, vec![0, 64, 255]).unwrap();
        assert_eq!(run(eight.clone(), 200).samples(), [0, 128, 255]);
        assert_eq!(run(eight, 50).samples(), [0, 16, 255]);
        // 1023 * (256/1023)^(1/2) = 511.75 -> 512; 1023 * (256/1023)^2 = 64.07 -> 64.
        let ten = Image::new(3, 1, 10, vec![0, 256, 1023]).unwrap();
        assert_eq!(run(ten.clone(), 200).samples(), [0, 512, 1023]);
        assert_eq!(run(ten, 50).samples(), [0, 64, 1023]);
        // 16 bits: 65535 * (16383.75/65535)^(1/2) = 32767.5 -> 32768 (or 32767 on a ulp): exact
        // quarter of the scale, so the result is within one count of half.
        let sixteen = Image::new(2, 1, 16, vec![16_384, 65_535]).unwrap();
        let out = run(sixteen, 200);
        assert!(out.samples()[0].abs_diff(32_768) <= 1);
        assert_eq!(out.samples()[1], 65_535);
    }

    #[test]
    fn tables_are_monotonic_and_keep_the_endpoints_at_every_depth_and_gamma() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            for gamma in [10, 25, 50, 99, 101, 220, 500, 1_000] {
                let lut = table(max, gamma);
                assert_eq!(lut.len(), usize::from(max) + 1);
                assert_eq!(lut[0], 0, "bits {bits} gamma {gamma}");
                assert_eq!(lut[usize::from(max)], max, "bits {bits} gamma {gamma}");
                assert!(
                    lut.windows(2).all(|w| w[0] <= w[1]),
                    "bits {bits} gamma {gamma}"
                );
            }
        }
    }

    #[test]
    fn above_one_brightens_and_below_one_darkens() {
        let image = Image::new(1, 1, 8, vec![100]).unwrap();
        assert!(run(image.clone(), 220).samples()[0] > 100);
        assert!(run(image, 45).samples()[0] < 100);
    }

    #[test]
    fn the_range_is_refused_outside_ten_to_one_thousand_hundredths() {
        let refuse = |g: i64| Params::resolve(&Gamma.parameters(), &json!({ "gamma": g }));
        assert!(refuse(9).is_err());
        assert!(refuse(1_001).is_err());
        assert!(refuse(10).is_ok());
        assert!(refuse(1_000).is_ok());
    }
}
