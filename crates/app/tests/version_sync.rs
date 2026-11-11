// SPDX-License-Identifier: GPL-3.0-or-later

//! The binary and the interface report the same version: the workspace version is the single
//! source and `frontend/package.json` mirrors it (`docs/development/build.md#version-and-build-number`).

use std::fs;
use std::path::Path;

#[test]
fn the_frontend_version_is_the_workspace_version() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = fs::read_to_string(manifest.join("../../frontend/package.json")).unwrap();
    let package: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        package["version"],
        env!("CARGO_PKG_VERSION"),
        "update frontend/package.json (and package-lock.json) when the workspace version changes"
    );
}
