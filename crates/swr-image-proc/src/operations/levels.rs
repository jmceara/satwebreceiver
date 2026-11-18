// SPDX-License-Identifier: GPL-3.0-or-later

//! Levels: a linear stretch between a black point and a white point. A sample at or below the black
//! point becomes 0, one at or above the white point becomes the largest value of the bit depth, and
//! those between are spread linearly (rounded to the nearest). The points are fractions of the full
//! scale (hundredths of a percent), so a chain means the same at any bit depth, and the work is done
//! at the transmitted depth: nothing is reduced to 8 bits.

use super::per_ten_thousand;
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

/// The levels operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Levels;

fn points(params: &Params, max: u16) -> (u32, u32) {
    let at = |name: &str| {
        u32::try_from(per_ten_thousand(params.integer(name), u64::from(max))).unwrap_or(u32::MAX)
    };
    (at("blackPoint"), at("whitePoint"))
}

impl Operation for Levels {
    fn id(&self) -> &'static str {
        "levels"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "blackPoint",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: 0,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
            ParamDescriptor {
                name: "whitePoint",
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX,
                    default: SCALE_PERCENT_MAX,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            },
        ]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        if params.integer("blackPoint") >= params.integer("whitePoint") {
            return Err(OperationError::InvalidCombination(
                "the black point must be below the white point",
            ));
        }
        Ok(())
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let max = image.max_value();
        let (black, white) = points(params, max);
        // At a coarse bit depth two points that differ can round to the same count.
        if white <= black {
            return Err(OperationError::InvalidCombination(
                "the points are closer than one level at this bit depth",
            ));
        }
        if (black, white) == (0, u32::from(max)) {
            return Ok(image);
        }
        let span = white - black;
        for sample in image.samples_mut() {
            let value = u32::from(*sample);
            *sample = if value <= black {
                0
            } else if value >= white {
                max
            } else {
                let stretched = ((value - black) * u32::from(max) + span / 2) / span;
                u16::try_from(stretched.min(u32::from(max))).unwrap_or(max)
            };
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(image: Image, black: i64, white: i64) -> Result<Image, OperationError> {
        let params = Params::resolve(
            &Levels.parameters(),
            &json!({"blackPoint": black, "whitePoint": white}),
        )
        .unwrap();
        Levels.apply(image, &params)
    }

    #[test]
    fn the_stretch_gives_the_reference_output_at_8_bits() {
        // 20 % of 255 is 51 and 80 % is 204: a span of 153.
        let image = Image::new(7, 1, 8, vec![0, 51, 52, 128, 203, 204, 255]).unwrap();
        let out = run(image, 2000, 8000).unwrap();
        // (52-51)*255/153 = 1.67 -> 2; (128-51)*255/153 = 128.3 -> 128; (203-51)*255/153 = 253.3 -> 253.
        assert_eq!(out.samples(), [0, 0, 2, 128, 253, 255, 255]);
    }

    #[test]
    fn the_work_is_done_at_the_transmitted_bit_depth() {
        // 10 bits: 25 % of 1023 is 256 and 75 % is 767 (rounded half up): a span of 511.
        let image = Image::new(5, 1, 10, vec![0, 256, 512, 767, 1023]).unwrap();
        let out = run(image, 2500, 7500).unwrap();
        assert_eq!(out.bits(), 10);
        // (512 - 256) * 1023 / 511 = 512.5, rounded to 513.
        assert_eq!(out.samples(), [0, 0, 513, 1023, 1023]);
    }

    #[test]
    fn the_default_points_leave_the_image_unchanged() {
        let image = Image::new(3, 1, 10, vec![0, 500, 1023]).unwrap();
        assert_eq!(run(image.clone(), 0, 10_000).unwrap(), image);
    }

    #[test]
    fn a_black_point_not_below_the_white_point_is_refused() {
        let image = Image::new(1, 1, 8, vec![9]).unwrap();
        assert!(matches!(
            run(image.clone(), 5000, 5000),
            Err(OperationError::InvalidCombination(_))
        ));
        assert!(matches!(
            run(image, 9000, 1000),
            Err(OperationError::InvalidCombination(_))
        ));
        // Two points that differ but round to the same count of a 2-bit image (max 3).
        assert!(matches!(
            run(Image::new(1, 1, 2, vec![1]).unwrap(), 4000, 4100),
            Err(OperationError::InvalidCombination(_))
        ));
    }
}
