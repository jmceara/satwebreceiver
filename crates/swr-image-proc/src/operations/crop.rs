// SPDX-License-Identifier: GPL-3.0-or-later

//! Crop: removes a margin from each side. The margins are fractions of the image (hundredths of a
//! percent of its width or height), so the same chain cuts the same area of the reduced image of a
//! preview and of the full image; the edges are rounded to the nearest pixel.

use super::per_ten_thousand;
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

const NAMES: [&str; 4] = ["left", "top", "right", "bottom"];

/// The crop operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Crop;

impl Operation for Crop {
    fn id(&self) -> &'static str {
        "crop"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        NAMES
            .iter()
            .map(|name| ParamDescriptor {
                name,
                kind: ParamKind::Integer {
                    min: 0,
                    max: SCALE_PERCENT_MAX - 1,
                    default: 0,
                    scale: SCALE_PERCENT,
                },
                unit: "%",
            })
            .collect()
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        if params.integer("left") + params.integer("right") >= SCALE_PERCENT_MAX
            || params.integer("top") + params.integer("bottom") >= SCALE_PERCENT_MAX
        {
            return Err(OperationError::InvalidCombination(
                "the margins of a side must leave part of the image",
            ));
        }
        Ok(())
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let (w, h, bits) = (
            image.width() as usize,
            image.height() as usize,
            image.bits(),
        );
        let edge = |name: &str, size: usize| {
            usize::try_from(per_ten_thousand(params.integer(name), size as u64)).unwrap_or(size)
        };
        let (x0, y0) = (edge("left", w), edge("top", h));
        let (x1, y1) = (
            w.saturating_sub(edge("right", w)),
            h.saturating_sub(edge("bottom", h)),
        );
        if x1 <= x0 || y1 <= y0 {
            return Err(OperationError::EmptyResult);
        }
        if (x0, y0, x1, y1) == (0, 0, w, h) {
            return Ok(image);
        }
        let source = image.samples();
        let mut out = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            out.extend_from_slice(&source[y * w + x0..y * w + x1]);
        }
        let new_width = u32::try_from(x1 - x0).map_err(|_| OperationError::EmptyResult)?;
        let new_height = u32::try_from(y1 - y0).map_err(|_| OperationError::EmptyResult)?;
        Ok(Image::from_parts(new_width, new_height, bits, out).with_scale_of(&image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn crop(image: Image, margins: &serde_json::Value) -> Result<Image, OperationError> {
        let params = Params::resolve(&Crop.parameters(), margins).unwrap();
        Crop.apply(image, &params)
    }

    fn numbered(w: u32, h: u32) -> Image {
        let samples = (0..w * h)
            .map(|n| u16::try_from(n % 60_000).unwrap())
            .collect();
        Image::new(w, h, 16, samples).unwrap()
    }

    #[test]
    fn the_margins_cut_the_pixels_they_name() {
        // 10 x 10, 20 % off the left and 10 % off the top: 8 x 9 pixels from (2, 1).
        let out = crop(numbered(10, 10), &json!({"left": 2000, "top": 1000})).unwrap();
        assert_eq!((out.width(), out.height()), (8, 9));
        assert_eq!(out.samples()[0], 12);
        assert_eq!(out.samples()[7], 19);
        assert_eq!(out.samples()[8], 22);
        let half = crop(numbered(10, 10), &json!({"right": 5000, "bottom": 5000})).unwrap();
        assert_eq!((half.width(), half.height()), (5, 5));
        assert_eq!(half.samples()[..5], [0, 1, 2, 3, 4]);
    }

    #[test]
    fn no_margin_leaves_the_image_unchanged() {
        let image = numbered(7, 5);
        assert_eq!(crop(image.clone(), &json!({})).unwrap(), image);
    }

    #[test]
    fn the_same_margins_cut_the_same_area_at_any_size() {
        let margins = json!({"left": 1000, "right": 2500, "top": 500, "bottom": 500});
        let big = crop(numbered(1000, 800), &margins).unwrap();
        let small = crop(numbered(100, 80), &margins).unwrap();
        assert_eq!((big.width(), big.height()), (650, 720));
        assert_eq!((small.width(), small.height()), (65, 72));
    }

    #[test]
    fn margins_that_leave_nothing_are_refused() {
        let params =
            Params::resolve(&Crop.parameters(), &json!({"left": 6000, "right": 4000})).unwrap();
        assert_eq!(
            Crop.check(&params),
            Err(OperationError::InvalidCombination(
                "the margins of a side must leave part of the image"
            ))
        );
        // A tiny image whose rounding would leave no pixel.
        assert_eq!(
            crop(numbered(1, 1), &json!({"left": 5000})),
            Err(OperationError::EmptyResult)
        );
        assert!(Params::resolve(&Crop.parameters(), &json!({"left": 10_000})).is_err());
    }
}
