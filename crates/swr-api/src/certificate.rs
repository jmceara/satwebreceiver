// SPDX-License-Identifier: GPL-3.0-or-later

//! What a device needs to trust the station's HTTPS (task 124,
//! `docs/user-guide/remote-access.md#trusting-the-certificate-on-a-phone`).
//!
//! - `GET /api/v1/system/certificate` (public): the HTTPS mode, whether this connection is secure,
//!   and the fingerprints of the certificate. A certificate is public by nature (every client that
//!   connects receives it); the fingerprint is what the person compares with the one the station
//!   writes in its log and shows in the interface.
//! - `GET /api/v1/system/certificate/authority` (public): the certificate of the station's own
//!   authority (PEM, `.crt`), only for a generated certificate. A phone installs it once and then
//!   trusts the station, whatever server certificate it renews.

use axum::Extension;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use serde::Serialize;

use crate::auth::SecureTransport;
use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::route::RequestRoute;
use crate::system::ApiContext;
use crate::tls::CertificateInfo;

/// Path of the certificate information.
pub const CERTIFICATE_PATH: &str = "/api/v1/system/certificate";
/// Path of the authority certificate download.
pub const CERTIFICATE_AUTHORITY_PATH: &str = "/api/v1/system/certificate/authority";
/// Why the certificate information is public.
pub const CERTIFICATE_PUBLIC: &str =
    "the public certificate fingerprints; every client that connects receives the certificate";
/// Why the authority download is public.
pub const CERTIFICATE_AUTHORITY_PUBLIC: &str = "the public certificate of the station's own authority, which a device must install before it can trust the station";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CertificateBody {
    /// `off`, `files` or `generated`: how the station itself speaks HTTPS. `off` also when a
    /// reverse proxy in front terminates HTTPS.
    https: &'static str,
    /// This connection is secure: the station speaks HTTPS, or a trusted proxy says it does.
    secure: bool,
    /// The certificate, when the station speaks HTTPS itself.
    certificate: Option<CertificateInfo>,
    /// The authority certificate can be downloaded.
    authority_download: bool,
    /// The port of the HTTPS address for a phone on the same host (ADR-047); `null` without one, and
    /// to a request that a reverse proxy passed on: that port is not at the address of the proxy.
    phone_port: Option<u16>,
}

/// `GET /api/v1/system/certificate`.
pub(crate) async fn info(
    State(context): State<ApiContext>,
    transport: Option<Extension<SecureTransport>>,
    route: Option<Extension<RequestRoute>>,
) -> Response {
    let tls = context.certificate();
    let body = CertificateBody {
        https: tls.map_or("off", |tls| match tls.info().source {
            crate::tls::CertificateSource::Files => "files",
            crate::tls::CertificateSource::Generated => "generated",
        }),
        secure: transport.is_some(),
        certificate: tls.map(|tls| tls.info().clone()),
        authority_download: tls.is_some_and(|tls| tls.authority_pem().is_some()),
        phone_port: context
            .phone_port()
            .filter(|_| !route.is_some_and(|Extension(route)| route.passed_on())),
    };
    json_response(StatusCode::OK, &body)
}

/// `GET /api/v1/system/certificate/authority`.
pub(crate) async fn authority(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let pem = context
        .certificate()
        .and_then(|tls| tls.authority_pem())
        .ok_or_else(|| ApiFailure::api(ApiError::NotFound))?;
    let mut response = Response::new(Body::from(pem.to_owned()));
    let headers = response.headers_mut();
    // Android and iOS offer to install a file served with this type.
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/x-x509-ca-cert"),
    );
    headers.insert(
        header::CONTENT_DISPOSITION,
        HeaderValue::from_static("attachment; filename=\"satwebreceiver-authority.crt\""),
    );
    Ok(response)
}
