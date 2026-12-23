// SPDX-License-Identifier: GPL-3.0-or-later

//! The API tokens of the service (task 361, ADR-041 decisions 3 and 4): create, verify, list,
//! revoke, revoke all of a user and purge.
//!
//! - **In memory by hash.** The tokens that are not revoked (50 live at most, plus the expired
//!   ones until they are purged) are read from the store once, on first use, and kept by the
//!   SHA-256 of their text. A token that is not there is refused without reading the store, and
//!   the store alone never gives a token back: it keeps only the hash.
//! - **The owner.** The role of the owner is kept with the token and changed by
//!   [`Authenticator::set_role`], so a demotion is seen by the next verification. Disabling or
//!   removing the owner and an administrator's password reset revoke the tokens for good.
//! - **Time.** As the sessions: within a run the age of a token is measured on the monotonic
//!   clock, so a jump of the wall clock neither ends nor extends it. A token read from the store
//!   gets its age from the stored wall-clock times; one created more than
//!   [`CLOCK_SKEW_TOLERANCE`] in the future means the clock moved back and the token is
//!   refused. Unlike a session, **a refusal because of time writes nothing**: the token is not
//!   revoked and is looked at again with the next request until the clock is right.
//! - **Last use** is written at most once a minute and keeps the client address.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use swr_core::{EventBus, Sensitive};
use swr_storage::credentials::api_tokens::{
    self as store, ApiTokenRecord, CreateApiToken, LoadedApiToken, NewApiToken,
};

use super::{Authenticator, Password, lock, password_bounds, verify_password};
use crate::api_token::{
    ADDRESS_EVENT_INTERVAL, ApiPrincipal, ApiToken, CreatedToken, DEFAULT_EXPIRY_DAYS, KEEP_ENDED,
    LAST_USE_WRITE_INTERVAL, MAX_EXPIRY_DAYS, MAX_NAME_CHARS, MAX_TOKENS_PER_USER,
    MAX_TOKENS_TOTAL, MIN_EXPIRY_DAYS, NewToken, ScopeSet, TokenEnd, TokenEvent, TokenInfo,
    TokenState,
};
use crate::error::{AuthError, FieldProblem};
use crate::session::{CLOCK_SKEW_TOLERANCE, ClientInfo};
use crate::user::Role;

/// How the time of a token stands at a verification.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Time {
    Valid,
    Expired,
    /// The stored creation time is ahead of the clock: refused, nothing written.
    Suspect,
}

/// The in-memory record of a token that is not revoked.
#[derive(Debug)]
pub(super) struct TokenLive {
    id: i64,
    user_id: i64,
    name: String,
    scopes: ScopeSet,
    role: Role,
    created_at: SystemTime,
    expires_at: SystemTime,
    /// The monotonic instant and the time left at it; `None` until the stored times are read
    /// against a clock that agrees with them.
    anchor: Option<(Instant, Duration)>,
    expiry_reported: bool,
    /// A use is recorded.
    used: bool,
    /// When the last use was last written to the store.
    written: Option<Instant>,
    address: Option<String>,
    address_event: Option<Instant>,
}

/// What one use of a token asks of the caller.
struct Use {
    write: bool,
    events: Vec<TokenEvent>,
}

impl TokenLive {
    fn loaded(row: &LoadedApiToken, scopes: ScopeSet, role: Role) -> Self {
        let record = &row.record;
        Self {
            id: record.id,
            user_id: record.user_id,
            name: record.name.clone(),
            scopes,
            role,
            created_at: record.created_at,
            expires_at: record.expires_at,
            anchor: None,
            expiry_reported: false,
            used: record.last_used_at.is_some(),
            written: None,
            address: record.last_used_address.clone(),
            address_event: None,
        }
    }

    fn time(&mut self, now: Instant, wall: SystemTime) -> Time {
        if let Some((base, left)) = self.anchor {
            return if now.saturating_duration_since(base) < left {
                Time::Valid
            } else {
                Time::Expired
            };
        }
        if self
            .created_at
            .duration_since(wall)
            .is_ok_and(|ahead| ahead > CLOCK_SKEW_TOLERANCE)
        {
            return Time::Suspect;
        }
        match self.expires_at.duration_since(wall) {
            Ok(left) if !left.is_zero() => {
                self.anchor = Some((now, left));
                Time::Valid
            }
            _ => Time::Expired,
        }
    }

