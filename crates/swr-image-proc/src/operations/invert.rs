// SPDX-License-Identifier: GPL-3.0-or-later

//! Invert: every sample `v` becomes `max - v`, `max` being the largest value of the bit depth. Doing
//! it twice gives the original back, exactly.

use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, Params};

/// The invert operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Invert;

impl Operation for Invert {
    fn id(&self) -> &'static str {
        "invert"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        Vec::new()
    }

    fn apply(&self, mut image: Image, _params: &Params) -> Result<Image, OperationError> {
        let max = image.max_value();
        for sample in image.samples_mut() {
            *sample = max - *sample;
        }
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn every_sample_becomes_the_complement_at_the_bit_depth() {
        let params = Params::resolve(&[], &Value::Null).unwrap();
        let image = Image::new(4, 1, 10, vec![0, 1, 512, 1023]).unwrap();
        let inverted = Invert.apply(image.clone(), &params).unwrap();
        assert_eq!(inverted.samples(), [1023, 1022, 511, 0]);
        assert_eq!(inverted.bits(), 10);
        // An involution.
        assert_eq!(Invert.apply(inverted, &params).unwrap(), image);
        let eight = Image::new(2, 1, 8, vec![0, 255]).unwrap();
        assert_eq!(Invert.apply(eight, &params).unwrap().samples(), [255, 0]);
    }
}
