// SPDX-License-Identifier: GPL-3.0-or-later

//! The satellites a beginner can choose from the registered place of the station (task 440, ADR-046).
//!
//! `GET /api/v1/antenna/satellites`: every built-in satellite with its elevation, whether it can be received, the reason when
//! not, and the best one. The rule is `swr_satellite::offer`. A station without a place answers `located: false` and no best
//! one. The place itself is never part of the answer, and is never taken from the address of the request.

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_satellite::{LOWEST_RECEIVABLE_ELEVATION_DEG, best, offer};

use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the resource.
pub const SATELLITE_OFFER_PATH: &str = "/api/v1/antenna/satellites";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody {
    id: String,
    name: String,
    /// Degrees above the horizon; `null` without a place or for a satellite that passes.
    elevation_deg: Option<f64>,
    receivable: bool,
    /// `notTransmitting`, `testingPasses`, `belowHorizon`, `onHorizon`, `testingLargeDish` or `testing`; `null` when receivable.
    reason: Option<&'static str>,
    /// It can be received and sits low: the station needs a clear horizon.
    needs_clear_horizon: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OfferBody {
    /// Whether the place of the station is registered.
    located: bool,
    lowest_elevation_deg: f64,
    /// The highest one that can be received; `null` without a place or when there is none.
    best: Option<String>,
    /// The ones that can be received first.
    satellites: Vec<SatelliteBody>,
}

/// `GET /api/v1/antenna/satellites`.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let (satellites, config) = crate::satellites::services(&context)?;
    let place = config.snapshot().settings().antenna.station_location();
    let offered = offer(satellites.catalog().profiles(), place.as_ref());
    let body = OfferBody {
        located: place.is_some(),
        lowest_elevation_deg: LOWEST_RECEIVABLE_ELEVATION_DEG,
        best: best(&offered).map(|s| s.id.clone()),
        satellites: offered
            .into_iter()
            .map(|s| SatelliteBody {
                receivable: s.refusal.is_none(),
                reason: s.refusal.map(swr_satellite::OfferRefusal::name),
                needs_clear_horizon: s.needs_clear_horizon(),
                elevation_deg: s.elevation_deg,
                id: s.id,
                name: s.name,
            })
            .collect(),
    };
    Ok(json_response(StatusCode::OK, &body))
}
