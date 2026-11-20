// SPDX-License-Identifier: GPL-3.0-or-later

//! The authentication resources (task 116) and the session check of every API request.
//!
//! - `GET /api/v1/auth/session` (public): whether authentication is active and the user of the
//!   session, or `null`.
//! - `POST /api/v1/auth/sign-in` (public): user name and password; on success a session cookie.
//!   Every failure (unknown user, wrong password, disabled user) is the same `401
//!   auth.sign_in_failed`; an empty or over-long field is `400 auth.invalid_request` before any
//!   hashing.
//! - `POST /api/v1/auth/sign-out` (public): ends the session on the server and clears the cookie.
//! - `PUT /api/v1/auth/password`: changes the password of the signed-in user, who gives the
//!   current one.
//!
//! **Session check.** While authentication is active (an enabled administrator exists), every
//! `/api/` request outside [`is_public`] needs a valid session, or answers `401
//! auth.not_authenticated`; the WebSocket handshake included. Until task 117 adds permissions,
//! any valid session passes. While authentication is not active nothing is checked: the server
//! then listens on loopback only ([`crate::access::plan`]).
//!
//! **Cookie.** `swr_session`, the 64 hexadecimal digits of the token, `Path=/; HttpOnly;
//! SameSite=Strict`, no `Max-Age` (expiry is task 118). `Secure` is set only when the request
//! arrived over HTTPS; this version serves plain HTTP and trusts no proxy yet (task 124), so it is
//! not set, which keeps `http://localhost` working.
//!
//! **Security log.** Sign-in success and failure, sign-out and password change, in the `Security`
//! category, with the client address: never a password, a token or a hash, and the user name of a
//! failure only when the user exists.

use std::net::SocketAddr;

use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use swr_auth::{AuthError, Authenticator, Password, Principal, SessionToken};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::middleware::is_api_path;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the session state.
pub const AUTH_SESSION_PATH: &str = "/api/v1/auth/session";
/// Path of the sign-in.
pub const AUTH_SIGN_IN_PATH: &str = "/api/v1/auth/sign-in";
/// Path of the sign-out.
pub const AUTH_SIGN_OUT_PATH: &str = "/api/v1/auth/sign-out";
/// Path of the password change.
pub const AUTH_PASSWORD_PATH: &str = "/api/v1/auth/password";
/// Name of the session cookie.
pub const SESSION_COOKIE: &str = "swr_session";

/// The requests answered without a session while authentication is active: the authentication
/// resources themselves and the system information (`authentication.md#first-access`).
#[must_use]
pub fn is_public(method: &Method, path: &str) -> bool {
    matches!(
        (method.as_str(), path),
        ("GET", AUTH_SESSION_PATH | crate::router::SYSTEM_INFO_PATH)
            | ("POST", AUTH_SIGN_IN_PATH | AUTH_SIGN_OUT_PATH)
    )
}

/// The session token of the request's cookie, when it has the form of one.
fn token_of(headers: &HeaderMap) -> Option<SessionToken> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .and_then(|(_, value)| SessionToken::parse(value.trim()))
}

fn set_cookie(token: &SessionToken) -> Option<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{SESSION_COOKIE}={}; Path=/; HttpOnly; SameSite=Strict",
        token.expose()
    ))
    .ok()
}

