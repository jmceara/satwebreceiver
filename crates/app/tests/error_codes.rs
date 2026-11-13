// SPDX-License-Identifier: GPL-3.0-or-later

//! Error codes are unique across the workspace and namespaced by their module.

use std::collections::BTreeSet;

fn all_codes() -> Vec<(&'static str, &'static str)> {
    let lists: [(&str, &[&str]); 14] = [
        ("config", swr_config::ERROR_CODES),
        ("config", swr_config::ISSUE_CODES),
        ("storage", swr_storage::ERROR_CODES),
        ("logging", swr_logging::ERROR_CODES),
        ("monitor", swr_monitor::ERROR_CODES),
        ("satellite", swr_satellite::ERROR_CODES),
        ("plugin", swr_plugin::ERROR_CODES),
        ("sdr", swr_sdr_hal::ERROR_CODES),
        ("device", swr_device::ERROR_CODES),
        ("dsp", swr_dsp::ERROR_CODES),
        ("pipeline", swr_pipeline::ERROR_CODES),
        ("auth", swr_auth::ERROR_CODES),
        ("api", swr_api::ERROR_CODES),
        ("goes_hrit", swr_plugin_goes_hrit::ERROR_CODES),
    ];
    lists
        .iter()
        .flat_map(|(module, codes)| codes.iter().map(move |code| (*module, *code)))
        .collect()
}

#[test]
fn codes_are_unique_across_the_workspace() {
    let codes = all_codes();
    let unique: BTreeSet<_> = codes.iter().map(|(_, code)| *code).collect();
    assert_eq!(unique.len(), codes.len(), "duplicate error code");
}

#[test]
fn codes_are_namespaced_by_their_module() {
    for (module, code) in all_codes() {
        assert!(swr_core::is_valid_code(module, code), "{code} in {module}");
    }
}
