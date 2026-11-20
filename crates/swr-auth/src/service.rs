// SPDX-License-Identifier: GPL-3.0-or-later

//! The authentication service: users, sign-in, the minimal session contract of task 116 and the
//! authentication-active predicate. Sessions get their complete life cycle (expiry, renewal,
//! revocation lists) from task 118; authorization from task 117.
//!
//! - **Uniform failure.** Unknown user, wrong password and disabled user give the same
//!   [`AuthError::SignInFailed`] after the same work: an unknown user is verified against a hash
//!   of a random password made at start-up with the current parameters.
//! - **Input bounds first.** An empty or over-long user name or password is refused before any
//!   lookup or hashing; nothing is truncated.
//! - **Off the runtime.** Every hash and verification runs on the [`HashPool`].
//! - **Re-hash.** A successful sign-in whose stored hash has other parameters than the current
//!   ones stores a new hash made with them.
//! - **Sessions.** A random token per sign-in (no fixation); the store keeps its SHA-256 only. A
//!   small in-memory map of the sessions already checked saves a database read per request; it
//!   is cleared whenever a user changes.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{Sensitive, ThreadManager};
use swr_storage::credentials::{self, NewUser, UserRecord};
use swr_storage::db::Database;

use crate::error::{AuthError, FieldProblem};
use crate::password::{
    HashParams, MAX_PASSWORD_BYTES, MAX_PASSWORD_CHARS, Password, check_policy, hash_password,
    needs_rehash, verify_password,
};
use crate::pool::{DEFAULT_QUEUE, DEFAULT_WORKERS, HashPool};
use crate::token::SessionToken;
use crate::user::{MAX_SIGN_IN_NAME_CHARS, Role, User, name_key, validate_user_name};

/// Most sessions kept in the in-memory map; a full map is emptied (the store stays the truth).
const MAX_CACHED_SESSIONS: usize = 1_024;

/// Who a session belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Identifier of the user.
    pub user_id: i64,
    /// The name as entered when the user was created.
    pub name: String,
    /// The role.
    pub role: Role,
}

/// A successful sign-in.
#[derive(Debug)]
pub struct SignedIn {
    /// The new session token, for the cookie; the store has only its hash.
    pub token: SessionToken,
    /// The user.
    pub principal: Principal,
    /// Whether the stored hash was replaced by one with the current parameters.
    pub rehashed: bool,
}

struct Inner {
    database: Database,
    params: HashParams,
    pool: HashPool,
    /// Hash of a random password with the current parameters, verified for unknown users.
    dummy: Sensitive<String>,
    active: AtomicBool,
    sessions: Mutex<HashMap<String, Principal>>,
}

/// The authentication service. Cheap to clone.
#[derive(Clone)]
pub struct Authenticator {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Authenticator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Authenticator")
            .field("params", &self.inner.params)
            .field("active", &self.is_active())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Checks the bounds of a sign-in request, before any lookup or hashing.
///
/// # Errors
///
/// [`AuthError::InvalidRequest`] naming every empty or over-long field.
pub fn check_sign_in_input(user_name: &str, password: &Password) -> Result<(), AuthError> {
    let mut fields: Vec<FieldProblem> = Vec::new();
    if user_name.is_empty() {
        fields.push(("userName", "auth.required"));
    } else if user_name.chars().count() > MAX_SIGN_IN_NAME_CHARS
        || user_name.len() > credentials::MAX_NAME_BYTES
    {
        fields.push(("userName", "auth.too_long"));
    }
    fields.extend(password_bounds("password", password));
    if fields.is_empty() {
        Ok(())
    } else {
        Err(AuthError::InvalidRequest { fields })
    }
}

fn password_bounds(field: &'static str, password: &Password) -> Option<FieldProblem> {
    if password.is_empty() {
        Some((field, "auth.required"))
    } else if password.expose().len() > MAX_PASSWORD_BYTES || password.chars() > MAX_PASSWORD_CHARS
    {
        Some((field, "auth.too_long"))
    } else {
        None
    }
}

fn user_of(record: UserRecord) -> Result<User, AuthError> {
    Ok(User {
        id: record.id,
        role: Role::from_name(&record.role).ok_or(AuthError::Failed("stored role"))?,
        name: record.name,
        enabled: record.enabled,
        created_at: record.created_at,
        last_sign_in_at: record.last_sign_in_at,
    })
}

impl Authenticator {
    /// Starts the service over the credential store with the default pool (2 threads, 8 waiting).
    /// Makes the hash of the unknown users on the calling thread: call it at start-up, outside
    /// the asynchronous runtime. The predicate is `false` until [`Authenticator::refresh`].
    ///
    /// # Errors
    ///
    /// [`AuthError::Failed`] when a thread, the random source or the hashing fails.
    pub fn start(
        database: Database,
        params: HashParams,
        threads: &ThreadManager,
    ) -> Result<Self, AuthError> {
        Self::start_with(database, params, threads, DEFAULT_WORKERS, DEFAULT_QUEUE)
    }

