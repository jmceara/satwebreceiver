// SPDX-License-Identifier: GPL-3.0-or-later

//! Logging (layer 1).
//!
//! Exclusive resource: the log files and the subscriber that stores log records.
//!
//! Not implemented yet beyond a minimal console output (task 015 replaces its body).

mod error;

pub use error::{ERROR_CODES, LoggingError};

use swr_core::{ModuleDescriptor, StandardState};

/// Installs the global log subscriber: console output, level from `RUST_LOG`, default `info`.
///
/// Task 015 replaces the body with the full logging system; the call does not change.
///
/// # Errors
/// Returns the reason when a global subscriber is already installed.
pub fn init() -> Result<(), String> {
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .try_init()
        .map_err(|e| e.to_string())
}

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-logging", "Logging", 1, StandardState::NotImplemented)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-logging");
        assert_eq!(d.layer(), 1);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
