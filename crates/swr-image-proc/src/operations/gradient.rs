// SPDX-License-Identifier: GPL-3.0-or-later

//! Gradient: a single channel becomes an RGB or RGBA image by the colour its **physical value**
//! has in a gradient (colour stops in the unit of the value; the semantics of the `goesproc`
//! gradient of Goestools). The count of every pixel is converted to its value through the scale of
//! the image (task 244: the image data function of the product), the colour is interpolated between
//! the two neighbouring stops, and a value outside the first and last stop takes the colour of that
//! end. The result has an alpha channel only when the gradient has a transparent stop.
//!
//! The step needs the scale of the counts: an image without one (a product with no image data
//! function, or counts an earlier step changed) is refused, never coloured from invented values.
//! The work is integer arithmetic over a table of one colour per count.

use crate::catalog::{self, CUSTOM, GRADIENT_PRESETS};
use crate::format::{Gradient, MAX_TEXT_BYTES};
use std::sync::Arc;

use crate::image::Image;
use crate::legend::Legend;
use crate::operation::{ChannelRule, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};
use crate::scale::is_kelvin;

/// The gradient operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct GradientMap;

fn gradient_of(params: &Params) -> Result<Gradient, OperationError> {
    let preset = params.choice("preset");
    if preset == CUSTOM {
        Gradient::parse(params.text("custom")).map_err(|e| OperationError::InvalidTable(e.reason()))
    } else {
        catalog::gradient_named(preset).ok_or(OperationError::InvalidTable("no such gradient"))
    }
}

