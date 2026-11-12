// SPDX-License-Identifier: GPL-3.0-or-later

//! Identifiers of the pipeline model: of a pipeline, of a stage in it, of a stage kind and of a
//! port.

use std::fmt;
use std::sync::Arc;

/// Longest identifier, in bytes.
pub const MAX_IDENTIFIER_LEN: usize = 64;

/// A checked identifier: 1 to 64 bytes of lowercase ASCII letters, digits, `-`, `_` and `.`,
/// starting with a letter or a digit. Safe in a URL path segment, a log field and a file name.
/// Cloning is cheap.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier(Arc<str>);

impl Identifier {
    /// Checks `text`; `None` when it is not a valid identifier.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let bytes = text.as_bytes();
        let first = *bytes.first()?;
        let valid = bytes.len() <= MAX_IDENTIFIER_LEN
            && (first.is_ascii_lowercase() || first.is_ascii_digit())
            && bytes.iter().all(|&b| {
                b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_' | b'.')
            });
        valid.then(|| Self(Arc::from(text)))
    }

    /// The identifier text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", &*self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_and_invalid_identifiers() {
        for good in ["some-plugin", "a", "0", "plugin.stage_1", "x-y.z"] {
            assert_eq!(
                Identifier::parse(good).map(|i| i.to_string()),
                Some(good.to_owned())
            );
        }
        let long = "a".repeat(MAX_IDENTIFIER_LEN + 1);
        for bad in ["", "-a", ".a", "_a", "A", "a b", "a/b", "é", long.as_str()] {
            assert!(Identifier::parse(bad).is_none(), "{bad:?}");
        }
        assert!(Identifier::parse(&"a".repeat(MAX_IDENTIFIER_LEN)).is_some());
    }
}
