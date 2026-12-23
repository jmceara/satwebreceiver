// SPDX-License-Identifier: GPL-3.0-or-later

//! The authentication service: users, sign-in, the session life cycle (task 118) and the
//! authentication-active predicate; authorization is task 117.
//!
//! - **Uniform failure.** Unknown user, wrong password and disabled user give the same
//!   [`AuthError::SignInFailed`] after the same work: an unknown user is verified against a hash
//!   of a random password made at start-up with the current parameters.
//! - **Input bounds first.** An empty or over-long user name or password is refused before any
//!   lookup or hashing; nothing is truncated.
//! - **Off the runtime.** Every hash and verification runs on the [`HashPool`].
//! - **Re-hash.** A successful sign-in whose stored hash has other parameters than the current
//!   ones stores a new hash made with them.
//! - **Sessions.** A random token per sign-in and per password change (no fixation); the store
//!   keeps its SHA-256 only. The live sessions are kept in a bounded in-memory map, the source of
//!   their monotonic ages ([`crate::session`]); every revocation removes them from it
//!   synchronously before it returns, and an epoch counter stops a concurrent store read from
//!   putting one back. Each ended session is published once on
//!   [`Authenticator::session_events`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use swr_core::{EventBus, Sensitive, ThreadManager};
use swr_storage::credentials::{self, NewSession, NewUser, UserRecord};
use swr_storage::db::Database;

use crate::api_token::{TokenEnd, TokenEvent};
use crate::error::{AuthError, FieldProblem};
use crate::password::{
    HashParams, MAX_PASSWORD_BYTES, MAX_PASSWORD_CHARS, Password, check_policy, hash_password,
    needs_rehash, verify_password,
};
use crate::pool::{DEFAULT_QUEUE, DEFAULT_WORKERS, HashPool};
use crate::session::{
    ClientInfo, Clock, EndCause, Live, SecurityEvent, SessionCheck, SessionEnded, SessionInfo,
    SessionPolicy, SystemClock,
};
use crate::setup::{SetupCode, SetupGate};
use crate::token::SessionToken;
use crate::user::{MAX_SIGN_IN_NAME_CHARS, Role, User, name_key, validate_user_name};

mod api_tokens;

pub use api_tokens::TokenPurge;

/// Most sessions kept in the in-memory map: as many as the store holds, so every live session of
/// this run keeps its monotonic ages. A full map drops its longest idle entry.
const MAX_CACHED_SESSIONS: usize = credentials::MAX_SESSIONS as usize;
/// Store reads of one validation while revocations keep running.
const LOAD_ATTEMPTS: usize = 4;

/// Who a session belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// Public identifier of the session (never the token; task 120 matches connections by it).
    pub session_id: i64,
    /// Identifier of the user.
    pub user_id: i64,
    /// The name as entered when the user was created.
    pub name: String,
    /// The role.
    pub role: Role,
    /// The user must choose a new password before anything else (task 173).
    pub must_change_password: bool,
}

/// What the first-access flow needs to create the first administrator.
#[derive(Debug)]
pub struct SetupRequest {
    /// The user name of the administrator.
    pub user_name: String,
    /// The password.
    pub password: Password,
    /// The one-time setup code; ignored when `local`.
    pub code: Option<String>,
    /// The request came from the machine itself (loopback, not through a proxy): the code is not
    /// needed.
    pub local: bool,
}

/// A successful sign-in (or a renewal after a password change).
#[derive(Debug)]
pub struct SignedIn {
    /// The new session token, for the cookie; the store has only its hash.
    pub token: SessionToken,
    /// The user and the new session.
    pub principal: Principal,
    /// Whether the stored hash was replaced by one with the current parameters.
    pub rehashed: bool,
}

