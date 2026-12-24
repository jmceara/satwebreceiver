// SPDX-License-Identifier: GPL-3.0-or-later

//! Request rate limiting (task 121, `docs/security/rate-limiting.md`).
//!
//! - **Classes.** Every route declares a [`RateClass`] next to its permission ([`crate::authorization::Routes`]):
//!   files of the interface, reads, state-changing requests, heavy operations, authentication
//!   and WebSocket upgrades. An API path without a declaration falls into the strictest general
//!   class, [`RateClass::Write`].
//! - **Keys.** Before authentication a request is counted against its client address (an IPv6
//!   address by its `/64` network, which one host usually owns whole); after authentication it is
//!   counted against its user too. Both must admit it.
//! - **Algorithm.** The generic cell rate algorithm, the exact equivalent of a token bucket of
//!   `burst` tokens refilled at `per_minute`: one integer per key and class (the theoretical
//!   arrival time, in nanoseconds of the injected clock), a constant-time decision, no floating
//!   point.
//! - **Bounded state.** The keys live in [`lru::Lru`] tables of fixed capacity split in
//!   [`SHARDS`] independent locks; a flood of distinct addresses replaces entries and never adds
//!   memory. No lock is shared with the WebSocket delivery or the reception.
//! - **Tokens** (task 362). A request of the external API is counted against its token, not a
//!   user, with limits of its own ([`token::TokenLimits`]); refused tokens are counted by address.
//! - **Refusal.** `429 api.rate_limited` with `Retry-After`, in the error format of every API
//!   error (a file of the interface gets the same answer).
//! - **Observability.** Counters per class ([`RateLimitSource`], `api.rate_limited.*` in
//!   Monitoring) and `Security` log entries aggregated per key and minute, with a global budget
//!   per minute ([`LOG_LIMIT`]).

mod lru;
pub(crate) mod throttle;
pub(crate) mod token;

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::{MatchedPath, Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use swr_auth::{ApiPrincipal, Principal};
use swr_core::{PerformanceProfile, ProfileId};
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

use crate::authorization::RouteTable;
use crate::error::ApiError;
use crate::middleware::is_api_path;
use crate::response::ApiFailure;
use crate::route::RequestRoute;
use crate::system::ApiContext;

use lru::Lru;

/// Independent tables of a limiter; a key always lands in the same one.
pub const SHARDS: usize = 8;
/// Most `Security` log entries of the limiter in one minute; the rest are counted and reported
/// once in the next minute.
pub const LOG_LIMIT: u32 = 20;
/// Length of the aggregation window of the log, in nanoseconds (one minute).
const LOG_WINDOW_NANOS: u64 = 60_000_000_000;
const NANOS_PER_MINUTE: u64 = 60_000_000_000;

/// Tracked keys of a computer profile, per table (address and user keys share it).
pub const DEFAULT_MAX_KEYS: usize = 8_192;
/// Tracked keys of the Raspberry Pi 3 profile.
pub const PI3_MAX_KEYS: usize = 2_048;

/// Read requests per minute of one client, computer and Raspberry Pi 4/5 profiles.
pub const DEFAULT_READ_PER_MINUTE: u32 = 1_800;
/// Read requests per minute of one client, Raspberry Pi 3 profile.
pub const PI3_READ_PER_MINUTE: u32 = 1_200;
/// State-changing requests per minute of one client.
pub const DEFAULT_WRITE_PER_MINUTE: u32 = 300;
/// State-changing requests per minute of one client, Raspberry Pi 3 profile.
pub const PI3_WRITE_PER_MINUTE: u32 = 180;
/// Heavy operations per minute of one client.
pub const DEFAULT_HEAVY_PER_MINUTE: u32 = 30;
/// Heavy operations per minute of one client, Raspberry Pi 3 profile.
pub const PI3_HEAVY_PER_MINUTE: u32 = 12;
/// Authentication requests per minute of one client (not configurable).
pub const AUTH_PER_MINUTE: u32 = 30;
/// WebSocket upgrade attempts per minute of one client (not configurable): every page load opens
/// one, and the measured interface peaked at 86 loads a minute.
pub const WEBSOCKET_PER_MINUTE: u32 = 120;
/// Default burst, in seconds of allowance.
pub const DEFAULT_BURST_SECONDS: u32 = 20;

/// The class of a route, each with its own limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateClass {
    /// Files of the interface (every path outside `/api/`).
    Static,
    /// `GET` requests of the API.
    Read,
    /// `POST`, `PUT` and `DELETE` requests of the API; also an API path without a declaration.
    Write,
    /// Expensive operations: re-index, export and downloads, retention preview and run, log
    /// export.
    Heavy,
    /// Sign-in, first access, password change and sign-out.
    Auth,
    /// WebSocket upgrade attempts.
    WebSocket,
}

