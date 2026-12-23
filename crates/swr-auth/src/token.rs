// SPDX-License-Identifier: GPL-3.0-or-later

//! Session tokens (`docs/security/authentication.md#sessions`): 256 bits from the operating
//! system random source, sent to the browser once in the session cookie as 64 lowercase
//! hexadecimal digits. The server keeps only the SHA-256 of the token.

use std::fmt::Write as _;

use sha2::{Digest, Sha256};

use crate::error::AuthError;

/// Length of a token, in bytes of randomness.
pub const TOKEN_BYTES: usize = 32;
/// Length of the text form of a token (hexadecimal).
pub const TOKEN_TEXT_LEN: usize = 2 * TOKEN_BYTES;

/// A session token. Its debug output is redacted; it has no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct SessionToken(String);

pub(crate) fn hex(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(2 * bytes.len());
    for byte in bytes {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

impl SessionToken {
    /// A new token from the operating system random source.
    ///
    /// # Errors
    ///
    /// [`AuthError::Failed`] when the random source fails.
    pub fn generate() -> Result<Self, AuthError> {
        let mut bytes = [0u8; TOKEN_BYTES];
        getrandom::fill(&mut bytes).map_err(|_| AuthError::Failed("random source"))?;
        let token = Self(hex(&bytes));
        bytes.fill(0);
        Ok(token)
    }

    /// The token of a cookie value: exactly 64 lowercase hexadecimal digits, else `None`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        (text.len() == TOKEN_TEXT_LEN
            && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| Self(text.to_owned()))
    }

    /// The text that goes into the cookie.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The SHA-256 of the token, in lowercase hexadecimal: what the store keeps.
    #[must_use]
    pub fn hash(&self) -> String {
        hex(&Sha256::digest(self.0.as_bytes()))
    }
}

impl std::fmt::Debug for SessionToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(swr_core::REDACTED)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_random_hexadecimal_and_parse_back() {
        let a = SessionToken::generate().unwrap();
        let b = SessionToken::generate().unwrap();
        assert_ne!(a, b);
        assert_eq!(a.expose().len(), TOKEN_TEXT_LEN);
        assert_eq!(SessionToken::parse(a.expose()), Some(a.clone()));
        for bad in ["", "abc", &"A".repeat(64), &"g".repeat(64), &"0".repeat(65)] {
            assert!(SessionToken::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn the_store_keeps_a_hash_that_is_not_the_token() {
        let token = SessionToken::parse(&"0".repeat(64)).unwrap();
        let hash = token.hash();
        assert_eq!(hash.len(), 64);
        assert_ne!(hash, token.expose());
        assert_eq!(
            hash,
            "60e05bd1b195af2f94112fa7197a5c88289058840ce7c6df9693756bc6250f55"
        );
        assert!(!format!("{token:?}").contains("000"));
    }
}
