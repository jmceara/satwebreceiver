// SPDX-License-Identifier: GPL-3.0-or-later

//! The repository of the credential store (task 116, ADR-015; `auth.sqlite`, opened with
//! [`Database::open_credentials`]): users with their Argon2id PHC hashes, and sessions keyed by
//! the SHA-256 of their token, with a public identifier, the client and the revocation (task 118). Only `swr-auth` calls it; the rules (user name form, password
//! policy, hashing, the last administrator) are there. This module only stores, bounds and reads.
//!
//! Nothing here receives a password or a session token: only a hash of each. The hash text is
//! still kept out of debug output ([`Sensitive`]).

use std::time::SystemTime;

use swr_core::Sensitive;

pub mod api_tokens;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};

/// Most users the store keeps.
pub const MAX_USERS: u32 = 256;
/// Most sessions the store keeps: beyond it the oldest is removed when a new one is created.
pub const MAX_SESSIONS: u32 = 1_024;
/// Longest user name, in bytes (the rule of `swr-auth` is stricter).
pub const MAX_NAME_BYTES: usize = 256;
/// Longest stored password hash, in bytes.
pub const MAX_HASH_BYTES: usize = 512;
/// Length of a stored token hash: SHA-256 in lowercase hexadecimal.
pub const TOKEN_HASH_LEN: usize = 64;

/// A user to create.
#[derive(Clone, Debug)]
pub struct NewUser {
    /// The name as entered.
    pub name: String,
    /// The comparison form of the name, unique.
    pub name_key: String,
    /// The role (`viewer`, `operator`, `admin`).
    pub role: String,
    /// Whether the user may sign in.
    pub enabled: bool,
    /// The password hash (PHC string).
    pub password_hash: Sensitive<String>,
    /// Creation time.
    pub created_at: SystemTime,
    /// Whether the user must choose a new password at the first sign-in (task 173).
    pub must_change_password: bool,
}

/// A stored user.
#[derive(Clone, Debug)]
pub struct UserRecord {
    /// Identifier.
    pub id: i64,
    /// The name as entered.
    pub name: String,
    /// The role.
    pub role: String,
    /// Whether the user may sign in.
    pub enabled: bool,
    /// The password hash (PHC string).
    pub password_hash: Sensitive<String>,
    /// Creation time.
    pub created_at: SystemTime,
    /// Last successful sign-in.
    pub last_sign_in_at: Option<SystemTime>,
    /// Whether the user must choose a new password at the next sign-in (task 173).
    pub must_change_password: bool,
}

const USER_COLUMNS: &str = "users.id, users.name, users.role, users.enabled, users.password_hash, users.created_at, \
     users.last_sign_in_at, users.must_change_password";

fn user_of(row: &[DbValue]) -> Result<UserRecord, DbError> {
    let text = |index: usize| {
        row.get(index)
            .and_then(DbValue::as_str)
            .map(str::to_owned)
            .ok_or(DbError::Corrupt)
    };
    let integer = |index: usize| row.get(index).and_then(DbValue::as_i64);
    Ok(UserRecord {
        id: integer(0).ok_or(DbError::Corrupt)?,
        name: text(1)?,
        role: text(2)?,
        enabled: row
            .get(3)
            .and_then(DbValue::as_bool)
            .ok_or(DbError::Corrupt)?,
        password_hash: Sensitive::new(text(4)?),
        created_at: time_from_micros(integer(5).ok_or(DbError::Corrupt)?),
        last_sign_in_at: integer(6).map(time_from_micros),
        must_change_password: integer(7).is_some_and(|value| value != 0),
    })
}

fn valid_hash(hash: &str) -> bool {
    !hash.is_empty() && hash.len() <= MAX_HASH_BYTES
}

