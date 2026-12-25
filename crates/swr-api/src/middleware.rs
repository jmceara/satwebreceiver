// SPDX-License-Identifier: GPL-3.0-or-later

//! The two layers every request goes through, outermost first:
//!
//! 1. [`envelope`]: request identifier, duration limit, completion of error responses,
//!    security headers and the request log.
//! 2. [`guard`]: header and query size, `Host`, `Origin`, body size and media type checks, before
//!    routing.

use std::net::SocketAddr;
use std::time::Instant;

use axum::body::HttpBody;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::auth::SecureTransport;
use crate::error::ApiError;
use crate::response::{ApiFailure, RequestId, error_response};
use crate::route::RequestRoute;
use crate::system::ApiContext;

/// Prefix of the paths that belong to the API; everything else belongs to the interface.
pub(crate) fn is_api_path(path: &str) -> bool {
    path == "/api" || path.starts_with("/api/")
}

/// Longest path written to the log, in characters.
const MAX_LOGGED_PATH: usize = 200;

/// Content security policy, from `docs/security/network-security.md#security-headers`.
const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; style-src 'self'; \
img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; object-src 'none'; \
base-uri 'none'; frame-ancestors 'none'; form-action 'self'";

/// `Strict-Transport-Security`: one year, without `includeSubDomains` (the station does not own
/// the domain it is served under) and without `preload`.
const HSTS: &str = "max-age=31536000";

pub(crate) async fn envelope(
    State(context): State<ApiContext>,
    mut request: Request,
    next: Next,
) -> Response {
    let id = RequestId::generate();
    let started = Instant::now();
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    request.extensions_mut().insert(id.clone());
    // How the request reached the server: the client address and the transport, read from the
    // forwarding headers only when a trusted proxy sent them (task 124).
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(peer)| *peer);
    let route = RequestRoute::resolve(context.access(), peer, request.headers());
    let secure = route.secure();
    if secure {
        request.extensions_mut().insert(SecureTransport);
    }
    request.extensions_mut().insert(route);

    // An upload of a backup (task 030) is bounded by its size limit, not by the request time.
    let limit = if crate::backup::UPLOAD_PATHS.contains(&path.as_str()) {
        context
            .limits()
            .request_timeout
            .max(crate::limits::UPLOAD_REQUEST_TIMEOUT)
    } else {
        context.limits().request_timeout
    };
    let response = match tokio::time::timeout(limit, next.run(request)).await {
        Ok(response) => response,
        Err(_) => ApiFailure::api(ApiError::RequestTimeout).into_response(),
    };
    let (mut response, failure) = complete(response, &path, &id);

    security_headers(
        response.headers_mut(),
        is_api_path(&path),
        context.access().hsts(secure),
    );
    response
        .headers_mut()
        .insert(HeaderName::from_static("x-request-id"), id.header_value());
    log_request(&method, &path, &response, failure.as_ref(), &id, started);
    response
}

/// Turns the response into its final form: an error gets the JSON error body with the request
/// identifier. Errors of the handlers carry an [`ApiFailure`]; errors produced by the routing
/// and by the extractors of the framework (empty bodies) are recognized by their status.
fn complete(mut response: Response, path: &str, id: &RequestId) -> (Response, Option<ApiFailure>) {
    let failure = if let Some(failure) = response.extensions_mut().remove::<ApiFailure>() {
        Some(failure)
    } else if response.status().as_u16() >= 400 && is_api_path(path) && !is_json(&response) {
        Some(failure_for_status(response.status()))
    } else {
        None
    };
    let Some(failure) = failure else {
        return (response, None);
    };
    let mut rendered = error_response(&failure, id);
    // The framework states the allowed methods of a 405 in `Allow`; keep it.
    if let Some(allow) = response.headers().get(header::ALLOW) {
        rendered.headers_mut().insert(header::ALLOW, allow.clone());
    }
    // A refusal that clears a stale session cookie (task 118) keeps its `Set-Cookie`.
    if let Some(cookie) = response.headers().get(header::SET_COOKIE) {
        rendered
            .headers_mut()
            .insert(header::SET_COOKIE, cookie.clone());
    }
    // A `401` of the external API names the scheme it wants (task 362); keep it.
    if let Some(challenge) = response.headers().get(header::WWW_AUTHENTICATE) {
        rendered
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, challenge.clone());
    }
    // A `416` states the size of the file in `Content-Range` (task 095); keep it.
    if let Some(range) = response.headers().get(header::CONTENT_RANGE) {
        rendered
            .headers_mut()
            .insert(header::CONTENT_RANGE, range.clone());
    }
    (rendered, Some(failure))
}

