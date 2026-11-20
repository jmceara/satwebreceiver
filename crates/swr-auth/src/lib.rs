// SPDX-License-Identifier: GPL-3.0-or-later

//! Authentication and Authorization (layer 4).
//!
//! Exclusive resource: credentials, sessions and permissions.
//!
//! Task 116 delivers authentication: the user model, Argon2id password hashing with its policy
//! and re-hash, the credential store of ADR-015 (through the repository of
//! `swr-storage`), sign-in and sign-out with the minimal session contract, password change and
//! the authentication-active predicate. Authorization (permissions, task 117) and the complete
//! session life cycle (task 118) are not part of it. Contract: `docs/modules/swr-auth.md`.

mod error;
pub mod password;
mod pool;
mod service;
pub mod token;
pub mod user;

pub use error::{AuthError, ERROR_CODES, FIELD_CODES, FieldProblem};
pub use password::{HashParams, Password};
pub use pool::{DEFAULT_QUEUE, DEFAULT_WORKERS, HashPool};
pub use service::{Authenticator, Principal, SignedIn, check_sign_in_input};
pub use token::SessionToken;
pub use user::{Role, User};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate. `Available`: authentication works; authorization is still
/// to come (task 117) and is described in the module page.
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