fn valid_token_hash(hash: &str) -> bool {
    hash.len() == TOKEN_HASH_LEN && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Creates a user and returns its identifier.
///
/// # Errors
///
/// `Constraint` when the name key is taken; `InvalidRequest` for a text out of its limits or a
/// full store; the database error otherwise.
pub async fn create_user(database: &Database, user: NewUser) -> Result<i64, DbError> {
    let name_ok = |v: &str| !v.is_empty() && v.len() <= MAX_NAME_BYTES;
    if !name_ok(&user.name)
        || !name_ok(&user.name_key)
        || !valid_hash(user.password_hash.expose())
        || !matches!(user.role.as_str(), "viewer" | "operator" | "admin")
    {
        return Err(DbError::InvalidRequest("user"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let count = query(session, "SELECT COUNT(*) FROM users", &[])?
                    .rows
                    .first()
                    .and_then(|r| r.first())
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                if count >= i64::from(MAX_USERS) {
                    return Err(DbError::InvalidRequest("user count"));
                }
                execute(
                    session,
                    "INSERT INTO users (name, name_key, role, enabled, password_hash, created_at, \
                     must_change_password) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::text(user.name.clone()),
                        DbValue::text(user.name_key.clone()),
                        DbValue::text(user.role.clone()),
                        DbValue::from_bool(user.enabled),
                        DbValue::text(user.password_hash.expose().clone()),
                        DbValue::from_time(user.created_at),
                        DbValue::from_bool(user.must_change_password),
                    ],
                )?;
                let rows = query(
                    session,
                    "SELECT id FROM users WHERE name_key = ?",
                    &[DbValue::text(user.name_key.clone())],
                )?;
                rows.rows
                    .first()
                    .and_then(|r| r.first())
                    .and_then(DbValue::as_i64)
                    .ok_or(DbError::Failed)
            })
        })
        .await
}

/// The user with this name key.
///
/// # Errors
///
/// The database error.
pub async fn find_user(database: &Database, name_key: &str) -> Result<Option<UserRecord>, DbError> {
    if name_key.is_empty() || name_key.len() > MAX_NAME_BYTES {
        return Ok(None);
    }
    let key = name_key.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("SELECT {USER_COLUMNS} FROM users WHERE name_key = ?"),
                &[DbValue::text(key)],
            )?;
            rows.rows.first().map(|row| user_of(row)).transpose()
        })
        .await
}

/// The user with this identifier.
///
/// # Errors
///
/// The database error.
pub async fn user_by_id(database: &Database, id: i64) -> Result<Option<UserRecord>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("SELECT {USER_COLUMNS} FROM users WHERE id = ?"),
                &[DbValue::Integer(id)],
            )?;
            rows.rows.first().map(|row| user_of(row)).transpose()
        })
        .await
}

/// Every user, by name key.
///
/// # Errors
///
/// The database error.
pub async fn list_users(database: &Database) -> Result<Vec<UserRecord>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("SELECT {USER_COLUMNS} FROM users ORDER BY name_key LIMIT {MAX_USERS}"),
                &[],
            )?;
            rows.rows.iter().map(|row| user_of(row)).collect()
        })
        .await
}

/// Number of enabled users with the `admin` role.
///
/// # Errors
///
/// The database error.
pub async fn count_enabled_admins(database: &Database) -> Result<u64, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                "SELECT COUNT(*) FROM users WHERE role = 'admin' AND enabled = 1",
                &[],
            )?;
            let count = rows
                .rows
                .first()
                .and_then(|r| r.first())
                .and_then(DbValue::as_i64)
                .unwrap_or(0);
            Ok(u64::try_from(count).unwrap_or(0))
        })
        .await
}

