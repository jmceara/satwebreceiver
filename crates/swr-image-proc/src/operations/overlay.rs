// SPDX-License-Identifier: GPL-3.0-or-later

//! Map overlay (task 246): country borders, coastlines and lakes, the lines of states and provinces and
//! a latitude and longitude grid burned into an image in its native projection. Since task 249 the
//! image may be a colour one (a gradient, a colour map, a composition): the step can follow a colour
//! step, so the coloured products of the automatic rules carry their borders; `white`, `black` and
//! `gray` are then 255, 0 and 128 in each colour channel, and the alpha of an RGBA image is made opaque
//! under the line.
//!
//! The lines come from the packaged Natural Earth data ([`crate::map`]) and are projected through the
//! georeference of the image ([`crate::Image::georeference`], the native navigation of task 245): the
//! image must be georeferenced and its pixels not moved since, so the operation is refused after a crop, a
//! rotation or a flip, and for an image whose navigation is unknown ([`OperationError::NoGeoreference`]).
//! The projected lines are cached per navigation, so a chain on the same satellite and region does
//! the projection once.
//!
//! Parameters: the layers (`borders`, `states`, `grid` and the `gridStep` in degrees), the `colour` (`white`,
//! `black` or `gray`: the maximum, the minimum or the middle of the scale), the `width` of the stroke in
//! **pixels of the full-size image** (tenths of a pixel; a reduced preview draws the proportional width, so it
//! looks like the final image made small) and the `opacity`. A sample equal to the fill count of an incomplete
//! image is not drawn on and a result is never the fill count. The result is a visual aid: it never
//! changes the counts it does not draw on and is not a calibrated measurement of position (the
//! accuracy is that of the navigation, about one pixel, and of the 1:50 000 000 data, a few kilometres).

use crate::image::Image;
use crate::map::{self, Layer, Stroke};
use crate::operation::{ChannelRule, Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params, SCALE_PERCENT, SCALE_PERCENT_MAX};

/// Tenths of a pixel per pixel of stroke width.
const WIDTH_SCALE: u32 = 10;

/// The overlay operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct Overlay;

fn boolean(name: &'static str, default: bool) -> ParamDescriptor {
    ParamDescriptor {
        name,
        kind: ParamKind::Boolean { default },
        unit: "",
    }
}

impl Operation for Overlay {
    fn id(&self) -> &'static str {
        "overlay"
    }

    fn version(&self) -> u32 {
        1
    }

    fn channels(&self) -> ChannelRule {
        ChannelRule::Any
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            boolean("borders", true),
            boolean("states", false),
            boolean("grid", false),
            ParamDescriptor {
                name: "gridStep",
                kind: ParamKind::Integer {
                    min: 1,
                    max: 30,
                    default: 10,
                    scale: 1,
                },
                unit: "\u{b0}",
            },
            ParamDescriptor {
                name: "colour",
                kind: ParamKind::Choice {
                    options: &["white", "black", "gray"],
                    default: "white",
                },
                unit: "",
            },
            ParamDescriptor {
                name: "width",
                kind: ParamKind::Integer {
                    min: 3,
                    max: 100,
                    default: 10,
                    scale: WIDTH_SCALE,
                },
                unit: "px",
            },
            ParamDescriptor {
                name: "opacity",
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
        if !(params.boolean("borders") || params.boolean("states") || params.boolean("grid")) {
            return Err(OperationError::InvalidCombination(
                "choose at least one layer: borders, states or grid",
            ));
        }
        Ok(())
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        self.check(params)?;
        let Some(georef) = image.georeference().cloned() else {
            return Err(OperationError::NoGeoreference);
        };
        let full = georef.size();
        if full.0 == 0 || full.1 == 0 {
            return Err(OperationError::NoGeoreference);
        }
        let (width, height) = (image.width() as usize, image.height() as usize);
        #[allow(clippy::cast_precision_loss)]
        let scale = image.width() as f32 / full.0 as f32;
        let max = image.max_value();
        let target = match params.choice("colour") {
            "black" => 0,
            "gray" => max / 2,
            _ => max,
        };
        #[allow(clippy::cast_precision_loss)]
        let stroke = Stroke {
            width: params.integer("width") as f32 / WIDTH_SCALE as f32 * scale,
            target,
            opacity: u32::try_from(params.integer("opacity")).unwrap_or(0),
        };
        let no_data = image.fill();
        let step = u32::try_from(params.integer("gridStep")).unwrap_or(10);
        let layers = [
            (Layer::Borders, params.boolean("borders")),
            (Layer::States, params.boolean("states")),
            (Layer::Grid, params.boolean("grid")),
        ];
        let channels = usize::from(image.channels());
        let colour: u16 = match params.choice("colour") {
            "black" => 0,
            "gray" => 128,
            _ => 255,
        };
        let samples = image.samples_mut();
        for (layer, on) in layers {
            if on {
                let lines = map::projected(&georef, layer, step);
                if channels == 1 {
                    map::draw(samples, (width, height), &lines, scale, stroke, no_data);
                } else {
                    let target = [colour; 3];
                    map::draw_color(
                        samples,
                        (width, height),
                        channels,
                        target,
                        &lines,
                        scale,
                        stroke,
                    );
                }
            }
        }
        Ok(image.with_fill(no_data).with_georeference(Some(georef)))
    }
}