impl RateClass {
    /// Every class, in the order of [`RateLimits::classes`].
    pub const ALL: [Self; 6] = [
        Self::Static,
        Self::Read,
        Self::Write,
        Self::Heavy,
        Self::Auth,
        Self::WebSocket,
    ];

    /// Stable name (documentation, logs, monitoring).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Read => "read",
            Self::Write => "write",
            Self::Heavy => "heavy",
            Self::Auth => "auth",
            Self::WebSocket => "websocket",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Static => 0,
            Self::Read => 1,
            Self::Write => 2,
            Self::Heavy => 3,
            Self::Auth => 4,
            Self::WebSocket => 5,
        }
    }

    /// The class a route gets from its method when it declares none.
    #[must_use]
    pub fn for_method(method: &str) -> Self {
        if method == "GET" {
            Self::Read
        } else {
            Self::Write
        }
    }
}

/// The limit of one class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClassLimit {
    /// Sustained requests per minute.
    pub per_minute: u32,
    /// Requests admitted at once above the sustained rate (at least 1).
    pub burst: u32,
}

impl ClassLimit {
    /// A limit whose burst is `burst_seconds` of its allowance (at least 1).
    #[must_use]
    pub fn new(per_minute: u32, burst_seconds: u32) -> Self {
        let burst = u64::from(per_minute) * u64::from(burst_seconds) / 60;
        Self {
            per_minute: per_minute.max(1),
            burst: u32::try_from(burst).unwrap_or(u32::MAX).max(1),
        }
    }

    /// Nanoseconds between two requests at the sustained rate.
    fn interval(self) -> u64 {
        NANOS_PER_MINUTE / u64::from(self.per_minute.max(1))
    }

    /// How far ahead of time the requests of one key may run.
    fn tolerance(self) -> u64 {
        self.interval()
            .saturating_mul(u64::from(self.burst.max(1) - 1))
    }
}

/// The limits of the limiter: defaults per performance profile, the `security` section on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimits {
    /// Whether the general limiter is on. Sign-in throttling is on regardless.
    pub enabled: bool,
    /// The limit of each class, in the order of [`RateClass::ALL`].
    pub classes: [ClassLimit; 6],
    /// Keys tracked by each limiter table.
    pub max_keys: usize,
}

impl Default for RateLimits {
    fn default() -> Self {
        Self::with_rates(
            DEFAULT_READ_PER_MINUTE,
            DEFAULT_WRITE_PER_MINUTE,
            DEFAULT_HEAVY_PER_MINUTE,
            DEFAULT_BURST_SECONDS,
            DEFAULT_MAX_KEYS,
        )
    }
}

impl RateLimits {
    fn with_rates(read: u32, write: u32, heavy: u32, burst_seconds: u32, max_keys: usize) -> Self {
        Self {
            enabled: true,
            classes: [
                ClassLimit::new(read, burst_seconds),
                ClassLimit::new(read, burst_seconds),
                ClassLimit::new(write, burst_seconds),
                ClassLimit::new(heavy, burst_seconds),
                ClassLimit::new(AUTH_PER_MINUTE, burst_seconds),
                ClassLimit::new(WEBSOCKET_PER_MINUTE, burst_seconds),
            ],
            max_keys,
        }
    }

