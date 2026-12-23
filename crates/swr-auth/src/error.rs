// SPDX-License-Identifier: GPL-3.0-or-later

//! Error type of the Authentication and Authorization.
//!
//! No error carries a password, a token or a hash. A failed sign-in is one variant whatever the
//! cause (unknown user, wrong password, disabled user), with one code, class and message.

use swr_core::{ErrorClass, FieldError};

/// Error codes of this crate, namespaced by module and never reused.
pub const ERROR_CODES: &[&str] = &[
    "auth.invalid_request",
    "auth.sign_in_failed",
    "auth.not_authenticated",
    "auth.forbidden",
    "auth.current_password_incorrect",
    "auth.password_policy",
    "auth.invalid_user_name",
    "auth.user_exists",
    "auth.user_not_found",
    "auth.session_not_found",
    "auth.last_administrator",
    "auth.password_change_required",
    "auth.setup_required",
    "auth.setup_closed",
    "auth.setup_code_invalid",
    "auth.token_invalid",
    "auth.token_not_accepted",
    "auth.scope_missing",
    "auth.token_limit",
    "auth.token_not_found",
    "auth.clock_not_reliable",
    "auth.busy",
    "auth.unavailable",
    "auth.failed",
];

/// Codes of the field problems ([`AuthError::InvalidRequest`] and [`AuthError::PasswordPolicy`]).
pub const FIELD_CODES: &[&str] = &[
    "auth.required",
    "auth.too_long",
    "auth.password_too_short",
    "auth.password_too_long",
    "auth.password_same_as_user_name",
    "auth.invalid_role",
    "auth.invalid_name",
    "auth.invalid_scope",
    "auth.invalid_expiry",
];

/// A problem of one input field: the field name of the API and the code of the problem.
pub type FieldProblem = (&'static str, &'static str);

/// Errors of the Authentication and Authorization.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// An input is empty or longer than its limit; checked before any hashing.
    #[error("the request is not valid")]
    InvalidRequest {
        /// The problems.
        fields: Vec<FieldProblem>,
    },
    /// The user name or the password is not correct, or the user is disabled. `known_user` is
    /// the stored name when the user exists (for the security log only; never sent).
    #[error("sign-in failed")]
    SignInFailed {
        /// The stored name of an existing user; `None` for an unknown user.
        known_user: Option<String>,
    },
    /// No valid session.
    #[error("not authenticated")]
    NotAuthenticated,
    /// The signed-in user's role does not grant the permission (task 117). Says nothing about
    /// whether the resource exists.
    #[error("not permitted")]
    Forbidden,
    /// The current password given to change it is not correct.
    #[error("the current password is not correct")]
    CurrentPasswordIncorrect,
    /// The new password does not follow the policy.
    #[error("the password does not follow the policy ({code})")]
    PasswordPolicy {
        /// The field (`password` or `newPassword` in the API).
        field: &'static str,
        /// The rule: `auth.password_too_short`, `auth.password_too_long` or
        /// `auth.password_same_as_user_name`.
        code: &'static str,
    },
    /// The user name does not have the allowed form.
    #[error("the user name is not valid")]
    InvalidUserName,
    /// A user with the same name (compared without case) exists.
    #[error("a user with this name exists")]
    UserExists,
    /// No such user.
    #[error("no such user")]
    UserNotFound,
    /// No live session with this identifier (task 118).
    #[error("no such session")]
    SessionNotFound,
    /// The operation would leave no enabled administrator.
    #[error("the last enabled administrator cannot be disabled, removed or demoted")]
    LastAdministrator,
    /// The user must choose a new password before anything else (an administrator set or reset
    /// it, task 173).
    #[error("the password must be changed first")]
    PasswordChangeRequired,
    /// No administrator exists yet: the first one is created by the first-access flow, which
    /// the operation needs to wait for.
    #[error("the first administrator has not been created")]
    SetupRequired,
    /// The first-access flow is over: an administrator exists.
    #[error("the first-access setup is closed")]
    SetupClosed,
    /// The setup code is missing, wrong, expired or used up.
    #[error("the setup code is not valid")]
    SetupCodeInvalid,
    /// The API token is malformed, unknown, expired or revoked: the same answer for all of them
    /// (ADR-041 decision 5), so a caller learns nothing about which.
    #[error("the token is not valid")]
    TokenInvalid,
    /// An API token was sent to a route that does not accept tokens (every path under `/api/`
    /// but the external API), valid or not (ADR-041 decision 5).
    #[error("API tokens are not accepted on this route")]
    TokenNotAccepted,
    /// The token lacks the scope of the route, or its owner's role lost the permission behind it.
    #[error("the token lacks the scope {scope}")]
    ScopeMissing {
        /// The scope the route needs.
        scope: &'static str,
    },
    /// The owner has the most live tokens, or the station has.
    #[error("the limit of API tokens is reached")]
    TokenLimit,
    /// No live token with this identifier.
    #[error("no such token")]
    TokenNotFound,
    /// A stored time is later than the clock, which moved back: nothing is created until the
    /// clock is right (fails safe).
    #[error("the clock is behind the stored times")]
    ClockNotReliable,
    /// Too many password hashes are waiting; nothing was done.
    #[error("the password hashing queue is full")]
    Busy,
    /// The credential store cannot be used.
    #[error("the credential store is not available")]
    Unavailable,
    /// Unexpected failure (random source, hashing library, store).
    #[error("authentication failed: {0}")]
    Failed(&'static str),
}

