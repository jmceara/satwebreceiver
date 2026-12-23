// SPDX-License-Identifier: GPL-3.0-or-later

//! The tokens of the external API in the credential store (task 361, ADR-041 decision 3). A row
//! keeps the SHA-256 of the token, the first 8 digits for the list, the scopes as text, the
//! times, the last use and the revocation with its cause. The token itself is never stored and
//! nothing here receives it. Only `swr-auth` calls this module: the form of the token, the scope
//! catalog, the limits' meaning and the time rules are there.

use std::time::SystemTime;

use swr_core::Sensitive;

use super::{MAX_CLIENT_ADDRESS_BYTES, ids_of, single_integer, valid_cause, valid_token_hash};
use crate::db::contract::{execute, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};

/// Most rows the table keeps, live and ended: beyond it the oldest ended rows go first.
pub const MAX_API_TOKEN_ROWS: u32 = 1_024;
/// Longest token name, in bytes.
pub const MAX_API_TOKEN_NAME_BYTES: usize = 256;
/// Longest stored list of scopes, in bytes.
pub const MAX_API_TOKEN_SCOPES_BYTES: usize = 512;
/// Length of the visible prefix kept for the list.
pub const API_TOKEN_PREFIX_LEN: usize = 8;

/// A token to store.
#[derive(Clone, Debug)]
pub struct NewApiToken {
    /// The SHA-256 of the token, 64 lowercase hexadecimal digits.
    pub token_hash: Sensitive<String>,
    /// The owner.
    pub user_id: i64,
    /// The name given to the token.
    pub name: String,
    /// The first 8 hexadecimal digits of the token.
    pub prefix: String,
    /// The scope names, comma-separated.
    pub scopes: String,
    /// Creation time.
    pub created_at: SystemTime,
    /// Expiry time.
    pub expires_at: SystemTime,
}

/// A stored token. Never carries the token hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApiTokenRecord {
    /// Public identifier, never reused.
    pub id: i64,
    /// The owner.
    pub user_id: i64,
    /// The stored name of the owner.
    pub owner_name: String,
    /// The name given to the token.
    pub name: String,
    /// The first 8 hexadecimal digits of the token.
    pub prefix: String,
    /// The scope names, comma-separated.
    pub scopes: String,
    /// Creation time.
    pub created_at: SystemTime,
    /// Expiry time.
    pub expires_at: SystemTime,
    /// Last recorded use.
    pub last_used_at: Option<SystemTime>,
    /// Client address of the last recorded use.
    pub last_used_address: Option<String>,
    /// When the token was revoked, if it was.
    pub revoked_at: Option<SystemTime>,
    /// Why it was revoked (a cause name of `swr-auth`).
    pub revoke_cause: Option<String>,
}

/// A live token read at start-up, with what the verification keeps in memory.
#[derive(Clone, Debug)]
pub struct LoadedApiToken {
    /// The row.
    pub record: ApiTokenRecord,
    /// The SHA-256 of the token.
    pub token_hash: Sensitive<String>,
    /// The present role of the owner.
    pub role: String,
    /// Whether the owner may sign in.
    pub owner_enabled: bool,
}

/// What [`create_api_token`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CreateApiToken {
    /// Stored, with this identifier.
    Created(i64),
    /// The owner already has the most live tokens.
    UserLimit,
    /// The store already has the most live tokens.
    TotalLimit,
    /// The table is full of live tokens' rows (cannot happen with the limits in force).
    Full,
}

const COLUMNS: &str = "api_tokens.id, api_tokens.user_id, users.name, api_tokens.name, \
     api_tokens.prefix, api_tokens.scopes, api_tokens.created_at, api_tokens.expires_at, \
     api_tokens.last_used_at, api_tokens.last_used_address, api_tokens.revoked_at, \
     api_tokens.revoke_cause";

/// Number of columns of [`COLUMNS`].
const COLUMN_COUNT: usize = 12;