/// Replaces the password hash and sets whether the user must choose a new password at the next
/// sign-in (an administrator's reset sets it, the user's own change clears it); returns whether
/// the user exists.
///
/// # Errors
///
/// `InvalidRequest` for a hash out of its limits; the database error.
pub async fn set_password(
    database: &Database,
    id: i64,
    hash: Sensitive<String>,
    must_change: bool,
) -> Result<bool, DbError> {
    if !valid_hash(hash.expose()) {
        return Err(DbError::InvalidRequest("password hash"));
    }
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE users SET password_hash = ?, must_change_password = ? WHERE id = ?",
                &[
                    DbValue::text(hash.expose().clone()),
                    DbValue::from_bool(must_change),
                    DbValue::Integer(id),
                ],
            )
            .map(|changed| changed > 0)
        })
        .await
}

/// Replaces the password hash of a user, leaving the change-required flag as it is (a re-hash
/// with new parameters); returns whether the user exists.
///
/// # Errors
///
/// `InvalidRequest` for a hash out of its limits; the database error.
pub async fn set_password_hash(
    database: &Database,
    id: i64,
    hash: Sensitive<String>,
) -> Result<bool, DbError> {
    if !valid_hash(hash.expose()) {
        return Err(DbError::InvalidRequest("password hash"));
    }
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE users SET password_hash = ? WHERE id = ?",
                &[DbValue::text(hash.expose().clone()), DbValue::Integer(id)],
            )
            .map(|changed| changed > 0)
        })
        .await
}

/// Enables or disables a user; returns whether the user exists. The sessions are ended by
/// `swr-auth` ([`revoke_sessions_of`]), which also reports them.
///
/// # Errors
///
/// The database error.
pub async fn set_enabled(database: &Database, id: i64, enabled: bool) -> Result<bool, DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE users SET enabled = ? WHERE id = ?",
                &[DbValue::from_bool(enabled), DbValue::Integer(id)],
            )
            .map(|changed| changed > 0)
        })
        .await
}

/// Changes the role of a user; returns whether the user exists.
///
/// # Errors
///
/// `InvalidRequest` for an unknown role; the database error.
pub async fn set_role(database: &Database, id: i64, role: &str) -> Result<bool, DbError> {
    if !matches!(role, "viewer" | "operator" | "admin") {
        return Err(DbError::InvalidRequest("role"));
    }
    let role = role.to_owned();
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE users SET role = ? WHERE id = ?",
                &[DbValue::text(role.clone()), DbValue::Integer(id)],
            )
            .map(|changed| changed > 0)
        })
        .await
}

/// Removes a user, its sessions and its API tokens; returns whether the user existed.
///
/// # Errors
///
/// The database error.
pub async fn delete_user(database: &Database, id: i64) -> Result<bool, DbError> {
    database
        .write(move |session| {
            transaction(session, |session| {
                execute(
                    session,
                    "DELETE FROM sessions WHERE user_id = ?",
                    &[DbValue::Integer(id)],
                )?;
                execute(
                    session,
                    "DELETE FROM api_tokens WHERE user_id = ?",
                    &[DbValue::Integer(id)],
                )?;
                execute(
                    session,
                    "DELETE FROM users WHERE id = ?",
                    &[DbValue::Integer(id)],
                )
                .map(|changed| changed > 0)
            })
        })
        .await
}

/// Records a successful sign-in.
///
/// # Errors
///
/// The database error.
pub async fn record_sign_in(database: &Database, id: i64, at: SystemTime) -> Result<(), DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE users SET last_sign_in_at = ? WHERE id = ?",
                &[DbValue::from_time(at), DbValue::Integer(id)],
            )
            .map(drop)
        })
        .await
}

/// Longest stored client address, in bytes.
pub const MAX_CLIENT_ADDRESS_BYTES: usize = 64;
/// Longest stored user-agent summary, in bytes.
pub const MAX_USER_AGENT_BYTES: usize = 128;
/// Longest revocation cause, in bytes.
pub const MAX_CAUSE_BYTES: usize = 32;

