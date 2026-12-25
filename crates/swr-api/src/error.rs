// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Web API and the mapping of error classes to HTTP statuses.
//!
//! The error body is defined in `docs/architecture/api-conventions.md#errors`.

use axum::http::StatusCode;
use swr_core::ErrorClass;

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "api.not_implemented",
    "api.not_found",
    "api.method_not_allowed",
    "api.request_timeout",
    "api.body_too_large",
    "api.unsupported_media_type",
    "api.malformed_body",
    "api.precondition_required",
    "api.restart_unsupported",
    "api.host_not_allowed",
    "api.origin_not_allowed",
    "api.headers_too_large",
    "api.query_too_long",
    "api.internal_error",
    "api.ws_handshake_invalid",
    "api.ws_connection_limit",
    "api.stream_limit",
    "api.rescan_in_progress",
    "api.rescan_rate_limited",
    "api.device_owned_by_pipeline",
    "api.field_required",
    "api.rate_limited",
    "api.sign_in_throttled",
    "api.accounts_unavailable",
    // The messages of the WebSocket protocol (`ws::WS_ERROR_CODES`).
    "api.ws_malformed_message",
    "api.ws_unknown_type",
    "api.ws_unknown_field",
    "api.ws_rate_limited",
    "api.ws_unknown_channel",
    "api.ws_binary_not_supported",
    "api.ws_subscription_limit",
    "api.ws_already_subscribed",
    "api.ws_not_subscribed",
    "api.ws_message_too_big",
    "api.ws_too_many_violations",
    "api.ws_field_required",
    "api.ws_field_invalid",
];

/// Errors of the Web API.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The module does not exist yet in this version.
    #[error("the Web API is not implemented")]
    NotImplemented,
    /// The path does not name an API resource.
    #[error("no API resource at this path")]
    NotFound,
    /// The resource does not support the method.
    #[error("method not allowed for this resource")]
    MethodNotAllowed,
    /// The request took longer than the limit.
    #[error("the request exceeded the duration limit")]
    RequestTimeout,
    /// The body is larger than the limit.
    #[error("the request body exceeds the size limit")]
    BodyTooLarge,
    /// The body is not `application/json`.
    #[error("the request body is not application/json")]
    UnsupportedMediaType,
    /// The body is not valid for the endpoint.
    #[error("the request body is malformed")]
    MalformedBody,
    /// The request needs a precondition header (`If-Match`).
    #[error("the request needs the If-Match header")]
    PreconditionRequired,
    /// This installation cannot restart the application (no service manager brings it back).
    #[error("the application cannot be restarted from the interface")]
    RestartUnsupported,
    /// The `Host` header is not in the allow-list.
    #[error("the Host header is not allowed")]
    HostNotAllowed,
    /// The `Origin` header is missing or not in the allow-list.
    #[error("the Origin header is missing or not allowed")]
    OriginNotAllowed,
    /// The request headers are larger than the limit.
    #[error("the request headers exceed the size limit")]
    HeadersTooLarge,
    /// The query string is longer than the limit (task 119).
    #[error("the query string exceeds the size limit")]
    QueryTooLong,
    /// The request is not a valid WebSocket upgrade.
    #[error("the request is not a valid WebSocket handshake")]
    WebSocketHandshakeInvalid,
    /// The WebSocket connection limit is reached, or the application is stopping.
    #[error("the WebSocket connection limit is reached")]
    WebSocketConnectionLimit,
    /// The limit of event streams of a token, or in all, is reached (task 365).
    #[error("the event stream limit is reached")]
    StreamLimit,
    /// A rescan of the SDR devices was asked while another one runs.
    #[error("a device rescan is already in progress")]
    RescanInProgress,
    /// A rescan of the SDR devices was asked too soon after the last one.
    #[error("a device rescan was made too recently")]
    RescanRateLimited,
    /// A command on an SDR device that a running pipeline instance reads (task 159).
    #[error("the SDR device is used by a running pipeline")]
    DeviceOwnedByPipeline,
    /// A request without a field the operation needs (task 159); `fields` names them.
    #[error("a required field is missing")]
    FieldRequired,
    /// The client sent more requests of this class than its rate allows (task 121).
    #[error("the request rate limit is reached")]
    RateLimited,
    /// Too many failed sign-in attempts from this address or for this user name (task 121).
    #[error("sign-in attempts are throttled")]
    SignInThrottled,
    /// The accounts of the station cannot be read: nobody is let in until they can (task 451).
    #[error("the accounts store cannot be read")]
    AccountsUnavailable,
    /// Unexpected failure while serving the request.
    #[error("internal error while serving the request")]
    Internal,
}

