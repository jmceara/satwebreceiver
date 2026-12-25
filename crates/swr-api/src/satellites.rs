// SPDX-License-Identifier: GPL-3.0-or-later

//! The satellite resources (task 165): list the profiles with the selection, read one profile,
//! and select the satellite of a pipeline.
//!
//! The selection is stored in the `satellites` section of the configuration, so it is saved
//! through the configuration manager with the same revision (`ETag` / `If-Match`) conventions as
//! `PUT /api/v1/config/sections/{section}`; there is no second persistence mechanism.

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_config::{Applied, ConfigError, ConfigManager, Section, Settings, ValidationIssue};
use swr_satellite::{
    OperationalStatus, Overview, ProfileView, SatelliteManager, SelectionView, resolve,
};

use crate::config::{candidate, if_match, manager, with_etag};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the satellite list.
pub const SATELLITES_PATH: &str = "/api/v1/satellites";
/// Path of one satellite profile, with the identifier in the last segment.
pub const SATELLITE_PATH: &str = "/api/v1/satellites/{id}";
/// Path of the selection of one pipeline, with the pipeline identifier in the last segment.
pub const SATELLITE_SELECTION_PATH: &str = "/api/v1/satellites/selection/{pipeline}";

/// The services both resources need: the satellite manager and the configuration manager.
pub(crate) fn services(
    context: &ApiContext,
) -> Result<(&SatelliteManager, &std::sync::Arc<ConfigManager>), ApiFailure> {
    let satellites = context
        .satellites()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    Ok((satellites.as_ref(), manager(context)?))
}

fn failure(error: swr_satellite::SatelliteError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ListBody {
    revision: String,
    #[serde(flatten)]
    overview: Overview,
}

/// `GET /api/v1/satellites`: the profiles, the skipped sources, the ignored overrides, the
/// selection of every pipeline and the first-use suggestion. The entity tag is the revision to
/// send with a selection.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let (satellites, config) = services(&context)?;
    let snapshot = config.snapshot();
    let body = ListBody {
        revision: snapshot.revision().to_string(),
        overview: satellites.overview(&snapshot.settings().satellites),
    };
    Ok(with_etag(
        json_response(StatusCode::OK, &body),
        snapshot.revision(),
    ))
}

/// `GET /api/v1/satellites/{id}`: `404 satellite.unknown_profile` for an unknown identifier.
pub(crate) async fn detail(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let (satellites, config) = services(&context)?;
    let view: ProfileView = satellites
        .detail(&config.snapshot().settings().satellites, &id)
        .map_err(failure)?;
    Ok(json_response(StatusCode::OK, &view))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SelectRequest {
    profile_id: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SelectedBody {
    revision: String,
    selection: SelectionView,
    status: OperationalStatus,
    not_transmitting: bool,
    warnings: Vec<ValidationIssue>,
}

/// `PUT /api/v1/satellites/selection/{pipeline}` with `{"profileId": "..."}` and `If-Match`.
/// A satellite that is not transmitting can be selected; the answer says so.
pub(crate) async fn select(
    State(context): State<ApiContext>,
    Path(pipeline): Path<String>,
    headers: HeaderMap,
    JsonBody(request): JsonBody<SelectRequest>,
) -> Result<Response, ApiFailure> {
    let (satellites, config) = services(&context)?;
    let expected = if_match(&headers)?;
    let selected = satellites
        .select(
            &config.snapshot().settings().satellites,
            &pipeline,
            &request.profile_id,
        )
        .map_err(failure)?;
    let values = serde_json::to_value(&selected.satellites)
        .map_err(|_| ApiFailure::api(ApiError::MalformedBody))?;
    let document = candidate(config, Section::Satellites.key(), values)?;
    let applied = config
        .apply_document(expected, &document)
        .map_err(|error: ConfigError| ApiFailure::from(swr_core::Error::from(error)))?;
    let (revision, warnings) = match applied {
        Applied::Unchanged(revision) => (revision, Vec::new()),
        Applied::Changed {
            revision, warnings, ..
        } => (revision, warnings),
    };
    let snapshot = config.snapshot();
    let settings: &Settings = snapshot.settings();
    let body = SelectedBody {
        revision: revision.to_string(),
        selection: resolve(satellites.catalog(), &settings.satellites, &pipeline),
        status: selected.status,
        not_transmitting: selected.not_transmitting(),
        warnings,
    };
    Ok(with_etag(json_response(StatusCode::OK, &body), revision))
}