/// A session to store.
#[derive(Clone, Debug)]
pub struct NewSession {
    /// The SHA-256 of the token, 64 lowercase hexadecimal digits.
    pub token_hash: Sensitive<String>,
    /// The user.
    pub user_id: i64,
    /// Creation time (also the first activity).
    pub created_at: SystemTime,
    /// Client address seen at sign-in.
    pub client_address: String,
    /// User-agent summary seen at sign-in.
    pub user_agent: String,
}

/// A stored session. Never carries the token hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionRecord {
    /// Public identifier, never reused.
    pub id: i64,
    /// The user.
    pub user_id: i64,
    /// Creation time.
    pub created_at: SystemTime,
    /// Last recorded activity (written at a bounded rate by `swr-auth`).
    pub last_used_at: SystemTime,
    /// Client address seen at sign-in.
    pub client_address: String,
    /// User-agent summary seen at sign-in.
    pub user_agent: String,
    /// When the session was revoked, if it was.
    pub revoked_at: Option<SystemTime>,
    /// Why it was revoked (a cause name of `swr-auth`).
    pub revoke_cause: Option<String>,
}

/// What [`create_session`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CreatedSession {
    /// The identifier of the new session.
    pub id: i64,
    /// Live sessions of the same user revoked (cause `limit`) to stay within the per-user bound.
    pub revoked: Vec<i64>,
    /// Live sessions removed, with their user, to stay within [`MAX_SESSIONS`] (revoked rows go
    /// first).
    pub removed: Vec<(i64, i64)>,
}

const SESSION_COLUMNS: &str = "sessions.id, sessions.user_id, sessions.created_at, \
     sessions.last_used_at, sessions.client_address, sessions.user_agent, sessions.revoked_at, \
     sessions.revoke_cause";

/// Number of columns of [`SESSION_COLUMNS`].
const SESSION_COLUMN_COUNT: usize = 8;

fn session_of(row: &[DbValue]) -> Result<SessionRecord, DbError> {
    let integer = |index: usize| row.get(index).and_then(DbValue::as_i64);
    let text = |index: usize| row.get(index).and_then(DbValue::as_str).map(str::to_owned);
    Ok(SessionRecord {
        id: integer(0).ok_or(DbError::Corrupt)?,
        user_id: integer(1).ok_or(DbError::Corrupt)?,
        created_at: time_from_micros(integer(2).ok_or(DbError::Corrupt)?),
        last_used_at: time_from_micros(integer(3).ok_or(DbError::Corrupt)?),
        client_address: text(4).ok_or(DbError::Corrupt)?,
        user_agent: text(5).ok_or(DbError::Corrupt)?,
        revoked_at: integer(6).map(time_from_micros),
        revoke_cause: text(7),
    })
}

fn ids_of(rows: &[Vec<DbValue>]) -> Vec<i64> {
    rows.iter()
        .filter_map(|row| row.first().and_then(DbValue::as_i64))
        .collect()
}

fn single_integer(rows: &[Vec<DbValue>]) -> Option<i64> {
    rows.first()
        .and_then(|r| r.first())
        .and_then(DbValue::as_i64)
}

