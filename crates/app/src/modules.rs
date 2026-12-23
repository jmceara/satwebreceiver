// SPDX-License-Identifier: GPL-3.0-or-later

//! Module list of the composition root, built from the descriptors of every crate.

use std::path::Path;

use swr_config::{ValidationContext, Validator};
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
        swr_satellite::descriptor(),
        swr_sdr_hal::descriptor(),
        swr_device::descriptor(),
        swr_alert::descriptor(),
        swr_dsp::descriptor(),
        swr_plugin::descriptor(),
        swr_pipeline::descriptor(),
        swr_auth::descriptor(),
        swr_api::descriptor(),
    ]
}

/// The validation gate of the configuration: the built-in rules with the environment they need
/// (the directory of the executable, which a data directory may not be). The validators of the
/// sections of higher layers are registered here (`Validator::register`) by the task that gives
/// the section its options.
#[must_use]
pub fn config_validator() -> Validator {
    let executable_dir = std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf));
    Validator::new(ValidationContext { executable_dir })
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_core::StandardState;

    #[test]
    fn lists_the_modules_in_layer_order_with_their_states() {
        let modules = descriptors();
        assert_eq!(modules.len(), 14);
        let available: Vec<_> = modules
            .iter()
            .filter(|m| m.state() == &StandardState::Available)
            .map(ModuleDescriptor::id)
            .collect();
        assert_eq!(
            available,
            [
                "swr-core",
                "swr-config",
                "swr-storage",
                "swr-logging",
                "swr-monitor",
                "swr-satellite",
                "swr-alert",
                "swr-plugin",
                "swr-pipeline",
                "swr-auth",
                "swr-api"
            ]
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
