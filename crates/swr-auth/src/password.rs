// SPDX-License-Identifier: GPL-3.0-or-later

//! Passwords (`docs/security/authentication.md#passwords`): the policy, and Argon2id hashing in the
//! PHC string format through the `RustCrypto` `argon2` crate (no cryptography of this project).
//!
//! - Policy: 12 to 128 characters (Unicode scalar values), any character, no composition rule, not
//!   equal to the user name (compared without case). Nothing is ever truncated: a longer value is
//!   refused before any hashing.
//! - Each hash has its own random 16-byte salt from the operating system, and carries its
//!   algorithm, version and parameters; [`needs_rehash`] tells when stored parameters differ from
//!   the current ones, so the sign-in can hash the password again with them.
//! - [`Password`] keeps the text out of every debug output and overwrites its bytes when dropped
//!   (best effort: copies made by the allocator or the request parser are not reached).

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

use crate::error::AuthError;

/// Shortest password, in characters.
pub const MIN_PASSWORD_CHARS: usize = 12;
/// Longest password, in characters.
pub const MAX_PASSWORD_CHARS: usize = 128;
/// Longest password, in bytes (128 characters of at most 4 bytes).
pub const MAX_PASSWORD_BYTES: usize = 4 * MAX_PASSWORD_CHARS;

/// A password in memory. Its debug output is redacted; it has no `Display`; its bytes are
/// overwritten when it is dropped.
pub struct Password(Vec<u8>);

impl Password {
    /// Wraps a password.
    #[must_use]
    pub fn new(text: String) -> Self {
        Self(text.into_bytes())
    }

    /// The text, for the code that hashes or checks it.
    #[must_use]
    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }

    /// Length in characters.
    #[must_use]
    pub fn chars(&self) -> usize {
        self.expose().chars().count()
    }

    /// Whether it is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(swr_core::REDACTED)
    }
}

impl Drop for Password {
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

/// The Argon2id parameters of new hashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HashParams {
    /// Memory, KiB.
    pub memory_kib: u32,
    /// Iterations.
    pub iterations: u32,
    /// Lanes.
    pub parallelism: u32,
}

impl HashParams {
    /// The parameters of `authentication.md`: 19 MiB, 2 iterations, 1 lane (the OWASP minimum
    /// for Argon2id).
    pub const DEFAULT: Self = Self {
        memory_kib: 19 * 1024,
        iterations: 2,
        parallelism: 1,
    };

    fn argon2(self) -> Result<Argon2<'static>, AuthError> {
        let params = Params::new(self.memory_kib, self.iterations, self.parallelism, None)
            .map_err(|_| AuthError::Failed("hash parameters"))?;
        Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
    }
}

impl Default for HashParams {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Hashes a password with a new random salt; returns the PHC string.
///
/// # Errors
///
/// [`AuthError::Failed`] when the random source or the library fails.
pub fn hash_password(password: &Password, params: HashParams) -> Result<String, AuthError> {
    let hash = params
        .argon2()?
        .hash_password(password.expose().as_bytes())
        .map_err(|_| AuthError::Failed("password hashing"))?;
    Ok(hash.to_string())
}

/// Whether `password` matches the PHC string `stored`, with the parameters stored in it. A
/// stored text that is not a valid Argon2 hash never matches.
#[must_use]
pub fn verify_password(password: &Password, stored: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.expose().as_bytes(), &parsed)
        .is_ok()
}

/// Whether a stored hash was made with another algorithm, version or parameters than `params`
/// (or cannot be read): the next successful sign-in hashes the password again.
#[must_use]
pub fn needs_rehash(stored: &str, params: HashParams) -> bool {
    let Ok(parsed) = PasswordHash::new(stored) else {
        return true;
    };
    let Ok(found) = Params::try_from(&parsed) else {
        return true;
    };
    parsed.algorithm.as_str() != "argon2id"
        || parsed.version != Some(0x13)
        || found.m_cost() != params.memory_kib
        || found.t_cost() != params.iterations
        || found.p_cost() != params.parallelism
}

/// The parameters stored in a hash: memory (KiB), iterations, lanes.
#[must_use]
pub fn stored_params(stored: &str) -> Option<HashParams> {
    let parsed = PasswordHash::new(stored).ok()?;
    let found = Params::try_from(&parsed).ok()?;
    Some(HashParams {
        memory_kib: found.m_cost(),
        iterations: found.t_cost(),
        parallelism: found.p_cost(),
    })
}

