// SPDX-License-Identifier: GPL-3.0-or-later

//! `satellites` section: the satellite selected for each pipeline and the operator's corrections
//! of the frequencies of the built-in satellite profiles (`docs/modules/swr-satellite.md`).
//!
//! The section stores only identifiers and numbers. Whether a profile or a transmission exists is
//! decided by `swr-satellite`, which owns the profiles; this crate only checks the shape.

use std::collections::BTreeMap;

use serde::Serialize;

/// Most entries accepted in each map of the section.
pub const MAX_SATELLITE_ENTRIES: usize = 64;
/// Longest identifier (pipeline, profile or transmission), in bytes.
pub const MAX_IDENTIFIER_BYTES: usize = 64;
/// Lowest frequency accepted for an override, in hertz.
pub const MIN_FREQUENCY_HZ: u64 = 1_000_000;
/// Highest frequency accepted for an override, in hertz.
pub const MAX_FREQUENCY_HZ: u64 = 40_000_000_000;

/// Whether `text` is a valid identifier: 1 to [`MAX_IDENTIFIER_BYTES`] bytes of lowercase ASCII
/// letters, digits and hyphens, starting with a letter or a digit.
#[must_use]
pub fn is_identifier(text: &str) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= MAX_IDENTIFIER_BYTES
        && bytes[0] != b'-'
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
}

/// The key of a frequency override: `<profile id>/<transmission id>`.
#[must_use]
pub fn override_key(profile_id: &str, transmission_id: &str) -> String {
    format!("{profile_id}/{transmission_id}")
}

/// Splits an override key into the profile and the transmission identifiers; `None` when the key
/// is not two valid identifiers separated by one `/`.
#[must_use]
pub fn split_override_key(key: &str) -> Option<(&str, &str)> {
    let (profile, transmission) = key.split_once('/')?;
    (is_identifier(profile) && is_identifier(transmission)).then_some((profile, transmission))
}

/// `satellites` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Satellites {
    /// Active satellite profile per pipeline: `{ "<pipeline id>": "<profile id>" }`. Empty by
    /// default: nothing is selected until the operator selects.
    pub selection: BTreeMap<String, String>,
    /// Corrected transmission frequencies, in hertz:
    /// `{ "<profile id>/<transmission id>": <hertz> }`. Empty by default (the profile values
    /// apply).
    pub frequency_overrides: BTreeMap<String, u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_lowercase_words_with_hyphens() {
        assert!(is_identifier("goes-19"));
        assert!(is_identifier("0"));
        assert!(!is_identifier(""));
        assert!(!is_identifier("-a"));
        assert!(!is_identifier("A"));
        assert!(!is_identifier("a/b"));
        assert!(!is_identifier("a b"));
        assert!(!is_identifier(&"a".repeat(MAX_IDENTIFIER_BYTES + 1)));
        assert!(is_identifier(&"a".repeat(MAX_IDENTIFIER_BYTES)));
    }

    #[test]
    fn override_keys_round_trip() {
        let key = override_key("sat-1", "hrit");
        assert_eq!(key, "sat-1/hrit");
        assert_eq!(split_override_key(&key), Some(("sat-1", "hrit")));
        assert_eq!(split_override_key("sat-1"), None);
        assert_eq!(split_override_key("sat-1/a/b"), None);
        assert_eq!(split_override_key("/a"), None);
    }

    #[test]
    fn the_section_is_written_with_camel_case_keys() {
        assert_eq!(
            serde_json::to_value(Satellites::default()).unwrap(),
            serde_json::json!({ "selection": {}, "frequencyOverrides": {} })
        );
    }
}