/// What [`Authenticator::purge`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PurgeReport {
    /// Sessions found expired and ended.
    pub expired: usize,
    /// Ended sessions removed from the store.
    pub removed: u64,
    /// API tokens found past their expiry and reported (task 361).
    pub tokens_expired: usize,
    /// API token rows removed from the store (revoked or expired for 30 days).
    pub tokens_removed: u64,
}

/// How the service starts.
#[derive(Clone)]
pub struct AuthOptions {
    /// Parameters of new hashes.
    pub params: HashParams,
    /// Hashing threads.
    pub workers: usize,
    /// Hashes that may wait.
    pub queue: usize,
    /// Session expiry and bounds.
    pub sessions: SessionPolicy,
    /// The clocks of the sessions.
    pub clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for AuthOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AuthOptions")
            .field("params", &self.params)
            .field("workers", &self.workers)
            .field("queue", &self.queue)
            .field("sessions", &self.sessions)
            .finish_non_exhaustive()
    }
}

impl AuthOptions {
    /// The default pool and session policy, the system clock, and these hash parameters.
    #[must_use]
    pub fn new(params: HashParams) -> Self {
        Self {
            params,
            workers: DEFAULT_WORKERS,
            queue: DEFAULT_QUEUE,
            sessions: SessionPolicy::DEFAULT,
            clock: Arc::new(SystemClock),
        }
    }
}

struct Inner {
    database: Database,
    params: HashParams,
    pool: HashPool,
    /// Hash of a random password with the current parameters, verified for unknown users.
    dummy: Sensitive<String>,
    active: AtomicBool,
    policy: SessionPolicy,
    clock: Arc<dyn Clock>,
    events: EventBus<SessionEnded>,
    /// Failed sign-ins and lockouts (task 314).
    security: EventBus<SecurityEvent>,
    /// Incremented by every revocation; see the module documentation.
    epoch: AtomicU64,
    /// Live sessions by token hash.
    sessions: Mutex<HashMap<String, Live>>,
    /// The API tokens that are not revoked, by hash (task 361).
    tokens: Mutex<HashMap<String, api_tokens::TokenLive>>,
    /// The tokens were read from the store.
    tokens_loaded: AtomicBool,
    /// The life of the API tokens, for the security log.
    token_events: EventBus<TokenEvent>,
    /// The one-time setup code (task 173).
    setup: Mutex<SetupGate>,
    /// A first-access request is running.
    setup_busy: AtomicBool,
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
            .field("policy", &self.inner.policy)
            .field("active", &self.is_active())
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn insert_bounded(sessions: &mut HashMap<String, Live>, hash: String, live: Live, now: Instant) {
    if sessions.len() >= MAX_CACHED_SESSIONS && !sessions.contains_key(&hash) {
        // The longest idle goes; it is read again from the store when used.
        if let Some(oldest) = sessions
            .iter()
            .max_by_key(|(_, live)| live.idle(now))
            .map(|(hash, _)| hash.clone())
        {
            sessions.remove(&oldest);
        }
    }
    sessions.insert(hash, live);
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
        must_change_password: record.must_change_password,
    })
}

fn cause_of(record: &credentials::SessionRecord) -> EndCause {
    record
        .revoke_cause
        .as_deref()
        .and_then(EndCause::from_name)
        .unwrap_or(EndCause::Revoked)
}

impl Authenticator {
    /// Starts the service over the credential store with the default pool (2 threads, 8 waiting)
    /// and the default session policy. Makes the hash of the unknown users on the calling thread:
    /// call it at start-up, outside the asynchronous runtime. The predicate is `false` until
    /// [`Authenticator::refresh`].
    ///
    /// # Errors
    ///
    /// [`AuthError::Failed`] when a thread, the random source or the hashing fails.
    pub fn start(
        database: Database,
        params: HashParams,
        threads: &ThreadManager,
    ) -> Result<Self, AuthError> {
        Self::start_with_options(database, AuthOptions::new(params), threads)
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
        Self::start_with_options(
            database,
            AuthOptions {
                workers,
                queue,
                ..AuthOptions::new(params)
            },
            threads,
        )
    }