    /// [`Authenticator::start`] with another pool size.
    ///
    /// # Errors
    ///
    /// As [`Authenticator::start`].
    pub fn start_with(
        database: Database,
        params: HashParams,
        threads: &ThreadManager,
        workers: usize,
        queue: usize,
    ) -> Result<Self, AuthError> {
        let pool = HashPool::start(threads, workers, queue)?;
        let random = SessionToken::generate()?;
        let dummy = hash_password(&Password::new(random.expose().to_owned()), params)?;
        Ok(Self {
            inner: Arc::new(Inner {
                database,
                params,
                pool,
                dummy: Sensitive::new(dummy),
                active: AtomicBool::new(false),
                sessions: Mutex::new(HashMap::new()),
            }),
        })
    }

    /// The parameters of new hashes.
    #[must_use]
    pub fn params(&self) -> HashParams {
        self.inner.params
    }

    /// The authentication-active predicate: at least one enabled administrator exists (as of the
    /// last [`Authenticator::refresh`], which every change made through this service runs).
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.inner.active.load(Ordering::Acquire)
    }

    /// Reads the predicate from the store.
    ///
    /// # Errors
    ///
    /// The store error; the predicate keeps its previous value.
    pub async fn refresh(&self) -> Result<bool, AuthError> {
        let admins = credentials::count_enabled_admins(&self.inner.database).await?;
        let active = admins > 0;
        self.inner.active.store(active, Ordering::Release);
        Ok(active)
    }

    async fn refresh_quietly(&self) {
        // A failed read keeps the previous value; the next change or start-up reads it again.
        let _ = self.refresh().await;
    }

    /// Signs a user in: checks the input bounds, verifies the password on the hashing threads
    /// (against a dummy hash for an unknown user), re-hashes with the current parameters when
    /// needed, and stores a new session.
    ///
    /// # Errors
    ///
    /// [`AuthError::InvalidRequest`] for an empty or over-long input; [`AuthError::SignInFailed`]
    /// for an unknown user, a wrong password or a disabled user; `Busy`, `Unavailable`, `Failed`.
    pub async fn sign_in(
        &self,
        user_name: &str,
        password: Password,
    ) -> Result<SignedIn, AuthError> {
        check_sign_in_input(user_name, &password)?;
        let record = credentials::find_user(&self.inner.database, &name_key(user_name)).await?;
        let stored = record.as_ref().map_or_else(
            || self.inner.dummy.expose().clone(),
            |user| user.password_hash.expose().clone(),
        );
        let params = self.inner.params;
        let (matched, new_hash) = self
            .inner
            .pool
            .run(move || {
                let matched = verify_password(&password, &stored);
                let new_hash = (matched && needs_rehash(&stored, params))
                    .then(|| hash_password(&password, params).ok())
                    .flatten();
                (matched, new_hash)
            })
            .await?;
        let record = match record {
            Some(user) if matched && user.enabled => user,
            other => {
                return Err(AuthError::SignInFailed {
                    known_user: other.map(|user| user.name),
                });
            }
        };
        let user = user_of(record)?;
        let rehashed = match new_hash {
            Some(hash) => {
                credentials::set_password_hash(&self.inner.database, user.id, Sensitive::new(hash))
                    .await?
            }
            None => false,
        };
        let now = SystemTime::now();
        credentials::record_sign_in(&self.inner.database, user.id, now).await?;
        let token = SessionToken::generate()?;
        credentials::create_session(&self.inner.database, token.hash(), user.id, now).await?;
        let principal = Principal {
            user_id: user.id,
            name: user.name,
            role: user.role,
        };
        self.remember(token.hash(), principal.clone());
        Ok(SignedIn {
            token,
            principal,
            rehashed,
        })
    }

    fn remember(&self, token_hash: String, principal: Principal) {
        let mut sessions = lock(&self.inner.sessions);
        if sessions.len() >= MAX_CACHED_SESSIONS {
            sessions.clear();
        }
        sessions.insert(token_hash, principal);
    }

    fn forget_user(&self, user_id: i64, keep: Option<&str>) {
        lock(&self.inner.sessions)
            .retain(|hash, principal| principal.user_id != user_id || Some(hash.as_str()) == keep);
    }