impl AuthError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } => "auth.invalid_request",
            Self::SignInFailed { .. } => "auth.sign_in_failed",
            Self::NotAuthenticated => "auth.not_authenticated",
            Self::Forbidden => "auth.forbidden",
            Self::CurrentPasswordIncorrect => "auth.current_password_incorrect",
            Self::PasswordPolicy { .. } => "auth.password_policy",
            Self::InvalidUserName => "auth.invalid_user_name",
            Self::UserExists => "auth.user_exists",
            Self::UserNotFound => "auth.user_not_found",
            Self::SessionNotFound => "auth.session_not_found",
            Self::LastAdministrator => "auth.last_administrator",
            Self::PasswordChangeRequired => "auth.password_change_required",
            Self::SetupRequired => "auth.setup_required",
            Self::SetupClosed => "auth.setup_closed",
            Self::SetupCodeInvalid => "auth.setup_code_invalid",
            Self::TokenInvalid => "auth.token_invalid",
            Self::TokenNotAccepted => "auth.token_not_accepted",
            Self::ScopeMissing { .. } => "auth.scope_missing",
            Self::TokenLimit => "auth.token_limit",
            Self::TokenNotFound => "auth.token_not_found",
            Self::ClockNotReliable => "auth.clock_not_reliable",
            Self::Busy => "auth.busy",
            Self::Unavailable => "auth.unavailable",
            Self::Failed(_) => "auth.failed",
        }
    }

    /// Class, the only thing the API maps to a status.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::InvalidRequest { .. }
            | Self::CurrentPasswordIncorrect
            | Self::PasswordPolicy { .. }
            | Self::InvalidUserName => ErrorClass::InvalidInput,
            Self::SignInFailed { .. } | Self::NotAuthenticated | Self::TokenInvalid => {
                ErrorClass::NotAuthenticated
            }
            Self::Forbidden
            | Self::ScopeMissing { .. }
            | Self::TokenNotAccepted
            | Self::PasswordChangeRequired
            | Self::SetupCodeInvalid => ErrorClass::NotPermitted,
            Self::UserExists
            | Self::LastAdministrator
            | Self::SetupRequired
            | Self::SetupClosed
            | Self::TokenLimit => ErrorClass::Conflict,
            Self::UserNotFound | Self::SessionNotFound | Self::TokenNotFound => {
                ErrorClass::NotFound
            }
            Self::Busy | Self::Unavailable | Self::ClockNotReliable => {
                ErrorClass::TemporarilyUnavailable
            }
            Self::Failed(_) => ErrorClass::Internal,
        }
    }

    fn safe_message(&self) -> &'static str {
        match self {
            Self::InvalidRequest { .. } => "The request is not valid.",
            Self::SignInFailed { .. } => "The user name or password is not correct.",
            Self::NotAuthenticated => "Sign in to continue.",
            Self::Forbidden => "You do not have permission for this operation.",
            Self::CurrentPasswordIncorrect => "The current password is not correct.",
            Self::PasswordPolicy { .. } => {
                "The password must have 12 to 128 characters and differ from the user name."
            }
            Self::InvalidUserName => {
                "The user name must have 3 to 32 letters, digits, dots, hyphens or underscores, \
                 starting with a letter or a digit."
            }
            Self::UserExists => "A user with this name exists.",
            Self::UserNotFound => "The user does not exist.",
            Self::SessionNotFound => "The session does not exist or has ended.",
            Self::LastAdministrator => {
                "The last enabled administrator cannot be disabled, removed or demoted."
            }
            Self::PasswordChangeRequired => "Choose a new password to continue.",
            Self::SetupRequired => "Create the first administrator before managing users.",
            Self::SetupClosed => "The first administrator already exists.",
            Self::SetupCodeInvalid => {
                "The setup code is not valid. Use the code printed in the log at start-up."
            }
            Self::TokenInvalid => "The token is not valid.",
            Self::TokenNotAccepted => "This route does not accept API tokens.",
            Self::ScopeMissing { .. } => "The token does not have the scope this route needs.",
            Self::TokenLimit => "The limit of live API tokens has been reached.",
            Self::TokenNotFound => "The token does not exist or has ended.",
            Self::ClockNotReliable => {
                "The system clock is behind the stored times. Set the clock and try again."
            }
            Self::Busy => "Too many sign-in attempts are being checked. Try again in a moment.",
            Self::Unavailable => "The credential store is not available.",
            Self::Failed(_) => "Authentication failed because of an internal error.",
        }
    }

    fn fields(&self) -> Vec<FieldError> {
        let message = |code: &str| match code {
            "auth.required" => "The field is required.",
            "auth.too_long" => "The value is too long.",
            "auth.password_too_short" => "The password must have at least 12 characters.",
            "auth.password_too_long" => "The password must have at most 128 characters.",
            "auth.password_same_as_user_name" => "The password must differ from the user name.",
            "auth.invalid_role" => "The role must be viewer, operator or admin.",
            "auth.invalid_name" => {
                "The name must have 1 to 64 characters without control characters."
            }
            "auth.invalid_scope" => "Give at least one scope, all of them known.",
            "auth.invalid_expiry" => "The expiry must be 1 to 365 days.",
            _ => "The value is not valid.",
        };
        let field = |name: &str, code: &'static str| FieldError {
            field: name.to_owned(),
            code,
            message: message(code).to_owned(),
        };
        match self {
            Self::InvalidRequest { fields } => fields
                .iter()
                .map(|(name, code)| field(name, code))
                .collect(),
            Self::PasswordPolicy { field: name, code } => vec![field(name, code)],
            Self::CurrentPasswordIncorrect => vec![FieldError {
                field: "currentPassword".to_owned(),
                code: "auth.current_password_incorrect",
                message: "The current password is not correct.".to_owned(),
            }],
            _ => Vec::new(),
        }
    }
}