    /// [`Authenticator::start`] with every option.
    ///
    /// # Errors
    ///
    /// As [`Authenticator::start`].
    pub fn start_with_options(
        database: Database,
        options: AuthOptions,
        threads: &ThreadManager,
    ) -> Result<Self, AuthError> {
        let pool = HashPool::start(threads, options.workers, options.queue)?;
        let random = SessionToken::generate()?;
        let dummy = hash_password(&Password::new(random.expose().to_owned()), options.params)?;
        Ok(Self {
            inner: Arc::new(Inner {
                database,
                params: options.params,
                pool,
                dummy: Sensitive::new(dummy),
                active: AtomicBool::new(false),
                policy: options.sessions,
                clock: options.clock,
                events: EventBus::new(),
                security: EventBus::new(),
                epoch: AtomicU64::new(0),
                sessions: Mutex::new(HashMap::new()),
                tokens: Mutex::new(HashMap::new()),
                tokens_loaded: AtomicBool::new(false),
                token_events: EventBus::new(),
                setup: Mutex::new(SetupGate::default()),
                setup_busy: AtomicBool::new(false),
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
    /// needed, and stores a new session with a new token.
    ///
    /// # Errors
    ///
    /// [`AuthError::InvalidRequest`] for an empty or over-long input; [`AuthError::SignInFailed`]
    /// for an unknown user, a wrong password or a disabled user; `Busy`, `Unavailable`, `Failed`.
    pub async fn sign_in(
        &self,
        user_name: &str,
        password: Password,
        client: &ClientInfo,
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
                let known_user = other.map(|user| user.name);
                self.inner.security.publish(SecurityEvent::SignInFailed {
                    client: client.address.clone(),
                    user: known_user.clone(),
                });
                return Err(AuthError::SignInFailed { known_user });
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
        credentials::record_sign_in(&self.inner.database, user.id, self.inner.clock.wall()).await?;
        let (token, principal) = self.open_session(&user, client).await?;
        Ok(SignedIn {
            token,
            principal,
            rehashed,
        })
    }

    // ---- Sessions (task 118) ----

    /// The expiry policy.
    #[must_use]
    pub fn policy(&self) -> SessionPolicy {
        self.inner.policy
    }

    /// The bus on which every ended session is published once ([`SessionEnded`]).
    #[must_use]
    pub fn session_events(&self) -> &EventBus<SessionEnded> {
        &self.inner.events
    }

    /// The bus of the security events the alerts read: failed sign-ins, published here, and
    /// lockouts, reported by the throttle of the Web API.
    #[must_use]
    pub fn security_events(&self) -> &EventBus<SecurityEvent> {
        &self.inner.security
    }

    /// Reports that sign-in attempts from `client` are refused after repeated failures.
    pub fn report_lockout(&self, client: &str) {
        self.inner.security.publish(SecurityEvent::Lockout {
            client: client.to_owned(),
        });
    }

    fn publish(&self, ended: impl IntoIterator<Item = (i64, i64)>, cause: EndCause) {
        for (session_id, user_id) in ended {
            self.inner.events.publish(SessionEnded {
                session_id,
                user_id,
                cause,
            });
        }
    }

    /// Removes sessions from the in-memory map, synchronously; bumps the epoch so a concurrent
    /// read from the store does not put one back.
    fn forget(&self, matches: impl Fn(&Live) -> bool) {
        let mut sessions = lock(&self.inner.sessions);
        sessions.retain(|_, live| !matches(live));
        self.inner.epoch.fetch_add(1, Ordering::AcqRel);
    }

    /// Stores a new session of a user and remembers it.
    async fn open_session(
        &self,
        user: &User,
        client: &ClientInfo,
    ) -> Result<(SessionToken, Principal), AuthError> {
        let token = SessionToken::generate()?;
        let created = credentials::create_session(
            &self.inner.database,
            NewSession {
                token_hash: Sensitive::new(token.hash()),
                user_id: user.id,
                created_at: self.inner.clock.wall(),
                client_address: client.address.clone(),
                user_agent: client.user_agent.clone(),
            },
            self.inner.policy.max_per_user,
        )
        .await?;
        let principal = Principal {
            session_id: created.id,
            user_id: user.id,
            name: user.name.clone(),
            role: user.role,
            must_change_password: user.must_change_password,
        };
        let mut ended: Vec<(i64, i64)> = created.revoked.iter().map(|id| (*id, user.id)).collect();
        ended.extend(created.removed.iter().copied());
        if !ended.is_empty() {
            self.forget(|live| ended.iter().any(|(id, _)| *id == live.principal.session_id));
            self.publish(ended, EndCause::Limit);
        }
        let now = self.inner.clock.monotonic();
        insert_bounded(
            &mut lock(&self.inner.sessions),
            token.hash(),
            Live::new(principal.clone(), now),
            now,
        );
        Ok((token, principal))
    }

    /// Revokes sessions in the store and the map, and reports those that were live.
    async fn end_sessions(
        &self,
        ids: Vec<i64>,
        user_id: i64,
        cause: EndCause,
    ) -> Result<Vec<i64>, AuthError> {
        self.forget(|live| ids.contains(&live.principal.session_id));
        let ended = credentials::revoke_sessions(
            &self.inner.database,
            ids,
            self.inner.clock.wall(),
            cause.name(),
        )
        .await?;
        self.publish(ended.iter().map(|id| (*id, user_id)), cause);
        Ok(ended)
    }

    /// Revokes the live sessions of a user except `keep`, and reports them.
    async fn end_sessions_of(
        &self,
        user_id: i64,
        keep: Option<i64>,
        cause: EndCause,
    ) -> Result<Vec<i64>, AuthError> {
        self.forget(|live| {
            live.principal.user_id == user_id && Some(live.principal.session_id) != keep
        });
        let ended = credentials::revoke_sessions_of(
            &self.inner.database,
            user_id,
            keep,
            self.inner.clock.wall(),
            cause.name(),
        )
        .await?;
        self.publish(ended.iter().map(|id| (*id, user_id)), cause);
        Ok(ended)
    }

    /// Validates a session token: the principal of a live session (its activity recorded), or
    /// why there is none. An expired session is revoked and reported at once.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn validate(&self, token: &SessionToken) -> Result<SessionCheck, AuthError> {
        let hash = token.hash();
        let now = self.inner.clock.monotonic();
        let cached = {
            let mut sessions = lock(&self.inner.sessions);
            sessions
                .get_mut(&hash)
                .map(|live| match live.expiry(now, &self.inner.policy) {
                    Some(cause) => Err((live.principal.clone(), cause)),
                    None => Ok((live.principal.clone(), live.touch(now))),
                })
        };
        match cached {
            Some(Ok((principal, write))) => {
                if write {
                    // A failed write only makes the stored activity older; the map is the truth.
                    let _ = credentials::touch_session(
                        &self.inner.database,
                        principal.session_id,
                        self.inner.clock.wall(),
                    )
                    .await;
                }
                Ok(SessionCheck::Valid(principal))
            }
            Some(Err((principal, cause))) => {
                self.end_sessions(vec![principal.session_id], principal.user_id, cause)
                    .await?;
                Ok(SessionCheck::Expired(cause))
            }
            None => self.load(hash).await,
        }
    }

    /// Reads a session that is not in the map from the store.
    async fn load(&self, hash: String) -> Result<SessionCheck, AuthError> {
        for _ in 0..LOAD_ATTEMPTS {
            let epoch = self.inner.epoch.load(Ordering::Acquire);
            let Some((record, user)) =
                credentials::session_by_token_hash(&self.inner.database, &hash).await?
            else {
                return Ok(SessionCheck::Missing);
            };
            if record.revoked_at.is_some() {
                let cause = cause_of(&record);
                return Ok(if cause.is_expiry() {
                    SessionCheck::Expired(cause)
                } else {
                    SessionCheck::Revoked(cause)
                });
            }
            if !user.enabled {
                // Disabling revokes the sessions; this one was missed (a failed write).
                self.end_sessions(vec![record.id], user.id, EndCause::UserDisabled)
                    .await?;
                return Ok(SessionCheck::Revoked(EndCause::UserDisabled));
            }
            let user = user_of(user)?;
            let principal = Principal {
                session_id: record.id,
                user_id: user.id,
                name: user.name,
                role: user.role,
                must_change_password: user.must_change_password,
            };
            let now = self.inner.clock.monotonic();
            let mut live = match Live::loaded(
                principal.clone(),
                record.created_at,
                record.last_used_at,
                self.inner.clock.wall(),
                now,
                &self.inner.policy,
            ) {
                Ok(live) => live,
                Err(cause) => {
                    self.end_sessions(vec![record.id], principal.user_id, cause)
                        .await?;
                    return Ok(SessionCheck::Expired(cause));
                }
            };
            live.touch(now);
            {
                let mut sessions = lock(&self.inner.sessions);
                if self.inner.epoch.load(Ordering::Acquire) != epoch {
                    // A revocation ran meanwhile: read again.
                    continue;
                }
                insert_bounded(&mut sessions, hash.clone(), live, now);
            }
            let _ = credentials::touch_session(
                &self.inner.database,
                principal.session_id,
                self.inner.clock.wall(),
            )
            .await;
            return Ok(SessionCheck::Valid(principal));
        }
        // Revocations kept running: refuse this request; the next one reads again.
        Ok(SessionCheck::Missing)
    }

    /// The user of a valid session; `None` otherwise ([`Authenticator::validate`] says why).
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn session(&self, token: &SessionToken) -> Result<Option<Principal>, AuthError> {
        Ok(self.validate(token).await?.principal())
    }

    /// Ends the session of a token (sign-out); returns its user when it was live.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn sign_out(&self, token: &SessionToken) -> Result<Option<Principal>, AuthError> {
        self.end_token(token, EndCause::SignOut).await
    }

    /// Ends the session of a token with a cause; returns its user when it was live.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn end_token(
        &self,
        token: &SessionToken,
        cause: EndCause,
    ) -> Result<Option<Principal>, AuthError> {
        let Some(principal) = self.session(token).await? else {
            return Ok(None);
        };
        self.end_sessions(vec![principal.session_id], principal.user_id, cause)
            .await?;
        Ok(Some(principal))
    }

    /// Ends every session of the user of a token, this one included ("sign out everywhere");
    /// returns the user and how many sessions ended.
    ///
    /// # Errors
    ///
    /// `NotAuthenticated` without a valid session; the store error.
    pub async fn sign_out_everywhere(
        &self,
        token: &SessionToken,
    ) -> Result<(Principal, usize), AuthError> {
        let principal = self
            .session(token)
            .await?
            .ok_or(AuthError::NotAuthenticated)?;
        let ended = self
            .end_sessions_of(principal.user_id, None, EndCause::SignOutEverywhere)
            .await?;
        Ok((principal, ended.len()))
    }

    /// The sessions of one user, or of every user, newest first; ended ones until purged.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn list_sessions(&self, user_id: Option<i64>) -> Result<Vec<SessionInfo>, AuthError> {
        let lifetime = self.inner.policy.lifetime;
        Ok(credentials::list_sessions(&self.inner.database, user_id)
            .await?
            .into_iter()
            .map(|record| SessionInfo {
                id: record.id,
                user_id: record.user_id,
                created_at: record.created_at,
                last_used_at: record.last_used_at,
                expires_at: record.created_at + lifetime,
                ended: record.revoked_at.map(|_| cause_of(&record)),
                client_address: record.client_address,
                user_agent: record.user_agent,
            })
            .collect())
    }

    /// Revokes one live session (administration); returns it as it was.
    ///
    /// # Errors
    ///
    /// `SessionNotFound` when no live session has this identifier; the store error.
    pub async fn revoke_session(&self, session_id: i64) -> Result<SessionInfo, AuthError> {
        let info = self
            .list_sessions(None)
            .await?
            .into_iter()
            .find(|info| info.id == session_id && info.ended.is_none())
            .ok_or(AuthError::SessionNotFound)?;
        if self
            .end_sessions(vec![session_id], info.user_id, EndCause::Revoked)
            .await?
            .is_empty()
        {
            return Err(AuthError::SessionNotFound);
        }
        Ok(info)
    }

    /// Revokes every live session of a user (administration); returns how many.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn revoke_user_sessions(&self, user_id: i64) -> Result<usize, AuthError> {
        Ok(self
            .end_sessions_of(user_id, None, EndCause::Revoked)
            .await?
            .len())
    }