    /// The default limits, switched off (tests of other subjects that send many requests from one
    /// client). Sign-in throttling stays on.
    #[must_use]
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }

    /// The defaults of the profile: the Raspberry Pi 3 has lower rates and fewer keys.
    #[must_use]
    pub fn for_profile(profile: &PerformanceProfile) -> Self {
        if profile.id() == ProfileId::RaspberryPi3 {
            Self::with_rates(
                PI3_READ_PER_MINUTE,
                PI3_WRITE_PER_MINUTE,
                PI3_HEAVY_PER_MINUTE,
                DEFAULT_BURST_SECONDS,
                PI3_MAX_KEYS,
            )
        } else {
            Self::default()
        }
    }

    /// These limits with the `security` section: a rate of `0` keeps the profile's. The validation
    /// of the configuration kept every value within its bounds already.
    #[must_use]
    pub fn with_security(self, security: &swr_config::Security) -> Self {
        let rate = |value: u64, profile: ClassLimit| {
            if value == 0 {
                profile.per_minute
            } else {
                u32::try_from(value).unwrap_or(u32::MAX)
            }
        };
        let burst =
            u32::try_from(security.rate_limit_burst_seconds).unwrap_or(DEFAULT_BURST_SECONDS);
        let read = rate(
            security.rate_limit_read_per_minute,
            self.limit(RateClass::Read),
        );
        let write = rate(
            security.rate_limit_write_per_minute,
            self.limit(RateClass::Write),
        );
        let heavy = rate(
            security.rate_limit_heavy_per_minute,
            self.limit(RateClass::Heavy),
        );
        Self {
            enabled: security.rate_limit_enabled,
            ..Self::with_rates(read, write, heavy, burst, self.max_keys)
        }
    }

    /// The limit of a class.
    #[must_use]
    pub fn limit(&self, class: RateClass) -> ClassLimit {
        self.classes[class.index()]
    }
}

/// Whom a request is counted against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Key {
    /// A client address: IPv4, or the `/64` network of an IPv6 address.
    Address([u8; 16]),
    /// A signed-in user, by a keyed hash of the name in lower case (fixed size).
    User(u64),
    /// No client address is known (no connection information).
    Unknown,
}

/// The key of a client address.
pub(crate) fn address_key(address: Option<IpAddr>) -> Key {
    match address.map(|address| address.to_canonical()) {
        Some(IpAddr::V4(v4)) => Key::Address(v4.to_ipv6_mapped().octets()),
        Some(IpAddr::V6(v6)) => {
            let mut octets = v6.octets();
            octets[8..].fill(0);
            Key::Address(octets)
        }
        None => Key::Unknown,
    }
}

/// One tracked key of one class.
#[derive(Debug, Clone, Copy)]
struct Slot {
    /// Theoretical arrival time of the next request, nanoseconds of the clock.
    tat: u64,
    /// Refusals since the last log entry of this key.
    refused: u32,
    /// Log window of the last entry of this key, `u64::MAX` when none was written.
    logged_window: u64,
}

impl Slot {
    const fn new() -> Self {
        Self {
            tat: 0,
            refused: 0,
            logged_window: u64::MAX,
        }
    }
}

/// The admission of one request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Decision {
    /// Admitted.
    Admit,
    /// Refused; retry after this many seconds (at least 1). `log` carries the refusals of the key
    /// since its previous log entry when one is due now (one entry per key and window).
    Refuse { retry_after: u32, log: Option<u32> },
}

/// The core decision of the generic cell rate algorithm on one slot.
fn admit(slot: &mut Slot, now: u64, limit: ClassLimit) -> Result<(), u64> {
    let tat = slot.tat.max(now);
    let allowed_at = tat.saturating_sub(limit.tolerance());
    if now < allowed_at {
        return Err(allowed_at - now);
    }
    slot.tat = tat.saturating_add(limit.interval());
    Ok(())
}

/// Seconds to announce in `Retry-After` for a wait in nanoseconds: rounded up, at least 1.
fn seconds(wait: u64) -> u32 {
    u32::try_from(wait.div_ceil(1_000_000_000).max(1)).unwrap_or(u32::MAX)
}

/// Counters of the limiter, read by Monitoring.
#[derive(Debug, Default)]
pub struct RateCounters {
    refused: [AtomicU64; 6],
    sign_in_throttled: AtomicU64,
    evicted: AtomicU64,
    token_limited: AtomicU64,
    token_addresses_limited: AtomicU64,
}

