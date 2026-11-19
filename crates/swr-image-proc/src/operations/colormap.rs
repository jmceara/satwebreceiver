// SPDX-License-Identifier: GPL-3.0-or-later

//! Colour map: a single channel becomes an 8-bit RGB image by looking each sample up in a list of
//! colours spread evenly over the input range of its bit depth (a built-in map of the catalog or the
//! colours of the `custom` parameter, [`crate::format::ColorList`]). The input is not read as a
//! physical value: a map of physical units is the gradient operation.

use crate::catalog::{self, COLORMAP_PRESETS, CUSTOM};
use crate::format::{ColorList, MAX_TEXT_BYTES};
use std::sync::Arc;

use crate::image::Image;
use crate::legend::Legend;
use crate::operation::{ChannelRule, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The colour map operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColorMap;

fn colors_of(params: &Params) -> Result<ColorList, OperationError> {
    let preset = params.choice("preset");
    if preset == CUSTOM {
        ColorList::parse(params.text("custom"))
            .map_err(|e| OperationError::InvalidTable(e.reason()))
    } else {
        catalog::color_list_named(preset).ok_or(OperationError::InvalidTable("no such map"))
    }
}

impl Operation for ColorMap {
    fn id(&self) -> &'static str {
        "colormap"
    }

    fn version(&self) -> u32 {
        1
    }

    fn channels(&self) -> ChannelRule {
        ChannelRule::GrayToColor
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "preset",
                kind: ParamKind::Choice {
                    options: COLORMAP_PRESETS,
                    default: "viridis",
                },
                unit: "",
            },
            ParamDescriptor {
                name: "custom",
                kind: ParamKind::Text {
                    max_len: MAX_TEXT_BYTES,
                },
                unit: "",
            },
        ]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        colors_of(params).map(|_| ())
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        let colors = colors_of(params)?;
        let max = u32::from(image.max_value());
        let table: Vec<[u8; 3]> = (0..=max).map(|v| colors.color_for(v, max)).collect();
        let mut out = Vec::with_capacity(image.samples().len() * 3);
        for &sample in image.samples() {
            let color = table[usize::from(sample)];
            out.extend(color.map(u16::from));
        }
        let legend = Legend::from_colors(&colors, max, image.scale().map(|s| &**s)).ok();
        Image::new_color(image.width(), image.height(), 3, out)
            .map(|made| {
                made.with_legend(legend.map(Arc::new))
                    .with_facts(image.facts().cloned())
                    .with_georeference(image.georeference().cloned())
            })
            .map_err(|_| OperationError::EmptyResult)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(image: Image, parameters: &serde_json::Value) -> Image {
        let params = Params::resolve(&ColorMap.parameters(), parameters).unwrap();
        ColorMap.check(&params).unwrap();
        ColorMap.apply(image, &params).unwrap()
    }

    #[test]
    fn grayscale_gives_equal_channels_and_keeps_the_size() {
        let image = Image::new(3, 1, 8, vec![0, 128, 255]).unwrap();
        let out = run(image, &json!({"preset": "grayscale"}));
        assert_eq!(
            (out.width(), out.height(), out.channels(), out.bits()),
            (3, 1, 3, 8)
        );
        assert_eq!(out.samples(), [0, 0, 0, 128, 128, 128, 255, 255, 255]);
    }

    #[test]
    fn the_ends_of_every_depth_take_the_ends_of_the_map() {
        for bits in [8_u8, 10, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let image = Image::new(2, 1, bits, vec![0, max]).unwrap();
            let out = run(image, &json!({"preset": "viridis"}));
            assert_eq!(out.samples()[..3], [68, 1, 84], "{bits}");
            assert_eq!(out.samples()[3..], [253, 231, 37], "{bits}");
        }
    }

    #[test]
    fn a_custom_list_is_used_and_a_bad_one_refused() {
        let image = Image::new(2, 1, 8, vec![0, 255]).unwrap();
        let out = run(
            image,
            &json!({"preset": "custom", "custom": "#ff0000 #0000ff"}),
        );
        assert_eq!(out.samples(), [255, 0, 0, 0, 0, 255]);
        let params = Params::resolve(
            &ColorMap.parameters(),
            &json!({"preset": "custom", "custom": "#ff0000"}),
        )
        .unwrap();
        assert!(ColorMap.check(&params).is_err());
    }

    #[test]
    fn a_colour_result_cannot_feed_a_step_and_the_chain_says_it_is_colour() {
        use crate::{Chain, ChainError, Registry};
        let registry = Registry::standard();
        let chain = Chain::from_json(&json!([{"id": "colormap"}]), &registry).unwrap();
        assert!(chain.makes_color());
        assert_eq!(
            Chain::from_json(&json!([{"id": "colormap"}, {"id": "invert"}]), &registry)
                .unwrap_err(),
            ChainError::Operation {
                step: 1,
                error: OperationError::ColourInput
            }
        );
        let out = chain
            .apply(Image::new(2, 1, 8, vec![0, 255]).unwrap())
            .unwrap();
        assert!(out.is_color());
        assert_eq!(out.display_samples().len(), 6);
    }
}