    /// Ends the sessions held in memory whose idle or absolute age has passed, publishing each on
    /// the session bus; returns how many. Reads no store row and records no activity, so it is
    /// cheap enough to run every minute (the WebSocket connections of an expired session close on
    /// the published event, task 120).
    ///
    /// # Errors
    ///
    /// The store error of writing the revocation.
    pub async fn expire_due(&self) -> Result<usize, AuthError> {
        let now = self.inner.clock.monotonic();
        let policy = self.inner.policy;
        let due: Vec<(i64, i64, EndCause)> = lock(&self.inner.sessions)
            .values()
            .filter_map(|live| {
                live.expiry(now, &policy)
                    .map(|cause| (live.principal.session_id, live.principal.user_id, cause))
            })
            .collect();
        let mut expired = 0;
        for (session_id, user_id, cause) in due {
            expired += self
                .end_sessions(vec![session_id], user_id, cause)
                .await?
                .len();
        }
        Ok(expired)
    }

    /// Whether the session with this public identifier is held in memory and has not expired.
    /// `false` for an ended session, and also for a live one the bounded map dropped (it is read
    /// again from the store at its next request).
    #[must_use]
    pub fn is_live(&self, session_id: i64) -> bool {
        let now = self.inner.clock.monotonic();
        let policy = self.inner.policy;
        lock(&self.inner.sessions).values().any(|live| {
            live.principal.session_id == session_id && live.expiry(now, &policy).is_none()
        })
    }