fn valid_cause(cause: &str) -> bool {
    !cause.is_empty()
        && cause.len() <= MAX_CAUSE_BYTES
        && cause.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Stores a session of a user, under the SHA-256 of its token. When the user has
/// `max_per_user` live sessions, the oldest are revoked (cause `limit`); when the store holds
/// [`MAX_SESSIONS`] rows, the revoked rows go first, then the oldest live ones.
///
/// # Errors
///
/// `InvalidRequest` for a token hash that is not 64 lowercase hexadecimal digits, a text over its
/// limit or a zero bound; the database error.
pub async fn create_session(
    database: &Database,
    new: NewSession,
    max_per_user: u32,
) -> Result<CreatedSession, DbError> {
    if !valid_token_hash(new.token_hash.expose())
        || new.client_address.len() > MAX_CLIENT_ADDRESS_BYTES
        || new.user_agent.len() > MAX_USER_AGENT_BYTES
        || max_per_user == 0
    {
        return Err(DbError::InvalidRequest("session"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let user = DbValue::Integer(new.user_id);
                let at = DbValue::from_time(new.created_at);
                let live = query(
                    session,
                    "SELECT id FROM sessions WHERE user_id = ? AND revoked_at IS NULL \
                     ORDER BY created_at, id",
                    std::slice::from_ref(&user),
                )?;
                let live = ids_of(&live.rows);
                let bound = usize::try_from(max_per_user).unwrap_or(usize::MAX);
                let excess = (live.len() + 1).saturating_sub(bound);
                let revoked: Vec<i64> = live.into_iter().take(excess).collect();
                for id in &revoked {
                    execute(
                        session,
                        "UPDATE sessions SET revoked_at = ?, revoke_cause = ? WHERE id = ?",
                        &[at.clone(), DbValue::text("limit"), DbValue::Integer(*id)],
                    )?;
                }
                let count =
                    single_integer(&query(session, "SELECT COUNT(*) FROM sessions", &[])?.rows)
                        .unwrap_or(0);
                let mut removed = Vec::new();
                if count >= i64::from(MAX_SESSIONS) {
                    let excess = count - i64::from(MAX_SESSIONS) + 1;
                    let victims = query(
                        session,
                        "SELECT id, user_id, revoked_at FROM sessions \
                         ORDER BY revoked_at IS NULL, created_at, id LIMIT ?",
                        &[DbValue::Integer(excess)],
                    )?;
                    for row in &victims.rows {
                        let id = row
                            .first()
                            .and_then(DbValue::as_i64)
                            .ok_or(DbError::Corrupt)?;
                        let owner = row
                            .get(1)
                            .and_then(DbValue::as_i64)
                            .ok_or(DbError::Corrupt)?;
                        if row.get(2).and_then(DbValue::as_i64).is_none() {
                            removed.push((id, owner));
                        }
                        execute(
                            session,
                            "DELETE FROM sessions WHERE id = ?",
                            &[DbValue::Integer(id)],
                        )?;
                    }
                }
                execute(
                    session,
                    "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at, \
                     client_address, user_agent) VALUES (?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::text(new.token_hash.expose().clone()),
                        user,
                        at.clone(),
                        at,
                        DbValue::text(new.client_address.clone()),
                        DbValue::text(new.user_agent.clone()),
                    ],
                )?;
                let id = single_integer(
                    &query(
                        session,
                        "SELECT id FROM sessions WHERE token_hash = ?",
                        &[DbValue::text(new.token_hash.expose().clone())],
                    )?
                    .rows,
                )
                .ok_or(DbError::Corrupt)?;
                Ok(CreatedSession {
                    id,
                    revoked,
                    removed,
                })
            })
        })
        .await
}

/// A session and its user, by the SHA-256 of its token; `None` when no such session exists.
///
/// # Errors
///
/// The database error.
pub async fn session_by_token_hash(
    database: &Database,
    token_hash: &str,
) -> Result<Option<(SessionRecord, UserRecord)>, DbError> {
    if !valid_token_hash(token_hash) {
        return Ok(None);
    }
    let hash = token_hash.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {SESSION_COLUMNS}, {USER_COLUMNS} FROM sessions \
                     JOIN users ON users.id = sessions.user_id WHERE sessions.token_hash = ?"
                ),
                &[DbValue::text(hash)],
            )?;
            rows.rows
                .first()
                .map(|row| {
                    Ok((
                        session_of(row)?,
                        user_of(row.get(SESSION_COLUMN_COUNT..).unwrap_or(&[]))?,
                    ))
                })
                .transpose()
        })
        .await
}