fn record_of(row: &[DbValue]) -> Result<ApiTokenRecord, DbError> {
    let integer = |index: usize| row.get(index).and_then(DbValue::as_i64);
    let text = |index: usize| row.get(index).and_then(DbValue::as_str).map(str::to_owned);
    Ok(ApiTokenRecord {
        id: integer(0).ok_or(DbError::Corrupt)?,
        user_id: integer(1).ok_or(DbError::Corrupt)?,
        owner_name: text(2).ok_or(DbError::Corrupt)?,
        name: text(3).ok_or(DbError::Corrupt)?,
        prefix: text(4).ok_or(DbError::Corrupt)?,
        scopes: text(5).ok_or(DbError::Corrupt)?,
        created_at: time_from_micros(integer(6).ok_or(DbError::Corrupt)?),
        expires_at: time_from_micros(integer(7).ok_or(DbError::Corrupt)?),
        last_used_at: integer(8).map(time_from_micros),
        last_used_address: text(9),
        revoked_at: integer(10).map(time_from_micros),
        revoke_cause: text(11),
    })
}

fn valid_new(new: &NewApiToken) -> bool {
    valid_token_hash(new.token_hash.expose())
        && !new.name.is_empty()
        && new.name.len() <= MAX_API_TOKEN_NAME_BYTES
        && new.prefix.len() == API_TOKEN_PREFIX_LEN
        && new
            .prefix
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && !new.scopes.is_empty()
        && new.scopes.len() <= MAX_API_TOKEN_SCOPES_BYTES
        && new.expires_at > new.created_at
}

/// Stores a token. A token is live while it is not revoked and its expiry is after `now`; the
/// call refuses (writing nothing) when the owner has `per_user` live tokens or the store has
/// `total`. When the table holds [`MAX_API_TOKEN_ROWS`] rows, the oldest ended ones are removed.
///
/// # Errors
///
/// `InvalidRequest` for a hash that is not 64 lowercase hexadecimal digits, a text out of its
/// limits, an expiry not after the creation or a zero bound; the database error.
pub async fn create_api_token(
    database: &Database,
    new: NewApiToken,
    per_user: u32,
    total: u32,
    now: SystemTime,
) -> Result<CreateApiToken, DbError> {
    if !valid_new(&new) || per_user == 0 || total == 0 {
        return Err(DbError::InvalidRequest("api token"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let at = DbValue::from_time(now);
                let live = |session: &mut dyn crate::db::Session, user: Option<i64>| {
                    let (sql, params) = match user {
                        Some(id) => (
                            "SELECT COUNT(*) FROM api_tokens WHERE user_id = ? \
                             AND revoked_at IS NULL AND expires_at > ?",
                            vec![DbValue::Integer(id), at.clone()],
                        ),
                        None => (
                            "SELECT COUNT(*) FROM api_tokens \
                             WHERE revoked_at IS NULL AND expires_at > ?",
                            vec![at.clone()],
                        ),
                    };
                    query(session, sql, &params).map(|rows| single_integer(&rows.rows).unwrap_or(0))
                };
                if live(session, Some(new.user_id))? >= i64::from(per_user) {
                    return Ok(CreateApiToken::UserLimit);
                }
                if live(session, None)? >= i64::from(total) {
                    return Ok(CreateApiToken::TotalLimit);
                }
                let count =
                    single_integer(&query(session, "SELECT COUNT(*) FROM api_tokens", &[])?.rows)
                        .unwrap_or(0);
                if count >= i64::from(MAX_API_TOKEN_ROWS) {
                    let excess = count - i64::from(MAX_API_TOKEN_ROWS) + 1;
                    let victims = query(
                        session,
                        "SELECT id FROM api_tokens WHERE revoked_at IS NOT NULL OR expires_at <= ? \
                         ORDER BY COALESCE(revoked_at, expires_at), id LIMIT ?",
                        &[at.clone(), DbValue::Integer(excess)],
                    )?;
                    let victims = ids_of(&victims.rows);
                    if i64::try_from(victims.len()).unwrap_or(0) < excess {
                        return Ok(CreateApiToken::Full);
                    }
                    for id in victims {
                        execute(
                            session,
                            "DELETE FROM api_tokens WHERE id = ?",
                            &[DbValue::Integer(id)],
                        )?;
                    }
                }
                execute(
                    session,
                    "INSERT INTO api_tokens (user_id, name, token_hash, prefix, scopes, \
                     created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::Integer(new.user_id),
                        DbValue::text(new.name.clone()),
                        DbValue::text(new.token_hash.expose().clone()),
                        DbValue::text(new.prefix.clone()),
                        DbValue::text(new.scopes.clone()),
                        DbValue::from_time(new.created_at),
                        DbValue::from_time(new.expires_at),
                    ],
                )?;
                let id = single_integer(
                    &query(
                        session,
                        "SELECT id FROM api_tokens WHERE token_hash = ?",
                        &[DbValue::text(new.token_hash.expose().clone())],
                    )?
                    .rows,
                )
                .ok_or(DbError::Corrupt)?;
                Ok(CreateApiToken::Created(id))
            })
        })
        .await
}

