// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface preferences of a user (task 407, ADR-044 decision 4): the dashboard style, theme,
//! density, menu variant and the layout of each style, kept by the server so a choice follows the
//! person to every device.
//!
//! `GET /api/v1/preferences/ui` is public because the sign-in page needs the theme of the station:
//! it answers `{revision, updatedAt, preferences, defaults}` with `ETag: "<revision>"`. `defaults`
//! are the five administrator defaults (`interface.*` of the configuration). Signed out, `revision`,
//! `updatedAt` and `preferences` are `null` and only `defaults` is meaningful; signed in without a
//! document, `revision` is 0 and `preferences` is `null`.
//!
//! `PUT /api/v1/preferences/ui` needs a signed-in user, the whole document as the body and
//! `If-Match` with the revision it was based on (`"0"` creates). A stale revision is
//! `409 preferences.stale_revision` with the current document; an invalid document is `400
//! preferences.invalid` with one `fields` entry for each problem. There is no user identifier in the
//! request: the session's user is the only one that can be read or written, administrators included.
//! The document holds no secret and is bounded (48 KiB); the server logs that it was saved, never
//! its content.

mod validate;

use std::time::SystemTime;

use axum::Extension;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_auth::Principal;
use swr_core::{ErrorClass, FieldError};
use swr_storage::db::Database;
use swr_storage::ui_preferences::{self, PutOutcome};

use crate::auth::token_of;
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::database_failure;
use crate::response::RequestId;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the interface preferences of the signed-in user.
pub const PREFERENCES_UI_PATH: &str = "/api/v1/preferences/ui";
/// Why the read is public: the sign-in page needs the theme of the station; signed out it carries
/// only the five administrator defaults.
pub const PREFERENCES_UI_PUBLIC: &str =
    "gives the sign-in page the administrator defaults; a user's own document needs the session";

/// The store, for the resources.
#[derive(Clone)]
pub(crate) struct PreferencesServices {
    pub(crate) database: Database,
}

fn services(context: &ApiContext) -> Result<&PreferencesServices, ApiFailure> {
    context
        .ui_preferences()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Defaults {
    dashboard_style: String,
    dashboard_preset: String,
    theme: String,
    density: String,
    menu_variant: String,
}

fn defaults_of(context: &ApiContext) -> Defaults {
    let interface = context
        .config()
        .manager
        .as_ref()
        .map_or_else(swr_config::Interface::default, |manager| {
            manager.snapshot().settings().interface.clone()
        });
    Defaults {
        dashboard_style: interface.dashboard_style,
        dashboard_preset: interface.dashboard_preset,
        theme: interface.theme,
        density: interface.density,
        menu_variant: interface.menu_variant,
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReadBody {
    revision: Option<i64>,
    updated_at: Option<String>,
    preferences: Option<Value>,
    defaults: Defaults,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SavedBody {
    revision: i64,
    updated_at: String,
}

fn etag(revision: i64) -> HeaderValue {
    HeaderValue::from_str(&format!("\"{revision}\""))
        .unwrap_or_else(|_| HeaderValue::from_static("\"0\""))
}

/// The user of the request and the creation time of the user, when signed in.
async fn user_of(
    context: &ApiContext,
    headers: &HeaderMap,
) -> Result<Option<(i64, SystemTime)>, ApiFailure> {
    let Some(auth) = context.auth() else {
        return Ok(None);
    };
    if !auth.is_active() {
        return Ok(None);
    }
    let Some(token) = token_of(headers) else {
        return Ok(None);
    };
    let principal = auth
        .session(&token)
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    match principal {
        Some(principal) => created_at(context, principal.user_id)
            .await
            .map(|at| at.map(|at| (principal.user_id, at))),
        None => Ok(None),
    }
}

async fn created_at(context: &ApiContext, user_id: i64) -> Result<Option<SystemTime>, ApiFailure> {
    let Some(auth) = context.auth() else {
        return Ok(None);
    };
    let users = auth
        .list_users()
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    Ok(users
        .iter()
        .find(|user| user.id == user_id)
        .map(|user| user.created_at))
}

/// What a stored document becomes for the interface: `None` when it is newer than this build
/// understands (it is kept, not overwritten, until the user saves), the document upgraded to the
/// current version otherwise. Version 1 is the only one so far, so no step exists yet; a later
/// version adds its step here.
fn readable(json: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(json).ok()?;
    let version = value.get("schemaVersion").and_then(Value::as_u64)?;
    (version <= validate::SCHEMA_VERSION).then_some(value)
}

/// `GET /api/v1/preferences/ui`.
pub(crate) async fn get(
    State(context): State<ApiContext>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let defaults = defaults_of(&context);
    let Some((user_id, created)) = user_of(&context, &headers).await? else {
        return Ok(json_response(
            StatusCode::OK,
            &ReadBody {
                revision: None,
                updated_at: None,
                preferences: None,
                defaults,
            },
        ));
    };
    let stored = ui_preferences::get(&services(&context)?.database, user_id, created)
        .await
        .map_err(database_failure)?;
    let (revision, body) = match stored {
        Some(stored) => (
            stored.revision,
            ReadBody {
                revision: Some(stored.revision),
                updated_at: Some(format_time(stored.updated_at)),
                preferences: readable(&stored.json),
                defaults,
            },
        ),
        None => (
            0,
            ReadBody {
                revision: Some(0),
                updated_at: None,
                preferences: None,
                defaults,
            },
        ),
    };
    let mut response = json_response(StatusCode::OK, &body);
    response.headers_mut().insert(header::ETAG, etag(revision));
    Ok(response)
}

fn invalid(problems: &[validate::Problem]) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "preferences",
        "preferences.invalid",
        ErrorClass::InvalidInput,
        "The preferences are not valid.",
    );
    for problem in problems {
        error = error.with_field(FieldError {
            field: problem.path.clone(),
            code: problem.code,
            message: format!("{}: {}", problem.path, problem.code.replace('_', " ")),
        });
    }
    ApiFailure::from(error)
}

fn if_match(headers: &HeaderMap) -> Result<i64, ApiFailure> {
    headers
        .get(header::IF_MATCH)
        .ok_or_else(|| ApiFailure::api(ApiError::PreconditionRequired))?
        .to_str()
        .ok()
        .and_then(|text| text.trim().trim_matches('"').parse::<i64>().ok())
        .filter(|revision| *revision >= 0)
        .ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))
}