fn is_json(response: &Response) -> bool {
    response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("application/json"))
}

fn failure_for_status(status: StatusCode) -> ApiFailure {
    let error = match status {
        StatusCode::NOT_FOUND => ApiError::NotFound,
        StatusCode::METHOD_NOT_ALLOWED => ApiError::MethodNotAllowed,
        StatusCode::REQUEST_TIMEOUT => ApiError::RequestTimeout,
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::BodyTooLarge,
        StatusCode::UNSUPPORTED_MEDIA_TYPE => ApiError::UnsupportedMediaType,
        StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE => ApiError::HeadersTooLarge,
        s if s.is_client_error() => {
            let mut failure = ApiFailure::api(ApiError::MalformedBody);
            failure.status = s;
            return failure;
        }
        _ => ApiError::Internal,
    };
    ApiFailure::api(error)
}

/// Security headers of `docs/security/network-security.md#security-headers`. No CORS header is
/// ever sent. `Cache-Control: no-store` on API responses; the interface sets its own.
fn security_headers(headers: &mut HeaderMap, api: bool, hsts: bool) {
    const FIXED: [(&str, &str); 7] = [
        ("content-security-policy", CONTENT_SECURITY_POLICY),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("x-frame-options", "DENY"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
        (
            "permissions-policy",
            "camera=(), microphone=(), geolocation=(self), accelerometer=(self), gyroscope=(self), magnetometer=(self), usb=()",
        ),
    ];
    for (name, value) in FIXED {
        headers.insert(
            HeaderName::from_static(name),
            HeaderValue::from_static(value),
        );
    }
    // Over HTTPS the browser is told to keep using it (one year, this host only).
    if hsts {
        headers.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static(HSTS),
        );
    }
    // A handler that serves a validated, private resource (the thumbnails, task 089) sets its own.
    if api && !headers.contains_key(header::CACHE_CONTROL) {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
}

/// Whether the failure only tells the client when to come back (`503` with `Retry-After`: a picture still being made, a
/// full queue). It is an expected answer, not a failure of the station, so the log does not show it as an error (task 450).
/// The refusals of a station without its accounts are not errors either: the start logged the cause once (task 451).
fn is_wait(error: &swr_core::Error) -> bool {
    error.class() == swr_core::ErrorClass::TemporarilyUnavailable
        && (error.retry_after_seconds().is_some()
            || error.code() == crate::error::ApiError::AccountsUnavailable.code())
}

fn log_request(
    method: &Method,
    path: &str,
    response: &Response,
    failure: Option<&ApiFailure>,
    id: &RequestId,
    started: Instant,
) {
    let status = response.status().as_u16();
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let request_id = id.as_str();
    // A path is chosen by the client: control characters would let it forge log lines.
    let shown: String = path
        .chars()
        .take(MAX_LOGGED_PATH)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect();
    // Never the body, the credentials or the query values: only method, path and outcome.
    match failure {
        Some(failure) if status >= 500 && !is_wait(failure.error()) => swr_logging::network!(
            error,
            method = %method, path = %shown, status, duration_ms, request_id,
            error = %failure.error().log_detail(),
            "request failed"
        ),
        Some(failure) => swr_logging::network!(
            info,
            method = %method, path = %shown, status, duration_ms, request_id,
            code = failure.error().code(),
            "request refused"
        ),
        None => swr_logging::network!(
            debug,
            method = %method, path = %shown, status, duration_ms, request_id,
            "request"
        ),
    }
}

pub(crate) async fn guard(
    State(context): State<ApiContext>,
    request: Request,
    next: Next,
) -> Response {
    match check(&context, &request) {
        Ok(()) => next.run(request).await,
        Err(error) => ApiFailure::api(error).into_response(),
    }
}

fn check(context: &ApiContext, request: &Request) -> Result<(), ApiError> {
    let limits = context.limits();
    let headers = request.headers();
    let size = request.uri().to_string().len()
        + headers
            .iter()
            .map(|(name, value)| name.as_str().len() + value.len())
            .sum::<usize>();
    if size > limits.max_header_bytes {
        return Err(ApiError::HeadersTooLarge);
    }
    if request
        .uri()
        .query()
        .is_some_and(|query| query.len() > limits.max_query_bytes)
    {
        return Err(ApiError::QueryTooLong);
    }

    // Behind a trusted reverse proxy the name the browser used is the one the proxy forwards
    // (`X-Forwarded-Host`, `Forwarded: host=`); its own `Host` is then only the proxy's.
    let route = request.extensions().get::<RequestRoute>();
    let secure = route.is_some_and(RequestRoute::secure);
    let host = route
        .and_then(RequestRoute::forwarded_host)
        .or_else(|| single_header(headers, &header::HOST))
        .or_else(|| {
            request
                .uri()
                .authority()
                .map(axum::http::uri::Authority::as_str)
        });
    if !host.is_some_and(|host| context.access().host_allowed(host)) {
        return Err(ApiError::HostNotAllowed);
    }

    // The WebSocket handshake is a GET that changes state on the server side (it opens a
    // connection a page can drive), so it needs the same `Origin` as a state-changing request. The
    // scheme of the `Origin` is the one of the connection the browser used: `https` when the
    // server speaks HTTPS or a trusted proxy says it did.
    if (matches!(
        *request.method(),
        Method::POST | Method::PUT | Method::PATCH | Method::DELETE
    ) || request.uri().path() == crate::ws::WS_PATH)
        && !single_header(headers, &header::ORIGIN)
            .is_some_and(|origin| context.access().origin_allowed_for(origin, secure))
    {
        return Err(ApiError::OriginNotAllowed);
    }

    let length = match headers.get(header::CONTENT_LENGTH) {
        Some(value) => Some(
            value
                .to_str()
                .ok()
                .and_then(|text| text.parse::<u64>().ok())
                .ok_or(ApiError::MalformedBody)?,
        ),
        None => None,
    };
    // The upload of a backup file (task 030) is the one body that is not JSON: its handler checks
    // its own type allow-list and size limit, and streams it to a file instead of buffering it.
    if crate::backup::UPLOAD_PATHS.contains(&request.uri().path())
        || crate::watermark::UPLOAD_PATHS.contains(&request.uri().path())
    {
        return Ok(());
    }
    if length.is_some_and(|length| length > limits.max_body_bytes as u64) {
        return Err(ApiError::BodyTooLarge);
    }

    let has_body = length.is_some_and(|length| length > 0)
        || headers.contains_key(header::TRANSFER_ENCODING)
        || !request.body().is_end_stream();
    // Every body the API reads is JSON; a `DELETE` with a body follows the same rule (task 119).
    if has_body
        && matches!(
            *request.method(),
            Method::POST | Method::PUT | Method::PATCH | Method::DELETE
        )
        && !is_json_media_type(headers)
    {
        return Err(ApiError::UnsupportedMediaType);
    }
    Ok(())
}

/// The value of a header that must appear once; `None` when absent, repeated or not text.
fn single_header<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    first.to_str().ok()
}

