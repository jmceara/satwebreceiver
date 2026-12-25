// SPDX-License-Identifier: GPL-3.0-or-later

//! Authorization of every API request (task 117, `docs/security/authorization.md`).
//!
//! - **Declaration.** Routes are registered only through [`Routes`], which takes the access of
//!   each method and path, and its rate class (task 121, [`RateClass`]: from the method unless
//!   [`Routes::class`] names another): a permission, [`Access::Authenticated`] (any signed-in user) or
//!   [`Access::Public`] with its reason. A matched path that has no declaration (a route added
//!   around the builder) is refused with `403 auth.forbidden` whatever the authentication state:
//!   deny by default.
//! - **Decision.** One layer resolves the [`Subject`] (unrestricted while authentication is not
//!   active, anonymous without a valid session, the user otherwise) and calls the single decision
//!   function [`swr_auth::authorize`]. No endpoint compares role names.
//! - **Password change required** (task 173). A user whose password an administrator set or reset
//!   may only change it (and sign out): every other request answers `403 auth.password_change_required`.
//! - **Errors.** Anonymous → `401 auth.not_authenticated`; signed in without the permission →
//!   `403 auth.forbidden`. An unknown API path or method needs a session too, so neither error
//!   reveals whether a resource exists.
//! - **API tokens** (task 362, ADR-041 decisions 3, 5 and 7). Only the routes under
//!   [`EXTERNAL_PREFIX`] take a token, and only when declared with [`Routes::get_external`]
//!   (deny by default, `GET` only): they ignore the session cookie, need `Authorization: Bearer`
//!   with one valid token, and check its scope. Every other path under `/api/` refuses a Bearer
//!   value that has the form of a token (`403 auth.token_not_accepted`), valid or not, also beside
//!   a valid session. Every refused token counts against its client address.
//! - **Security log.** Each refusal is logged in the `Security` category (user, permission,
//!   method and path, or channel), at most [`DENIAL_LOG_LIMIT`] per [`DENIAL_LOG_WINDOW`]; the
//!   rest are counted and reported once when the window ends.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::handler::Handler;
use axum::http::{HeaderMap, HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post, put};
use swr_auth::{
    ApiToken, AuthError, Permission, Principal, Scope, SessionToken, Subject, authorize,
    authorize_scope,
};

use crate::auth::{
    AUTH_PASSWORD_PATH, AUTH_SIGN_OUT_EVERYWHERE_PATH, SecureTransport, clear_cookie,
    has_session_cookie, token_of,
};
use crate::external::Deprecation;
use crate::middleware::is_api_path;
use crate::rate_limit::{Decision, RateClass, address_key, refusal};
use crate::response::ApiFailure;
use crate::route::RequestRoute;
use crate::system::ApiContext;

/// Who may use a route or a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Answered without a session; the text is the documented reason.
    Public(&'static str),
    /// Any signed-in user (their own account).
    Authenticated,
    /// Users whose role grants the permission.
    Permission(Permission),
}

impl From<Permission> for Access {
    fn from(permission: Permission) -> Self {
        Self::Permission(permission)
    }
}

impl Access {
    /// The name in the documentation table: `public`, `authenticated` or the permission.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Public(_) => "public",
            Self::Authenticated => "authenticated",
            Self::Permission(permission) => permission.name(),
        }
    }
}

/// Prefix of the paths of the external API, the only ones that take an API token (ADR-041).
pub const EXTERNAL_PREFIX: &str = "/api/external/";

/// The reason a route of the external API gives where the table asks for one: it answers only to
/// a token, which a layer of its own checks (never the session).
pub const TOKEN_ROUTE_REASON: &str = "API token (Authorization: Bearer), not a session";

/// Whether the path belongs to the external API.
pub(crate) fn is_external_path(path: &str) -> bool {
    path == "/api/external" || path.starts_with(EXTERNAL_PREFIX)
}

/// What a route of the external API asks of the token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenAccess {
    /// Any valid token.
    Any,
    /// A token with this scope, whose owner's role has the permission behind it.
    Scope(Scope),
}

