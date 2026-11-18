// SPDX-License-Identifier: GPL-3.0-or-later

//! Rotate: a turn clockwise by 90, 180 or 270 degrees. The pixels are moved, never interpolated.

use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The rotate operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Rotate;

impl Operation for Rotate {
    fn id(&self) -> &'static str {
        "rotate"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "angle",
            kind: ParamKind::Choice {
                options: &["90", "180", "270"],
                default: "90",
            },
            unit: "°",
        }]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        let (w, h, bits) = (
            image.width() as usize,
            image.height() as usize,
            image.bits(),
        );
        let source = image.samples();
        let angle = params.choice("angle");
        if angle == "180" {
            let out: Vec<u16> = source.iter().rev().copied().collect();
            return Ok(
                Image::from_parts(image.width(), image.height(), bits, out).with_scale_of(&image)
            );
        }
        // A quarter turn swaps the sides: the new image is `h` wide and `w` high.
        let mut out = vec![0_u16; w * h];
        for y in 0..h {
            for x in 0..w {
                let value = source[y * w + x];
                // Clockwise the pixel (x, y) goes to (h - 1 - y, x); the other way to (y, w - 1 - x).
                let (nx, ny) = if angle == "90" {
                    (h - 1 - y, x)
                } else {
                    (y, w - 1 - x)
                };
                out[ny * h + nx] = value;
            }
        }
        Ok(Image::from_parts(image.height(), image.width(), bits, out).with_scale_of(&image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(angle: &str) -> (u32, u32, Vec<u16>) {
        // 1 2 3
        // 4 5 6
        let image = Image::new(3, 2, 8, vec![1, 2, 3, 4, 5, 6]).unwrap();
        let params = Params::resolve(&Rotate.parameters(), &json!({ "angle": angle })).unwrap();
        let out = Rotate.apply(image, &params).unwrap();
        (out.width(), out.height(), out.into_samples())
    }

    #[test]
    fn each_angle_gives_the_reference_output() {
        // 90 clockwise: the left column read from the bottom becomes the top row.
        assert_eq!(run("90"), (2, 3, vec![4, 1, 5, 2, 6, 3]));
        assert_eq!(run("180"), (3, 2, vec![6, 5, 4, 3, 2, 1]));
        assert_eq!(run("270"), (2, 3, vec![3, 6, 2, 5, 1, 4]));
    }

    #[test]
    fn four_quarter_turns_give_the_original() {
        let image = Image::new(5, 3, 10, (0..15).collect()).unwrap();
        let params = Params::resolve(&Rotate.parameters(), &json!({})).unwrap();
        let mut turned = image.clone();
        for _ in 0..4 {
            turned = Rotate.apply(turned, &params).unwrap();
        }
        assert_eq!(turned, image);
    }
}
