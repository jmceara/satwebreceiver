// SPDX-License-Identifier: GPL-3.0-or-later

//! The fetch contract of the orbital sources. This crate never opens a connection: the composition
//! root gives the API a [`Fetcher`] (the HTTP client lives there) and nothing at all when the
//! network fetch is not allowed. The URL of every request is built here from the configured
//! source, so a request can only go to an address the operator wrote in the configuration.

use std::time::Duration;

use swr_config::{ORBITAL_NORAD_PLACEHOLDER, OrbitalSource};

/// What a request may use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FetchLimits {
    /// Largest answer body, in bytes; a longer one is refused ([`FetchError::TooLarge`]).
    pub max_bytes: usize,
    /// Longest the whole request may take.
    pub timeout: Duration,
}

impl Default for FetchLimits {
    fn default() -> Self {
        Self {
            max_bytes: 2 * 1_048_576,
            timeout: Duration::from_secs(20),
        }
    }
}

/// Why a request failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The server answered with this HTTP status.
    Status(u16),
    /// The answer is longer than the limit.
    TooLarge,
    /// The request ran out of time.
    Timeout,
    /// The connection or the exchange failed; the message is technical and carries no URL.
    Network(String),
    /// The answer is not text.
    NotText,
}

impl FetchError {
    /// Stable code, as the API writes it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Status(_) => "orbital.fetch_status",
            Self::TooLarge => "orbital.fetch_too_large",
            Self::Timeout => "orbital.fetch_timeout",
            Self::Network(_) => "orbital.fetch_network",
            Self::NotText => "orbital.fetch_not_text",
        }
    }

    /// A technical description, in English.
    #[must_use]
    pub fn detail(&self) -> String {
        match self {
            Self::Status(status) => format!("the server answered with status {status}"),
            Self::TooLarge => "the answer is larger than the limit".to_owned(),
            Self::Timeout => "the request timed out".to_owned(),
            Self::Network(message) => message.clone(),
            Self::NotText => "the answer is not text".to_owned(),
        }
    }
}

/// An HTTP client for the orbital sources: one `GET`, a bounded body, a deadline. An
/// implementation follows at most three redirects and never sends credentials or cookies.
pub trait Fetcher: Send + Sync {
    /// Gets `url` and returns the body as text.
    ///
    /// # Errors
    ///
    /// [`FetchError`] when the exchange does not end in a bounded text body with a success status.
    fn get(&self, url: &str, limits: FetchLimits) -> Result<String, FetchError>;

    /// Gets `url` and returns the body as bytes (an archive). The default refuses, for clients
    /// that only read text.
    ///
    /// # Errors
    ///
    /// [`FetchError`] when the exchange does not end in a bounded body with a success status.
    fn get_bytes(&self, url: &str, limits: FetchLimits) -> Result<Vec<u8>, FetchError> {
        let _ = (url, limits);
        Err(FetchError::Network(
            "this client reads text only".to_owned(),
        ))
    }
}

/// One request a refresh makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRequest {
    /// The catalog number the request is for, or `None` when the URL has no placeholder and one
    /// answer carries the elements of many satellites.
    pub norad_id: Option<u64>,
    /// The URL to get.
    pub url: String,
}

/// The requests a refresh of `source` makes for the satellites `norad_ids` (each once, in
/// ascending order): one per satellite when the URL holds the placeholder, otherwise a single one.
#[must_use]
pub fn source_requests(source: &OrbitalSource, norad_ids: &[u64]) -> Vec<SourceRequest> {
    if source.url.contains(ORBITAL_NORAD_PLACEHOLDER) {
        let mut ids: Vec<u64> = norad_ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .map(|id| SourceRequest {
                norad_id: Some(id),
                url: source
                    .url
                    .replace(ORBITAL_NORAD_PLACEHOLDER, &id.to_string()),
            })
            .collect()
    } else if norad_ids.is_empty() {
        Vec::new()
    } else {
        vec![SourceRequest {
            norad_id: None,
            url: source.url.clone(),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(url: &str) -> OrbitalSource {
        OrbitalSource {
            id: "s".to_owned(),
            name: "S".to_owned(),
            url: url.to_owned(),
            format: "tle".to_owned(),
        }
    }

    #[test]
    fn a_placeholder_makes_one_request_per_satellite() {
        let requests = source_requests(
            &source("https://h/gp?c={noradId}&f=json"),
            &[60133, 41866, 60133],
        );
        assert_eq!(
            requests,
            vec![
                SourceRequest {
                    norad_id: Some(41866),
                    url: "https://h/gp?c=41866&f=json".to_owned()
                },
                SourceRequest {
                    norad_id: Some(60133),
                    url: "https://h/gp?c=60133&f=json".to_owned()
                },
            ]
        );
    }

    #[test]
    fn a_plain_url_makes_one_request_only_when_a_satellite_needs_elements() {
        let plain = source("https://h/weather.tle");
        assert_eq!(
            source_requests(&plain, &[1, 2]),
            vec![SourceRequest {
                norad_id: None,
                url: "https://h/weather.tle".to_owned()
            }]
        );
        assert!(source_requests(&plain, &[]).is_empty());
        assert!(source_requests(&source("https://h/{noradId}"), &[]).is_empty());
    }

    #[test]
    fn error_codes_are_stable() {
        assert_eq!(FetchError::Status(404).code(), "orbital.fetch_status");
        assert_eq!(
            FetchError::Status(404).detail(),
            "the server answered with status 404"
        );
        assert_eq!(FetchError::TooLarge.code(), "orbital.fetch_too_large");
        assert_eq!(FetchError::Timeout.code(), "orbital.fetch_timeout");
        assert_eq!(
            FetchError::Network("x".into()).code(),
            "orbital.fetch_network"
        );
        assert_eq!(FetchError::NotText.code(), "orbital.fetch_not_text");
    }
}