impl From<Scope> for TokenAccess {
    fn from(scope: Scope) -> Self {
        Self::Scope(scope)
    }
}

impl TokenAccess {
    /// The name in the documentation table: `any` or the scope.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Scope(scope) => scope.name(),
        }
    }
}

/// One declared route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RouteDecl {
    /// `GET`, `POST`, `PUT` or `DELETE`.
    pub method: &'static str,
    /// The path as registered (`{name}` for a parameter).
    pub path: &'static str,
    /// Who may use it.
    pub access: Access,
    /// Its rate limit class (task 121).
    pub class: RateClass,
    /// What it asks of an API token; `Some` only for a route of the external API (task 362),
    /// whose `access` is then [`Access::Public`] with [`TOKEN_ROUTE_REASON`]: no session is read.
    pub token: Option<TokenAccess>,
}

/// The declarations of the router, looked up by method and matched path.
#[derive(Debug, Default)]
pub struct RouteTable {
    entries: Vec<RouteDecl>,
    index: HashMap<(&'static str, &'static str), (Access, RateClass)>,
    tokens: HashMap<(&'static str, &'static str), TokenAccess>,
    deprecations: HashMap<(&'static str, &'static str), Deprecation>,
    paths: HashSet<&'static str>,
}

impl RouteTable {
    fn push(&mut self, decl: RouteDecl) {
        let previous = self
            .index
            .insert((decl.method, decl.path), (decl.access, decl.class));
        assert!(
            previous.is_none(),
            "{} {} declared twice",
            decl.method,
            decl.path
        );
        if let Some(token) = decl.token {
            self.tokens.insert((decl.method, decl.path), token);
        }
        self.paths.insert(decl.path);
        self.entries.push(decl);
    }

    /// What a method on a matched path asks of an API token; `None` when it takes none.
    #[must_use]
    pub fn token_access(&self, method: &Method, path: &str) -> Option<TokenAccess> {
        let method = if method == Method::HEAD {
            "GET"
        } else {
            method.as_str()
        };
        self.paths
            .get(path)
            .and_then(|path| self.tokens.get(&(method, *path)).copied())
    }

    /// The deprecation of a method on a matched path, when the route is deprecated (task 364).
    #[must_use]
    pub fn deprecation(&self, method: &Method, path: &str) -> Option<Deprecation> {
        let method = if method == Method::HEAD {
            "GET"
        } else {
            method.as_str()
        };
        self.paths
            .get(path)
            .and_then(|path| self.deprecations.get(&(method, *path)).copied())
    }

    /// Every declaration, in registration order.
    #[must_use]
    pub fn entries(&self) -> &[RouteDecl] {
        &self.entries
    }

    /// The access of a method on a matched path. `HEAD` is answered by the `GET` route.
    #[must_use]
    pub fn lookup(&self, method: &Method, path: &str) -> Option<Access> {
        self.declaration(method, path).map(|(access, _)| access)
    }

    /// The rate class of a method on a matched path; `None` when the method is not declared there.
    #[must_use]
    pub fn class_of(&self, method: &Method, path: &str) -> Option<RateClass> {
        self.declaration(method, path).map(|(_, class)| class)
    }

    fn declaration(&self, method: &Method, path: &str) -> Option<(Access, RateClass)> {
        let method = if method == Method::HEAD {
            "GET"
        } else {
            method.as_str()
        };
        self.paths
            .get(path)
            .and_then(|path| self.index.get(&(method, *path)).copied())
    }

    fn set_last_class(&mut self, class: RateClass) {
        let Some(last) = self.entries.last_mut() else {
            debug_assert!(false, "a route is declared before its class");
            return;
        };
        last.class = class;
        if let Some(entry) = self.index.get_mut(&(last.method, last.path)) {
            entry.1 = class;
        }
    }

    fn declares_path(&self, path: &str) -> bool {
        self.paths.contains(path)
    }
}

/// Router under construction whose every route carries its [`Access`].
pub struct Routes {
    router: Router<ApiContext>,
    table: RouteTable,
}

