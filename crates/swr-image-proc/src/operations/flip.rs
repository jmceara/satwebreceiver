// SPDX-License-Identifier: GPL-3.0-or-later

//! Flip: mirrors the image left to right, top to bottom, or both (a half turn).

use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The flip operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Flip;

impl Operation for Flip {
    fn id(&self) -> &'static str {
        "flip"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![ParamDescriptor {
            name: "axis",
            kind: ParamKind::Choice {
                options: &["horizontal", "vertical", "both"],
                default: "horizontal",
            },
            unit: "",
        }]
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        let (w, h, bits) = (
            image.width() as usize,
            image.height() as usize,
            image.bits(),
        );
        let axis = params.choice("axis");
        // "horizontal" mirrors left to right, "vertical" top to bottom.
        let (mirror_x, mirror_y) = (axis != "vertical", axis != "horizontal");
        let source = image.samples();
        let mut out = Vec::with_capacity(source.len());
        for y in 0..h {
            let row = if mirror_y { h - 1 - y } else { y };
            let line = &source[row * w..(row + 1) * w];
            if mirror_x {
                out.extend(line.iter().rev());
            } else {
                out.extend_from_slice(line);
            }
        }
        Ok(Image::from_parts(image.width(), image.height(), bits, out).with_scale_of(&image))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(axis: &str) -> Vec<u16> {
        let image = Image::new(3, 2, 8, vec![1, 2, 3, 4, 5, 6]).unwrap();
        let params = Params::resolve(&Flip.parameters(), &json!({ "axis": axis })).unwrap();
        Flip.apply(image, &params).unwrap().into_samples()
    }

    #[test]
    fn each_axis_gives_the_reference_output() {
        assert_eq!(run("horizontal"), [3, 2, 1, 6, 5, 4]);
        assert_eq!(run("vertical"), [4, 5, 6, 1, 2, 3]);
        assert_eq!(run("both"), [6, 5, 4, 3, 2, 1]);
    }
}
