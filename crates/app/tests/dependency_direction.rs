// SPDX-License-Identifier: GPL-3.0-or-later

//! Fails when a workspace crate depends on a workspace crate that
//! `docs/architecture/modules.md` does not allow. The allow-list is the only place that
//! declares the rule; a crate missing from it fails the check, so every new crate must be declared.

use std::collections::BTreeSet;
use std::process::Command;

/// Allowed workspace dependencies per crate (mirror of `docs/architecture/modules.md`).
const ALLOWED: &[(&str, &[&str])] = &[
    ("swr-core", &[]),
    ("swr-config", &["swr-core"]),
    ("swr-storage", &["swr-core", "swr-config"]),
    ("swr-alert", &["swr-core", "swr-config"]),
    ("swr-logging", &["swr-core"]),
    ("swr-monitor", &["swr-core"]),
    ("swr-satellite", &["swr-core", "swr-config"]),
    ("swr-sdr-hal", &["swr-core"]),
    ("swr-device", &["swr-core", "swr-sdr-hal", "swr-config"]),
    ("swr-dsp", &["swr-core"]),
    ("swr-plugin", &["swr-core"]),
    ("swr-pipeline", &["swr-core", "swr-dsp", "swr-plugin"]),
    ("swr-decoder", &["swr-core", "swr-dsp"]),
    (
        "swr-plugin-goes-hrit",
        &["swr-core", "swr-dsp", "swr-decoder", "swr-plugin"],
    ),
    (
        "swr-plugin-himawaricast",
        &["swr-core", "swr-dsp", "swr-decoder", "swr-plugin"],
    ),
    (
        "swr-plugin-meteor-lrpt",
        &["swr-core", "swr-dsp", "swr-decoder", "swr-plugin"],
    ),
    ("swr-image-proc", &["swr-core"]),
    (
        "swr-image",
        &["swr-core", "swr-storage", "swr-config", "swr-image-proc"],
    ),
    ("swr-auth", &["swr-core", "swr-config", "swr-storage"]),
    (
        "swr-api",
        &[
            "swr-core",
            "swr-alert",
            "swr-config",
            "swr-storage",
            "swr-image",
            "swr-image-proc",
            "swr-logging",
            "swr-monitor",
            "swr-satellite",
            "swr-plugin",
            "swr-pipeline",
            "swr-dsp",
            "swr-auth",
            "swr-sdr-hal",
            "swr-device",
        ],
    ),
    (
        "satwebreceiver",
        &[
            "swr-core",
            "swr-alert",
            "swr-config",
            "swr-storage",
            "swr-image",
            "swr-logging",
            "swr-monitor",
            "swr-satellite",
            "swr-sdr-hal",
            "swr-device",
            "swr-dsp",
            "swr-plugin",
            "swr-pipeline",
            "swr-auth",
            "swr-api",
            "swr-plugin-goes-hrit",
            "swr-plugin-himawaricast",
            "swr-plugin-meteor-lrpt",
            "swr-decoder",
        ],
    ),
];

/// Returns one message per violation found in a `cargo metadata --no-deps` document.
fn violations(metadata: &serde_json::Value) -> Vec<String> {
    let packages = metadata["packages"].as_array().cloned().unwrap_or_default();
    let workspace: BTreeSet<String> = packages
        .iter()
        .filter_map(|p| p["name"].as_str().map(str::to_owned))
        .collect();
    let mut found = Vec::new();
    for package in &packages {
        let name = package["name"].as_str().unwrap_or_default();
        let Some((_, allowed)) = ALLOWED.iter().find(|(n, _)| *n == name) else {
            found.push(format!("crate `{name}` is not declared in the allow-list"));
            continue;
        };
        for dep in package["dependencies"].as_array().into_iter().flatten() {
            let dep_name = dep["name"].as_str().unwrap_or_default();
            // A crate's dev-dependency on itself only enables a test feature of its own (the
            // contract suite of swr-sdr-hal); it is not an edge between modules.
            if dep_name == name && dep["kind"].as_str() == Some("dev") {
                continue;
            }
            if workspace.contains(dep_name) && !allowed.contains(&dep_name) {
                found.push(format!("crate `{name}` must not depend on `{dep_name}`"));
            }
        }
    }
    found
}

fn workspace_metadata() -> serde_json::Value {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    let output = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap_or_else(|e| unreachable!("cannot run cargo metadata: {e}"));
    assert!(output.status.success(), "cargo metadata failed");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| unreachable!("invalid metadata: {e}"))
}

#[test]
fn workspace_respects_dependency_direction() {
    let found = violations(&workspace_metadata());
    assert!(
        found.is_empty(),
        "dependency violations:\n{}",
        found.join("\n")
    );
}

#[test]
fn check_detects_forbidden_and_undeclared_crates() {
    let metadata = serde_json::json!({"packages": [
        {"name": "swr-config", "dependencies": [{"name": "swr-storage"}, {"name": "serde"}]},
        {"name": "swr-storage", "dependencies": []},
        {"name": "swr-unknown", "dependencies": []},
    ]});
    let found = violations(&metadata);
    assert_eq!(
        found,
        [
            "crate `swr-config` must not depend on `swr-storage`",
            "crate `swr-unknown` is not declared in the allow-list",
        ]
    );
}

#[test]
fn only_a_dev_dependency_on_itself_is_allowed() {
    let metadata = serde_json::json!({"packages": [
        {"name": "swr-sdr-hal", "dependencies": [
            {"name": "swr-core", "kind": null},
            {"name": "swr-sdr-hal", "kind": "dev"},
        ]},
        {"name": "swr-core", "dependencies": [{"name": "swr-core", "kind": null}]},
    ]});
    assert_eq!(
        violations(&metadata),
        ["crate `swr-core` must not depend on `swr-core`"]
    );
}
