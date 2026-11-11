// SPDX-License-Identifier: GPL-3.0-or-later

//! Request identifiers, JSON responses and the error response of the API
//! (`docs/architecture/api-conventions.md#errors`).

use std::hash::{BuildHasher, Hasher, RandomState};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use swr_core::ErrorClass;

use crate::error::{ApiError, status_for_class};

/// Identifier of one request, a 26-character ULID-style text: 48 bits of time and 80 bits of
/// noise. It correlates the response with the log; it is not a secret.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(String);

const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

impl RequestId {
    /// A new identifier, unique within the process and practically unique across processes.
    #[must_use]
    pub fn generate() -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            & 0xFFFF_FFFF_FFFF;
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        // `RandomState` is seeded by the operating system once per thread; two hashers over the
        // counter give the noise bits.
        let noise = |salt: u64| {
            let mut hasher = RandomState::new().build_hasher();
            hasher.write_u64(count);
            hasher.write_u64(salt);
            hasher.finish()
        };
        let value = (u128::from(millis) << 80)
            | (u128::from(noise(1) >> 16) << 32)
            | u128::from((noise(2) >> 32) as u32);
        let mut text = String::with_capacity(26);
        // 26 characters of 5 bits cover 130 bits; the first character carries the top 3 bits.
        for index in (0..26).rev() {
            let digit = ((value >> (index * 5)) & 0x1F) as usize;
            text.push(char::from(CROCKFORD.get(digit).copied().unwrap_or(b'0')));
        }
        Self(text)
    }

    /// The identifier text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The identifier as a header value.
    #[must_use]
    pub fn header_value(&self) -> HeaderValue {
        HeaderValue::from_str(&self.0).unwrap_or_else(|_| HeaderValue::from_static("invalid"))
    }
}

/// A failed request: the error of the model and the status to answer with.
///
/// Handlers return it (`Result<_, ApiFailure>`); the response is completed by the envelope with
/// the request identifier, and the internal detail goes to the log only.
#[derive(Debug, Clone)]
pub struct ApiFailure {
    pub(crate) error: Arc<swr_core::Error>,
    pub(crate) status: StatusCode,
}

impl ApiFailure {
    /// A failure of a protocol-level error, with the status fixed by the conventions.
    #[must_use]
    pub fn api(error: ApiError) -> Self {
        let status = error.status();
        Self {
            error: Arc::new(error.into()),
            status,
        }
    }

    /// The status the response carries.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        self.status
    }

    /// The error of the model.
    #[must_use]
    pub fn error(&self) -> &swr_core::Error {
        &self.error
    }
}

impl From<swr_core::Error> for ApiFailure {
    /// The status is the one of the error class.
    fn from(error: swr_core::Error) -> Self {
        let status = status_for_class(error.class());
        Self {
            error: Arc::new(error),
            status,
        }
    }
}

impl From<ApiError> for ApiFailure {
    fn from(error: ApiError) -> Self {
        Self::api(error)
    }
}

impl IntoResponse for ApiFailure {
    /// A response with no body that carries the failure; the envelope renders the body, because
    /// only it knows the request identifier.
    fn into_response(self) -> Response {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = self.status;
        response.extensions_mut().insert(self);
        response
    }
}

#[derive(Serialize)]
struct ErrorEnvelope<'a> {
    error: ErrorBody<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorBody<'a> {
    code: &'a str,
    class: &'static str,
    message: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<FieldBody<'a>>,
}

#[derive(Serialize)]
struct FieldBody<'a> {
    field: &'a str,
    code: &'a str,
    message: &'a str,
}

/// Message of every `internal` error: the cause is in the log, found through the request
/// identifier, and never in the response.
pub(crate) const INTERNAL_MESSAGE: &str =
    "An internal error occurred. Check the log with the request identifier.";

/// Content type of every JSON body.
pub(crate) const JSON_CONTENT_TYPE: &str = "application/json; charset=utf-8";

