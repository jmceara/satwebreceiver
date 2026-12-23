// SPDX-License-Identifier: GPL-3.0-or-later

//! The authentication resources (task 116) and the session check of every API request.
//!
//! - `GET /api/v1/auth/session` (public): whether authentication is active and the user of the
//!   session, or `null`.
//! - `POST /api/v1/auth/sign-in` (public): user name and password; on success a session cookie.
//!   Every failure (unknown user, wrong password, disabled user) is the same `401
//!   auth.sign_in_failed`; an empty or over-long field is `400 auth.invalid_request` before any
//!   hashing.
//! - `POST /api/v1/auth/setup` (public): creates the first administrator while none exists and
//!   signs it in (task 173, below).
//! - `POST /api/v1/auth/sign-out` (public): ends the session on the server and clears the cookie.
//! - `PUT /api/v1/auth/password`: changes the password of the signed-in user, who gives the
//!   current one. Every session of the user ends and this client gets a new cookie (task 118).
//! - `POST /api/v1/auth/sign-out-everywhere`: ends every session of the signed-in user, this one
//!   included, and clears the cookie (task 118).
//!
//! **First access** (task 173, ADR-031). While no enabled administrator exists, the session answer
//! says `setup: {open: true, codeRequired}` and `POST /api/v1/auth/setup` (`userName`, `password`,
//! optional `setupCode`) creates one. A request from the machine itself needs no code: its peer
//! address is loopback and it carries no forwarding header (a reverse proxy on the same host would
//! otherwise make every client look local); behind a *trusted* proxy ([`crate::route`]) it is the
//! client address the proxy reports that must be loopback, and a proxy that reports none makes
//! every client unknown. Any other request needs the one-time setup code the
//! server printed in the log at start-up ([`swr_auth::setup`]). Once an administrator exists the
//! resource answers `409 auth.setup_closed`.
//!
//! **Session check and permissions.** Done by the authorization layer of every request
//! ([`crate::authorization`], task 117): the four public requests above answer without a
//! session; every other one needs a session whose role grants the route's permission. The session
//! answer carries the permission set of the user, which the interface uses to show only what the
//! user may use.
//!
//! **Cookie** (task 118). The 64 hexadecimal digits of the token, `Path=/; HttpOnly;
//! SameSite=Strict`, host-only (no `Domain`), `Max-Age` equal to the absolute lifetime of the
//! session. Over HTTPS (a request that carries [`SecureTransport`], put there by the outermost layer when
//! the server speaks HTTPS or a trusted proxy reports it, task 124) it is `__Host-swr_session` with `Secure`; over plain
//! HTTP it is `swr_session` without `Secure`, which keeps `http://localhost` working. A cookie
//! that names no valid session is cleared in the answer that refuses it; sign-out clears it.
//!
//! **Throttling** (task 121, [`crate::rate_limit::throttle`]). Sign-in and password change are
//! refused with `429 api.sign_in_throttled` and `Retry-After` before the password is hashed while
//! the client address or the user name has too many recent failures; known and unknown names are
//! treated alike.
//!
//! **Security log.** Sign-in success (with the session identifier) and failure, sign-out, sign-out
//! everywhere and password change, in the `Security` category, with the client address: never a
//! password, a token or a hash, and the user name of a failure only when the user exists. The end
//! of every session, with its cause, is logged by the composition root from the session events.

use std::time::Duration;

use axum::Extension;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use swr_auth::{
    AuthError, Authenticator, ClientInfo, EndCause, Password, Principal, SessionToken,
    SetupRequest, Subject,
};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::rate_limit::address_key;
use crate::rate_limit::throttle::Throttled;
use crate::response::{ApiFailure, json_response};
use crate::route::RequestRoute;
use crate::system::ApiContext;