impl RateCounters {
    /// Requests refused in a class since the start.
    #[must_use]
    pub fn refused(&self, class: RateClass) -> u64 {
        self.refused[class.index()].load(Ordering::Relaxed)
    }

    /// Sign-in and password-change attempts refused by the throttle since the start.
    #[must_use]
    pub fn sign_in_throttled(&self) -> u64 {
        self.sign_in_throttled.load(Ordering::Relaxed)
    }

    /// Keys forgotten to make room since the start.
    #[must_use]
    pub fn evicted(&self) -> u64 {
        self.evicted.load(Ordering::Relaxed)
    }

    /// Requests of the external API refused by the limit of their token since the start.
    #[must_use]
    pub fn token_limited(&self) -> u64 {
        self.token_limited.load(Ordering::Relaxed)
    }

    /// Refused tokens answered `429` because their address sent too many since the start.
    #[must_use]
    pub fn token_addresses_limited(&self) -> u64 {
        self.token_addresses_limited.load(Ordering::Relaxed)
    }

    pub(crate) fn count_throttled(&self) {
        self.sign_in_throttled.fetch_add(1, Ordering::Relaxed);
    }
}

/// The global budget of log entries per window.
#[derive(Debug)]
struct LogBudget {
    window: u64,
    written: u32,
    suppressed: u32,
}

/// What to do with one due log entry.
#[derive(Debug, PartialEq, Eq)]
enum Budget {
    Write { suppressed: u32 },
    Skip,
}

impl LogBudget {
    fn take(&mut self, now: u64) -> Budget {
        let window = now / LOG_WINDOW_NANOS;
        let mut suppressed = 0;
        if window != self.window {
            suppressed = self.suppressed;
            *self = Self {
                window,
                written: 0,
                suppressed: 0,
            };
        }
        if self.written < LOG_LIMIT {
            self.written += 1;
            Budget::Write { suppressed }
        } else {
            self.suppressed += 1;
            Budget::Skip
        }
    }
}

/// One shard of the limiter: the slots by client key and route class.
type Shard = Mutex<Lru<(Key, RateClass), Slot>>;

/// The request rate limiter and the sign-in throttle of one server.
pub struct RateLimiter {
    limits: RateLimits,
    shards: Box<[Shard]>,
    hasher: RandomState,
    counters: Arc<RateCounters>,
    log: Mutex<LogBudget>,
    throttle: throttle::SignInThrottle,
    token: token::TokenState,
}