fn clear_cookie() -> HeaderValue {
    HeaderValue::from_static("swr_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
}

fn failure(error: AuthError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

fn client(info: Option<&ConnectInfo<SocketAddr>>) -> String {
    info.map_or_else(|| "unknown".to_owned(), |info| info.0.ip().to_string())
}

/// The session check of every request (see the module documentation). A request that passes
/// with a session carries its [`Principal`] in its extensions.
pub(crate) async fn check_session(
    State(context): State<ApiContext>,
    mut request: Request,
    next: Next,
) -> Response {
    let Some(auth) = context.auth() else {
        return next.run(request).await;
    };
    let path = request.uri().path();
    if !is_api_path(path) || !auth.is_active() || is_public(request.method(), path) {
        return next.run(request).await;
    }
    let Some(token) = token_of(request.headers()) else {
        return failure(AuthError::NotAuthenticated).into_response();
    };
    match auth.session(&token).await {
        Ok(Some(principal)) => {
            request.extensions_mut().insert(principal);
            next.run(request).await
        }
        Ok(None) => failure(AuthError::NotAuthenticated).into_response(),
        Err(error) => failure(error).into_response(),
    }
}

fn service(context: &ApiContext) -> Result<&Authenticator, ApiFailure> {
    context
        .auth()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UserBody {
    name: String,
    role: &'static str,
}

impl From<Principal> for UserBody {
    fn from(principal: Principal) -> Self {
        Self {
            name: principal.name,
            role: principal.role.name(),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBody {
    authentication_active: bool,
    user: Option<UserBody>,
}

/// `GET /api/v1/auth/session`.
pub(crate) async fn session(
    State(context): State<ApiContext>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let Some(auth) = context.auth() else {
        return Ok(json_response(
            StatusCode::OK,
            &SessionBody {
                authentication_active: false,
                user: None,
            },
        ));
    };
    let user = match token_of(&headers) {
        Some(token) => auth.session(&token).await.map_err(failure)?,
        None => None,
    };
    let mut response = json_response(
        StatusCode::OK,
        &SessionBody {
            authentication_active: auth.is_active(),
            user: user.clone().map(UserBody::from),
        },
    );
    // A cookie that names no session is cleared, so the browser stops sending it.
    if user.is_none() && token_of(&headers).is_some() {
        response
            .headers_mut()
            .insert(header::SET_COOKIE, clear_cookie());
    }
    Ok(response)
}

/// A password as it arrives in a body: redacted in debug output.
#[derive(Deserialize)]
#[serde(transparent)]
pub(crate) struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(swr_core::REDACTED)
    }
}

impl Secret {
    fn into_password(self) -> Password {
        Password::new(self.0)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SignInBody {
    user_name: String,
    password: Secret,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SignedInBody {
    user: UserBody,
}

/// `POST /api/v1/auth/sign-in`.
pub(crate) async fn sign_in(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    JsonBody(body): JsonBody<SignInBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let address = client(info.as_ref().map(|axum::Extension(info)| info));
    match auth
        .sign_in(&body.user_name, body.password.into_password())
        .await
    {
        Ok(signed) => {
            swr_logging::security!(
                info,
                user = signed.principal.name.as_str(),
                client = address.as_str(),
                rehashed = signed.rehashed,
                "sign-in succeeded"
            );
            let cookie = set_cookie(&signed.token);
            let mut response = json_response(
                StatusCode::OK,
                &SignedInBody {
                    user: signed.principal.into(),
                },
            );
            if let Some(cookie) = cookie {
                response.headers_mut().insert(header::SET_COOKIE, cookie);
            }
            Ok(response)
        }
        Err(AuthError::SignInFailed { known_user }) => {
            if let Some(user) = known_user.as_deref() {
                swr_logging::security!(warn, user, client = address.as_str(), "sign-in failed");
            } else {
                swr_logging::security!(
                    warn,
                    client = address.as_str(),
                    "sign-in failed for an unknown user name"
                );
            }
            Err(failure(AuthError::SignInFailed { known_user: None }))
        }
        Err(error) => Err(failure(error)),
    }
}

/// `POST /api/v1/auth/sign-out`. Answers `204` with or without a session.
pub(crate) async fn sign_out(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    if let Some(token) = token_of(&headers)
        && let Some(principal) = auth.sign_out(&token).await.map_err(failure)?
    {
        let address = client(info.as_ref().map(|axum::Extension(info)| info));
        swr_logging::security!(
            info,
            user = principal.name.as_str(),
            client = address.as_str(),
            "signed out"
        );
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response
        .headers_mut()
        .insert(header::SET_COOKIE, clear_cookie());
    Ok(response)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PasswordBody {
    current_password: Secret,
    new_password: Secret,
}

/// `PUT /api/v1/auth/password`.
pub(crate) async fn change_password(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<PasswordBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let token = token_of(&headers).ok_or_else(|| failure(AuthError::NotAuthenticated))?;
    let address = client(info.as_ref().map(|axum::Extension(info)| info));
    match auth
        .change_password(
            &token,
            body.current_password.into_password(),
            body.new_password.into_password(),
        )
        .await
    {
        Ok(principal) => {
            swr_logging::security!(
                info,
                user = principal.name.as_str(),
                client = address.as_str(),
                "password changed; the other sessions of the user ended"
            );
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Err(AuthError::CurrentPasswordIncorrect) => {
            if let Ok(Some(principal)) = auth.session(&token).await {
                swr_logging::security!(
                    warn,
                    user = principal.name.as_str(),
                    client = address.as_str(),
                    "password change refused: the current password is not correct"
                );
            }
            Err(failure(AuthError::CurrentPasswordIncorrect))
        }
        Err(error) => Err(failure(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(cookies: &[&str]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for cookie in cookies {
            map.append(header::COOKIE, HeaderValue::from_str(cookie).unwrap());
        }
        map
    }

    #[test]
    fn the_session_cookie_is_found_among_others() {
        let token = "ab".repeat(32);
        let found = token_of(&headers(&[&format!("a=b; swr_session={token}; c=d")]));
        assert_eq!(found.map(|t| t.expose().to_owned()), Some(token.clone()));
        assert!(token_of(&headers(&["a=b", &format!("swr_session={token}")])).is_some());
        assert!(token_of(&headers(&["swr_session=short"])).is_none());
        assert!(token_of(&headers(&[&format!("other_session={token}")])).is_none());
        assert!(token_of(&headers(&[])).is_none());
    }

    #[test]
    fn the_cookie_attributes_follow_the_policy() {
        let token = SessionToken::parse(&"cd".repeat(32)).unwrap();
        let value = set_cookie(&token).unwrap();
        let text = value.to_str().unwrap();
        assert!(text.starts_with("swr_session="));
        for attribute in ["Path=/", "HttpOnly", "SameSite=Strict"] {
            assert!(text.contains(attribute), "{attribute}");
        }
        assert!(!text.contains("Secure"), "plain HTTP in this version");
        assert!(!text.contains("Domain"), "host-only");
        assert!(clear_cookie().to_str().unwrap().contains("Max-Age=0"));
    }

    #[test]
    fn the_public_requests_are_the_documented_ones() {
        assert!(is_public(&Method::GET, AUTH_SESSION_PATH));
        assert!(is_public(&Method::POST, AUTH_SIGN_IN_PATH));
        assert!(is_public(&Method::POST, AUTH_SIGN_OUT_PATH));
        assert!(is_public(&Method::GET, "/api/v1/system/info"));
        assert!(!is_public(&Method::PUT, AUTH_PASSWORD_PATH));
        assert!(!is_public(&Method::GET, AUTH_SIGN_IN_PATH));
        assert!(!is_public(&Method::GET, "/api/v1/config"));
        assert!(!is_public(&Method::GET, "/api/v1/ws"));
    }

    #[test]
    fn a_password_in_a_body_never_shows_in_debug_output() {
        let body: SignInBody =
            serde_json::from_str(r#"{"userName":"admin","password":"hunter2 hunter2"}"#).unwrap();
        assert!(!format!("{body:?}").contains("hunter2"));
        assert!(
            serde_json::from_str::<SignInBody>(
                r#"{"userName":"a","password":"b","remember":true}"#
            )
            .is_err(),
            "unknown fields are refused"
        );
    }
}
