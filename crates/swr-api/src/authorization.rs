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
//! - **Security log.** Each refusal is logged in the `Security` category (user, permission,
//!   method and path, or channel), at most [`DENIAL_LOG_LIMIT`] per [`DENIAL_LOG_WINDOW`]; the
//!   rest are counted and reported once when the window ends.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{MatchedPath, Request, State};
use axum::handler::Handler;
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodRouter, delete, get, post, put};
use swr_auth::{AuthError, Permission, Principal, SessionToken, Subject, authorize};

use crate::auth::{
    AUTH_PASSWORD_PATH, AUTH_SIGN_OUT_EVERYWHERE_PATH, SecureTransport, clear_cookie,
    has_session_cookie, token_of,
};
use crate::middleware::is_api_path;
use crate::rate_limit::RateClass;
use crate::response::ApiFailure;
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
}

/// The declarations of the router, looked up by method and matched path.
#[derive(Debug, Default)]
pub struct RouteTable {
    entries: Vec<RouteDecl>,
    index: HashMap<(&'static str, &'static str), (Access, RateClass)>,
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
        self.paths.insert(decl.path);
        self.entries.push(decl);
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
            self.add($method, path, access.into(), $routing(handler))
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

    fn add(
        mut self,
        method: &'static str,
        path: &'static str,
        access: Access,
        route: MethodRouter<ApiContext>,
    ) -> Self {
        self.table.push(RouteDecl {
            method,
            path,
            access,
            class: RateClass::for_method(method),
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

    /// Adds the routes of `other`.
    #[must_use]
    pub fn merge(mut self, other: Self) -> Self {
        for decl in other.table.entries {
            self.table.push(decl);
        }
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
}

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

/// Logs one refusal within the budget. `target` is `METHOD path` or `channel <name>`.
pub(crate) fn log_denial(user: Option<&str>, permission: &str, target: &str) {
    let now = Instant::now();
    let budget = {
        let mut guard = DENIALS
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard
            .get_or_insert_with(|| DenialBudget::new(now))
            .take(now)
    };
    let Budget::Log { suppressed } = budget else {
        return;
    };
    if suppressed > 0 {
        swr_logging::security!(
            warn,
            suppressed,
            "authorization refusals not logged in the previous window"
        );
    }
    swr_logging::security!(
        warn,
        user = user.unwrap_or("-"),
        permission,
        target,
        "authorization refused"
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