    fn principal(&self) -> ApiPrincipal {
        ApiPrincipal {
            token_id: self.id,
            user_id: self.user_id,
            name: self.name.clone(),
            scopes: self.scopes,
            role: self.role,
        }
    }

    fn event_for(&self, address: &str, first: bool) -> TokenEvent {
        let (id, user_id, name, address) =
            (self.id, self.user_id, self.name.clone(), address.to_owned());
        if first {
            TokenEvent::FirstUsed {
                id,
                user_id,
                name,
                address,
            }
        } else {
            TokenEvent::NewAddress {
                id,
                user_id,
                name,
                address,
            }
        }
    }

    /// Records a use from `address`: whether the store is due to be written and which events
    /// follow.
    fn record_use(&mut self, now: Instant, address: &str) -> Use {
        let first = !self.used;
        let changed = self.address.as_deref() != Some(address);
        let mut events = Vec::new();
        let address_due = self
            .address_event
            .is_none_or(|at| now.saturating_duration_since(at) >= ADDRESS_EVENT_INTERVAL);
        if first || (changed && address_due) {
            events.push(self.event_for(address, first));
            self.address_event = Some(now);
        }
        let write = first
            || self
                .written
                .is_none_or(|at| now.saturating_duration_since(at) >= LAST_USE_WRITE_INTERVAL);
        if write {
            self.written = Some(now);
        }
        self.used = true;
        if changed {
            self.address = Some(address.to_owned());
        }
        Use { write, events }
    }
}

/// What [`Authenticator::purge_api_tokens`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenPurge {
    /// Tokens found past their expiry that had not been reported in this run.
    pub expired: usize,
    /// Rows revoked or expired for more than [`KEEP_ENDED`] that were removed.
    pub removed: u64,
}

fn validate(request: &NewToken) -> Result<(ScopeSet, u32), AuthError> {
    let mut fields: Vec<FieldProblem> = Vec::new();
    let name = request.name.trim();
    if name.is_empty()
        || name.chars().count() > MAX_NAME_CHARS
        || name.chars().any(char::is_control)
    {
        fields.push(("name", "auth.invalid_name"));
    }
    let scopes = ScopeSet::from_names(request.scopes.iter().map(String::as_str))
        .filter(|set| !set.is_empty());
    if scopes.is_none() {
        fields.push(("scopes", "auth.invalid_scope"));
    }
    let days = request.expires_in_days.unwrap_or(DEFAULT_EXPIRY_DAYS);
    if !(MIN_EXPIRY_DAYS..=MAX_EXPIRY_DAYS).contains(&days) {
        fields.push(("expiresInDays", "auth.invalid_expiry"));
    }
    match scopes {
        Some(scopes) if fields.is_empty() => Ok((scopes, days)),
        _ => Err(AuthError::InvalidRequest { fields }),
    }
}

fn info_of(record: &ApiTokenRecord, wall: SystemTime) -> TokenInfo {
    let state = if record.revoked_at.is_some() {
        TokenState::Revoked(
            record
                .revoke_cause
                .as_deref()
                .and_then(TokenEnd::from_name)
                .unwrap_or(TokenEnd::Revoked),
        )
    } else if record.expires_at <= wall {
        TokenState::Expired
    } else {
        TokenState::Active
    };
    TokenInfo {
        id: record.id,
        user_id: record.user_id,
        owner_name: record.owner_name.clone(),
        name: record.name.clone(),
        prefix: record.prefix.clone(),
        scopes: ScopeSet::from_stored(&record.scopes).unwrap_or_default(),
        created_at: record.created_at,
        expires_at: record.expires_at,
        last_used_at: record.last_used_at,
        last_used_address: record.last_used_address.clone(),
        state,
    }
}

impl Authenticator {
    /// The bus of the events of the life of a token ([`TokenEvent`]), for the `Security` log.
    #[must_use]
    pub fn token_events(&self) -> &EventBus<TokenEvent> {
        &self.inner.token_events
    }

