// SPDX-License-Identifier: GPL-3.0-or-later

//! Extractor for JSON request bodies. Endpoints that take a body use it, so that a body over the
//! limit or not valid for the endpoint always answers in the error format.

use axum::body::Bytes;
use axum::extract::{FromRequest, Request};
use axum::http::StatusCode;
use serde::de::DeserializeOwned;

use crate::error::ApiError;
use crate::response::ApiFailure;

/// The body of a request, read within the size limit and parsed as JSON into `T`.
///
/// The media type is checked before routing (`application/json`, 415), and the size limit is
/// the one of the router (`ApiLimits::max_body_bytes`, 413). A body that is not valid JSON, or
/// does not fit `T`, is `api.malformed_body` (400); the parser's message is never returned
/// because it can describe internals.
#[derive(Debug)]
pub struct JsonBody<T>(pub T);

impl<S, T> FromRequest<S> for JsonBody<T>
where
    S: Send + Sync,
    T: DeserializeOwned,
{
    type Rejection = ApiFailure;

    async fn from_request(request: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = Bytes::from_request(request, state)
            .await
            .map_err(|rejection| {
                if rejection.status() == StatusCode::PAYLOAD_TOO_LARGE {
                    ApiFailure::api(ApiError::BodyTooLarge)
                } else {
                    ApiFailure::api(ApiError::MalformedBody)
                }
            })?;
        serde_json::from_slice(&bytes)
            .map(JsonBody)
            .map_err(|_| ApiFailure::api(ApiError::MalformedBody))
    }
}