impl Default for Routes {
    fn default() -> Self {
        Self::new()
    }
}

macro_rules! method {
    ($name:ident, $routing:ident, $method:literal) => {
        #[doc = concat!("Registers `", $method, " path` with its access.")]
        #[must_use]
        pub fn $name<H, T>(self, path: &'static str, access: impl Into<Access>, handler: H) -> Self
        where
            H: Handler<T, ApiContext>,
            T: 'static,
        {
            self.add($method, path, access.into(), None, $routing(handler))
        }
    };
}

impl Routes {
    /// No route.
    #[must_use]
    pub fn new() -> Self {
        Self {
            router: Router::new(),
            table: RouteTable::default(),
        }
    }

    method!(get, get, "GET");
    method!(post, post, "POST");
    method!(put, put, "PUT");
    method!(delete, delete, "DELETE");

    /// Registers `GET path` of the external API (task 362): it takes an API token with this
    /// access and never a session.
    ///
    /// # Panics
    /// When the path is not under [`EXTERNAL_PREFIX`] (a programming error, caught by the tests).
    #[must_use]
    pub fn get_external<H, T>(
        self,
        path: &'static str,
        access: impl Into<TokenAccess>,
        handler: H,
    ) -> Self
    where
        H: Handler<T, ApiContext>,
        T: 'static,
    {
        assert!(
            path.starts_with(EXTERNAL_PREFIX),
            "{path} takes a token and must be under {EXTERNAL_PREFIX}"
        );
        self.add(
            "GET",
            path,
            Access::Public(TOKEN_ROUTE_REASON),
            Some(access.into()),
            get(handler),
        )
    }

    fn add(
        mut self,
        method: &'static str,
        path: &'static str,
        access: Access,
        token: Option<TokenAccess>,
        route: MethodRouter<ApiContext>,
    ) -> Self {
        // The external API answers only to a token, and a token opens only it.
        assert!(
            token.is_some() == is_external_path(path),
            "{method} {path}: the paths under {EXTERNAL_PREFIX} are declared with get_external, and only them"
        );
        self.table.push(RouteDecl {
            method,
            path,
            access,
            class: RateClass::for_method(method),
            token,
        });
        self.router = self.router.route(path, route);
        self
    }

    /// Gives the route declared last another rate class than the one of its method (task 121).
    ///
    /// # Panics
    /// When no route was declared yet (a programming error, caught by the tests).
    #[must_use]
    pub fn class(mut self, class: RateClass) -> Self {
        self.table.set_last_class(class);
        self
    }

    /// Marks the route declared last as deprecated: its answers carry the headers of the policy
    /// (ADR-041 decision 8). Only a route of the external API can be.
    ///
    /// # Panics
    /// When no route was declared yet, or the last one is not a route of the external API (a
    /// programming error, caught by the tests).
    #[must_use]
    pub fn deprecated(mut self, deprecation: Deprecation) -> Self {
        let last = self.table.entries.last().copied();
        assert!(
            last.is_some_and(|last| last.token.is_some()),
            "only a route of the external API can be deprecated"
        );
        if let Some(last) = last {
            self.table
                .deprecations
                .insert((last.method, last.path), deprecation);
        }
        self
    }

    /// Adds the routes of `other`.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        for decl in other.table.entries {
            self.table.push(decl);
        }
        self.table.deprecations.extend(other.table.deprecations);
        self.router = self.router.merge(other.router);
        self
    }

    /// The router and its declarations.
    pub(crate) fn into_parts(self) -> (Router<ApiContext>, RouteTable) {
        (self.router, self.table)
    }

    /// The declarations.
    #[must_use]
    pub fn table(&self) -> &RouteTable {
        &self.table
    }
}

/// State of the authorization layer.
#[derive(Clone)]
pub(crate) struct Enforcer {
    pub(crate) context: ApiContext,
    pub(crate) table: Arc<RouteTable>,
    /// The budget of the log entries of refused tokens: apart from the one of the sessions, so a
    /// flood of one cannot hide the other.
    pub(crate) token_denials: Arc<Mutex<Option<DenialBudget>>>,
}

