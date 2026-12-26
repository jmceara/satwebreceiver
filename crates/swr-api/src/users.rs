// SPDX-License-Identifier: GPL-3.0-or-later

//! The administration resources (task 173): users, their roles, and the active sessions.
//!
//! - `GET /api/v1/users` (`administration.view`): every user with role, state, last sign-in, the
//!   change-required flag and the number of live sessions; the roles that can be assigned.
//! - `POST /api/v1/users` (`users.manage`): creates a user; the password the administrator sets
//!   must be changed at the first sign-in unless the request says otherwise.
//! - `PUT /api/v1/users/{id}/role`, `PUT /api/v1/users/{id}/enabled`,
//!   `PUT /api/v1/users/{id}/password` (a reset: the user must choose a new password),
//!   `DELETE /api/v1/users/{id}`, `DELETE /api/v1/users/{id}/sessions` (`users.manage`). The last
//!   enabled administrator cannot be disabled, demoted or removed (`409 auth.last_administrator`).
//! - `GET /api/v1/sessions` (`administration.view`): the live sessions, never a token or its hash;
//!   `DELETE /api/v1/sessions/{id}` revokes one, `DELETE /api/v1/sessions` every other one than
//!   the caller's (`users.manage`).
//!
//! While no administrator exists these answer `409 auth.setup_required`: the first administrator is
//! created by the first-access flow ([`crate::auth`]), not here, so that the setup code cannot be
//! bypassed. Every change is logged in the `Security` category with the acting user.

use axum::Extension;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_auth::{AuthError, Authenticator, Principal, Role, SessionInfo, User};

use crate::auth::{Secret, failure};
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the users.
pub const USERS_PATH: &str = "/api/v1/users";
/// Path of the role of a user.
pub const USER_ROLE_PATH: &str = "/api/v1/users/{id}/role";
/// Path of the enabled state of a user.
pub const USER_ENABLED_PATH: &str = "/api/v1/users/{id}/enabled";
/// Path of the password reset of a user.
pub const USER_PASSWORD_PATH: &str = "/api/v1/users/{id}/password";
/// Path of one user.
pub const USER_PATH: &str = "/api/v1/users/{id}";
/// Path of the sessions of one user, for revoking them.
pub const USER_SESSIONS_REVOKE_PATH: &str = "/api/v1/users/{id}/sessions";
/// Path of the active sessions.
pub const SESSIONS_PATH: &str = "/api/v1/sessions";
/// Path of one session.
pub const SESSION_PATH: &str = "/api/v1/sessions/{id}";

/// The service, available and with at least one administrator: the first-access flow is over.
fn service(context: &ApiContext) -> Result<&Authenticator, ApiFailure> {
    let auth = context
        .auth()
        .ok_or_else(|| ApiFailure::api(crate::error::ApiError::NotImplemented))?;
    if auth.is_active() {
        Ok(auth)
    } else {
        Err(failure(AuthError::SetupRequired))
    }
}

fn actor(principal: Option<&Extension<Principal>>) -> &str {
    principal.map_or("-", |Extension(principal)| principal.name.as_str())
}

fn parse_id(text: &str, missing: AuthError) -> Result<i64, ApiFailure> {
    text.parse::<i64>()
        .ok()
        .filter(|id| *id > 0)
        .ok_or_else(|| failure(missing))
}

fn user_id(text: &str) -> Result<i64, ApiFailure> {
    parse_id(text, AuthError::UserNotFound)
}

