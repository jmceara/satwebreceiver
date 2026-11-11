// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared foundation of `SatWebReceiver` (layer 0, no workspace dependencies).

/// Product name.
pub const APP_NAME: &str = "SatWebReceiver";

/// Product version, taken from the workspace package metadata at compile time.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_is_project_name() {
        assert_eq!(APP_NAME, "SatWebReceiver");
    }

    #[test]
    fn version_matches_package_version() {
        assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
        assert_ne!(APP_VERSION, "");
    }
}
