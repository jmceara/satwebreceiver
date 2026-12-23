// SPDX-License-Identifier: GPL-3.0-or-later

//! First access (task 173, `docs/security/authentication.md#first-access`): while no administrator
//! exists, the first one is created from the machine itself (loopback) or with a one-time setup
//! code that the server prints in the log at start-up.
//!
//! The code has 125 random bits written as five groups of five characters of the base32 alphabet
//! (`ABCDE-FGHIJ-...`). The service keeps only its SHA-256 and the time it expires, in memory:
//! the text exists once, in the value [`SetupCode`] handed to the caller that logs it, and is
//! never stored or logged again. The code expires after [`SETUP_CODE_VALIDITY`], is used up by the
//! administrator it creates, and is withdrawn after [`MAX_CODE_FAILURES`] wrong guesses; a
//! withdrawn or expired code is replaced by a new one (the caller logs the new text), so a station
//! is never left without a way in.

use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};
use swr_core::Sensitive;

use crate::error::AuthError;

/// How long a setup code can be used.
pub const SETUP_CODE_VALIDITY: Duration = Duration::from_hours(1);
/// Wrong codes after which the code is withdrawn.
pub const MAX_CODE_FAILURES: u32 = 5;
/// Characters of a setup code, without separators.
pub const SETUP_CODE_CHARS: usize = 25;
/// Longest input accepted as a setup code, before any normalization.
pub const MAX_CODE_INPUT_CHARS: usize = 64;

const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// A new setup code, for the log. Its debug output is redacted; there is no `Display`.
#[derive(Clone)]
pub struct SetupCode {
    text: Sensitive<String>,
    valid_for: Duration,
}

impl SetupCode {
    /// The text to print: five groups of five characters, joined by `-`.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.text.expose()
    }

    /// How long the code can be used.
    #[must_use]
    pub fn valid_for(&self) -> Duration {
        self.valid_for
    }
}

impl std::fmt::Debug for SetupCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(swr_core::REDACTED)
    }
}