    /// Reads the tokens that are not revoked into memory, once. A token whose owner is disabled
    /// (a revocation that was missed) is revoked here.
    async fn ensure_tokens(&self) -> Result<(), AuthError> {
        if self.inner.tokens_loaded.load(Ordering::Acquire) {
            return Ok(());
        }
        let rows = store::load_live_api_tokens(&self.inner.database).await?;
        let mut missed = Vec::new();
        {
            let mut map = lock(&self.inner.tokens);
            if self.inner.tokens_loaded.load(Ordering::Acquire) {
                return Ok(());
            }
            for row in &rows {
                let (Some(role), Some(scopes)) = (
                    Role::from_name(&row.role),
                    ScopeSet::from_stored(&row.record.scopes),
                ) else {
                    continue;
                };
                if row.owner_enabled {
                    map.insert(
                        row.token_hash.expose().clone(),
                        TokenLive::loaded(row, scopes, role),
                    );
                } else {
                    missed.push(row.record.user_id);
                }
            }
            self.inner.tokens_loaded.store(true, Ordering::Release);
        }
        missed.sort_unstable();
        missed.dedup();
        for user_id in missed {
            self.end_tokens_of(user_id, TokenEnd::UserDisabled).await?;
        }
        Ok(())
    }

    /// Removes tokens from memory, synchronously, and returns `(id, owner, name)` of each.
    fn forget_tokens(&self, matches: impl Fn(&TokenLive) -> bool) -> Vec<(i64, i64, String)> {
        let mut map = lock(&self.inner.tokens);
        let mut gone = Vec::new();
        map.retain(|_, live| {
            let remove = matches(live);
            if remove {
                gone.push((live.id, live.user_id, live.name.clone()));
            }
            !remove
        });
        gone
    }

    fn publish_revoked(
        &self,
        revoked: impl IntoIterator<Item = (i64, i64)>,
        known: &[(i64, i64, String)],
        cause: TokenEnd,
    ) {
        for (id, user_id) in revoked {
            let name = known
                .iter()
                .find(|(known_id, _, _)| *known_id == id)
                .map(|(_, _, name)| name.clone())
                .unwrap_or_default();
            self.inner.token_events.publish(TokenEvent::Revoked {
                id,
                user_id,
                name,
                cause,
            });
        }
    }

    /// The owner of a token to be created, once the password given is verified.
    async fn owner_with_password(
        &self,
        owner_id: i64,
        password: Password,
    ) -> Result<swr_storage::credentials::UserRecord, AuthError> {
        let owner = swr_storage::credentials::user_by_id(&self.inner.database, owner_id)
            .await?
            .ok_or(AuthError::UserNotFound)?;
        if !owner.enabled {
            return Err(AuthError::Forbidden);
        }
        let stored = owner.password_hash.expose().clone();
        let correct = self
            .inner
            .pool
            .run(move || verify_password(&password, &stored))
            .await?;
        if correct {
            Ok(owner)
        } else {
            Err(AuthError::CurrentPasswordIncorrect)
        }
    }

    /// Creates a token for `owner_id` and returns it **once**: the store keeps only its hash.
    /// The owner must give the current password again.
    ///
    /// # Errors
    ///
    /// `InvalidRequest` (`name`, `scopes`, `expiresInDays`, `currentPassword`),
    /// `CurrentPasswordIncorrect`, `UserNotFound`, `Forbidden` for a disabled owner,
    /// `TokenLimit`, `ClockNotReliable` when a stored creation time is ahead of the clock,
    /// store and pool errors.
    pub async fn create_api_token(
        &self,
        owner_id: i64,
        password: Password,
        request: NewToken,
    ) -> Result<CreatedToken, AuthError> {
        let (scopes, days) = validate(&request)?;
        if let Some(problem) = password_bounds("currentPassword", &password) {
            return Err(AuthError::InvalidRequest {
                fields: vec![problem],
            });
        }
        self.ensure_tokens().await?;
        let owner = self.owner_with_password(owner_id, password).await?;
        let wall = self.inner.clock.wall();
        let now = self.inner.clock.monotonic();
        if lock(&self.inner.tokens).values().any(|live| {
            live.created_at
                .duration_since(wall)
                .is_ok_and(|ahead| ahead > CLOCK_SKEW_TOLERANCE)
        }) {
            return Err(AuthError::ClockNotReliable);
        }
        let token = ApiToken::generate()?;
        let lifetime = Duration::from_secs(u64::from(days) * 86_400);
        let name = request.name.trim().to_owned();
        let new = NewApiToken {
            token_hash: Sensitive::new(token.hash()),
            user_id: owner_id,
            name: name.clone(),
            prefix: token.visible(),
            scopes: scopes.to_stored(),
            created_at: wall,
            expires_at: wall + lifetime,
        };
        let id = match store::create_api_token(
            &self.inner.database,
            new,
            MAX_TOKENS_PER_USER,
            MAX_TOKENS_TOTAL,
            wall,
        )
        .await?
        {
            CreateApiToken::Created(id) => id,
            CreateApiToken::UserLimit | CreateApiToken::TotalLimit | CreateApiToken::Full => {
                return Err(AuthError::TokenLimit);
            }
        };
        let role = Role::from_name(&owner.role).ok_or(AuthError::Failed("stored role"))?;
        lock(&self.inner.tokens).insert(
            token.hash(),
            TokenLive {
                id,
                user_id: owner_id,
                name: name.clone(),
                scopes,
                role,
                created_at: wall,
                expires_at: wall + lifetime,
                anchor: Some((now, lifetime)),
                expiry_reported: false,
                used: false,
                written: None,
                address: None,
                address_event: None,
            },
        );
        self.inner.token_events.publish(TokenEvent::Created {
            id,
            user_id: owner_id,
            name: name.clone(),
            scopes,
            expires_at: wall + lifetime,
        });
        Ok(CreatedToken {
            info: TokenInfo {
                id,
                user_id: owner_id,
                owner_name: owner.name,
                name,
                prefix: token.visible(),
                scopes,
                created_at: wall,
                expires_at: wall + lifetime,
                last_used_at: None,
                last_used_address: None,
                state: TokenState::Active,
            },
            token,
        })
    }

