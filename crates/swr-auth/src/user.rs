// SPDX-License-Identifier: GPL-3.0-or-later

//! The user model (`docs/security/authentication.md#users-and-roles`): a local account with one
//! role. User names are 3 to 32 ASCII letters, digits, `.`, `-` or `_`, starting with a letter or
//! a digit; they are kept as entered and compared without case (two names that differ only in
//! case are the same user).

use std::time::SystemTime;

use crate::error::AuthError;

/// Shortest user name, in characters.
pub const MIN_USER_NAME_CHARS: usize = 3;
/// Longest user name, in characters.
pub const MAX_USER_NAME_CHARS: usize = 32;
/// Longest user name accepted by the sign-in request before any lookup, in characters. Longer
/// than the rule, so an existing user is never refused by the format alone; it bounds the input.
pub const MAX_SIGN_IN_NAME_CHARS: usize = 64;

/// The role of a user. `Admin` decides the authentication-active predicate; the permissions of
/// each role are [`Role::permissions`] (task 117).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// Reads dashboards, images, history and status.
    Viewer,
    /// Also controls reception.
    Operator,
    /// Everything, including users and security.
    Admin,
}

impl Role {
    /// Every role.
    pub const ALL: [Self; 3] = [Self::Viewer, Self::Operator, Self::Admin];

    /// The stored and API name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Viewer => "viewer",
            Self::Operator => "operator",
            Self::Admin => "admin",
        }
    }

    /// The role of a name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|role| role.name() == name)
    }
}

/// A user, without its password hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Identifier in the credential store.
    pub id: i64,
    /// The name as entered.
    pub name: String,
    /// The role.
    pub role: Role,
    /// Whether the user may sign in.
    pub enabled: bool,
    /// Creation time.
    pub created_at: SystemTime,
    /// Last successful sign-in.
    pub last_sign_in_at: Option<SystemTime>,
    /// Whether the user must choose a new password before anything else: an administrator set
    /// or reset it.
    pub must_change_password: bool,
}

/// Checks the form of a new user name.
///
/// # Errors
///
/// [`AuthError::InvalidUserName`].
pub fn validate_user_name(name: &str) -> Result<(), AuthError> {
    let count = name.chars().count();
    let form = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric());
    if (MIN_USER_NAME_CHARS..=MAX_USER_NAME_CHARS).contains(&count) && form {
        Ok(())
    } else {
        Err(AuthError::InvalidUserName)
    }
}

/// The comparison form of a user name: ASCII lowercase.
#[must_use]
pub fn name_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_follow_the_rule() {
        for ok in ["admin", "Op_1", "a.b-c", "abc", &"x".repeat(32)] {
            assert!(validate_user_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "ab",
            &"x".repeat(33),
            "_admin",
            ".admin",
            "ad min",
            "admín",
            "admin\n",
            "a/b",
        ] {
            assert_eq!(
                validate_user_name(bad),
                Err(AuthError::InvalidUserName),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn names_compare_without_case() {
        assert_eq!(name_key("Admin"), name_key("ADMIN"));
        assert_eq!(name_key("Admin"), "admin");
    }

    #[test]
    fn roles_round_trip_by_name() {
        for role in Role::ALL {
            assert_eq!(Role::from_name(role.name()), Some(role));
        }
        assert_eq!(Role::from_name("root"), None);
    }
}