impl Enforcer {
    pub(crate) fn new(context: ApiContext, table: Arc<RouteTable>) -> Self {
        Self {
            context,
            table,
            token_denials: Arc::new(Mutex::new(None)),
        }
    }
}

/// The public routes that still answer while the accounts cannot be read (task 451): what the
/// station is, its certificate, and the public gallery, which never depended on an account. The
/// session, the sign-in and the first access are not among them.
pub(crate) const OPEN_WITHOUT_ACCOUNTS: [&str; 4] = [
    crate::router::SYSTEM_INFO_PUBLIC,
    crate::certificate::CERTIFICATE_PUBLIC,
    crate::certificate::CERTIFICATE_AUTHORITY_PUBLIC,
    crate::public_gallery::PUBLIC_GALLERY_PUBLIC,
];

/// The authorization layer (see the module documentation). A request that passes with a session
/// carries its [`Principal`] in its extensions.
pub(crate) async fn enforce(
    State(enforcer): State<Enforcer>,
    mut request: Request,
    next: Next,
) -> Response {
    let path = request.uri().path();
    // The files of the interface and its client routes are public.
    if !is_api_path(path) {
        return next.run(request).await;
    }
    let matched = request
        .extensions()
        .get::<MatchedPath>()
        .map(|m| m.as_str().to_owned());
    let access = match matched.as_deref() {
        Some(matched) if !enforcer.table.declares_path(matched) => {
            swr_logging::security!(
                error,
                method = request.method().as_str(),
                path = matched,
                "request refused: the route has no declared permission"
            );
            return failure(AuthError::Forbidden);
        }
        Some(matched) => enforcer.table.lookup(request.method(), matched),
        // Unknown API path: the fallback answers 404, but only to a subject that may ask.
        None => None,
    };
    if enforcer.context.accounts_unavailable()
        && !matches!(access, Some(Access::Public(why)) if OPEN_WITHOUT_ACCOUNTS.contains(&why))
    {
        return ApiFailure::api(crate::error::ApiError::AccountsUnavailable).into_response();
    }
    if is_external_path(request.uri().path()) {
        return enforce_external(&enforcer, matched.as_deref(), request, next).await;
    }
    // A token belongs to the external API only: here it is refused, valid or not, and without a
    // word on which, so the route cannot be used to test tokens (ADR-041 decision 5).
    if bearer_values(request.headers()).any(ApiToken::looks_like) {
        return refuse_token(&enforcer, &request, None, AuthError::TokenNotAccepted);
    }
    if let Some(Access::Public(_)) = access {
        return next.run(request).await;
    }
    let token = token_of(request.headers());
    let principal = match resolve(&enforcer.context, token).await {
        Ok(principal) => principal,
        Err(error) => return failure(error),
    };
    // A cookie that names no valid session (expired, revoked, malformed) is cleared in the
    // refusal, so the browser stops sending it (task 118).
    let stale =
        principal.is_none() && active(&enforcer.context) && has_session_cookie(request.headers());
    let secure = request.extensions().get::<SecureTransport>().is_some();
    let subject = match (&principal, active(&enforcer.context)) {
        (_, false) => Subject::Unrestricted,
        (Some(principal), true) => Subject::User(principal),
        (None, true) => Subject::Anonymous,
    };
    let decision = match access {
        Some(Access::Permission(permission)) => authorize(subject, permission),
        // `Authenticated`, an unknown path or a method the route does not have (405).
        _ if matches!(subject, Subject::Anonymous) => Err(AuthError::NotAuthenticated),
        _ => Ok(()),
    };
    if let Err(error) = decision {
        let permission = match access {
            Some(access) => access.name(),
            None => "authenticated",
        };
        log_denial(
            principal.as_ref().map(|p| p.name.as_str()),
            permission,
            &format!("{} {}", request.method(), request.uri().path()),
        );
        let mut response = failure(error);
        if stale {
            response
                .headers_mut()
                .insert(axum::http::header::SET_COOKIE, clear_cookie(secure));
        }
        return response;
    }
    if let Some(principal) = principal {
        // A user whose password an administrator set may only change it (task 173).
        if principal.must_change_password
            && !(matched.as_deref() == Some(AUTH_PASSWORD_PATH)
                || matched.as_deref() == Some(AUTH_SIGN_OUT_EVERYWHERE_PATH))
        {
            log_denial(
                Some(principal.name.as_str()),
                "password change",
                &format!("{} {}", request.method(), request.uri().path()),
            );
            return failure(AuthError::PasswordChangeRequired);
        }
        request.extensions_mut().insert(principal);
    }
    next.run(request).await
}