/// The tokens that are not revoked, with the hash, the present role of the owner and whether the
/// owner may sign in: what the verification keeps in memory. Expired ones are included (they
/// stay until purged, and the clock may be corrected).
///
/// # Errors
///
/// The database error.
pub async fn load_live_api_tokens(database: &Database) -> Result<Vec<LoadedApiToken>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {COLUMNS}, api_tokens.token_hash, users.role, users.enabled \
                     FROM api_tokens JOIN users ON users.id = api_tokens.user_id \
                     WHERE api_tokens.revoked_at IS NULL \
                     ORDER BY api_tokens.id LIMIT {MAX_API_TOKEN_ROWS}"
                ),
                &[],
            )?;
            rows.rows
                .iter()
                .map(|row| {
                    let text = |index: usize| {
                        row.get(COLUMN_COUNT + index)
                            .and_then(DbValue::as_str)
                            .map(str::to_owned)
                            .ok_or(DbError::Corrupt)
                    };
                    Ok(LoadedApiToken {
                        record: record_of(row)?,
                        token_hash: Sensitive::new(text(0)?),
                        role: text(1)?,
                        owner_enabled: row
                            .get(COLUMN_COUNT + 2)
                            .and_then(DbValue::as_bool)
                            .ok_or(DbError::Corrupt)?,
                    })
                })
                .collect()
        })
        .await
}

/// The tokens of one user, or of every user, newest first (ended ones until purged).
///
/// # Errors
///
/// The database error.
pub async fn list_api_tokens(
    database: &Database,
    user_id: Option<i64>,
) -> Result<Vec<ApiTokenRecord>, DbError> {
    database
        .read(move |session| {
            let (filter, params) = match user_id {
                Some(user) => ("WHERE api_tokens.user_id = ?", vec![DbValue::Integer(user)]),
                None => ("", Vec::new()),
            };
            let rows = query(
                session,
                &format!(
                    "SELECT {COLUMNS} FROM api_tokens JOIN users ON users.id = api_tokens.user_id \
                     {filter} ORDER BY api_tokens.created_at DESC, api_tokens.id DESC \
                     LIMIT {MAX_API_TOKEN_ROWS}"
                ),
                &params,
            )?;
            rows.rows.iter().map(|row| record_of(row)).collect()
        })
        .await
}

/// The token with this identifier.
///
/// # Errors
///
/// The database error.
pub async fn api_token_by_id(
    database: &Database,
    id: i64,
) -> Result<Option<ApiTokenRecord>, DbError> {
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!(
                    "SELECT {COLUMNS} FROM api_tokens JOIN users ON users.id = api_tokens.user_id \
                     WHERE api_tokens.id = ?"
                ),
                &[DbValue::Integer(id)],
            )?;
            rows.rows.first().map(|row| record_of(row)).transpose()
        })
        .await
}

