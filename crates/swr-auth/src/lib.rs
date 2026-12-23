// SPDX-License-Identifier: GPL-3.0-or-later

//! Authentication and Authorization (layer 4).
//!
//! Exclusive resource: credentials, sessions and permissions.
//!
//! Task 116 delivers authentication: the user model, Argon2id password hashing with its policy
//! and re-hash, the credential store of ADR-015 (through the repository of
//! `swr-storage`), sign-in and sign-out with the minimal session contract, password change and
//! the authentication-active predicate. Task 117 adds authorization: the permission catalog, the
//! role → permission table and the decision function [`authorize`]. Task 118 completes the
//! session life cycle ([`session`]): expiry, renewal, revocation, limits, purge and the
//! session-ended event. Task 173 adds the first-access flow ([`setup`]: the one-time setup code and the
//! creation of the first administrator), the administrator's password reset and the revocation of
//! every session. Contract: `docs/modules/swr-auth.md`.

pub mod api_token;
mod error;
pub mod password;
pub mod permission;
mod pool;
mod secrets;
mod service;
pub mod session;
pub mod setup;
pub mod token;
pub mod user;

pub use api_token::{
    ApiPrincipal, ApiToken, CreatedToken, NewToken, Scope, ScopeSet, TokenEnd, TokenEvent,
    TokenInfo, TokenState, authorize_scope,
};
pub use error::{AuthError, ERROR_CODES, FIELD_CODES, FieldProblem};
pub use password::{HashParams, Password};
pub use permission::{Permission, PermissionSet, Subject, authorize};
pub use pool::{DEFAULT_QUEUE, DEFAULT_WORKERS, HashPool};
pub use secrets::SecretStore;
pub use service::{
    AuthOptions, Authenticator, Principal, PurgeReport, SetupRequest, SignedIn, TokenPurge,
    check_sign_in_input,
};
pub use session::{
    ClientInfo, Clock, EndCause, SecurityEvent, SessionCheck, SessionEnded, SessionInfo,
    SessionPolicy, SystemClock,
};
pub use setup::{SETUP_CODE_VALIDITY, SetupCode};
pub use token::SessionToken;
pub use user::{Role, User};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate. `Available`: authentication and authorization work.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-auth",
        "Authentication and Authorization",
        4,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-auth");
        assert_eq!(d.layer(), 4);
        assert_eq!(d.state(), &StandardState::Available);
    }
}