/// The credentials of the `Authorization` headers that use the `Bearer` scheme.
fn bearer_values(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    headers
        .get_all(header::AUTHORIZATION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(bearer_credentials)
}

/// The credentials after the `Bearer` scheme (any case) of one header value.
fn bearer_credentials(value: &str) -> Option<&str> {
    let (scheme, rest) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| rest.trim_start())
}

/// What an external request carries as a credential.
enum Presented<'a> {
    /// No `Authorization` header with the `Bearer` scheme.
    Nothing,
    /// A header that cannot be one token: repeated, empty, with spaces, or a token in the address.
    Malformed,
    /// The text after `Bearer`.
    Token(&'a str),
}

fn presented(request: &Request) -> Presented<'_> {
    // A token in the address would end in logs, history and proxies: refused whatever else the
    // request carries.
    let in_address = request.uri().query().is_some_and(|query| {
        let lower = query.to_ascii_lowercase();
        lower.contains("swrt_") || lower.contains("swrt%5f")
    });
    if in_address {
        return Presented::Malformed;
    }
    let mut values = request.headers().get_all(header::AUTHORIZATION).iter();
    let Some(first) = values.next() else {
        return Presented::Nothing;
    };
    if values.next().is_some() {
        return Presented::Malformed;
    }
    let Ok(first) = first.to_str() else {
        return Presented::Malformed;
    };
    // `Bearer` alone is a token that is missing; another scheme is not ours (a proxy may use it).
    if first.eq_ignore_ascii_case("bearer") {
        return Presented::Malformed;
    }
    match bearer_credentials(first) {
        None => Presented::Nothing,
        Some(text) if text.is_empty() || text.contains(char::is_whitespace) => Presented::Malformed,
        Some(text) => Presented::Token(text),
    }
}

/// The layer of the external API: a token and nothing else (the session cookie is not read).
async fn enforce_external(
    enforcer: &Enforcer,
    matched: Option<&str>,
    mut request: Request,
    next: Next,
) -> Response {
    let context = &enforcer.context;
    let Some(auth) = context.auth().filter(|auth| auth.is_active()) else {
        // Before the first administrator no token can exist, and the open station of ADR-031 does
        // not reach this API.
        return refuse_token(enforcer, &request, None, AuthError::NotAuthenticated);
    };
    let text = match presented(&request) {
        Presented::Nothing => {
            return refuse_token(enforcer, &request, None, AuthError::NotAuthenticated);
        }
        Presented::Malformed => {
            return refuse_token(enforcer, &request, None, AuthError::TokenInvalid);
        }
        Presented::Token(text) => text,
    };
    let client = request
        .extensions()
        .get::<RequestRoute>()
        .map_or_else(|| "unknown".to_owned(), RequestRoute::client_text);
    let principal = match auth.verify_api_token(text, &client).await {
        Ok(principal) => principal,
        Err(error) => return refuse_token(enforcer, &request, None, error),
    };
    let access = matched.and_then(|matched| enforcer.table.token_access(request.method(), matched));
    if let Some(TokenAccess::Scope(scope)) = access
        && let Err(error) = authorize_scope(&principal, scope)
    {
        return refuse_token(enforcer, &request, Some(principal.token_id), error);
    }
    request.extensions_mut().insert(principal);
    let method = request.method().clone();
    let mut response = next.run(request).await;
    if let Some(deprecation) =
        matched.and_then(|matched| enforcer.table.deprecation(&method, matched))
    {
        deprecation.apply(response.headers_mut());
    }
    response
}

