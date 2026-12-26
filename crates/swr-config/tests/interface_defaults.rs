// SPDX-License-Identifier: GPL-3.0-or-later

//! The administrator default of the dashboard and menu choices (ADR-044, task 407): the
//! `interface.*` keys accept only the documented names and reach the typed settings.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use serde_json::json;
use swr_config::{Validator, fields};

#[test]
fn the_defaults_are_the_built_in_choices() {
    let interface = swr_config::Interface::default();
    assert_eq!(
        (
            interface.dashboard_style.as_str(),
            interface.dashboard_preset.as_str(),
            interface.theme.as_str(),
            interface.density.as_str(),
            interface.menu_variant.as_str(),
        ),
        ("widgets-story", "owner", "light", "style", "story")
    );
}

#[test]
fn the_descriptors_list_the_five_keys_as_enumerations_applied_at_once() {
    for key in [
        "interface.dashboardStyle",
        "interface.dashboardPreset",
        "interface.theme",
        "interface.density",
        "interface.menuVariant",
    ] {
        let field = fields()
            .into_iter()
            .find(|field| field.key == key)
            .unwrap_or_else(|| panic!("no descriptor for {key}"));
        assert!(!field.restart_required, "{key}");
    }
}

#[test]
fn a_known_name_is_accepted_and_an_unknown_one_is_refused_with_its_path() {
    let validator = Validator::default();
    let good = validator.dry_run(&json!({"interface": {
        "dashboardStyle": "signal-chain", "dashboardPreset": "minimal", "theme": "system",
        "density": "compact", "menuVariant": "classic"
    }}));
    assert!(!good.has_errors(), "{good:?}");
    for (key, bad) in [
        ("dashboardStyle", "retro"),
        ("dashboardPreset", "huge"),
        ("theme", "sepia"),
        ("density", "tiny"),
        ("menuVariant", "story2"),
    ] {
        let report = validator.dry_run(&json!({"interface": { key: bad }}));
        assert!(
            report.at(&format!("interface.{key}")).is_some(),
            "{key}: {report:?}"
        );
    }
}