/// Path of the session state.
pub const AUTH_SESSION_PATH: &str = "/api/v1/auth/session";
/// Path of the sign-in.
pub const AUTH_SIGN_IN_PATH: &str = "/api/v1/auth/sign-in";
/// Path of the first-access setup.
pub const AUTH_SETUP_PATH: &str = "/api/v1/auth/setup";
/// Path of the sign-out.
pub const AUTH_SIGN_OUT_PATH: &str = "/api/v1/auth/sign-out";
/// Path of the password change.
pub const AUTH_PASSWORD_PATH: &str = "/api/v1/auth/password";
/// Path of "sign out everywhere".
pub const AUTH_SIGN_OUT_EVERYWHERE_PATH: &str = "/api/v1/auth/sign-out-everywhere";
/// Name of the session cookie over plain HTTP.
pub const SESSION_COOKIE: &str = "swr_session";
/// Name of the session cookie over HTTPS: the `__Host-` prefix makes the browser refuse it unless
/// it is `Secure`, host-only and for the root path.
pub const SECURE_SESSION_COOKIE: &str = "__Host-swr_session";

/// Request extension: the request reached the server over HTTPS (natively or through a trusted
/// proxy, task 124). Without it the transport is plain HTTP.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SecureTransport;

/// Why the session state is public: the interface asks it before sign-in.
pub const SESSION_PUBLIC: &str = "whether authentication is active and who is signed in";
/// Why the sign-in is public: it creates the session.
pub const SIGN_IN_PUBLIC: &str = "creates the session";
/// Why the setup is public: it creates the first administrator, only while none exists, and only
/// from the machine itself or with the one-time setup code.
pub const SETUP_PUBLIC: &str = "creates the first administrator while none exists; from loopback or with the one-time setup code";
/// Why the sign-out is public: it only ends the session of the request's own cookie.
pub const SIGN_OUT_PUBLIC: &str = "ends the session of the request's own cookie";

/// The session token of the request's cookie, when it has the form of one. The secure name wins
/// when both are present.
pub(crate) fn token_of(headers: &HeaderMap) -> Option<SessionToken> {
    let mut plain = None;
    for (name, value) in headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
    {
        if name == SECURE_SESSION_COOKIE {
            return SessionToken::parse(value.trim());
        }
        if name == SESSION_COOKIE && plain.is_none() {
            plain = SessionToken::parse(value.trim());
        }
    }
    plain
}

/// Whether the request carries a session cookie at all (valid or not).
pub(crate) fn has_session_cookie(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .any(|(name, _)| name == SESSION_COOKIE || name == SECURE_SESSION_COOKIE)
}

/// The session cookie for the transport in use, living as long as the session may.
pub(crate) fn set_cookie(
    token: &SessionToken,
    secure: bool,
    lifetime: Duration,
) -> Option<HeaderValue> {
    let (name, secure) = if secure {
        (SECURE_SESSION_COOKIE, "; Secure")
    } else {
        (SESSION_COOKIE, "")
    };
    HeaderValue::from_str(&format!(
        "{name}={}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{secure}",
        token.expose(),
        lifetime.as_secs()
    ))
    .ok()
}

/// The answer that removes the session cookie of the transport in use.
pub(crate) fn clear_cookie(secure: bool) -> HeaderValue {
    if secure {
        HeaderValue::from_static(
            "__Host-swr_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0; Secure",
        )
    } else {
        HeaderValue::from_static("swr_session=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0")
    }
}

fn is_secure(transport: Option<&Extension<SecureTransport>>) -> bool {
    transport.is_some()
}

fn user_agent(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
}