impl From<swr_storage::db::DbError> for AuthError {
    fn from(error: swr_storage::db::DbError) -> Self {
        use swr_storage::db::DbError;
        match error {
            DbError::Busy => Self::Busy,
            DbError::Constraint => Self::UserExists,
            DbError::Unavailable | DbError::NotImplemented => Self::Unavailable,
            _ => Self::Failed("credential store"),
        }
    }
}

impl From<AuthError> for swr_core::Error {
    fn from(error: AuthError) -> Self {
        // The answer names the scope of the route (ADR-041 decision 5): the catalog is public.
        let message = match &error {
            AuthError::ScopeMissing { scope } => format!("The token needs the scope {scope}."),
            other => other.safe_message().to_owned(),
        };
        let mut core = swr_core::Error::new("auth", error.code(), error.class(), message);
        for field in error.fields() {
            core = core.with_field(field);
        }
        core.with_source(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every() -> Vec<AuthError> {
        vec![
            AuthError::InvalidRequest {
                fields: vec![("userName", "auth.required")],
            },
            AuthError::SignInFailed { known_user: None },
            AuthError::NotAuthenticated,
            AuthError::Forbidden,
            AuthError::CurrentPasswordIncorrect,
            AuthError::PasswordPolicy {
                field: "newPassword",
                code: "auth.password_too_short",
            },
            AuthError::InvalidUserName,
            AuthError::UserExists,
            AuthError::UserNotFound,
            AuthError::SessionNotFound,
            AuthError::LastAdministrator,
            AuthError::PasswordChangeRequired,
            AuthError::SetupRequired,
            AuthError::SetupClosed,
            AuthError::SetupCodeInvalid,
            AuthError::TokenInvalid,
            AuthError::TokenNotAccepted,
            AuthError::ScopeMissing { scope: "x" },
            AuthError::TokenLimit,
            AuthError::TokenNotFound,
            AuthError::ClockNotReliable,
            AuthError::Busy,
            AuthError::Unavailable,
            AuthError::Failed("x"),
        ]
    }

    #[test]
    fn every_variant_code_is_listed_and_valid() {
        let codes: Vec<&str> = every().iter().map(AuthError::code).collect();
        for code in &codes {
            assert!(ERROR_CODES.contains(code), "{code}");
            assert!(swr_core::is_valid_code("auth", code));
        }
        assert_eq!(ERROR_CODES.len(), codes.len());
        for code in FIELD_CODES {
            assert!(swr_core::is_valid_code("auth", code));
        }
    }

    #[test]
    fn a_failed_sign_in_says_the_same_whoever_the_user_is() {
        let unknown: swr_core::Error = AuthError::SignInFailed { known_user: None }.into();
        let known: swr_core::Error = AuthError::SignInFailed {
            known_user: Some("admin".into()),
        }
        .into();
        assert_eq!(unknown.code(), known.code());
        assert_eq!(unknown.class(), ErrorClass::NotAuthenticated);
        assert_eq!(unknown.message(), known.message());
        assert!(!known.message().contains("admin"));
        assert_eq!(unknown.causes(), known.causes());
    }

    #[test]
    fn field_problems_are_carried_to_the_api_error() {
        let core: swr_core::Error = AuthError::PasswordPolicy {
            field: "newPassword",
            code: "auth.password_same_as_user_name",
        }
        .into();
        assert_eq!(core.fields().len(), 1);
        assert_eq!(core.fields()[0].field, "newPassword");
        assert_eq!(core.fields()[0].code, "auth.password_same_as_user_name");
    }
}
