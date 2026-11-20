// SPDX-License-Identifier: GPL-3.0-or-later

//! The repository of the credential store (task 116, ADR-015; `auth.sqlite`, opened with
//! [`Database::open_credentials`]): users with their Argon2id PHC hashes, and sessions keyed by
//! the SHA-256 of their token. Only `swr-auth` calls it; the rules (user name form, password
//! policy, hashing, the last administrator) are there. This module only stores, bounds and reads.
//!
//! Nothing here receives a password or a session token: only a hash of each. The hash text is
//! still kept out of debug output ([`Sensitive`]).

use std::time::SystemTime;

use swr_core::Sensitive;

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
}

const USER_COLUMNS: &str = "users.id, users.name, users.role, users.enabled, users.password_hash, users.created_at, \
     users.last_sign_in_at";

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
                    "INSERT INTO users (name, name_key, role, enabled, password_hash, created_at) \
                     VALUES (?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::text(user.name.clone()),
                        DbValue::text(user.name_key.clone()),
                        DbValue::text(user.role.clone()),
                        DbValue::from_bool(user.enabled),
                        DbValue::text(user.password_hash.expose().clone()),
                        DbValue::from_time(user.created_at),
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

/// Replaces the password hash of a user; returns whether the user exists.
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

/// Enables or disables a user; returns whether the user exists. Disabling also removes the
/// sessions of the user.
///
/// # Errors
///
/// The database error.
pub async fn set_enabled(database: &Database, id: i64, enabled: bool) -> Result<bool, DbError> {
    database
        .write(move |session| {
            transaction(session, |session| {
                let changed = execute(
                    session,
                    "UPDATE users SET enabled = ? WHERE id = ?",
                    &[DbValue::from_bool(enabled), DbValue::Integer(id)],
                )?;
                if !enabled {
                    execute(
                        session,
                        "DELETE FROM sessions WHERE user_id = ?",
                        &[DbValue::Integer(id)],
                    )?;
                }
                Ok(changed > 0)
            })
        })
        .await
}

/// Removes a user and its sessions; returns whether the user existed.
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

/// Stores a session of a user, under the SHA-256 of its token. When the store holds
/// [`MAX_SESSIONS`] sessions, the oldest is removed first.
///
/// # Errors
///
/// `InvalidRequest` for a token hash that is not 64 lowercase hexadecimal digits; the database
/// error.
pub async fn create_session(
    database: &Database,
    token_hash: String,
    user_id: i64,
    at: SystemTime,
) -> Result<(), DbError> {
    if !valid_token_hash(&token_hash) {
        return Err(DbError::InvalidRequest("session"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let count = query(session, "SELECT COUNT(*) FROM sessions", &[])?
                    .rows
                    .first()
                    .and_then(|r| r.first())
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                if count >= i64::from(MAX_SESSIONS) {
                    let excess = count - i64::from(MAX_SESSIONS) + 1;
                    execute(
                        session,
                        "DELETE FROM sessions WHERE token_hash IN (SELECT token_hash FROM sessions \
                         ORDER BY created_at, token_hash LIMIT ?)",
                        &[DbValue::Integer(excess)],
                    )?;
                }
                execute(
                    session,
                    "INSERT INTO sessions (token_hash, user_id, created_at, last_used_at) \
                     VALUES (?, ?, ?, ?)",
                    &[
                        DbValue::text(token_hash.clone()),
                        DbValue::Integer(user_id),
                        DbValue::from_time(at),
                        DbValue::from_time(at),
                    ],
                )
                .map(drop)
            })
        })
        .await
}

/// The user of a session, by the SHA-256 of its token; `None` when no such session exists.
///
/// # Errors
///
/// The database error.
pub async fn session_user(
    database: &Database,
    token_hash: &str,
) -> Result<Option<UserRecord>, DbError> {
    if !valid_token_hash(token_hash) {
        return Ok(None);
    }
    let hash = token_hash.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {USER_COLUMNS} FROM sessions JOIN users ON users.id = sessions.user_id \
                     WHERE sessions.token_hash = ?"
                ),
                &[DbValue::text(hash)],
            )?;
            rows.rows.first().map(|row| user_of(row)).transpose()
        })
        .await
}

/// Removes a session; returns whether it existed.
///
/// # Errors
///
/// The database error.
pub async fn delete_session(database: &Database, token_hash: &str) -> Result<bool, DbError> {
    if !valid_token_hash(token_hash) {
        return Ok(false);
    }
    let hash = token_hash.to_owned();
    database
        .write(move |session| {
            execute(
                session,
                "DELETE FROM sessions WHERE token_hash = ?",
                &[DbValue::text(hash)],
            )
            .map(|changed| changed > 0)
        })
        .await
}

/// Removes the sessions of a user except `keep` (the SHA-256 of a token); returns how many.
///
/// # Errors
///
/// The database error.
pub async fn delete_sessions_of(
    database: &Database,
    user_id: i64,
    keep: Option<String>,
) -> Result<u64, DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "DELETE FROM sessions WHERE user_id = ? AND token_hash <> ?",
                &[
                    DbValue::Integer(user_id),
                    DbValue::text(keep.clone().unwrap_or_default()),
                ],
            )
        })
        .await
}

/// Number of stored sessions (tests and monitoring).
///
/// # Errors
///
/// The database error.
pub async fn count_sessions(database: &Database) -> Result<u64, DbError> {
    database
        .read(move |session| {
            let rows = query(session, "SELECT COUNT(*) FROM sessions", &[])?;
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

#[cfg(test)]
mod tests;
