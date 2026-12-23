// SPDX-License-Identifier: GPL-3.0-or-later

//! The token, the status and the satellites of the external API.

use axum::Extension;
use axum::extract::{Path, RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_auth::ApiPrincipal;
use swr_satellite::{OperationalStatus, Orbit, Polarization, ProfileView};

use super::common::{Collection, Paging, UNKNOWN, invalid, no_parameters, not_found, pairs};
use crate::config::manager;
use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TokenBody {
    name: String,
    scopes: Vec<&'static str>,
    expires_at: Option<String>,
}

/// `GET /token`: the name, scopes and expiry of the token the request used. Any valid token.
pub(super) async fn token(
    State(context): State<ApiContext>,
    Extension(principal): Extension<ApiPrincipal>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let auth = context
        .auth()
        .ok_or_else(|| ApiFailure::api(ApiError::Internal))?;
    let own = auth
        .list_api_tokens(Some(principal.user_id))
        .await
        .map_err(|error| ApiFailure::from(swr_core::Error::from(error)))?;
    let expires_at = own
        .iter()
        .find(|info| info.id == principal.token_id)
        .map(|info| format_time(info.expires_at));
    Ok(json_response(
        StatusCode::OK,
        &TokenBody {
            name: principal.name,
            scopes: principal.scopes.names(),
            expires_at,
        },
    ))
}

/// `GET /status`: the state of the station, its version and its times.
pub(super) async fn status(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    Ok(json_response(StatusCode::OK, &context.external_status()))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TransmissionBody {
    id: String,
    /// The frequency in effect, in hertz: an override of the operator when there is one.
    frequency_hz: u64,
    polarization: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SatelliteBody {
    id: String,
    name: String,
    operator: String,
    /// `geostationary` or `other`.
    orbit_type: &'static str,
    /// East positive, for a geostationary satellite; `null` for another orbit.
    longitude_deg: Option<f64>,
    status: &'static str,
    /// Some pipeline of the station has selected it.
    selected: bool,
    transmissions: Vec<TransmissionBody>,
}

const fn polarization(value: Polarization) -> &'static str {
    match value {
        Polarization::Horizontal => "horizontal",
        Polarization::Vertical => "vertical",
        Polarization::RightHandCircular => "right-hand-circular",
        Polarization::LeftHandCircular => "left-hand-circular",
    }
}

const fn operational(value: OperationalStatus) -> &'static str {
    match value {
        OperationalStatus::Transmitting => "transmitting",
        OperationalStatus::Standby => "standby",
        OperationalStatus::NotTransmitting => "not-transmitting",
        OperationalStatus::Decommissioned => "decommissioned",
    }
}

impl From<&ProfileView> for SatelliteBody {
    fn from(view: &ProfileView) -> Self {
        let profile = &view.profile;
        let (orbit_type, longitude_deg) = match &profile.orbit {
            Orbit::Geostationary { longitude_degrees } => {
                ("geostationary", Some(longitude_degrees.value))
            }
            Orbit::Other { .. } => ("other", None),
        };
        Self {
            id: profile.id.clone(),
            name: profile.name.clone(),
            operator: profile.operator.clone(),
            orbit_type,
            longitude_deg,
            status: operational(profile.status.value),
            selected: !view.selected_by.is_empty(),
            transmissions: view
                .effective_transmissions
                .iter()
                .map(|t| TransmissionBody {
                    id: t.id.clone(),
                    frequency_hz: t.frequency_hz,
                    polarization: profile
                        .transmission(&t.id)
                        .map_or("horizontal", |own| polarization(own.polarization)),
                })
                .collect(),
        }
    }
}

/// `GET /satellites`: the profiles, by identifier.
pub(super) async fn satellites(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let mut paging = Paging::default();
    let mut problems = Vec::new();
    for (name, value) in pairs(raw.as_deref(), &[])? {
        if !paging.read(&name, &value, &mut problems) {
            problems.push(UNKNOWN);
        }
    }
    if !problems.is_empty() {
        return Err(invalid(problems));
    }
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let config = manager(&context)?;
    let overview = satellites.overview(&config.snapshot().settings().satellites);
    let total = u64::try_from(overview.profiles.len()).unwrap_or(u64::MAX);
    let skip = usize::try_from(paging.offset).unwrap_or(usize::MAX);
    let items: Vec<SatelliteBody> = overview
        .profiles
        .iter()
        .skip(skip)
        .take(usize::try_from(paging.limit).unwrap_or(0))
        .map(SatelliteBody::from)
        .collect();
    let next_cursor = paging.next(items.len(), total);
    Ok(json_response(
        StatusCode::OK,
        &Collection { items, next_cursor },
    ))
}

/// `GET /satellites/{id}`.
pub(super) async fn satellite(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let config = manager(&context)?;
    let view = satellites
        .detail(&config.snapshot().settings().satellites, &id)
        .map_err(|_| not_found())?;
    Ok(json_response(StatusCode::OK, &SatelliteBody::from(&view)))
}
