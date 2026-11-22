// SPDX-License-Identifier: GPL-3.0-or-later

//! `antenna.orbitalData` (task 110): where the orbital elements (TLE or OMM) of the satellites
//! come from and when they are fetched. **Fetching from the network is off by default**
//! (local-first policy): while `enabled` is false the station makes no outbound request and the
//! only way to load elements is a file the operator uploads. The sources are configured URLs;
//! when `sources` is absent the documented default (`CelesTrak`, one request per satellite) is
//! offered, and an explicit empty list means no source.

use serde::Serialize;
use serde_json::Value;

/// Formats of orbital elements a source or an upload can carry.
pub const ORBITAL_FORMATS: [&str; 2] = ["tle", "omm-json"];
/// Most sources.
pub const MAX_ORBITAL_SOURCES: usize = 8;
/// Longest source name, in characters.
pub const MAX_ORBITAL_NAME_CHARS: usize = 64;
/// Longest source URL, in bytes.
pub const MAX_ORBITAL_URL_BYTES: usize = 512;
/// The text of a URL that is replaced by the NORAD catalog number of each satellite.
pub const ORBITAL_NORAD_PLACEHOLDER: &str = "{noradId}";
/// Fewest hours between two scheduled refreshes.
pub const MIN_REFRESH_HOURS: u64 = 1;
/// Most hours between two scheduled refreshes.
pub const MAX_REFRESH_HOURS: u64 = 168;
/// Default hours between two scheduled refreshes.
pub const DEFAULT_REFRESH_HOURS: u64 = 24;
/// Fewest days after which elements are flagged as old.
pub const MIN_WARN_AFTER_DAYS: u64 = 1;
/// Most days after which elements are flagged as old.
pub const MAX_WARN_AFTER_DAYS: u64 = 365;
/// Default days after which elements are flagged as old.
pub const DEFAULT_WARN_AFTER_DAYS: u64 = 7;

/// Identifier of the documented default source.
pub const DEFAULT_SOURCE_ID: &str = "celestrak";
/// Name of the documented default source.
pub const DEFAULT_SOURCE_NAME: &str = "CelesTrak";
/// URL of the documented default source: the general perturbations (GP) data of one catalog number
/// in OMM JSON ([CelesTrak](https://celestrak.org/NORAD/documentation/gp-data-formats.php)).
pub const DEFAULT_SOURCE_URL: &str =
    "https://celestrak.org/NORAD/elements/gp.php?CATNR={noradId}&FORMAT=json";

/// A configured source of orbital elements.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrbitalSource {
    /// Identifier: lowercase letters, digits and hyphens.
    pub id: String,
    /// Display name.
    pub name: String,
    /// `http` or `https` URL, no credentials. With [`ORBITAL_NORAD_PLACEHOLDER`] one request is
    /// made per satellite; without it one request returns the elements of many satellites, of
    /// which the registered ones are kept.
    pub url: String,
    /// One of [`ORBITAL_FORMATS`].
    pub format: String,
}

impl OrbitalSource {
    /// The documented default source.
    #[must_use]
    pub fn default_source() -> Self {
        Self {
            id: DEFAULT_SOURCE_ID.to_owned(),
            name: DEFAULT_SOURCE_NAME.to_owned(),
            url: DEFAULT_SOURCE_URL.to_owned(),
            format: "omm-json".to_owned(),
        }
    }
}

/// `antenna.orbitalData`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OrbitalData {
    /// Whether the station may fetch elements from the network (default: no).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The sources; absent means the documented default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sources: Option<Vec<OrbitalSource>>,
    /// Hours between two scheduled refreshes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_hours: Option<u64>,
    /// Days after which elements are flagged as old.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warn_after_days: Option<u64>,
}

impl OrbitalData {
    /// Whether the network fetch is allowed.
    #[must_use]
    pub fn fetch_enabled(&self) -> bool {
        self.enabled.unwrap_or(false)
    }

    /// The sources in force: the configured ones, or the documented default when none is set.
    #[must_use]
    pub fn effective_sources(&self) -> Vec<OrbitalSource> {
        self.sources
            .clone()
            .unwrap_or_else(|| vec![OrbitalSource::default_source()])
    }

    /// Hours between two scheduled refreshes.
    #[must_use]
    pub fn refresh_interval_hours(&self) -> u64 {
        self.refresh_hours.unwrap_or(DEFAULT_REFRESH_HOURS)
    }

    /// Days after which elements are flagged as old.
    #[must_use]
    pub fn warn_days(&self) -> u64 {
        self.warn_after_days.unwrap_or(DEFAULT_WARN_AFTER_DAYS)
    }
}