fn role_of(name: &str) -> Result<Role, ApiFailure> {
    Role::from_name(name).ok_or_else(|| {
        failure(AuthError::InvalidRequest {
            fields: vec![("role", "auth.invalid_role")],
        })
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UserBody {
    id: i64,
    name: String,
    role: &'static str,
    enabled: bool,
    created_at: String,
    last_sign_in_at: Option<String>,
    must_change_password: bool,
    sessions: usize,
}

impl UserBody {
    fn new(user: User, sessions: usize) -> Self {
        Self {
            id: user.id,
            name: user.name,
            role: user.role.name(),
            enabled: user.enabled,
            created_at: format_time(user.created_at),
            last_sign_in_at: user.last_sign_in_at.map(format_time),
            must_change_password: user.must_change_password,
            sessions,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct UsersBody {
    users: Vec<UserBody>,
    roles: Vec<&'static str>,
}

fn roles() -> Vec<&'static str> {
    Role::ALL.iter().map(|role| role.name()).collect()
}

/// `GET /api/v1/users`.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let users = auth.list_users().await.map_err(failure)?;
    let sessions = auth.list_sessions(None).await.map_err(failure)?;
    let users = users
        .into_iter()
        .map(|user| {
            let live = sessions
                .iter()
                .filter(|s| s.user_id == user.id && s.ended.is_none())
                .count();
            UserBody::new(user, live)
        })
        .collect();
    Ok(json_response(
        StatusCode::OK,
        &UsersBody {
            users,
            roles: roles(),
        },
    ))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateBody {
    user_name: String,
    role: String,
    password: Secret,
    #[serde(default = "yes")]
    must_change_password: bool,
}

fn yes() -> bool {
    true
}

/// `POST /api/v1/users`: `201` with the user.
pub(crate) async fn create(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    JsonBody(body): JsonBody<CreateBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let role = role_of(&body.role)?;
    let user = auth
        .create_user_with(
            &body.user_name,
            role,
            body.password.into_password(),
            body.must_change_password,
        )
        .await
        .map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = user.name.as_str(),
        role = role.name(),
        "user created"
    );
    Ok(json_response(StatusCode::CREATED, &UserBody::new(user, 0)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RoleBody {
    role: String,
}

/// The stored name of a user, for the log.
async fn name_of(auth: &Authenticator, id: i64) -> Result<String, ApiFailure> {
    auth.list_users()
        .await
        .map_err(failure)?
        .into_iter()
        .find(|user| user.id == id)
        .map(|user| user.name)
        .ok_or_else(|| failure(AuthError::UserNotFound))
}

/// `PUT /api/v1/users/{id}/role`: ends every session of the user.
pub(crate) async fn set_role(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<RoleBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = user_id(&id)?;
    let role = role_of(&body.role)?;
    let name = name_of(auth, id).await?;
    auth.set_role(id, role).await.map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        role = role.name(),
        "user role set; the sessions of the user ended"
    );
    Ok(no_content())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct EnabledBody {
    enabled: bool,
}

/// `PUT /api/v1/users/{id}/enabled`: disabling ends every session of the user.
pub(crate) async fn set_enabled(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<EnabledBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = user_id(&id)?;
    let name = name_of(auth, id).await?;
    auth.set_enabled(id, body.enabled).await.map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        enabled = body.enabled,
        "user enabled state set"
    );
    Ok(no_content())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct ResetBody {
    password: Secret,
}

/// `PUT /api/v1/users/{id}/password`: a reset. The user must choose a new password at the next
/// sign-in and every session of the user ends.
pub(crate) async fn reset_password(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
    JsonBody(body): JsonBody<ResetBody>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = user_id(&id)?;
    let name = name_of(auth, id).await?;
    auth.reset_password(id, body.password.into_password())
        .await
        .map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        "password reset; the user must choose a new one and the sessions of the user ended"
    );
    Ok(no_content())
}

/// `DELETE /api/v1/users/{id}`.
pub(crate) async fn remove(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = user_id(&id)?;
    let name = name_of(auth, id).await?;
    auth.delete_user(id).await.map_err(failure)?;
    // The interface preferences of the user go with the user (task 407).
    if let Some(preferences) = context.ui_preferences()
        && let Err(error) =
            swr_storage::ui_preferences::delete_user(&preferences.database, id).await
    {
        swr_logging::security!(
            warn,
            code = error.code(),
            "the interface preferences of a removed user were not deleted; the sweep at start removes them"
        );
    }
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        "user removed"
    );
    Ok(no_content())
}

fn no_content() -> Response {
    axum::response::IntoResponse::into_response(StatusCode::NO_CONTENT)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RevokedBody {
    revoked: usize,
}

/// `DELETE /api/v1/users/{id}/sessions`: ends every session of one user.
pub(crate) async fn revoke_user_sessions(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = user_id(&id)?;
    let name = name_of(auth, id).await?;
    let revoked = auth.revoke_user_sessions(id).await.map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        revoked,
        "sessions of the user revoked"
    );
    Ok(json_response(StatusCode::OK, &RevokedBody { revoked }))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionBody {
    id: i64,
    user_id: i64,
    user_name: String,
    created_at: String,
    last_used_at: String,
    expires_at: String,
    client_address: String,
    user_agent: String,
    /// The session of this request.
    current: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionsBody {
    sessions: Vec<SessionBody>,
}

fn session_body(info: SessionInfo, user_name: String, current: Option<i64>) -> SessionBody {
    SessionBody {
        current: current == Some(info.id),
        id: info.id,
        user_id: info.user_id,
        user_name,
        created_at: format_time(info.created_at),
        last_used_at: format_time(info.last_used_at),
        expires_at: format_time(info.expires_at),
        client_address: info.client_address,
        user_agent: info.user_agent,
    }
}

/// `GET /api/v1/sessions`: the live sessions, newest first.
pub(crate) async fn list_sessions(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let current = principal.map(|Extension(principal)| principal.session_id);
    let users = auth.list_users().await.map_err(failure)?;
    let sessions = auth
        .list_sessions(None)
        .await
        .map_err(failure)?
        .into_iter()
        .filter(|info| info.ended.is_none())
        .map(|info| {
            let name = users
                .iter()
                .find(|user| user.id == info.user_id)
                .map(|user| user.name.clone())
                .unwrap_or_default();
            session_body(info, name, current)
        })
        .collect();
    Ok(json_response(StatusCode::OK, &SessionsBody { sessions }))
}

/// `DELETE /api/v1/sessions/{id}`: revokes one live session; the user of it is sent to the sign-in
/// screen at the next request.
pub(crate) async fn revoke_session(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let id = parse_id(&id, AuthError::SessionNotFound)?;
    let info = auth.revoke_session(id).await.map_err(failure)?;
    let name = name_of(auth, info.user_id).await.unwrap_or_default();
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        user = name.as_str(),
        session = info.id,
        "session revoked"
    );
    Ok(no_content())
}

/// `DELETE /api/v1/sessions`: revokes every live session except the caller's own.
pub(crate) async fn revoke_other_sessions(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let auth = service(&context)?;
    let keep = principal.as_ref().map(|Extension(p)| p.session_id);
    let revoked = auth
        .revoke_all_sessions_except(keep)
        .await
        .map_err(failure)?;
    swr_logging::security!(
        info,
        actor = actor(principal.as_ref()),
        revoked,
        "every other session revoked"
    );
    Ok(json_response(StatusCode::OK, &RevokedBody { revoked }))
}