/// The comparison form of an entered code: no separators or spaces, upper case.
fn normalize(input: &str) -> String {
    input
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

fn digest(normalized: &str) -> [u8; 32] {
    Sha256::digest(normalized.as_bytes()).into()
}

fn same(a: &[u8; 32], b: &[u8; 32]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

struct Issued {
    hash: [u8; 32],
    expires: Instant,
    failures: u32,
}

/// The state of the setup code of one service.
#[derive(Default)]
pub(crate) struct SetupGate {
    issued: Option<Issued>,
}

impl SetupGate {
    /// Whether there is no usable code at `now`.
    pub(crate) fn needs_code(&self, now: Instant) -> bool {
        self.issued
            .as_ref()
            .is_none_or(|issued| now >= issued.expires)
    }

    /// Replaces the code with a new one valid from `now`.
    pub(crate) fn issue(&mut self, now: Instant) -> Result<SetupCode, AuthError> {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).map_err(|_| AuthError::Failed("random source"))?;
        let number = u128::from_be_bytes(bytes);
        bytes.fill(0);
        let mut plain = String::with_capacity(SETUP_CODE_CHARS + 4);
        for index in 0..SETUP_CODE_CHARS {
            if index > 0 && index % 5 == 0 {
                plain.push('-');
            }
            let shift = 128 - 5 * (index + 1);
            let value = usize::try_from((number >> shift) & 31).unwrap_or(0);
            plain.push(char::from(ALPHABET[value]));
        }
        self.issued = Some(Issued {
            hash: digest(&normalize(&plain)),
            expires: now + SETUP_CODE_VALIDITY,
            failures: 0,
        });
        Ok(SetupCode {
            text: Sensitive::new(plain),
            valid_for: SETUP_CODE_VALIDITY,
        })
    }

    /// Checks an entered code. A wrong one counts; the fifth withdraws the code. An expired code
    /// is dropped.
    pub(crate) fn check(&mut self, input: &str, now: Instant) -> Result<(), AuthError> {
        let Some(issued) = self.issued.as_mut() else {
            return Err(AuthError::SetupCodeInvalid);
        };
        if now >= issued.expires {
            self.issued = None;
            return Err(AuthError::SetupCodeInvalid);
        }
        let candidate =
            (input.chars().count() <= MAX_CODE_INPUT_CHARS).then(|| digest(&normalize(input)));
        if candidate.is_some_and(|candidate| same(&candidate, &issued.hash)) {
            return Ok(());
        }
        issued.failures += 1;
        if issued.failures >= MAX_CODE_FAILURES {
            self.issued = None;
        }
        Err(AuthError::SetupCodeInvalid)
    }

    /// Uses the code up.
    pub(crate) fn clear(&mut self) {
        self.issued = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_has_five_groups_of_five_base32_characters() {
        let mut gate = SetupGate::default();
        let code = gate.issue(Instant::now()).unwrap();
        let groups: Vec<&str> = code.expose().split('-').collect();
        assert_eq!(groups.len(), 5);
        for group in groups {
            assert_eq!(group.len(), 5);
            assert!(group.bytes().all(|b| ALPHABET.contains(&b)));
        }
        assert_eq!(code.valid_for(), SETUP_CODE_VALIDITY);
        assert!(!format!("{code:?}").contains(code.expose()));
    }

    #[test]
    fn codes_are_random() {
        let mut gate = SetupGate::default();
        let a = gate.issue(Instant::now()).unwrap();
        let b = gate.issue(Instant::now()).unwrap();
        assert_ne!(a.expose(), b.expose());
    }

    #[test]
    fn the_code_is_accepted_in_any_case_and_spacing() {
        let now = Instant::now();
        let mut gate = SetupGate::default();
        let code = gate.issue(now).unwrap();
        let typed = code.expose().to_ascii_lowercase().replace('-', " ");
        assert_eq!(gate.check(&typed, now), Ok(()));
        assert_eq!(
            gate.check(code.expose(), now),
            Ok(()),
            "checking does not use it up"
        );
        gate.clear();
        assert_eq!(
            gate.check(code.expose(), now),
            Err(AuthError::SetupCodeInvalid)
        );
    }

    #[test]
    fn the_code_expires() {
        let now = Instant::now();
        let mut gate = SetupGate::default();
        let code = gate.issue(now).unwrap();
        let almost = (now + SETUP_CODE_VALIDITY)
            .checked_sub(Duration::from_secs(1))
            .unwrap();
        assert!(!gate.needs_code(almost));
        assert_eq!(gate.check(code.expose(), almost), Ok(()));
        let late = now + SETUP_CODE_VALIDITY;
        assert!(gate.needs_code(late));
        assert_eq!(
            gate.check(code.expose(), late),
            Err(AuthError::SetupCodeInvalid)
        );
        assert!(gate.needs_code(now), "an expired code is dropped");
    }

    #[test]
    fn the_fifth_wrong_guess_withdraws_the_code() {
        let now = Instant::now();
        let mut gate = SetupGate::default();
        let code = gate.issue(now).unwrap();
        for _ in 0..MAX_CODE_FAILURES {
            assert_eq!(
                gate.check("AAAAA-AAAAA", now),
                Err(AuthError::SetupCodeInvalid)
            );
        }
        assert!(gate.needs_code(now));
        assert_eq!(
            gate.check(code.expose(), now),
            Err(AuthError::SetupCodeInvalid)
        );
    }

    #[test]
    fn an_over_long_input_counts_as_a_wrong_guess() {
        let now = Instant::now();
        let mut gate = SetupGate::default();
        gate.issue(now).unwrap();
        let long = "A".repeat(MAX_CODE_INPUT_CHARS + 1);
        assert_eq!(gate.check(&long, now), Err(AuthError::SetupCodeInvalid));
    }
}