impl ApiError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotImplemented => "api.not_implemented",
            Self::NotFound => "api.not_found",
            Self::MethodNotAllowed => "api.method_not_allowed",
            Self::RequestTimeout => "api.request_timeout",
            Self::BodyTooLarge => "api.body_too_large",
            Self::UnsupportedMediaType => "api.unsupported_media_type",
            Self::MalformedBody => "api.malformed_body",
            Self::PreconditionRequired => "api.precondition_required",
            Self::RestartUnsupported => "api.restart_unsupported",
            Self::HostNotAllowed => "api.host_not_allowed",
            Self::OriginNotAllowed => "api.origin_not_allowed",
            Self::HeadersTooLarge => "api.headers_too_large",
            Self::QueryTooLong => "api.query_too_long",
            Self::WebSocketHandshakeInvalid => "api.ws_handshake_invalid",
            Self::WebSocketConnectionLimit => "api.ws_connection_limit",
            Self::StreamLimit => "api.stream_limit",
            Self::RescanInProgress => "api.rescan_in_progress",
            Self::RescanRateLimited => "api.rescan_rate_limited",
            Self::DeviceOwnedByPipeline => "api.device_owned_by_pipeline",
            Self::FieldRequired => "api.field_required",
            Self::RateLimited => "api.rate_limited",
            Self::SignInThrottled => "api.sign_in_throttled",
            Self::AccountsUnavailable => "api.accounts_unavailable",
            Self::Internal => "api.internal_error",
        }
    }

    /// Class of the error model.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::NotImplemented => ErrorClass::NotImplemented,
            Self::NotFound => ErrorClass::NotFound,
            Self::OriginNotAllowed => ErrorClass::NotPermitted,
            Self::RequestTimeout
            | Self::WebSocketConnectionLimit
            | Self::StreamLimit
            | Self::AccountsUnavailable => ErrorClass::TemporarilyUnavailable,
            Self::BodyTooLarge
            | Self::HeadersTooLarge
            | Self::QueryTooLong
            | Self::RescanRateLimited
            | Self::RateLimited
            | Self::SignInThrottled => ErrorClass::ResourceLimitExceeded,
            Self::RescanInProgress | Self::DeviceOwnedByPipeline => ErrorClass::Conflict,
            Self::FieldRequired
            | Self::MethodNotAllowed
            | Self::UnsupportedMediaType
            | Self::MalformedBody
            | Self::PreconditionRequired
            | Self::HostNotAllowed
            | Self::WebSocketHandshakeInvalid => ErrorClass::InvalidInput,
            Self::Internal => ErrorClass::Internal,
            Self::RestartUnsupported => ErrorClass::Unsupported,
        }
    }

    /// HTTP status of the protocol-level errors, fixed by the conventions
    /// (`docs/architecture/api-conventions.md#errors`); other errors use the class table.
    #[must_use]
    pub fn status(&self) -> StatusCode {
        match self {
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::BodyTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            Self::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            Self::HostNotAllowed => StatusCode::MISDIRECTED_REQUEST,
            Self::HeadersTooLarge => StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            Self::QueryTooLong => StatusCode::URI_TOO_LONG,
            Self::MalformedBody | Self::FieldRequired | Self::WebSocketHandshakeInvalid => {
                StatusCode::BAD_REQUEST
            }
            Self::WebSocketConnectionLimit | Self::StreamLimit | Self::AccountsUnavailable => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            Self::NotImplemented
            | Self::NotFound
            | Self::OriginNotAllowed
            | Self::RestartUnsupported
            | Self::RescanInProgress
            | Self::RescanRateLimited
            | Self::RateLimited
            | Self::SignInThrottled
            | Self::DeviceOwnedByPipeline
            | Self::Internal => status_for_class(self.class()),
        }
    }

    pub(crate) fn safe_message(&self) -> &'static str {
        match self {
            Self::NotImplemented => "This feature is not implemented in this version.",
            Self::NotFound => "There is no API resource at this path.",
            Self::MethodNotAllowed => "This method is not allowed for this resource.",
            Self::RequestTimeout => "The request took too long and was stopped.",
            Self::BodyTooLarge => "The request body is larger than the allowed size.",
            Self::UnsupportedMediaType => "The request body must be application/json.",
            Self::MalformedBody => "The request body is not valid for this endpoint.",
            Self::PreconditionRequired => "This request needs the If-Match header.",
            Self::RestartUnsupported => {
                "This installation cannot restart the application; restart it from the service manager."
            }
            Self::HostNotAllowed => "The Host header is not allowed.",
            Self::OriginNotAllowed => "The Origin header is missing or not allowed.",
            Self::HeadersTooLarge => "The request headers are larger than the allowed size.",
            Self::QueryTooLong => "The query string is longer than the allowed size.",
            Self::WebSocketHandshakeInvalid => {
                "The request is not a valid WebSocket handshake for this endpoint."
            }
            Self::WebSocketConnectionLimit => {
                "The server accepts no more WebSocket connections at this time."
            }
            Self::StreamLimit => {
                "The server accepts no more event streams at this time, or this token has its share open."
            }
            Self::RescanInProgress => "A device rescan is already running; wait for it to finish.",
            Self::RescanRateLimited => {
                "A device rescan was made a moment ago; wait before scanning again."
            }
            Self::DeviceOwnedByPipeline => {
                "The SDR device is used by a running pipeline; stop the pipeline before changing the device."
            }
            Self::FieldRequired => "The request lacks a field this operation needs.",
            Self::RateLimited => "Too many requests; wait a moment before trying again.",
            Self::SignInThrottled => "Too many failed sign-in attempts; wait before trying again.",
            Self::AccountsUnavailable => {
                "The accounts of the station cannot be read, so it answers nobody. The log of the station says why."
            }
            Self::Internal => crate::response::INTERNAL_MESSAGE,
        }
    }
}