    /// Verifies the text of a token from `Authorization: Bearer`, used from `client_address`.
    /// A token that is not in memory is refused without reading the store; every refusal is the
    /// same [`AuthError::TokenInvalid`]. A valid token gives who it acts for: its scopes and the
    /// **present** role of its owner (use [`crate::authorize_scope`]).
    ///
    /// # Errors
    ///
    /// `TokenInvalid` for a malformed, unknown, expired or revoked token (or one whose stored
    /// times the clock contradicts: nothing is written); the store error on first use.
    pub async fn verify_api_token(
        &self,
        text: &str,
        client_address: &str,
    ) -> Result<ApiPrincipal, AuthError> {
        let token = ApiToken::parse(text).ok_or(AuthError::TokenInvalid)?;
        self.ensure_tokens().await?;
        let address = ClientInfo::new(client_address, None).address;
        let hash = token.hash();
        let now = self.inner.clock.monotonic();
        let wall = self.inner.clock.wall();
        let outcome = {
            let mut map = lock(&self.inner.tokens);
            let live = map.get_mut(&hash).ok_or(AuthError::TokenInvalid)?;
            match live.time(now, wall) {
                Time::Valid => {
                    let usage = live.record_use(now, &address);
                    Ok((live.principal(), usage))
                }
                Time::Expired => {
                    let report = (!live.expiry_reported).then(|| {
                        live.expiry_reported = true;
                        TokenEvent::Expired {
                            id: live.id,
                            user_id: live.user_id,
                            name: live.name.clone(),
                        }
                    });
                    Err(report)
                }
                Time::Suspect => Err(None),
            }
        };
        match outcome {
            Ok((principal, usage)) => {
                for event in usage.events {
                    self.inner.token_events.publish(event);
                }
                if usage.write {
                    // A failed write only makes the stored use older; memory is the truth.
                    let _ = store::touch_api_token(
                        &self.inner.database,
                        principal.token_id,
                        wall,
                        &address,
                    )
                    .await;
                }
                Ok(principal)
            }
            Err(report) => {
                if let Some(event) = report {
                    self.inner.token_events.publish(event);
                }
                Err(AuthError::TokenInvalid)
            }
        }
    }

    /// Where an open token stands now (task 365), for a connection that outlives its request: the
    /// principal with the **present** role of the owner, or `None` when the token was revoked
    /// (with its owner disabled or deleted, or the password reset), has expired, or is unknown.
    /// It records no use and writes nothing. A token verified a moment ago is always in memory.
    #[must_use]
    pub fn api_token_standing(&self, token_id: i64) -> Option<ApiPrincipal> {
        let now = self.inner.clock.monotonic();
        let wall = self.inner.clock.wall();
        let mut map = lock(&self.inner.tokens);
        let live = map.values_mut().find(|live| live.id == token_id)?;
        (live.time(now, wall) == Time::Valid).then(|| live.principal())
    }