    /// The user of a session; `None` when the token names no session, or its user is disabled
    /// or removed.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn session(&self, token: &SessionToken) -> Result<Option<Principal>, AuthError> {
        let hash = token.hash();
        if let Some(principal) = lock(&self.inner.sessions).get(&hash) {
            return Ok(Some(principal.clone()));
        }
        let Some(record) = credentials::session_user(&self.inner.database, &hash).await? else {
            return Ok(None);
        };
        if !record.enabled {
            return Ok(None);
        }
        let user = user_of(record)?;
        let principal = Principal {
            user_id: user.id,
            name: user.name,
            role: user.role,
        };
        self.remember(hash, principal.clone());
        Ok(Some(principal))
    }

    /// Ends a session on the server; returns its user when it existed.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn sign_out(&self, token: &SessionToken) -> Result<Option<Principal>, AuthError> {
        let principal = self.session(token).await?;
        let hash = token.hash();
        lock(&self.inner.sessions).remove(&hash);
        credentials::delete_session(&self.inner.database, &hash).await?;
        Ok(principal)
    }

    /// Changes the password of the user of a session, which must give its current password. The
    /// other sessions of the user end; this one stays.
    ///
    /// # Errors
    ///
    /// `NotAuthenticated` without a valid session; `InvalidRequest` for an empty or over-long
    /// current password; `PasswordPolicy` for the new one; `CurrentPasswordIncorrect`; store and
    /// pool errors.
    pub async fn change_password(
        &self,
        token: &SessionToken,
        current: Password,
        new: Password,
    ) -> Result<Principal, AuthError> {
        let principal = self
            .session(token)
            .await?
            .ok_or(AuthError::NotAuthenticated)?;
        if let Some(problem) = password_bounds("currentPassword", &current) {
            return Err(AuthError::InvalidRequest {
                fields: vec![problem],
            });
        }
        check_policy(&new, &principal.name, "newPassword")?;
        let record = credentials::user_by_id(&self.inner.database, principal.user_id)
            .await?
            .ok_or(AuthError::NotAuthenticated)?;
        let stored = record.password_hash.expose().clone();
        let params = self.inner.params;
        let new_hash = self
            .inner
            .pool
            .run(move || verify_password(&current, &stored).then(|| hash_password(&new, params)))
            .await?
            .ok_or(AuthError::CurrentPasswordIncorrect)??;
        credentials::set_password_hash(
            &self.inner.database,
            principal.user_id,
            Sensitive::new(new_hash),
        )
        .await?;
        let keep = token.hash();
        credentials::delete_sessions_of(
            &self.inner.database,
            principal.user_id,
            Some(keep.clone()),
        )
        .await?;
        self.forget_user(principal.user_id, Some(&keep));
        Ok(principal)
    }

    /// Creates a user. The first enabled `admin` makes authentication active.
    ///
    /// # Errors
    ///
    /// `InvalidUserName`, `PasswordPolicy`, `UserExists`, store and pool errors.
    pub async fn create_user(
        &self,
        user_name: &str,
        role: Role,
        password: Password,
    ) -> Result<User, AuthError> {
        validate_user_name(user_name)?;
        check_policy(&password, user_name, "password")?;
        let params = self.inner.params;
        let hash = self
            .inner
            .pool
            .run(move || hash_password(&password, params))
            .await??;
        let created_at = SystemTime::now();
        let id = credentials::create_user(
            &self.inner.database,
            NewUser {
                name: user_name.to_owned(),
                name_key: name_key(user_name),
                role: role.name().to_owned(),
                enabled: true,
                password_hash: Sensitive::new(hash),
                created_at,
            },
        )
        .await?;
        self.refresh_quietly().await;
        Ok(User {
            id,
            name: user_name.to_owned(),
            role,
            enabled: true,
            created_at,
            last_sign_in_at: None,
        })
    }

    async fn guard_last_admin(&self, id: i64) -> Result<UserRecord, AuthError> {
        let record = credentials::user_by_id(&self.inner.database, id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        if record.role == Role::Admin.name()
            && record.enabled
            && credentials::count_enabled_admins(&self.inner.database).await? <= 1
        {
            return Err(AuthError::LastAdministrator);
        }
        Ok(record)
    }

    /// Enables or disables a user; disabling ends its sessions. The last enabled administrator
    /// cannot be disabled.
    ///
    /// # Errors
    ///
    /// `UserNotFound`, `LastAdministrator`, store errors.
    pub async fn set_enabled(&self, id: i64, enabled: bool) -> Result<(), AuthError> {
        if !enabled {
            self.guard_last_admin(id).await?;
        }
        if !credentials::set_enabled(&self.inner.database, id, enabled).await? {
            return Err(AuthError::UserNotFound);
        }
        self.forget_user(id, None);
        self.refresh_quietly().await;
        Ok(())
    }

    /// Removes a user and its sessions. The last enabled administrator cannot be removed.
    ///
    /// # Errors
    ///
    /// `UserNotFound`, `LastAdministrator`, store errors.
    pub async fn delete_user(&self, id: i64) -> Result<(), AuthError> {
        self.guard_last_admin(id).await?;
        if !credentials::delete_user(&self.inner.database, id).await? {
            return Err(AuthError::UserNotFound);
        }
        self.forget_user(id, None);
        self.refresh_quietly().await;
        Ok(())
    }

    /// Every user, by name.
    ///
    /// # Errors
    ///
    /// Store errors.
    pub async fn list_users(&self) -> Result<Vec<User>, AuthError> {
        credentials::list_users(&self.inner.database)
            .await?
            .into_iter()
            .map(user_of)
            .collect()
    }

    /// Stops the hashing threads within `deadline`; returns whether they stopped. The store is
    /// closed by its owner.
    #[must_use = "false names threads that did not stop"]
    pub fn shutdown(&self, deadline: Duration) -> bool {
        self.inner.pool.shutdown(deadline)
    }
}

#[cfg(test)]
mod tests;