impl Operation for GradientMap {
    fn id(&self) -> &'static str {
        "gradient"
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
                    options: GRADIENT_PRESETS,
                    default: "goestools-ir",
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
        gradient_of(params).map(|_| ())
    }

    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError> {
        let gradient = gradient_of(params)?;
        let scale = image.scale().ok_or(OperationError::NoCalibration)?;
        // Only the kelvin is told apart from the other units: a temperature gradient on an image
        // whose values are not kelvin (a reflectance factor) would colour the wrong thing.
        if !gradient.unit().is_empty() && is_kelvin(gradient.unit()) != scale.is_kelvin() {
            return Err(OperationError::UnitMismatch);
        }
        let channels: u8 = if gradient.has_alpha() { 4 } else { 3 };
        let width = usize::from(channels);
        // A count with no value (outside the table) is transparent when the result can be, else
        // black.
        let blank: [u8; 4] = [0, 0, 0, if channels == 4 { 0 } else { 255 }];
        let table: Vec<[u8; 4]> = (0..=image.max_value())
            .map(|count| scale.milli(count).map_or(blank, |v| gradient.color_at(v)))
            .collect();
        let mut out = Vec::with_capacity(image.samples().len() * width);
        for &sample in image.samples() {
            let color = table[usize::from(sample)];
            out.extend(color[..width].iter().map(|&c| u16::from(c)));
        }
        let legend = Legend::from_gradient(&gradient, Some(scale.unit()));
        Image::new_color(image.width(), image.height(), channels, out)
            .map(|made| {
                made.with_legend(Some(Arc::new(legend)))
                    .with_facts(image.facts().cloned())
                    .with_georeference(image.georeference().cloned())
            })
            .map_err(|_| OperationError::EmptyResult)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scale::ValueScale;
    use serde_json::json;
    use std::sync::Arc;

    /// The scale of the infrared channels: count 0 is 340.35 K and 255 is 89.62 K, linear.
    fn infrared() -> Arc<ValueScale> {
        let milli = (0_i64..256)
            .map(|n| Some(340_350 - (340_350 - 89_620) * n / 255))
            .collect();
        Arc::new(ValueScale::new("K", milli))
    }

    fn run(image: Image, parameters: &serde_json::Value) -> Result<Image, OperationError> {
        let params = Params::resolve(&GradientMap.parameters(), parameters).unwrap();
        GradientMap.check(&params)?;
        GradientMap.apply(image, &params)
    }

    fn image(samples: Vec<u16>) -> Image {
        let width = u32::try_from(samples.len()).unwrap();
        Image::new(width, 1, 8, samples)
            .unwrap()
            .with_scale(Some(infrared()))
    }

    #[test]
    fn a_pixel_takes_the_colour_of_its_physical_value() {
        let image = image(vec![0, 255]);
        let out = run(image, &json!({"preset": "goestools-ir"})).unwrap();
        assert_eq!(out.channels(), 3);
        // Count 0 is 340 K (above the first stop: black); count 255 is 89 K (below the last: white).
        assert_eq!(out.samples(), [0, 0, 0, 255, 255, 255]);
    }

    #[test]
    fn the_hard_step_at_238_kelvin_separates_grey_from_cyan() {
        // The counts either side of 238 K: 340.35 - 250.73 * n / 255 = 238 gives n = 104.1.
        let out = run(image(vec![104, 105]), &json!({"preset": "goestools-ir"})).unwrap();
        let (warm, cold) = (&out.samples()[..3], &out.samples()[3..]);
        // 104 is 238.1 K: on the grey ramp; 105 is 237.1 K: on the colour scale, near cyan.
        assert!(warm[0] == warm[1] && warm[1] == warm[2], "{warm:?}");
        assert!(cold[0] < 20 && cold[1] > 230, "{cold:?}");
    }

    #[test]
    fn a_transparent_gradient_gives_alpha() {
        let out = run(
            image(vec![0, 255]),
            &json!({"preset": "satdump-ir-transparent"}),
        )
        .unwrap();
        assert_eq!(out.channels(), 4);
        // 340 K is above the last stop (330 K): the colour and the alpha of that end.
        assert_eq!(out.samples()[3], 0);
        let opaque = run(image(vec![0]), &json!({"preset": "satdump-ir"})).unwrap();
        assert_eq!(opaque.channels(), 3);
    }

    #[test]
    fn a_custom_gradient_in_kelvin_is_applied() {
        let custom = "unit K\nstop 340.35 #000000\nstop 89.62 #ffffff\n";
        let out = run(
            image(vec![0, 255]),
            &json!({"preset": "custom", "custom": custom}),
        )
        .unwrap();
        assert_eq!(out.samples(), [0, 0, 0, 255, 255, 255]);
    }

    #[test]
    fn an_image_with_no_scale_or_a_scale_another_step_broke_is_refused() {
        use crate::{Chain, ChainError, Registry};

        let bare = Image::new(2, 1, 8, vec![0, 255]).unwrap();
        assert_eq!(
            run(bare, &json!({"preset": "goestools-ir"})).unwrap_err(),
            OperationError::NoCalibration
        );
        // A step that changes the counts drops the scale; geometry keeps it.
        let registry = Registry::standard();
        let after_levels = Chain::from_json(
            &json!([{"id": "levels", "parameters": {"whitePoint": 9000}}, {"id": "gradient"}]),
            &registry,
        )
        .unwrap();
        assert_eq!(
            after_levels.apply(image(vec![0, 255])).unwrap_err(),
            ChainError::Operation {
                step: 1,
                error: OperationError::NoCalibration
            }
        );
        let after_flip = Chain::from_json(
            &json!([{"id": "flip", "parameters": {"axis": "horizontal"}}, {"id": "gradient"}]),
            &registry,
        )
        .unwrap();
        let out = after_flip.apply(image(vec![0, 255])).unwrap();
        assert_eq!(out.samples(), [255, 255, 255, 0, 0, 0]);
    }

    #[test]
    fn a_temperature_gradient_is_refused_on_values_that_are_not_kelvin() {
        let reflectance = Arc::new(ValueScale::new("", (0..256).map(Some).collect()));
        let image = Image::new(1, 1, 8, vec![10])
            .unwrap()
            .with_scale(Some(reflectance));
        assert_eq!(
            run(image, &json!({"preset": "goestools-ir"})).unwrap_err(),
            OperationError::UnitMismatch
        );
    }

    #[test]
    fn a_gradient_that_cannot_be_read_is_refused_when_the_chain_is_checked() {
        let params = Params::resolve(
            &GradientMap.parameters(),
            &json!({"preset": "custom", "custom": "stop 1 #000000"}),
        )
        .unwrap();
        assert!(matches!(
            GradientMap.check(&params),
            Err(OperationError::InvalidTable(_))
        ));
    }

    #[test]
    fn every_builtin_gradient_applies_to_a_scale_in_its_unit() {
        for entry in catalog::entries()
            .into_iter()
            .filter(|e| e.kind == catalog::Kind::Gradient)
        {
            let (first, last) = entry.range.unwrap();
            let milli = (0_i64..256)
                .map(|n| Some(first + (last - first) * n / 255))
                .collect();
            let image = Image::new(256, 1, 8, (0..256).collect())
                .unwrap()
                .with_scale(Some(Arc::new(ValueScale::new(entry.unit, milli))));
            let out = run(image, &json!({"preset": entry.id})).unwrap();
            assert_eq!(
                out.channels(),
                if entry.transparent { 4 } else { 3 },
                "{}",
                entry.id
            );
        }
    }
}