pub(crate) fn failure(error: AuthError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

/// The client address for the security log and the throttling key: the one a trusted proxy
/// reported, else the address of the connection (task 124).
fn client(route: Option<&RequestRoute>) -> String {
    route.map_or_else(|| "unknown".to_owned(), RequestRoute::client_text)
}

/// The answer to an attempt the throttle refused, with its aggregated log entry when due.
fn throttled(context: &ApiContext, refused: Throttled, address: &str, now: u64) -> ApiFailure {
    let limiter = context.rate_limiter();
    limiter.counters().count_throttled();
    if refused.log {
        limiter.log_refusal(now, address, crate::rate_limit::RateClass::Auth, 1);
        // Once per address and minute, like the log entry: the alerts read it (task 314).
        if let Some(auth) = context.auth() {
            auth.report_lockout(address);
        }
    }
    ApiFailure::from(
        swr_core::Error::from(ApiError::SignInThrottled)
            .with_retry_after_seconds(refused.retry_after),
    )
}

/// The time of the limiter clock, in nanoseconds.
fn now(context: &ApiContext) -> u64 {
    crate::rate_limit::nanos(context.clock().uptime())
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
    /// The user must choose a new password before anything else (an administrator set it).
    must_change_password: bool,
}

impl From<Principal> for UserBody {
    fn from(principal: Principal) -> Self {
        Self {
            name: principal.name,
            role: principal.role.name(),
            must_change_password: principal.must_change_password,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBody {
    authentication_active: bool,
    user: Option<UserBody>,
    /// The permissions of the request's subject: every one while authentication is not active,
    /// none without a session, the role's otherwise (`authorization.md#roles`).
    permissions: Vec<&'static str>,
    /// The first-access flow; absent when it is closed or there is no authentication service.
    #[serde(skip_serializing_if = "Option::is_none")]
    setup: Option<SetupState>,
}

/// The first-access flow as the interface needs it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SetupState {
    open: bool,
    /// The request must carry the setup code from the log: it does not come from the machine
    /// itself.
    code_required: bool,
}

/// Whether the request comes from the machine itself (`RequestRoute::is_local`): the first-access
/// flow needs no setup code for it. Without route information it is not.
pub(crate) fn is_local(route: Option<&RequestRoute>) -> bool {
    route.is_some_and(RequestRoute::is_local)
}

/// `GET /api/v1/auth/session`.
pub(crate) async fn session(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let Some(auth) = context.auth() else {
        return Ok(json_response(
            StatusCode::OK,
            &SessionBody {
                authentication_active: false,
                user: None,
                permissions: Subject::Unrestricted.granted().names(),
                setup: None,
            },
        ));
    };
    let user = match token_of(&headers) {
        Some(token) => auth.session(&token).await.map_err(failure)?,
        None => None,
    };
    let active = auth.is_active();
    let subject = match (&user, active) {
        (_, false) => Subject::Unrestricted,
        (Some(principal), true) => Subject::User(principal),
        (None, true) => Subject::Anonymous,
    };
    let permissions = subject.granted().names();
    let mut response = json_response(
        StatusCode::OK,
        &SessionBody {
            authentication_active: active,
            user: user.clone().map(UserBody::from),
            permissions,
            setup: (!active).then(|| SetupState {
                open: true,
                code_required: !is_local(info.as_ref().map(|axum::Extension(info)| info)),
            }),
        },
    );
    // A cookie that names no session is cleared, so the browser stops sending it.
    if user.is_none() && has_session_cookie(&headers) {
        response.headers_mut().insert(
            header::SET_COOKIE,
            clear_cookie(is_secure(transport.as_ref())),
        );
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
    pub(crate) fn into_password(self) -> Password {
        Password::new(self.0)
    }

    pub(crate) fn into_sensitive(self) -> swr_core::Sensitive<String> {
        swr_core::Sensitive::new(self.0)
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
    /// The permissions of the role, as in the session answer.
    permissions: Vec<&'static str>,
}

/// `POST /api/v1/auth/sign-in`. Always a new session; a session the request's cookie still named
/// ends (`renewed`), so a browser never holds two.
pub(crate) async fn sign_in(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<SignInBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let route = info.as_ref().map(|axum::Extension(info)| info);
    let address = client(route);
    let client_info = ClientInfo::new(&address, user_agent(&headers));
    let limiter = context.rate_limiter();
    let at = now(&context);
    let user_name = body.user_name;
    let password = body.password.into_password();
    let outcome = limiter
        .throttle()
        .attempt(
            address_key(route.and_then(RequestRoute::client)),
            limiter.user_key(&user_name),
            at,
            || auth.sign_in(&user_name, password, &client_info),
        )
        .await
        .map_err(|refused| throttled(&context, refused, &address, at))?;
    match outcome {
        Ok(signed) => {
            if let Some(previous) = token_of(&headers) {
                auth.end_token(&previous, EndCause::Renewed)
                    .await
                    .map_err(failure)?;
            }
            swr_logging::security!(
                info,
                user = signed.principal.name.as_str(),
                client = address.as_str(),
                session = signed.principal.session_id,
                rehashed = signed.rehashed,
                "sign-in succeeded; session created"
            );
            let cookie = set_cookie(
                &signed.token,
                is_secure(transport.as_ref()),
                auth.policy().lifetime,
            );
            let mut response = json_response(
                StatusCode::OK,
                &SignedInBody {
                    permissions: signed.principal.role.permissions().names(),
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SetupBody {
    user_name: String,
    password: Secret,
    setup_code: Option<Secret>,
}

/// `POST /api/v1/auth/setup`: creates the first administrator and signs it in (see the module
/// documentation).
pub(crate) async fn setup(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<SetupBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let connection = info.as_ref().map(|axum::Extension(info)| info);
    let local = is_local(connection);
    let address = client(connection);
    let client_info = ClientInfo::new(&address, user_agent(&headers));
    let request = SetupRequest {
        user_name: body.user_name,
        password: body.password.into_password(),
        code: body.setup_code.map(|code| code.0),
        local,
    };
    match auth.complete_setup(request, &client_info).await {
        Ok(signed) => {
            swr_logging::security!(
                info,
                user = signed.principal.name.as_str(),
                client = address.as_str(),
                local,
                "first administrator created; authentication is now active"
            );
            let mut response = json_response(
                StatusCode::OK,
                &SignedInBody {
                    permissions: signed.principal.role.permissions().names(),
                    user: signed.principal.into(),
                },
            );
            if let Some(cookie) = set_cookie(
                &signed.token,
                is_secure(transport.as_ref()),
                auth.policy().lifetime,
            ) {
                response.headers_mut().insert(header::SET_COOKIE, cookie);
            }
            Ok(response)
        }
        Err(error) => {
            if error == AuthError::SetupCodeInvalid {
                swr_logging::security!(
                    warn,
                    client = address.as_str(),
                    "first-access setup refused: the setup code is missing, wrong or expired"
                );
            }
            Err(failure(error))
        }
    }
}

/// `POST /api/v1/auth/sign-out`. Answers `204` with or without a session.
pub(crate) async fn sign_out(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    transport: Option<Extension<SecureTransport>>,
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
            session = principal.session_id,
            "signed out"
        );
    }
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        clear_cookie(is_secure(transport.as_ref())),
    );
    Ok(response)
}

/// `POST /api/v1/auth/sign-out-everywhere`. Ends every session of the user, this one included;
/// answers `204` and clears the cookie.
pub(crate) async fn sign_out_everywhere(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let token = token_of(&headers).ok_or_else(|| failure(AuthError::NotAuthenticated))?;
    let (principal, ended) = auth.sign_out_everywhere(&token).await.map_err(failure)?;
    let address = client(info.as_ref().map(|axum::Extension(info)| info));
    swr_logging::security!(
        info,
        user = principal.name.as_str(),
        client = address.as_str(),
        ended,
        "signed out everywhere"
    );
    let mut response = StatusCode::NO_CONTENT.into_response();
    response.headers_mut().insert(
        header::SET_COOKIE,
        clear_cookie(is_secure(transport.as_ref())),
    );
    Ok(response)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PasswordBody {
    current_password: Secret,
    new_password: Secret,
}

/// `PUT /api/v1/auth/password`. On success `204` with a new session cookie.
pub(crate) async fn change_password(
    State(context): State<ApiContext>,
    info: Option<axum::Extension<RequestRoute>>,
    principal: Option<Extension<Principal>>,
    transport: Option<Extension<SecureTransport>>,
    headers: HeaderMap,
    JsonBody(body): JsonBody<PasswordBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let token = token_of(&headers).ok_or_else(|| failure(AuthError::NotAuthenticated))?;
    let route = info.as_ref().map(|axum::Extension(info)| info);
    let address = client(route);
    let client_info = ClientInfo::new(&address, user_agent(&headers));
    let limiter = context.rate_limiter();
    let at = now(&context);
    // The signed-in user, put there by the authorization layer; without authentication (no
    // principal) the key is the empty name.
    let user = limiter.user_key(
        principal
            .as_ref()
            .map_or("", |Extension(p)| p.name.as_str()),
    );
    let outcome = limiter
        .throttle()
        .attempt(
            address_key(route.and_then(RequestRoute::client)),
            user,
            at,
            || {
                auth.change_password(
                    &token,
                    body.current_password.into_password(),
                    body.new_password.into_password(),
                    &client_info,
                )
            },
        )
        .await
        .map_err(|refused| throttled(&context, refused, &address, at))?;
    match outcome {
        Ok(signed) => {
            swr_logging::security!(
                info,
                user = signed.principal.name.as_str(),
                client = address.as_str(),
                session = signed.principal.session_id,
                "password changed; every session of the user ended and this one was renewed"
            );
            let mut response = StatusCode::NO_CONTENT.into_response();
            if let Some(cookie) = set_cookie(
                &signed.token,
                is_secure(transport.as_ref()),
                auth.policy().lifetime,
            ) {
                response.headers_mut().insert(header::SET_COOKIE, cookie);
            }
            Ok(response)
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
        let other = "cd".repeat(32);
        let found = token_of(&headers(&[&format!("a=b; swr_session={token}; c=d")]));
        assert_eq!(found.map(|t| t.expose().to_owned()), Some(token.clone()));
        assert!(token_of(&headers(&["a=b", &format!("swr_session={token}")])).is_some());
        assert!(token_of(&headers(&["swr_session=short"])).is_none());
        assert!(has_session_cookie(&headers(&["swr_session=short"])));
        assert!(token_of(&headers(&[&format!("other_session={token}")])).is_none());
        assert!(!has_session_cookie(&headers(&[&format!(
            "other_session={token}"
        )])));
        assert!(token_of(&headers(&[])).is_none());
        let both = token_of(&headers(&[&format!(
            "swr_session={token}; __Host-swr_session={other}"
        )]));
        assert_eq!(
            both.map(|t| t.expose().to_owned()),
            Some(other),
            "the secure one wins"
        );
    }

    #[test]
    fn the_cookie_attributes_follow_the_transport() {
        let token = SessionToken::parse(&"cd".repeat(32)).unwrap();
        let week = Duration::from_hours(168);
        let plain = set_cookie(&token, false, week).unwrap();
        let plain = plain.to_str().unwrap();
        assert!(plain.starts_with("swr_session="));
        for attribute in ["Path=/", "HttpOnly", "SameSite=Strict", "Max-Age=604800"] {
            assert!(plain.contains(attribute), "{attribute}");
        }
        assert!(!plain.contains("Secure"), "plain HTTP");
        assert!(!plain.contains("Domain"), "host-only");
        let secure = set_cookie(&token, true, week).unwrap();
        let secure = secure.to_str().unwrap();
        assert!(secure.starts_with("__Host-swr_session="));
        for attribute in [
            "Path=/",
            "HttpOnly",
            "SameSite=Strict",
            "Max-Age=604800",
            "; Secure",
        ] {
            assert!(secure.contains(attribute), "{attribute}");
        }
        assert!(!secure.contains("Domain"), "host-only");
        for secure in [false, true] {
            let cleared = clear_cookie(secure);
            let cleared = cleared.to_str().unwrap();
            assert!(cleared.contains("Max-Age=0"));
            assert_eq!(cleared.starts_with("__Host-"), secure);
            assert_eq!(cleared.contains("Secure"), secure);
        }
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
