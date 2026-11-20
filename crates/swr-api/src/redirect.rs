// SPDX-License-Identifier: GPL-3.0-or-later

//! The plain HTTP listener that sends every request to HTTPS (`network.httpRedirectPort`, task 124).
//!
//! It serves nothing else: no API, no interface, no cookie. The target is built from the `Host` the
//! request named, **only** when it is an allowed one (`network.allowedHosts`, loopback, the listen
//! address): an arbitrary `Host` would make the station an open redirector. The answer is `307`
//! with `no-store`, so a browser never keeps it after HTTPS is turned off.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::access::AccessPolicy;

#[derive(Clone)]
struct Target {
    access: AccessPolicy,
    https_port: u16,
}

/// The router of the redirect listener; `https_port` is the port the HTTPS server listens on.
pub(crate) fn router(access: AccessPolicy, https_port: u16) -> Router {
    Router::new()
        .fallback(redirect)
        .with_state(Target { access, https_port })
}

async fn redirect(State(target): State<Target>, request: Request) -> Response {
    let mut hosts = request.headers().get_all(header::HOST).iter();
    let host = match (hosts.next(), hosts.next()) {
        (Some(host), None) => host.to_str().ok(),
        _ => None,
    };
    let location = host
        .and_then(|host| target.access.https_authority(host, target.https_port))
        .and_then(|authority| {
            let path = request
                .uri()
                .path_and_query()
                .map_or("/", axum::http::uri::PathAndQuery::as_str);
            HeaderValue::from_str(&format!("https://{authority}{path}")).ok()
        });
    let mut response = Response::new(axum::body::Body::empty());
    match location {
        Some(location) => {
            *response.status_mut() = StatusCode::TEMPORARY_REDIRECT;
            response.headers_mut().insert(header::LOCATION, location);
        }
        // The host is not one this station answers to (or there is none).
        None => *response.status_mut() = StatusCode::MISDIRECTED_REQUEST,
    }
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-content-type-options"),
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    response
}