/// `PUT /api/v1/preferences/ui`.
pub(crate) async fn put(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    request_id: Option<Extension<RequestId>>,
    headers: HeaderMap,
    JsonBody(document): JsonBody<Value>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let expected = if_match(&headers)?;
    let problems = validate::check(&document);
    if !problems.is_empty() {
        return Err(invalid(&problems));
    }
    // Only a signed-in user has a document of their own; with authentication off there is none.
    let Some(Extension(principal)) = principal else {
        return Err(ApiFailure::api(ApiError::NotImplemented));
    };
    let Some(created) = created_at(&context, principal.user_id).await? else {
        return Err(ApiFailure::api(ApiError::NotFound));
    };
    let json = serde_json::to_string(&document).map_err(|_| ApiFailure::api(ApiError::Internal))?;
    let outcome = ui_preferences::put(
        &services.database,
        principal.user_id,
        created,
        expected,
        json,
        SystemTime::now(),
    )
    .await
    .map_err(database_failure)?;
    match outcome {
        PutOutcome::Stored {
            revision,
            updated_at,
        } => {
            swr_logging::security!(
                info,
                user = principal.name.as_str(),
                revision = revision,
                "interface preferences saved"
            );
            let mut response = json_response(
                StatusCode::OK,
                &SavedBody {
                    revision,
                    updated_at: format_time(updated_at),
                },
            );
            response.headers_mut().insert(header::ETAG, etag(revision));
            Ok(response)
        }
        PutOutcome::Stale(current) => Ok(stale_response(
            current.as_ref(),
            request_id.as_ref().map_or("", |Extension(id)| id.as_str()),
        )),
    }
}

/// The `409` answer: the error of the conventions and the current document, so the client can join
/// its own changes to it and send again.
fn stale_response(current: Option<&ui_preferences::Stored>, request_id: &str) -> Response {
    let revision = current.map_or(0, |current| current.revision);
    let body = serde_json::json!({
        "error": {
            "code": "preferences.stale_revision",
            "class": ErrorClass::Conflict.as_str(),
            "message": "The preferences were changed since they were read.",
            "requestId": request_id,
        },
        "revision": revision,
        "updatedAt": current.map(|current| format_time(current.updated_at)),
        "preferences": current.and_then(|current| readable(&current.json)),
    });
    let mut response = json_response(StatusCode::CONFLICT, &body);
    response.headers_mut().insert(header::ETAG, etag(revision));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_document_is_not_read_and_the_current_or_an_older_one_is() {
        assert!(readable(r#"{"schemaVersion":2}"#).is_none());
        assert!(readable(r#"{"schemaVersion":1,"theme":"dark"}"#).is_some());
        assert!(readable("not json").is_none());
        assert!(readable(r#"{"theme":"dark"}"#).is_none());
    }

    #[test]
    fn the_precondition_is_a_revision_with_or_without_quotes() {
        let mut headers = HeaderMap::new();
        assert!(if_match(&headers).is_err());
        headers.insert(header::IF_MATCH, HeaderValue::from_static("\"3\""));
        assert_eq!(if_match(&headers).unwrap(), 3);
        headers.insert(header::IF_MATCH, HeaderValue::from_static("0"));
        assert_eq!(if_match(&headers).unwrap(), 0);
        headers.insert(header::IF_MATCH, HeaderValue::from_static("-1"));
        assert!(if_match(&headers).is_err());
    }
}