/// `application/json`, optionally with `charset=utf-8` (API-6).
fn is_json_media_type(headers: &HeaderMap) -> bool {
    let Some(value) = single_header(headers, &header::CONTENT_TYPE) else {
        return false;
    };
    let mut parts = value.split(';').map(str::trim);
    if !parts
        .next()
        .is_some_and(|m| m.eq_ignore_ascii_case("application/json"))
    {
        return false;
    }
    parts.all(|parameter| {
        parameter.split_once('=').is_some_and(|(name, value)| {
            name.trim().eq_ignore_ascii_case("charset")
                && value.trim().trim_matches('"').eq_ignore_ascii_case("utf-8")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    /// Task 450: a page opened right after a restart asked for pictures not made yet and filled the log with errors.
    #[test]
    fn an_answer_that_says_when_to_come_back_is_not_an_error_of_the_station() {
        let error = |class| swr_core::Error::new("image", "image.thumbnail_not_ready", class, "x");
        let busy = swr_core::ErrorClass::TemporarilyUnavailable;
        assert!(is_wait(&error(busy).with_retry_after_seconds(2)));
        assert!(!is_wait(&error(busy)));
        assert!(!is_wait(
            &error(swr_core::ErrorClass::Internal).with_retry_after_seconds(2)
        ));
    }

    #[test]
    fn api_paths_are_recognized() {
        assert!(is_api_path("/api"));
        assert!(is_api_path("/api/"));
        assert!(is_api_path("/api/v1/system/info"));
        assert!(!is_api_path("/apix"));
        assert!(!is_api_path("/dashboard"));
        assert!(!is_api_path("/"));
    }

    #[test]
    fn json_media_type_rules() {
        for ok in [
            "application/json",
            "Application/JSON",
            "application/json; charset=utf-8",
            "application/json;charset=UTF-8",
            "application/json; charset=\"utf-8\"",
        ] {
            assert!(
                is_json_media_type(&headers(&[("content-type", ok)])),
                "{ok}"
            );
        }
        for bad in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "application/json; charset=latin1",
            "application/jsonp",
            "application/json; boundary=x",
            "multipart/form-data; boundary=x",
            "",
        ] {
            assert!(
                !is_json_media_type(&headers(&[("content-type", bad)])),
                "{bad}"
            );
        }
        assert!(!is_json_media_type(&headers(&[])));
        assert!(!is_json_media_type(&headers(&[
            ("content-type", "application/json"),
            ("content-type", "application/json")
        ])));
    }

    #[test]
    fn repeated_headers_are_not_a_single_value() {
        let map = headers(&[("host", "a"), ("host", "b")]);
        assert_eq!(single_header(&map, &header::HOST), None);
        assert_eq!(
            single_header(&headers(&[("host", "a")]), &header::HOST),
            Some("a")
        );
    }

    #[test]
    fn foreign_statuses_map_to_protocol_errors() {
        let cases = [
            (StatusCode::NOT_FOUND, "api.not_found"),
            (StatusCode::METHOD_NOT_ALLOWED, "api.method_not_allowed"),
            (StatusCode::PAYLOAD_TOO_LARGE, "api.body_too_large"),
            (
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "api.unsupported_media_type",
            ),
            (StatusCode::BAD_REQUEST, "api.malformed_body"),
            (StatusCode::INTERNAL_SERVER_ERROR, "api.internal_error"),
        ];
        for (status, code) in cases {
            let failure = failure_for_status(status);
            assert_eq!(failure.error().code(), code);
            if status != StatusCode::INTERNAL_SERVER_ERROR {
                assert_eq!(failure.status(), status);
            }
        }
    }

    #[test]
    fn security_headers_are_complete_and_never_allow_cross_origin_access() {
        let mut map = HeaderMap::new();
        security_headers(&mut map, true, false);
        for name in [
            "content-security-policy",
            "x-content-type-options",
            "referrer-policy",
            "x-frame-options",
            "cross-origin-opener-policy",
            "cross-origin-resource-policy",
            "permissions-policy",
        ] {
            assert!(map.contains_key(name), "{name}");
        }
        // The station page asks the browser for the position and the alignment page for the sensors:
        // `geolocation=()` would refuse them without ever showing the permission prompt.
        let policy = map["permissions-policy"].to_str().unwrap();
        for feature in ["geolocation", "accelerometer", "gyroscope", "magnetometer"] {
            assert!(
                policy.contains(&format!("{feature}=(self)")),
                "{feature}: {policy}"
            );
        }
        assert_eq!(map["cache-control"], "no-store");
        assert!(
            map.keys()
                .all(|k| !k.as_str().starts_with("access-control-"))
        );
        assert!(!map.contains_key("strict-transport-security"));
        let mut other = HeaderMap::new();
        security_headers(&mut other, false, false);
        assert!(!other.contains_key("cache-control"));
    }

    #[test]
    fn strict_transport_security_is_sent_only_when_asked_for() {
        let mut secure = HeaderMap::new();
        security_headers(&mut secure, false, true);
        assert_eq!(secure["strict-transport-security"], "max-age=31536000");
        // The policy is also on the interface files, not only on the API.
        assert!(secure.contains_key("content-security-policy"));
    }
}
