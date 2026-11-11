// SPDX-License-Identifier: GPL-3.0-or-later

//! Wrapper for sensitive values.

use std::fmt;

/// Fixed marker printed instead of a sensitive value.
pub const REDACTED: &str = "[redacted]";

/// A sensitive value (password, token, key). `Display` and `Debug` print only [`REDACTED`], so the
/// value cannot reach a message, a detail, a log record or a debug representation by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Sensitive<T>(T);

impl<T> Sensitive<T> {
    /// Wraps a value.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(value)
    }

    /// Explicit access to the value, for the code that really needs it.
    #[must_use]
    pub fn expose(&self) -> &T {
        &self.0
    }
}

impl<T> fmt::Debug for Sensitive<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

impl<T> fmt::Display for Sensitive<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(REDACTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, ErrorClass};

    #[derive(Debug)]
    struct LoginFailed {
        password: Sensitive<String>,
    }

    impl fmt::Display for LoginFailed {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            write!(f, "login failed with {}", self.password)
        }
    }

    impl std::error::Error for LoginFailed {}

    #[test]
    fn display_and_debug_hide_the_value() {
        let secret = Sensitive::new("hunter2".to_owned());
        assert_eq!(secret.to_string(), REDACTED);
        assert_eq!(format!("{secret:?}"), REDACTED);
        assert_eq!(secret.expose(), "hunter2");
    }

    #[test]
    fn value_never_reaches_an_error_representation() {
        let cause = LoginFailed {
            password: Sensitive::new("hunter2".to_owned()),
        };
        let error = Error::new(
            "auth",
            "auth.login_failed",
            ErrorClass::NotAuthenticated,
            "Login failed.",
        )
        .with_detail(format!("{cause:?}"))
        .with_source(cause);
        for text in [error.to_string(), format!("{error:?}"), error.log_detail()] {
            assert!(!text.contains("hunter2"), "{text}");
        }
        assert!(error.log_detail().contains(REDACTED));
    }
}