    /// The tokens of one user, or of every user, newest first, ended ones until purged. Never
    /// carries a token or its hash.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn list_api_tokens(&self, user_id: Option<i64>) -> Result<Vec<TokenInfo>, AuthError> {
        let wall = self.inner.clock.wall();
        Ok(store::list_api_tokens(&self.inner.database, user_id)
            .await?
            .iter()
            .map(|record| info_of(record, wall))
            .collect())
    }

    /// Revokes a token that is not revoked (an administrator's action) and reports it.
    ///
    /// # Errors
    ///
    /// `TokenNotFound` when there is none, or it was revoked already; the store error.
    pub async fn revoke_api_token(&self, id: i64) -> Result<TokenInfo, AuthError> {
        self.ensure_tokens().await?;
        let record = store::api_token_by_id(&self.inner.database, id)
            .await?
            .filter(|record| record.revoked_at.is_none())
            .ok_or(AuthError::TokenNotFound)?;
        let known = self.forget_tokens(|live| live.id == id);
        let revoked = store::revoke_api_tokens(
            &self.inner.database,
            vec![id],
            self.inner.clock.wall(),
            TokenEnd::Revoked.name(),
        )
        .await?;
        if revoked.is_empty() {
            return Err(AuthError::TokenNotFound);
        }
        self.publish_revoked(revoked, &known, TokenEnd::Revoked);
        let record = store::api_token_by_id(&self.inner.database, id)
            .await?
            .unwrap_or(record);
        Ok(info_of(&record, self.inner.clock.wall()))
    }

    /// Revokes every token of a user, for `cause`, and returns how many were revoked.
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn revoke_api_tokens_of(
        &self,
        user_id: i64,
        cause: TokenEnd,
    ) -> Result<usize, AuthError> {
        self.ensure_tokens().await?;
        self.end_tokens_of(user_id, cause).await
    }

    /// [`Authenticator::revoke_api_tokens_of`] once the tokens are in memory.
    async fn end_tokens_of(&self, user_id: i64, cause: TokenEnd) -> Result<usize, AuthError> {
        let known = self.forget_tokens(|live| live.user_id == user_id);
        let ids = store::revoke_api_tokens_of(
            &self.inner.database,
            user_id,
            self.inner.clock.wall(),
            cause.name(),
        )
        .await?;
        self.publish_revoked(ids.iter().map(|id| (*id, user_id)), &known, cause);
        Ok(ids.len())
    }

    /// Gives the tokens of a user the new role of their owner, at once.
    pub(super) async fn set_tokens_role(&self, user_id: i64, role: Role) -> Result<(), AuthError> {
        self.ensure_tokens().await?;
        for live in lock(&self.inner.tokens).values_mut() {
            if live.user_id == user_id {
                live.role = role;
            }
        }
        Ok(())
    }

    /// Reports the tokens found past their expiry (once each in this run) and removes the rows
    /// revoked or expired for more than 30 days. Nothing is removed while a token's stored
    /// creation time is ahead of the clock (it moved back).
    ///
    /// # Errors
    ///
    /// The store error.
    pub async fn purge_api_tokens(&self) -> Result<TokenPurge, AuthError> {
        self.ensure_tokens().await?;
        let wall = self.inner.clock.wall();
        let now = self.inner.clock.monotonic();
        let mut reports = Vec::new();
        let mut behind = false;
        for live in lock(&self.inner.tokens).values_mut() {
            match live.time(now, wall) {
                Time::Expired if !live.expiry_reported => {
                    live.expiry_reported = true;
                    reports.push(TokenEvent::Expired {
                        id: live.id,
                        user_id: live.user_id,
                        name: live.name.clone(),
                    });
                }
                Time::Suspect => behind = true,
                _ => {}
            }
        }
        let expired = reports.len();
        for event in reports {
            self.inner.token_events.publish(event);
        }
        let mut removed = 0;
        if !behind && let Some(cutoff) = wall.checked_sub(KEEP_ENDED) {
            removed = store::purge_api_tokens(&self.inner.database, cutoff).await?;
            lock(&self.inner.tokens).retain(|_, live| live.expires_at >= cutoff);
        }
        Ok(TokenPurge { expired, removed })
    }
}