/// Checks a new password against the policy. `field` is the API field the problem is reported
/// on.
///
/// # Errors
///
/// [`AuthError::PasswordPolicy`] with the rule that failed.
pub fn check_policy(
    password: &Password,
    user_name: &str,
    field: &'static str,
) -> Result<(), AuthError> {
    let count = password.chars();
    let code = if count < MIN_PASSWORD_CHARS {
        Some("auth.password_too_short")
    } else if count > MAX_PASSWORD_CHARS || password.expose().len() > MAX_PASSWORD_BYTES {
        Some("auth.password_too_long")
    } else if password.expose().to_lowercase() == user_name.to_lowercase() {
        Some("auth.password_same_as_user_name")
    } else {
        None
    };
    code.map_or(Ok(()), |code| {
        Err(AuthError::PasswordPolicy { field, code })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Small parameters, so the tests stay fast; the rules are the same.
    const FAST: HashParams = HashParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };

    fn pw(text: &str) -> Password {
        Password::new(text.to_owned())
    }

    #[test]
    fn verify_succeeds_for_the_password_and_fails_otherwise() {
        let hash = hash_password(&pw("correct horse battery"), FAST).unwrap();
        assert!(hash.starts_with("$argon2id$v=19$m=64,t=1,p=1$"), "{hash}");
        assert!(verify_password(&pw("correct horse battery"), &hash));
        assert!(!verify_password(&pw("correct horse batterY"), &hash));
        assert!(!verify_password(&pw(""), &hash));
        assert!(!verify_password(&pw("correct horse battery"), "not a hash"));
    }

    #[test]
    fn every_hash_has_its_own_salt_and_stores_its_parameters() {
        let a = hash_password(&pw("same password here"), FAST).unwrap();
        let b = hash_password(&pw("same password here"), FAST).unwrap();
        assert_ne!(a, b);
        let salt = |h: &str| PasswordHash::new(h).unwrap().salt.unwrap().to_string();
        assert_ne!(salt(&a), salt(&b));
        assert_eq!(stored_params(&a), Some(FAST));
        let default = hash_password(&pw("same password here"), HashParams::DEFAULT).unwrap();
        assert!(
            default.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{default}"
        );
        assert_eq!(stored_params(&default), Some(HashParams::DEFAULT));
    }

    #[test]
    fn raised_parameters_ask_for_a_new_hash() {
        let hash = hash_password(&pw("same password here"), FAST).unwrap();
        assert!(!needs_rehash(&hash, FAST));
        let raised = HashParams {
            memory_kib: 128,
            ..FAST
        };
        assert!(needs_rehash(&hash, raised));
        assert!(needs_rehash(
            &hash,
            HashParams {
                iterations: 2,
                ..FAST
            }
        ));
        assert!(needs_rehash("garbage", FAST));
    }

    #[test]
    fn the_policy_counts_characters_and_never_truncates() {
        let ok = |t: &str| check_policy(&pw(t), "admin", "password");
        assert!(ok("twelve chars").is_ok());
        assert!(ok(&"é".repeat(12)).is_ok(), "characters, not bytes");
        assert!(ok(&"x".repeat(128)).is_ok());
        let code = |t: &str| match ok(t) {
            Err(AuthError::PasswordPolicy { code, .. }) => code,
            other => panic!("{other:?}"),
        };
        assert_eq!(code("short"), "auth.password_too_short");
        assert_eq!(code(&"x".repeat(129)), "auth.password_too_long");
        assert_eq!(code(&"😀".repeat(129)), "auth.password_too_long");
        assert_eq!(
            check_policy(&pw("Administrator1"), "administrator1", "newPassword"),
            Err(AuthError::PasswordPolicy {
                field: "newPassword",
                code: "auth.password_same_as_user_name"
            })
        );
    }

    #[test]
    fn a_password_never_shows_in_debug_output() {
        let secret = pw("hunter2 hunter2");
        let text = format!("{secret:?} {:?}", Some(&secret));
        assert!(!text.contains("hunter2"));
        assert!(text.contains(swr_core::REDACTED));
    }
}