    /// Ends the expired sessions that nobody used since they expired, then removes every ended
    /// session from the store. Run periodically by the composition root.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn purge(&self) -> Result<PurgeReport, AuthError> {
        let wall = self.inner.clock.wall();
        let now = self.inner.clock.monotonic();
        let policy = self.inner.policy;
        // Sessions in the map: their monotonic ages decide.
        let mut expired = self.expire_due().await?;
        let known: Vec<i64> = lock(&self.inner.sessions)
            .values()
            .map(|live| live.principal.session_id)
            .collect();
        // The others: their stored wall-clock times decide.
        for record in credentials::list_sessions(&self.inner.database, None).await? {
            if record.revoked_at.is_some() || known.contains(&record.id) {
                continue;
            }
            let probe = Principal {
                session_id: record.id,
                user_id: record.user_id,
                name: String::new(),
                role: Role::Viewer,
                must_change_password: false,
            };
            if let Err(cause) = Live::loaded(
                probe,
                record.created_at,
                record.last_used_at,
                wall,
                now,
                &policy,
            ) {
                expired += self
                    .end_sessions(vec![record.id], record.user_id, cause)
                    .await?
                    .len();
            }
        }
        let removed = credentials::purge_sessions(&self.inner.database).await?;
        let tokens = self.purge_api_tokens().await?;
        Ok(PurgeReport {
            expired,
            removed,
            tokens_expired: tokens.expired,
            tokens_removed: tokens.removed,
        })
    }

    /// Changes the password of the user of a session, which must give its current password. Every
    /// session of the user ends (the others with `password_changed`, this one with `renewed`) and
    /// this client gets a new session with a new token.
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
        client: &ClientInfo,
    ) -> Result<SignedIn, AuthError> {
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
        credentials::set_password(
            &self.inner.database,
            principal.user_id,
            Sensitive::new(new_hash),
            false,
        )
        .await?;
        self.end_sessions_of(
            principal.user_id,
            Some(principal.session_id),
            EndCause::PasswordChanged,
        )
        .await?;
        self.end_sessions(
            vec![principal.session_id],
            principal.user_id,
            EndCause::Renewed,
        )
        .await?;
        let mut user = user_of(record)?;
        user.must_change_password = false;
        let (token, principal) = self.open_session(&user, client).await?;
        Ok(SignedIn {
            token,
            principal,
            rehashed: false,
        })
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
        self.create_user_with(user_name, role, password, false)
            .await
    }

    /// [`Authenticator::create_user`] that also says whether the user must choose a new password at
    /// the first sign-in (the administration screen sets it: the administrator knows the
    /// password the user starts with).
    ///
    /// # Errors
    ///
    /// As [`Authenticator::create_user`].
    pub async fn create_user_with(
        &self,
        user_name: &str,
        role: Role,
        password: Password,
        must_change_password: bool,
    ) -> Result<User, AuthError> {
        validate_user_name(user_name)?;
        check_policy(&password, user_name, "password")?;
        let params = self.inner.params;
        let hash = self
            .inner
            .pool
            .run(move || hash_password(&password, params))
            .await??;
        let created_at = self.inner.clock.wall();
        let id = credentials::create_user(
            &self.inner.database,
            NewUser {
                name: user_name.to_owned(),
                name_key: name_key(user_name),
                role: role.name().to_owned(),
                enabled: true,
                password_hash: Sensitive::new(hash),
                created_at,
                must_change_password,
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
            must_change_password,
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
        if !enabled {
            self.end_sessions_of(id, None, EndCause::UserDisabled)
                .await?;
            self.revoke_api_tokens_of(id, TokenEnd::UserDisabled)
                .await?;
        }
        self.refresh_quietly().await;
        Ok(())
    }

    /// Changes the role of a user and ends all its sessions. The last enabled administrator
    /// cannot be given another role.
    ///
    /// # Errors
    ///
    /// `UserNotFound`, `LastAdministrator`, store errors.
    pub async fn set_role(&self, id: i64, role: Role) -> Result<(), AuthError> {
        let record = if role == Role::Admin {
            credentials::user_by_id(&self.inner.database, id)
                .await?
                .ok_or(AuthError::UserNotFound)?
        } else {
            self.guard_last_admin(id).await?
        };
        if record.role == role.name() {
            return Ok(());
        }
        if !credentials::set_role(&self.inner.database, id, role.name()).await? {
            return Err(AuthError::UserNotFound);
        }
        self.end_sessions_of(id, None, EndCause::RoleChanged)
            .await?;
        self.set_tokens_role(id, role).await?;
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
        self.end_sessions_of(id, None, EndCause::UserDeleted)
            .await?;
        self.revoke_api_tokens_of(id, TokenEnd::UserDeleted).await?;
        if !credentials::delete_user(&self.inner.database, id).await? {
            return Err(AuthError::UserNotFound);
        }
        self.refresh_quietly().await;
        Ok(())
    }

    /// Sets a new password for a user (an administrator's reset, task 173): the user must choose
    /// their own at the next sign-in, and every session of the user ends (`password_changed`).
    ///
    /// # Errors
    ///
    /// `UserNotFound`, `PasswordPolicy`, store and pool errors.
    pub async fn reset_password(&self, id: i64, password: Password) -> Result<(), AuthError> {
        let record = credentials::user_by_id(&self.inner.database, id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        check_policy(&password, &record.name, "password")?;
        let params = self.inner.params;
        let hash = self
            .inner
            .pool
            .run(move || hash_password(&password, params))
            .await??;
        if !credentials::set_password(&self.inner.database, id, Sensitive::new(hash), true).await? {
            return Err(AuthError::UserNotFound);
        }
        self.end_sessions_of(id, None, EndCause::PasswordChanged)
            .await?;
        self.revoke_api_tokens_of(id, TokenEnd::PasswordReset)
            .await?;
        Ok(())
    }

    /// Revokes every live session except `keep` (administration), and returns how many ended.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn revoke_all_sessions_except(&self, keep: Option<i64>) -> Result<usize, AuthError> {
        let mut users: Vec<i64> = self
            .list_sessions(None)
            .await?
            .into_iter()
            .filter(|info| info.ended.is_none() && Some(info.id) != keep)
            .map(|info| info.user_id)
            .collect();
        users.sort_unstable();
        users.dedup();
        let mut ended = 0;
        for user_id in users {
            ended += self
                .end_sessions_of(user_id, keep, EndCause::Revoked)
                .await?
                .len();
        }
        Ok(ended)
    }

    // ---- First access (task 173) ----

    /// Whether the first-access flow is open: no enabled administrator exists.
    #[must_use]
    pub fn setup_open(&self) -> bool {
        !self.is_active()
    }

    /// Issues a setup code when the flow is open and there is none usable (never issued, expired,
    /// used up or withdrawn). The returned text is the only copy: the caller prints it once.
    /// `None` when the flow is closed or a usable code exists.
    ///
    /// # Errors
    ///
    /// `Failed` when the random source fails.
    pub fn issue_setup_code(&self) -> Result<Option<SetupCode>, AuthError> {
        if !self.setup_open() {
            return Ok(None);
        }
        let now = self.inner.clock.monotonic();
        let mut gate = lock(&self.inner.setup);
        if gate.needs_code(now) {
            gate.issue(now).map(Some)
        } else {
            Ok(None)
        }
    }

    /// Creates the first administrator and signs it in. From the machine itself (`local`) the
    /// setup code is not needed; from anywhere else it must be the current one, which this
    /// uses up. A wrong code counts; the fifth withdraws it ([`crate::setup`]).
    ///
    /// # Errors
    ///
    /// `SetupClosed` when an administrator exists; `SetupCodeInvalid`; `Busy` while another
    /// first-access request runs; the errors of [`Authenticator::create_user`].
    pub async fn complete_setup(
        &self,
        request: SetupRequest,
        client: &ClientInfo,
    ) -> Result<SignedIn, AuthError> {
        if self.refresh().await? {
            return Err(AuthError::SetupClosed);
        }
        if self
            .inner
            .setup_busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return Err(AuthError::Busy);
        }
        let outcome = self.setup_locked(request, client).await;
        self.inner.setup_busy.store(false, Ordering::Release);
        outcome
    }

    async fn setup_locked(
        &self,
        request: SetupRequest,
        client: &ClientInfo,
    ) -> Result<SignedIn, AuthError> {
        if !request.local {
            let now = self.inner.clock.monotonic();
            lock(&self.inner.setup).check(request.code.as_deref().unwrap_or(""), now)?;
        }
        let user = self
            .create_user(&request.user_name, Role::Admin, request.password)
            .await?;
        lock(&self.inner.setup).clear();
        credentials::record_sign_in(&self.inner.database, user.id, self.inner.clock.wall()).await?;
        let (token, principal) = self.open_session(&user, client).await?;
        Ok(SignedIn {
            token,
            principal,
            rehashed: false,
        })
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