/// The refusal of a token request: `401` with `WWW-Authenticate: Bearer` for a missing or invalid
/// token, `403` for a missing scope or a token on another route. Every refused token counts
/// against the client address; past the limit the answer is `429` (a valid token of the address
/// is not affected). The refusal is written to the `Security` log, within the budget.
fn refuse_token(
    enforcer: &Enforcer,
    request: &Request,
    token_id: Option<i64>,
    error: AuthError,
) -> Response {
    let route = request.extensions().get::<RequestRoute>();
    let client = route.map_or_else(|| "unknown".to_owned(), RequestRoute::client_text);
    let target = format!("{} {}", request.method(), request.uri().path());
    log_token_refusal(
        &enforcer.token_denials,
        error.code(),
        token_id,
        &client,
        &target,
    );
    let context = &enforcer.context;
    // A missing credential is not a refused token; a missing scope belongs to a valid one.
    let counted = matches!(error, AuthError::TokenInvalid | AuthError::TokenNotAccepted);
    if counted {
        let limiter = context.rate_limiter();
        let now = u64::try_from(context.clock().uptime().as_nanos()).unwrap_or(u64::MAX);
        let key = address_key(route.and_then(RequestRoute::client));
        if let Decision::Refuse { retry_after, log } = limiter.count_refused_token(key, now) {
            if let Some(refused) = log {
                limiter.log_refusal(now, &client, RateClass::Auth, refused);
            }
            return refusal(retry_after);
        }
    }
    let unauthenticated = matches!(error, AuthError::TokenInvalid | AuthError::NotAuthenticated);
    let mut response = failure(error);
    if unauthenticated {
        response
            .headers_mut()
            .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    }
    response
}

/// Whether authentication is active; never while the authentication service is absent.
pub(crate) fn active(context: &ApiContext) -> bool {
    context
        .auth()
        .is_some_and(swr_auth::Authenticator::is_active)
}

/// The principal of the request's session, if authentication is active and the session is valid.
async fn resolve(
    context: &ApiContext,
    token: Option<SessionToken>,
) -> Result<Option<Principal>, AuthError> {
    let Some(auth) = context.auth().filter(|auth| auth.is_active()) else {
        return Ok(None);
    };
    match token {
        Some(token) => auth.session(&token).await,
        None => Ok(None),
    }
}

fn failure(error: AuthError) -> Response {
    ApiFailure::from(swr_core::Error::from(error)).into_response()
}

/// Most refusals logged in one window.
pub const DENIAL_LOG_LIMIT: u32 = 20;
/// Length of the window of [`DENIAL_LOG_LIMIT`].
pub const DENIAL_LOG_WINDOW: Duration = Duration::from_secs(60);

/// Counts refusals in fixed windows so a flood cannot fill the log.
#[derive(Debug)]
pub(crate) struct DenialBudget {
    started: Instant,
    logged: u32,
    suppressed: u32,
}

/// What to do with one refusal.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Budget {
    /// Log it; `suppressed` refusals of the previous window were not logged.
    Log { suppressed: u32 },
    /// Do not log it.
    Skip,
}

impl DenialBudget {
    pub(crate) fn new(now: Instant) -> Self {
        Self {
            started: now,
            logged: 0,
            suppressed: 0,
        }
    }

    pub(crate) fn take(&mut self, now: Instant) -> Budget {
        let mut suppressed = 0;
        if now.duration_since(self.started) >= DENIAL_LOG_WINDOW {
            suppressed = self.suppressed;
            *self = Self::new(now);
        }
        if self.logged < DENIAL_LOG_LIMIT {
            self.logged += 1;
            Budget::Log { suppressed }
        } else {
            self.suppressed += 1;
            Budget::Skip
        }
    }
}

static DENIALS: Mutex<Option<DenialBudget>> = Mutex::new(None);

