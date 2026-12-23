// SPDX-License-Identifier: GPL-3.0-or-later

//! The saved filters of the text search (task 378): `GET` and `POST /api/v1/text-search/filters`,
//! `GET`, `PUT` and `DELETE /api/v1/text-search/filters/{id}`. A user has at most 50, each at most
//! 64 KB, with a name that is unique for the user; they see and change only their own, and the
//! filter of another user is `404`, as if it did not exist. Only the permission to view the text
//! search is needed: a saved filter is a note of the user's own, not data of the station.
//!
//! The definition is checked like a query when it is saved (fields, operators, values, limits), so
//! a filter that is stored is one the search accepts today.

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use serde_json::Value;
use swr_auth::Principal;
use swr_core::ErrorClass;
use swr_storage::text_filters::{self, MAX_DEFINITION_BYTES, MAX_NAME_CHARS, Saved, SavedFilter};

use super::request::{self, Refusal, SavedRequest};
use super::{owner, refusal, services};
use crate::json::JsonBody;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FilterBody {
    id: i64,
    name: String,
    source: String,
    definition: Value,
    created_at: String,
    updated_at: String,
}

fn body(filter: &SavedFilter) -> FilterBody {
    FilterBody {
        id: filter.id,
        name: filter.name.clone(),
        source: filter.source.clone(),
        definition: serde_json::from_str(&filter.definition).unwrap_or(Value::Null),
        created_at: format_time(filter.created_at),
        updated_at: format_time(filter.updated_at),
    }
}

#[derive(Serialize)]
struct ListBody {
    filters: Vec<FilterBody>,
}

fn not_found() -> ApiFailure {
    refusal(
        "textsearch.not_found",
        ErrorClass::NotFound,
        "There is no such saved filter.",
    )
}

fn parse_id(text: &str) -> Result<i64, ApiFailure> {
    text.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(not_found)
}

/// The name and the definition of a request, after checking them.
fn checked(request: &SavedRequest) -> Result<(String, &'static str, String), ApiFailure> {
    let name = request.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        return Err(Refusal::from_parts(
            "textsearch.invalid_name",
            "The name is 1 to 80 characters without control characters.",
            "name",
        )
        .into());
    }
    let search = request::search(
        &request.source,
        request.filter.as_ref(),
        request.columns.as_deref(),
        &request.sort,
    )?;
    request::page(None, request.page_size)?;
    let definition = serde_json::json!({
        "filter": request.filter,
        "columns": request.columns,
        "sort": request.sort,
        "pageSize": request.page_size,
    });
    let text = definition.to_string();
    if text.len() > MAX_DEFINITION_BYTES {
        return Err(refusal(
            "textsearch.definition_too_large",
            ErrorClass::InvalidInput,
            "The saved filter is larger than allowed.",
        ));
    }
    Ok((name.to_owned(), search.source.key(), text))
}

fn saved(result: Saved, status: StatusCode) -> Result<Response, ApiFailure> {
    match result {
        Saved::Stored(filter) => Ok(json_response(status, &body(&filter))),
        Saved::NameTaken => Err(refusal(
            "textsearch.filter_name_taken",
            ErrorClass::Conflict,
            "You already have a saved filter with this name.",
        )),
        Saved::LimitReached => Err(refusal(
            "textsearch.filter_limit",
            ErrorClass::ResourceLimitExceeded,
            "You have reached the number of saved filters allowed. Delete one first.",
        )),
        Saved::NotFound => Err(not_found()),
    }
}

/// `GET /api/v1/text-search/filters`.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let filters = text_filters::list(&services.database, owner(principal.as_ref()))
        .await
        .map_err(database_failure)?;
    Ok(json_response(
        StatusCode::OK,
        &ListBody {
            filters: filters.iter().map(body).collect(),
        },
    ))
}

/// `POST /api/v1/text-search/filters`.
pub(crate) async fn create(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    JsonBody(request): JsonBody<SavedRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let (name, source, definition) = checked(&request)?;
    let result = text_filters::create(
        &services.database,
        owner(principal.as_ref()),
        &name,
        source,
        &definition,
    )
    .await
    .map_err(database_failure)?;
    saved(result, StatusCode::CREATED)
}

/// `GET /api/v1/text-search/filters/{id}`.
pub(crate) async fn get(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_id(&id)?;
    let found = text_filters::get(&services.database, owner(principal.as_ref()), id)
        .await
        .map_err(database_failure)?;
    found
        .map(|filter| json_response(StatusCode::OK, &body(&filter)))
        .ok_or_else(not_found)
}

/// `PUT /api/v1/text-search/filters/{id}`.
pub(crate) async fn replace(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
    JsonBody(request): JsonBody<SavedRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_id(&id)?;
    let (name, source, definition) = checked(&request)?;
    let result = text_filters::replace(
        &services.database,
        owner(principal.as_ref()),
        id,
        &name,
        source,
        &definition,
    )
    .await
    .map_err(database_failure)?;
    saved(result, StatusCode::OK)
}

/// `DELETE /api/v1/text-search/filters/{id}`.
pub(crate) async fn delete(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let id = parse_id(&id)?;
    let removed = text_filters::delete(&services.database, owner(principal.as_ref()), id)
        .await
        .map_err(database_failure)?;
    if !removed {
        return Err(not_found());
    }
    let mut response = Response::new(axum::body::Body::empty());
    *response.status_mut() = StatusCode::NO_CONTENT;
    Ok(response)
}