/// HTTP status of an error class (`docs/architecture/api-conventions.md#errors`).
#[must_use]
pub fn status_for_class(class: ErrorClass) -> StatusCode {
    match class {
        ErrorClass::InvalidInput => StatusCode::BAD_REQUEST,
        ErrorClass::NotAuthenticated => StatusCode::UNAUTHORIZED,
        ErrorClass::NotPermitted => StatusCode::FORBIDDEN,
        ErrorClass::NotFound => StatusCode::NOT_FOUND,
        ErrorClass::Conflict => StatusCode::CONFLICT,
        ErrorClass::Unsupported => StatusCode::UNPROCESSABLE_ENTITY,
        ErrorClass::ResourceLimitExceeded => StatusCode::TOO_MANY_REQUESTS,
        ErrorClass::Internal => StatusCode::INTERNAL_SERVER_ERROR,
        ErrorClass::NotImplemented => StatusCode::NOT_IMPLEMENTED,
        ErrorClass::TemporarilyUnavailable => StatusCode::SERVICE_UNAVAILABLE,
    }
}

impl From<ApiError> for swr_core::Error {
    fn from(error: ApiError) -> Self {
        swr_core::Error::new("api", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all() -> Vec<ApiError> {
        vec![
            ApiError::NotImplemented,
            ApiError::NotFound,
            ApiError::MethodNotAllowed,
            ApiError::RequestTimeout,
            ApiError::BodyTooLarge,
            ApiError::UnsupportedMediaType,
            ApiError::MalformedBody,
            ApiError::PreconditionRequired,
            ApiError::RestartUnsupported,
            ApiError::HostNotAllowed,
            ApiError::OriginNotAllowed,
            ApiError::HeadersTooLarge,
            ApiError::QueryTooLong,
            ApiError::WebSocketHandshakeInvalid,
            ApiError::WebSocketConnectionLimit,
            ApiError::StreamLimit,
            ApiError::RescanInProgress,
            ApiError::RescanRateLimited,
            ApiError::DeviceOwnedByPipeline,
            ApiError::FieldRequired,
            ApiError::RateLimited,
            ApiError::SignInThrottled,
            ApiError::AccountsUnavailable,
            ApiError::Internal,
        ]
    }

    #[test]
    fn conversion_preserves_code_class_and_cause() {
        let core: swr_core::Error = ApiError::NotImplemented.into();
        assert_eq!(core.code(), "api.not_implemented");
        assert_eq!(core.class(), ErrorClass::NotImplemented);
        assert_eq!(core.module(), "api");
        assert_eq!(core.causes(), ["the Web API is not implemented"]);
        assert_eq!(
            core.message(),
            "This feature is not implemented in this version."
        );
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let errors = all();
        for error in &errors {
            assert!(ERROR_CODES.contains(&error.code()), "{}", error.code());
            assert!(swr_core::is_valid_code("api", error.code()));
        }
        // The rest of the list is the codes of the WebSocket messages and their fields.
        assert_eq!(
            ERROR_CODES.len(),
            errors.len() + crate::ws::WS_ERROR_CODES.len()
        );
        for code in crate::ws::WS_ERROR_CODES {
            assert!(ERROR_CODES.contains(code), "{code}");
        }
    }

    #[test]
    fn protocol_statuses_match_the_conventions() {
        let expected = [
            (ApiError::NotFound, 404),
            (ApiError::MethodNotAllowed, 405),
            (ApiError::RequestTimeout, 408),
            (ApiError::BodyTooLarge, 413),
            (ApiError::UnsupportedMediaType, 415),
            (ApiError::MalformedBody, 400),
            (ApiError::PreconditionRequired, 428),
            (ApiError::HostNotAllowed, 421),
            (ApiError::OriginNotAllowed, 403),
            (ApiError::HeadersTooLarge, 431),
            (ApiError::WebSocketHandshakeInvalid, 400),
            (ApiError::WebSocketConnectionLimit, 503),
            (ApiError::StreamLimit, 503),
            (ApiError::RescanInProgress, 409),
            (ApiError::RescanRateLimited, 429),
            (ApiError::DeviceOwnedByPipeline, 409),
            (ApiError::FieldRequired, 400),
            (ApiError::RateLimited, 429),
            (ApiError::SignInThrottled, 429),
            (ApiError::AccountsUnavailable, 503),
            (ApiError::Internal, 500),
            (ApiError::NotImplemented, 501),
        ];
        for (error, status) in expected {
            assert_eq!(error.status().as_u16(), status, "{}", error.code());
        }
    }

    #[test]
    fn every_class_maps_to_the_documented_status() {
        let expected = [
            (ErrorClass::InvalidInput, 400),
            (ErrorClass::NotAuthenticated, 401),
            (ErrorClass::NotPermitted, 403),
            (ErrorClass::NotFound, 404),
            (ErrorClass::Conflict, 409),
            (ErrorClass::Unsupported, 422),
            (ErrorClass::ResourceLimitExceeded, 429),
            (ErrorClass::Internal, 500),
            (ErrorClass::NotImplemented, 501),
            (ErrorClass::TemporarilyUnavailable, 503),
        ];
        assert_eq!(expected.len(), ErrorClass::ALL.len());
        for (class, status) in expected {
            assert_eq!(status_for_class(class).as_u16(), status, "{class}");
        }
    }

    #[test]
    fn safe_messages_carry_no_internal_detail() {
        for error in all() {
            let core: swr_core::Error = error.into();
            assert_ne!(core.message(), "");
            assert!(!core.message().contains("0.0.0.0"));
        }
    }
}