/// Why a source URL is refused, or `None` when it is acceptable: `http` or `https` only, a host,
/// no credentials, no whitespace or control characters, no braces other than the placeholder, at
/// most [`MAX_ORBITAL_URL_BYTES`] bytes. Whether the host answers is decided when it is fetched.
#[must_use]
pub fn source_url_problem(url: &str) -> Option<&'static str> {
    if url.len() > MAX_ORBITAL_URL_BYTES {
        return Some("too_long");
    }
    if !url.is_ascii() || url.chars().any(|c| c.is_control() || c == ' ') {
        return Some("characters");
    }
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    let Some(rest) = rest else {
        return Some("scheme");
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.starts_with(':') {
        return Some("host");
    }
    if authority.contains('@') {
        return Some("credentials");
    }
    if url
        .replace(ORBITAL_NORAD_PLACEHOLDER, "")
        .contains(['{', '}'])
    {
        return Some("placeholder");
    }
    if authority.contains(['{', '}']) {
        return Some("placeholder");
    }
    None
}

/// The `orbitalData` object of a document that passed the field rules; `None` when a value cannot
/// be read (the caller treats it as an error).
pub(crate) fn orbital_data_from_value(value: &Value) -> Option<OrbitalData> {
    let object = value.as_object()?;
    let enabled = match object.get("enabled") {
        None => None,
        Some(v) => Some(v.as_bool()?),
    };
    let whole = |key: &str| -> Option<Option<u64>> {
        match object.get(key) {
            None => Some(None),
            Some(v) => Some(Some(v.as_u64()?)),
        }
    };
    let sources = match object.get("sources") {
        None => None,
        Some(list) => Some(
            list.as_array()?
                .iter()
                .map(|item| {
                    let item = item.as_object()?;
                    Some(OrbitalSource {
                        id: item.get("id")?.as_str()?.to_owned(),
                        name: item.get("name")?.as_str()?.to_owned(),
                        url: item.get("url")?.as_str()?.to_owned(),
                        format: item.get("format")?.as_str()?.to_owned(),
                    })
                })
                .collect::<Option<Vec<_>>>()?,
        ),
    };
    Some(OrbitalData {
        enabled,
        sources,
        refresh_hours: whole("refreshHours")?,
        warn_after_days: whole("warnAfterDays")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_read_and_written_with_its_keys() {
        let value = serde_json::json!({
            "enabled": true,
            "sources": [
                { "id": "mirror", "name": "Mirror", "url": "http://192.168.0.2/tle?c={noradId}", "format": "tle" }
            ],
            "refreshHours": 12,
            "warnAfterDays": 3
        });
        let data = orbital_data_from_value(&value).unwrap();
        assert_eq!(serde_json::to_value(&data).unwrap(), value);
        assert!(data.fetch_enabled());
        assert_eq!(data.effective_sources().len(), 1);
        assert_eq!(data.refresh_interval_hours(), 12);
        assert_eq!(data.warn_days(), 3);
    }

    #[test]
    fn the_default_is_off_with_the_documented_source_offered() {
        let data = orbital_data_from_value(&serde_json::json!({})).unwrap();
        assert_eq!(data, OrbitalData::default());
        assert_eq!(serde_json::to_value(&data).unwrap(), serde_json::json!({}));
        assert!(!data.fetch_enabled());
        assert_eq!(
            data.effective_sources(),
            vec![OrbitalSource::default_source()]
        );
        assert_eq!(data.refresh_interval_hours(), DEFAULT_REFRESH_HOURS);
        assert_eq!(data.warn_days(), DEFAULT_WARN_AFTER_DAYS);
        let none = orbital_data_from_value(&serde_json::json!({ "sources": [] })).unwrap();
        assert_eq!(none.effective_sources().len(), 0);
    }

    #[test]
    fn a_wrong_type_is_unreadable() {
        assert!(orbital_data_from_value(&serde_json::json!({ "enabled": "yes" })).is_none());
        assert!(orbital_data_from_value(&serde_json::json!({ "sources": [{}] })).is_none());
        assert!(orbital_data_from_value(&serde_json::json!({ "refreshHours": -1 })).is_none());
    }

    #[test]
    fn the_default_url_is_acceptable_and_others_are_refused_with_a_reason() {
        assert_eq!(source_url_problem(DEFAULT_SOURCE_URL), None);
        assert_eq!(source_url_problem("http://localhost:8080/a.tle"), None);
        assert_eq!(source_url_problem("ftp://host/a"), Some("scheme"));
        assert_eq!(source_url_problem("https://"), Some("host"));
        assert_eq!(
            source_url_problem("https://user:pw@host/a"),
            Some("credentials")
        );
        assert_eq!(source_url_problem("https://host/a b"), Some("characters"));
        assert_eq!(
            source_url_problem("https://host/{other}"),
            Some("placeholder")
        );
        assert_eq!(
            source_url_problem("https://{noradId}.example/a"),
            Some("placeholder")
        );
        let long = format!("https://host/{}", "a".repeat(MAX_ORBITAL_URL_BYTES));
        assert_eq!(source_url_problem(&long), Some("too_long"));
    }
}
