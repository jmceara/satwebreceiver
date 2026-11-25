// SPDX-License-Identifier: GPL-3.0-or-later

//! The map layers of an image for the viewer (task 246): `GET /api/v1/products/{id}/overlay`.
//!
//! The lines of the map (country borders with coastlines and lakes, the lines of states and provinces,
//! a latitude and longitude graticule) projected into the pixels of an original in its native
//! projection, as vectors; the viewer draws them over the zoom layer and never touches the image. The
//! map data is Natural Earth, public domain, 1:50 000 000; the credit travels with the answer.

use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::ErrorClass;
use swr_image::overlay::{GRID_STEPS, MAP_CREDIT, OverlayLookup};
use swr_image_proc::map::Layer;

use crate::enhance::failure;
use crate::error::ApiError;
use crate::products::{SourceBody, find, invalid, parameters, services};
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the map layers of a product.
pub const PRODUCT_OVERLAY_PATH: &str = "/api/v1/products/{id}/overlay";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LayerBody {
    /// `borders`, `states` or `grid`.
    id: &'static str,
    /// The lines: each is the flat list `[x0, y0, x1, y1, ...]` of the pixels of the image (a pixel
    /// centre is a whole number; a coordinate is rounded to a tenth of a pixel).
    lines: Vec<Vec<f32>>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OverlayBody {
    id: String,
    /// The image has a native navigation and the lines are projected.
    georeferenced: bool,
    /// Why it has not (a stable text), when it has not.
    #[serde(skip_serializing_if = "Option::is_none")]
    reason: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    width_px: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    height_px: Option<u32>,
    /// The degrees between two lines of the graticule.
    #[serde(skip_serializing_if = "Option::is_none")]
    grid_step_degrees: Option<u32>,
    /// Where the map data comes from.
    credit: &'static str,
    layers: Vec<LayerBody>,
    /// For a derived image (task 292): the source whose navigation it inherits.
    #[serde(skip_serializing_if = "Option::is_none")]
    navigation_from: Option<SourceBody>,
}

fn tenths(value: f32) -> f32 {
    (value * 10.0).round() / 10.0
}

/// `GET /api/v1/products/{id}/overlay?layers=borders,states,grid&gridStep=10`: the map layers of an
/// image, projected into its pixels; a derived image uses the navigation it inherits from its sources
/// (task 292) and names that source in `navigationFrom`. `layers` is a comma-separated list of `borders` (countries,
/// coastlines and lakes), `states` (states and provinces that are not borders) and `grid`; the default is
/// `borders`. `gridStep` is the degrees between two lines of the graticule, 1 to 30 (default 10). An
/// image with no native navigation, and a derived version that inherits none, answer `200` with
/// `georeferenced: false` and the reason (the viewer says so; nothing is drawn). A product that is not an image is `404
/// image.not_an_image`; an unknown layer or a step out of range is `400`.
pub(crate) async fn overlay(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let mut layers: Vec<Layer> = Vec::new();
    let mut step = 10_u32;
    let mut problems = Vec::new();
    let mut asked_layers = false;
    for (name, value) in parameters(raw.as_deref())? {
        match name.as_str() {
            "layers" if !asked_layers => {
                asked_layers = true;
                for item in value.split(',').filter(|i| !i.is_empty()) {
                    match Layer::from_id(item) {
                        Some(layer) if !layers.contains(&layer) => layers.push(layer),
                        Some(_) => {}
                        None => problems.push((
                            "layers",
                            "image.invalid_layers",
                            "A layer is borders, states or grid.",
                        )),
                    }
                }
            }
            "gridStep" => match value.parse::<u32>() {
                Ok(n) if GRID_STEPS.contains(&n) => step = n,
                _ => problems.push((
                    "gridStep",
                    "image.invalid_grid_step",
                    "The graticule step is a whole number of degrees from 1 to 30.",
                )),
            },
            _ => problems.push((
                "query",
                "image.unknown_parameter",
                "A parameter of the query is not known, or is repeated.",
            )),
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    if !asked_layers {
        layers.push(Layer::Borders);
    }
    let product = find(&context, &id).await?;
    let index = services(&context)?.index.clone();
    let for_index = product.clone();
    let found = tokio::task::spawn_blocking(move || index.overlay(&for_index, &layers, step))
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    let body = match found {
        OverlayLookup::NotAnImage => {
            return Err(ApiFailure::from(failure(
                "image.not_an_image",
                ErrorClass::NotFound,
                "This product is not an image.",
            )));
        }
        OverlayLookup::NotGeoreferenced(reason) => OverlayBody {
            id,
            georeferenced: false,
            reason: Some(reason),
            width_px: None,
            height_px: None,
            grid_step_degrees: None,
            credit: MAP_CREDIT,
            layers: Vec::new(),
            navigation_from: None,
        },
        OverlayLookup::Ready(geometry) => OverlayBody {
            id,
            georeferenced: true,
            reason: None,
            width_px: Some(geometry.width),
            height_px: Some(geometry.height),
            grid_step_degrees: Some(geometry.grid_step),
            credit: MAP_CREDIT,
            layers: geometry
                .layers
                .iter()
                .map(|(layer, lines)| LayerBody {
                    id: layer.id(),
                    lines: lines
                        .iter()
                        .map(|line| {
                            line.iter()
                                .flat_map(|&(x, y)| [tenths(x), tenths(y)])
                                .collect()
                        })
                        .collect(),
                })
                .collect(),
            navigation_from: geometry.navigation_from.as_ref().map(SourceBody::of),
        },
    };
    Ok(json_response(StatusCode::OK, &body))
}
