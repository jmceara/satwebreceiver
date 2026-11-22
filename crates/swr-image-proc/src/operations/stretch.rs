// SPDX-License-Identifier: GPL-3.0-or-later

//! The `stretch` operation (task 105): a linear stretch in **physical units**. The value of every count
//! comes from the scale of the image (the image data function of the product, task 244); `from` is the
//! value that becomes 0 and `to` the value that becomes the largest count, linear between and clamped
//! outside. `from` may be above `to` (an inverted stretch). It is what the recipes of the false colour
//! products need ("channel 13 from 323 K to 203 K"): the same recipe is right for every channel
//! whatever its own count range. An image with no scale is refused (`NoCalibration`), and the result
//! has no scale (the counts changed).

use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The thousandths in a unit: the parameters are in thousandths so the work is in integers.
const MILLI: i64 = 1_000;
const LIMIT: i64 = 1_000_000 * MILLI;

/// The stretch in physical units.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stretch;

fn descriptor(name: &'static str, default: i64) -> ParamDescriptor {
    ParamDescriptor {
        name,
        kind: ParamKind::Integer {
            min: -LIMIT,
            max: LIMIT,
            default,
            scale: 1_000,
        },
        unit: "",
    }
}

impl Operation for Stretch {
    fn id(&self) -> &'static str {
        "stretch"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![descriptor("from", 0), descriptor("to", MILLI)]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        if params.integer("from") == params.integer("to") {
            return Err(OperationError::InvalidCombination(
                "`from` and `to` must differ",
            ));
        }
        Ok(())
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let scale = image
            .scale()
            .cloned()
            .ok_or(OperationError::NoCalibration)?;
        let (from, to) = (params.integer("from"), params.integer("to"));
        let max = image.max_value();
        let span = i128::from(to - from);
        let table: Vec<u16> = (0..=max)
            .map(|count| {
                let Some(value) = scale.milli(count) else {
                    return 0;
                };
                let numerator = i128::from(value - from) * i128::from(max);
                // Round half up, towards +infinity, for either sign of the span.
                let (n, d) = if span < 0 {
                    (-numerator, -span)
                } else {
                    (numerator, span)
                };
                let stretched = (2 * n + d).div_euclid(2 * d);
                u16::try_from(stretched.clamp(0, i128::from(max))).unwrap_or(max)
            })
            .collect();
        for sample in image.samples_mut() {
            *sample = table[usize::from(*sample)];
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::ValueScale;
    use serde_json::json;
    use std::sync::Arc;

    /// Counts 0..=255 stand for 100 K ... 355 K (1 K per count).
    fn image(counts: &[u16]) -> Image {
        let milli = (0..=255_i64).map(|c| Some((100 + c) * MILLI)).collect();
        Image::new(u32::try_from(counts.len()).unwrap(), 1, 8, counts.to_vec())
            .unwrap()
            .with_scale(Some(Arc::new(ValueScale::new("K", milli))))
    }

    fn run(image: Image, from: i64, to: i64) -> Result<Image, OperationError> {
        let params =
            Params::resolve(&Stretch.parameters(), &json!({"from": from, "to": to})).unwrap();
        Stretch.apply(image, &params)
    }

    #[test]
    fn the_values_between_from_and_to_are_spread_over_the_range() {
        // 150 K -> 0, 250 K -> 255: count 50 (150 K) 0, count 100 (200 K) 128, count 150 (250 K) 255.
        let out = run(image(&[0, 50, 100, 150, 255]), 150_000, 250_000).unwrap();
        assert_eq!(out.samples(), [0, 0, 128, 255, 255]);
    }

    #[test]
    fn from_above_to_inverts_the_stretch() {
        let out = run(image(&[50, 100, 150]), 250_000, 150_000).unwrap();
        assert_eq!(out.samples(), [255, 128, 0]);
    }

    #[test]
    fn the_result_has_no_scale_and_an_image_without_one_is_refused() {
        let out = run(image(&[10]), 0, 1_000).unwrap();
        assert!(out.scale().is_none());
        let bare = Image::new(1, 1, 8, vec![1]).unwrap();
        assert_eq!(run(bare, 0, 1_000), Err(OperationError::NoCalibration));
    }

    #[test]
    fn equal_points_are_refused() {
        assert!(matches!(
            run(image(&[1]), 5, 5),
            Err(OperationError::InvalidCombination(_))
        ));
    }
}
