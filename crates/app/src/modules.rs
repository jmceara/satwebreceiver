// SPDX-License-Identifier: GPL-3.0-or-later

//! Module list of the composition root, built from the descriptors of every crate.

use swr_core::ModuleDescriptor;

/// Descriptors of all modules known to this build, in layer order.
#[must_use]
pub fn descriptors() -> Vec<ModuleDescriptor> {
    vec![
        swr_core::descriptor(),
        swr_config::descriptor(),
        swr_storage::descriptor(),
        swr_logging::descriptor(),
        swr_monitor::descriptor(),
        swr_auth::descriptor(),
        swr_api::descriptor(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_core::StandardState;

    #[test]
    fn lists_seven_modules_with_core_config_logging_and_api_available() {
        let modules = descriptors();
        assert_eq!(modules.len(), 7);
        let available: Vec<_> = modules
            .iter()
            .filter(|m| m.state() == &StandardState::Available)
            .map(ModuleDescriptor::id)
            .collect();
        assert_eq!(
            available,
            ["swr-core", "swr-config", "swr-logging", "swr-api"]
        );
        assert_eq!(
            modules
                .iter()
                .filter(|m| m.state() == &StandardState::NotImplemented)
                .count(),
            3
        );
    }

    #[test]
    fn ids_are_unique() {
        let modules = descriptors();
        let mut ids: Vec<_> = modules.iter().map(ModuleDescriptor::id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), modules.len());
    }
}