/// The sessions of one user, or of every user, newest first (revoked ones until purged).
///
/// # Errors
///
/// The database error.
pub async fn list_sessions(
    database: &Database,
    user_id: Option<i64>,
) -> Result<Vec<SessionRecord>, DbError> {
    database
        .read(move |session| {
            let rows = match user_id {
                Some(user) => query(
                    session,
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM sessions WHERE user_id = ? \
                         ORDER BY created_at DESC, id DESC"
                    ),
                    &[DbValue::Integer(user)],
                )?,
                None => query(
                    session,
                    &format!(
                        "SELECT {SESSION_COLUMNS} FROM sessions ORDER BY created_at DESC, id DESC"
                    ),
                    &[],
                )?,
            };
            rows.rows.iter().map(|row| session_of(row)).collect()
        })
        .await
}

/// Records the last activity of a live session.
///
/// # Errors
///
/// The database error.
pub async fn touch_session(database: &Database, id: i64, at: SystemTime) -> Result<(), DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE sessions SET last_used_at = ? WHERE id = ? AND revoked_at IS NULL",
                &[DbValue::from_time(at), DbValue::Integer(id)],
            )
            .map(drop)
        })
        .await
}

/// Revokes live sessions by identifier; returns the identifiers that were live.
///
/// # Errors
///
/// `InvalidRequest` for a cause that is not 1 to 32 lowercase letters and `_`; the database
/// error.
pub async fn revoke_sessions(
    database: &Database,
    ids: Vec<i64>,
    at: SystemTime,
    cause: &'static str,
) -> Result<Vec<i64>, DbError> {
    if !valid_cause(cause) {
        return Err(DbError::InvalidRequest("cause"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let mut revoked = Vec::new();
                for id in &ids {
                    let changed = execute(
                        session,
                        "UPDATE sessions SET revoked_at = ?, revoke_cause = ? \
                         WHERE id = ? AND revoked_at IS NULL",
                        &[
                            DbValue::from_time(at),
                            DbValue::text(cause),
                            DbValue::Integer(*id),
                        ],
                    )?;
                    if changed > 0 {
                        revoked.push(*id);
                    }
                }
                Ok(revoked)
            })
        })
        .await
}

/// Revokes the live sessions of a user, except `keep`; returns their identifiers.
///
/// # Errors
///
/// As [`revoke_sessions`].
pub async fn revoke_sessions_of(
    database: &Database,
    user_id: i64,
    keep: Option<i64>,
    at: SystemTime,
    cause: &'static str,
) -> Result<Vec<i64>, DbError> {
    if !valid_cause(cause) {
        return Err(DbError::InvalidRequest("cause"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let rows = query(
                    session,
                    "SELECT id FROM sessions WHERE user_id = ? AND revoked_at IS NULL AND id <> ?",
                    &[
                        DbValue::Integer(user_id),
                        DbValue::Integer(keep.unwrap_or(-1)),
                    ],
                )?;
                let ids = ids_of(&rows.rows);
                for id in &ids {
                    execute(
                        session,
                        "UPDATE sessions SET revoked_at = ?, revoke_cause = ? WHERE id = ?",
                        &[
                            DbValue::from_time(at),
                            DbValue::text(cause),
                            DbValue::Integer(*id),
                        ],
                    )?;
                }
                Ok(ids)
            })
        })
        .await
}

/// Removes every revoked session; returns how many rows went.
///
/// # Errors
///
/// The database error.
pub async fn purge_sessions(database: &Database) -> Result<u64, DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "DELETE FROM sessions WHERE revoked_at IS NOT NULL",
                &[],
            )
        })
        .await
}

/// Number of stored sessions, live and revoked (tests and monitoring).
///
/// # Errors
///
/// The database error.
pub async fn count_sessions(database: &Database) -> Result<u64, DbError> {
    database
        .read(move |session| {
            let rows = query(session, "SELECT COUNT(*) FROM sessions", &[])?;
            Ok(u64::try_from(single_integer(&rows.rows).unwrap_or(0)).unwrap_or(0))
        })
        .await
}

#[cfg(test)]
mod tests;