/// Records the last use of a live token and the client address.
///
/// # Errors
///
/// `InvalidRequest` for an address over its limit; the database error.
pub async fn touch_api_token(
    database: &Database,
    id: i64,
    at: SystemTime,
    address: &str,
) -> Result<(), DbError> {
    if address.len() > MAX_CLIENT_ADDRESS_BYTES {
        return Err(DbError::InvalidRequest("client address"));
    }
    let address = address.to_owned();
    database
        .write(move |session| {
            execute(
                session,
                "UPDATE api_tokens SET last_used_at = ?, last_used_address = ? \
                 WHERE id = ? AND revoked_at IS NULL",
                &[
                    DbValue::from_time(at),
                    DbValue::text(address.clone()),
                    DbValue::Integer(id),
                ],
            )
            .map(drop)
        })
        .await
}

/// Revokes live tokens by identifier; returns the `(id, owner)` of those that were live.
///
/// # Errors
///
/// `InvalidRequest` for a cause that is not 1 to 32 lowercase letters and `_`; the database
/// error.
pub async fn revoke_api_tokens(
    database: &Database,
    ids: Vec<i64>,
    at: SystemTime,
    cause: &'static str,
) -> Result<Vec<(i64, i64)>, DbError> {
    if !valid_cause(cause) {
        return Err(DbError::InvalidRequest("cause"));
    }
    database
        .write(move |session| {
            transaction(session, |session| {
                let mut revoked = Vec::new();
                for id in &ids {
                    let owner = single_integer(
                        &query(
                            session,
                            "SELECT user_id FROM api_tokens WHERE id = ? AND revoked_at IS NULL",
                            &[DbValue::Integer(*id)],
                        )?
                        .rows,
                    );
                    let Some(owner) = owner else { continue };
                    execute(
                        session,
                        "UPDATE api_tokens SET revoked_at = ?, revoke_cause = ? WHERE id = ?",
                        &[
                            DbValue::from_time(at),
                            DbValue::text(cause),
                            DbValue::Integer(*id),
                        ],
                    )?;
                    revoked.push((*id, owner));
                }
                Ok(revoked)
            })
        })
        .await
}

/// Revokes the live tokens of a user; returns their identifiers.
///
/// # Errors
///
/// As [`revoke_api_tokens`].
pub async fn revoke_api_tokens_of(
    database: &Database,
    user_id: i64,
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
                    "SELECT id FROM api_tokens WHERE user_id = ? AND revoked_at IS NULL",
                    &[DbValue::Integer(user_id)],
                )?;
                let ids = ids_of(&rows.rows);
                for id in &ids {
                    execute(
                        session,
                        "UPDATE api_tokens SET revoked_at = ?, revoke_cause = ? WHERE id = ?",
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

/// Removes the rows revoked or expired before `before`; returns how many went.
///
/// # Errors
///
/// The database error.
pub async fn purge_api_tokens(database: &Database, before: SystemTime) -> Result<u64, DbError> {
    database
        .write(move |session| {
            execute(
                session,
                "DELETE FROM api_tokens WHERE (revoked_at IS NOT NULL AND revoked_at < ?) \
                 OR expires_at < ?",
                &[DbValue::from_time(before), DbValue::from_time(before)],
            )
        })
        .await
}

/// Number of stored rows, live and ended (tests and monitoring).
///
/// # Errors
///
/// The database error.
pub async fn count_api_tokens(database: &Database) -> Result<u64, DbError> {
    database
        .read(move |session| {
            let rows = query(session, "SELECT COUNT(*) FROM api_tokens", &[])?;
            Ok(u64::try_from(single_integer(&rows.rows).unwrap_or(0)).unwrap_or(0))
        })
        .await
}

#[cfg(test)]
mod tests;