/// A JSON response with the given status.
pub(crate) fn json_response<T: Serialize>(status: StatusCode, value: &T) -> Response {
    match serde_json::to_vec(value) {
        Ok(bytes) => {
            let mut response = Response::new(Body::from(bytes));
            *response.status_mut() = status;
            response.headers_mut().insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static(JSON_CONTENT_TYPE),
            );
            response
        }
        // Serializing a plain data structure does not fail; if it ever does, the client gets an
        // empty 500 and the envelope turns it into the error body.
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// The error response with its body: the JSON error object, `Retry-After` when known.
pub(crate) fn error_response(failure: &ApiFailure, id: &RequestId) -> Response {
    let error = failure.error();
    let internal = error.class() == ErrorClass::Internal;
    let body = ErrorEnvelope {
        error: ErrorBody {
            code: error.code(),
            class: error.class().as_str(),
            message: if internal {
                INTERNAL_MESSAGE
            } else {
                error.message()
            },
            request_id: id.as_str(),
            fields: error
                .fields()
                .iter()
                .filter(|_| !internal)
                .map(|f| FieldBody {
                    field: &f.field,
                    code: f.code,
                    message: &f.message,
                })
                .collect(),
        },
    };
    let mut response = json_response(failure.status(), &body);
    if let Some(seconds) = error.retry_after_seconds() {
        response
            .headers_mut()
            .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use swr_core::FieldError;

    #[test]
    fn request_ids_have_26_crockford_characters_and_do_not_repeat() {
        let mut seen = HashSet::new();
        for _ in 0..2000 {
            let id = RequestId::generate();
            assert_eq!(id.as_str().len(), 26);
            assert!(
                id.as_str().bytes().all(|b| CROCKFORD.contains(&b)),
                "{}",
                id.as_str()
            );
            assert!(seen.insert(id.as_str().to_owned()));
        }
    }

    #[test]
    fn request_ids_sort_by_creation_time() {
        let first = RequestId::generate();
        std::thread::sleep(std::time::Duration::from_millis(3));
        let second = RequestId::generate();
        assert!(first.as_str() < second.as_str());
    }

    #[test]
    fn failure_status_follows_the_class() {
        let error = swr_core::Error::new("sdr", "sdr.device_busy", ErrorClass::Conflict, "Busy.");
        assert_eq!(ApiFailure::from(error).status(), StatusCode::CONFLICT);
        assert_eq!(
            ApiFailure::api(ApiError::MethodNotAllowed).status(),
            StatusCode::METHOD_NOT_ALLOWED
        );
    }

    #[tokio::test]
    async fn error_body_has_the_documented_shape() {
        let error = swr_core::Error::new(
            "config",
            "config.invalid_value",
            ErrorClass::InvalidInput,
            "The sample rate is not supported by this device.",
        )
        .with_detail("secret detail")
        .with_field(FieldError {
            field: "sampleRateSps".to_owned(),
            code: "config.out_of_range",
            message: "Out of range.".to_owned(),
        });
        let id = RequestId::generate();
        let response = error_response(&ApiFailure::from(error), &id);
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers().get(header::CONTENT_TYPE).unwrap(),
            JSON_CONTENT_TYPE
        );
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let text = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(!text.contains("secret detail"));
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["error"]["code"], "config.invalid_value");
        assert_eq!(value["error"]["class"], "invalid_input");
        assert_eq!(value["error"]["requestId"], id.as_str());
        assert_eq!(value["error"]["fields"][0]["field"], "sampleRateSps");
        assert_eq!(value["error"]["fields"][0]["code"], "config.out_of_range");
    }

    #[tokio::test]
    async fn fields_are_omitted_when_there_is_no_validation_problem() {
        let id = RequestId::generate();
        let response = error_response(&ApiFailure::api(ApiError::NotFound), &id);
        let bytes = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(value["error"].get("fields").is_none());
    }

    #[test]
    fn retry_after_is_sent_when_known() {
        let error = swr_core::Error::new(
            "core",
            "core.busy",
            ErrorClass::TemporarilyUnavailable,
            "Busy.",
        )
        .with_retry_after_seconds(7);
        let response = error_response(&ApiFailure::from(error), &RequestId::generate());
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "7");
        let none = error_response(&ApiFailure::api(ApiError::NotFound), &RequestId::generate());
        assert!(none.headers().get(header::RETRY_AFTER).is_none());
    }
}