impl std::fmt::Debug for RateLimiter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RateLimiter")
            .field("limits", &self.limits)
            .finish_non_exhaustive()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RateLimiter {
    /// A limiter with these limits that adds to `counters`.
    #[must_use]
    pub fn new(limits: RateLimits, counters: Arc<RateCounters>) -> Self {
        let per_shard = limits.max_keys.div_ceil(SHARDS).max(1);
        Self {
            limits,
            shards: (0..SHARDS)
                .map(|_| Mutex::new(Lru::new(per_shard)))
                .collect(),
            hasher: RandomState::new(),
            // Sign-in attempts come from far fewer clients than requests: a quarter of the keys.
            throttle: throttle::SignInThrottle::new(limits.max_keys / 4),
            token: token::TokenState::new(token::TokenLimits::default(), limits.max_keys / 4),
            counters,
            log: Mutex::new(LogBudget {
                window: u64::MAX,
                written: 0,
                suppressed: 0,
            }),
        }
    }

    /// This limiter with the limits of the external API of another profile.
    #[must_use]
    pub fn with_token_limits(mut self, limits: token::TokenLimits) -> Self {
        self.token = token::TokenState::new(limits, self.limits.max_keys / 4);
        self
    }

    /// The limits of the external API in force.
    #[must_use]
    pub fn token_limits(&self) -> token::TokenLimits {
        self.token.limits()
    }

    /// The limits in force.
    #[must_use]
    pub fn limits(&self) -> &RateLimits {
        &self.limits
    }

    /// The counters.
    #[must_use]
    pub fn counters(&self) -> &Arc<RateCounters> {
        &self.counters
    }

    pub(crate) fn throttle(&self) -> &throttle::SignInThrottle {
        &self.throttle
    }

    /// The key of a user name.
    pub(crate) fn user_key(&self, name: &str) -> Key {
        Key::User(self.hasher.hash_one(name.to_lowercase()))
    }

    /// Tracked keys now, over every table.
    #[must_use]
    pub fn tracked_keys(&self) -> usize {
        self.shards.iter().map(|shard| lock(shard).len()).sum()
    }

    /// Admits or refuses one request of `class` counted against `key` at `now` (nanoseconds of the
    /// clock). A disabled limiter admits everything.
    pub(crate) fn check(&self, key: Key, class: RateClass, now: u64) -> Decision {
        if !self.limits.enabled {
            return Decision::Admit;
        }
        let limit = self.limits.limit(class);
        let shard =
            usize::try_from(self.hasher.hash_one((key, class)) % SHARDS as u64).unwrap_or(0);
        let mut table = lock(&self.shards[shard]);
        let (slot, evicted) = table.entry((key, class), Slot::new);
        if evicted {
            self.counters.evicted.fetch_add(1, Ordering::Relaxed);
        }
        match admit(slot, now, limit) {
            Ok(()) => Decision::Admit,
            Err(wait) => {
                self.counters.refused[class.index()].fetch_add(1, Ordering::Relaxed);
                slot.refused = slot.refused.saturating_add(1);
                let window = now / LOG_WINDOW_NANOS;
                let log = (slot.logged_window != window).then(|| {
                    slot.logged_window = window;
                    std::mem::take(&mut slot.refused)
                });
                Decision::Refuse {
                    retry_after: seconds(wait),
                    log,
                }
            }
        }
    }

    /// Admits or refuses one request of the token `id` (`heavy` for the downloads) at `now`.
    pub(crate) fn check_token(&self, id: i64, heavy: bool, now: u64) -> Decision {
        if !self.limits.enabled {
            return Decision::Admit;
        }
        let decision = self.token.check(id, heavy, now);
        if matches!(decision, Decision::Refuse { .. }) {
            self.counters.token_limited.fetch_add(1, Ordering::Relaxed);
        }
        decision
    }

    /// Counts one refused token of the client address `key`; a refusal when the address is over
    /// [`token::REFUSED_PER_MINUTE`] a minute.
    pub(crate) fn count_refused_token(&self, key: Key, now: u64) -> Decision {
        if !self.limits.enabled {
            return Decision::Admit;
        }
        let decision = self.token.count_refused(key, now);
        if matches!(decision, Decision::Refuse { .. }) {
            self.counters
                .token_addresses_limited
                .fetch_add(1, Ordering::Relaxed);
        }
        decision
    }

    /// Writes the aggregated `Security` entry of a key whose entry is due, within the budget.
    /// Returns whether it was written.
    pub(crate) fn log_refusal(&self, now: u64, who: &str, class: RateClass, refused: u32) -> bool {
        let budget = lock(&self.log).take(now);
        let Budget::Write { suppressed } = budget else {
            return false;
        };
        if suppressed > 0 {
            swr_logging::security!(
                warn,
                suppressed,
                "rate limit entries not written in the previous minute"
            );
        }
        swr_logging::security!(
            warn,
            client = who,
            class = class.name(),
            refused,
            "request rate limit reached; requests refused until the client slows down"
        );
        true
    }
}

/// The `429 api.rate_limited` answer with `Retry-After`, completed by the outermost layer into
/// the error format with the request identifier.
pub(crate) fn refusal(retry_after: u32) -> Response {
    ApiFailure::from(
        swr_core::Error::from(ApiError::RateLimited).with_retry_after_seconds(retry_after),
    )
    .into_response()
}

/// State of the two limiter layers.
#[derive(Clone)]
pub(crate) struct Gate {
    pub(crate) context: ApiContext,
    pub(crate) table: Arc<RouteTable>,
}

impl Gate {
    pub(crate) fn class(&self, request: &Request) -> RateClass {
        let path = request.uri().path();
        if !is_api_path(path) {
            return RateClass::Static;
        }
        request
            .extensions()
            .get::<MatchedPath>()
            .and_then(|matched| self.table.class_of(request.method(), matched.as_str()))
            .unwrap_or(RateClass::Write)
    }