/// Takes one entry of the budget of refusals; `false` when this one is not to be logged. The
/// refusals of the previous window that were not logged are reported once.
fn take_denial_budget(budgets: &Mutex<Option<DenialBudget>>) -> bool {
    let now = Instant::now();
    let budget = {
        let mut guard = budgets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .get_or_insert_with(|| DenialBudget::new(now))
            .take(now)
    };
    let Budget::Log { suppressed } = budget else {
        return false;
    };
    if suppressed > 0 {
        swr_logging::security!(
            warn,
            suppressed,
            "authorization refusals not logged in the previous window"
        );
    }
    true
}

/// Logs one refusal within the budget. `target` is `METHOD path` or `channel <name>`.
pub(crate) fn log_denial(user: Option<&str>, permission: &str, target: &str) {
    if !take_denial_budget(&DENIALS) {
        return;
    }
    swr_logging::security!(
        warn,
        user = user.unwrap_or("-"),
        permission,
        target,
        "authorization refused"
    );
}

/// Logs one refusal of an API token within its own budget: the code, the identifier of the token
/// when it is known (a valid one without the scope), the client and the target. The field is
/// `key_id` because the log drops every field whose name has `token`; the token is never here.
fn log_token_refusal(
    budget: &Mutex<Option<DenialBudget>>,
    code: &str,
    key_id: Option<i64>,
    client: &str,
    target: &str,
) {
    if !take_denial_budget(budget) {
        return;
    }
    swr_logging::security!(
        warn,
        code,
        key_id = key_id.map_or_else(|| "-".to_owned(), |id| id.to_string()),
        client,
        target,
        "API token refused"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_budget_logs_the_limit_then_reports_the_rest_once() {
        let start = Instant::now();
        let mut budget = DenialBudget::new(start);
        for _ in 0..DENIAL_LOG_LIMIT {
            assert_eq!(budget.take(start), Budget::Log { suppressed: 0 });
        }
        for _ in 0..1000 {
            assert_eq!(budget.take(start), Budget::Skip);
        }
        let later = start + DENIAL_LOG_WINDOW;
        assert_eq!(budget.take(later), Budget::Log { suppressed: 1000 });
        assert_eq!(budget.take(later), Budget::Log { suppressed: 0 });
    }

    #[test]
    fn head_uses_the_get_declaration() {
        async fn ok() {}
        let routes = Routes::new().get("/api/v1/x", Permission::MonitorView, ok);
        let table = routes.table();
        assert_eq!(
            table.lookup(&Method::HEAD, "/api/v1/x"),
            Some(Access::Permission(Permission::MonitorView))
        );
        assert_eq!(table.lookup(&Method::POST, "/api/v1/x"), None);
        assert!(table.declares_path("/api/v1/x"));
    }

    #[test]
    fn the_rate_class_follows_the_method_unless_declared() {
        async fn ok() {}
        let routes = Routes::new()
            .get("/api/v1/x", Permission::MonitorView, ok)
            .post("/api/v1/x", Permission::ConfigChange, ok)
            .get("/api/v1/y", Permission::LogsView, ok)
            .class(RateClass::Heavy);
        let table = routes.table();
        assert_eq!(
            table.class_of(&Method::GET, "/api/v1/x"),
            Some(RateClass::Read)
        );
        assert_eq!(
            table.class_of(&Method::HEAD, "/api/v1/x"),
            Some(RateClass::Read)
        );
        assert_eq!(
            table.class_of(&Method::POST, "/api/v1/x"),
            Some(RateClass::Write)
        );
        assert_eq!(
            table.class_of(&Method::GET, "/api/v1/y"),
            Some(RateClass::Heavy)
        );
        assert_eq!(table.class_of(&Method::DELETE, "/api/v1/x"), None);
        assert_eq!(table.entries()[2].class, RateClass::Heavy);
    }

    #[test]
    #[should_panic(expected = "declared twice")]
    fn a_route_cannot_be_declared_twice() {
        async fn ok() {}
        let _ = Routes::new()
            .get("/api/v1/x", Permission::MonitorView, ok)
            .get("/api/v1/x", Permission::MonitorView, ok);
    }
}
