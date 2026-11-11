// SPDX-License-Identifier: GPL-3.0-or-later

//! Request limits of the REST API, defined in one place
//! (`docs/architecture/api-conventions.md`, `docs/security/baseline.md` API-3).

use std::time::Duration;

/// Default request body limit: 64 KiB.
pub const DEFAULT_MAX_BODY_BYTES: usize = 64 * 1024;
/// Default limit of the request line and headers together: 16 KiB.
pub const DEFAULT_MAX_HEADER_BYTES: usize = 16 * 1024;
/// Default duration limit of one request.
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Limits applied to every request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiLimits {
    /// Largest request body, in bytes.
    pub max_body_bytes: usize,
    /// Largest size of the request target and headers together, in bytes.
    pub max_header_bytes: usize,
    /// Longest time a request may take, from the first byte read by the handler chain to the
    /// response.
    pub request_timeout: Duration,
}

impl Default for ApiLimits {
    fn default() -> Self {
        Self {
            max_body_bytes: DEFAULT_MAX_BODY_BYTES,
            max_header_bytes: DEFAULT_MAX_HEADER_BYTES,
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_the_documented_values() {
        let limits = ApiLimits::default();
        assert_eq!(limits.max_body_bytes, 65_536);
        assert_eq!(limits.max_header_bytes, 16_384);
        assert_eq!(limits.request_timeout, Duration::from_secs(30));
    }
}