    pub(crate) fn now(&self) -> u64 {
        u64::try_from(self.context.clock().uptime().as_nanos()).unwrap_or(u64::MAX)
    }

    fn decide(&self, key: Key, class: RateClass, who: impl FnOnce() -> String) -> Option<Response> {
        let limiter = self.context.rate_limiter();
        let now = self.now();
        match limiter.check(key, class, now) {
            Decision::Admit => None,
            Decision::Refuse { retry_after, log } => {
                if let Some(refused) = log {
                    limiter.log_refusal(now, &who(), class, refused);
                }
                Some(refusal(retry_after))
            }
        }
    }
}

/// The layer before authentication: every request counted against its client address.
pub(crate) async fn limit_client(
    State(gate): State<Gate>,
    request: Request,
    next: Next,
) -> Response {
    let class = gate.class(&request);
    let route = request.extensions().get::<RequestRoute>();
    let client = route.and_then(RequestRoute::client);
    let key = address_key(client);
    let who = || route.map_or_else(|| "unknown".to_owned(), RequestRoute::client_text);
    if let Some(refused) = gate.decide(key, class, who) {
        return refused;
    }
    next.run(request).await
}

/// The layer after authentication: a request with a signed-in user counted against the user too,
/// and one with a token against the token (its own allowance, not the owner's).
pub(crate) async fn limit_user(State(gate): State<Gate>, request: Request, next: Next) -> Response {
    if let Some(principal) = request.extensions().get::<Principal>() {
        let class = gate.class(&request);
        let key = gate.context.rate_limiter().user_key(&principal.name);
        let name = principal.name.clone();
        if let Some(refused) = gate.decide(key, class, || format!("user {name}")) {
            return refused;
        }
    } else if let Some(principal) = request.extensions().get::<ApiPrincipal>() {
        let heavy = gate.class(&request) == RateClass::Heavy;
        let (id, now) = (principal.token_id, gate.now());
        let limiter = gate.context.rate_limiter();
        if let Decision::Refuse { retry_after, log } = limiter.check_token(id, heavy, now) {
            if let Some(refused) = log {
                let class = if heavy {
                    RateClass::Heavy
                } else {
                    RateClass::Read
                };
                limiter.log_refusal(now, &format!("api key {id}"), class, refused);
            }
            return refusal(retry_after);
        }
    }
    next.run(request).await
}

/// Measurement names of [`RateLimitSource`], in the order of [`RateClass::ALL`], then the sign-in
/// throttle and the tracked keys.
pub const MEASUREMENTS: [&str; 8] = [
    "api.rate_limited.static",
    "api.rate_limited.read",
    "api.rate_limited.write",
    "api.rate_limited.heavy",
    "api.rate_limited.auth",
    "api.rate_limited.websocket",
    "api.sign_in_throttled",
    "api.rate_limit_evictions",
];

/// The counters of the limiter as a Monitoring source: requests refused per class since the start,
/// sign-in attempts throttled, keys forgotten to make room.
#[derive(Debug)]
pub struct RateLimitSource {
    counters: Arc<RateCounters>,
}

impl RateLimitSource {
    /// A source reading these counters.
    #[must_use]
    pub fn new(counters: Arc<RateCounters>) -> Self {
        Self { counters }
    }
}

impl MeasurementSource for RateLimitSource {
    fn id(&self) -> &'static str {
        "rate_limit"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        MEASUREMENTS
            .iter()
            .map(|name| MeasurementSpec::new(name, "requests", false).counter())
            .collect()
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let mut readings: Vec<Reading> = RateClass::ALL
            .iter()
            .map(|class| {
                Reading::measured(
                    MEASUREMENTS[class.index()],
                    Value::Integer(self.counters.refused(*class)),
                )
            })
            .collect();
        readings.push(Reading::measured(
            MEASUREMENTS[6],
            Value::Integer(self.counters.sign_in_throttled()),
        ));
        readings.push(Reading::measured(
            MEASUREMENTS[7],
            Value::Integer(self.counters.evicted()),
        ));
        Ok(readings)
    }
}

/// Converts a duration to nanoseconds of the limiter clock.
pub(crate) fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
