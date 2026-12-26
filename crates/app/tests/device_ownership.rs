// SPDX-License-Identifier: GPL-3.0-or-later

//! Only the device manager opens SDR devices (`docs/architecture/data-flow.md`, rule 9): no source
//! file outside `swr-device` and the SDR-HAL itself takes a driver entry point, the only way to
//! reach Connect.

use std::fs;
use std::path::{Path, PathBuf};

/// Crates allowed to hold a driver entry point: the SDR-HAL defines it, the device manager is
/// its only user.
const OWNERS: &[&str] = &["swr-sdr-hal", "swr-device"];

/// Calls that hand out a driver entry point or open a device.
const FORBIDDEN: &[&str] = &["entry_point(", ".connect(&"];

/// `--check` lists what each driver finds (task 140): it runs instead of the application, so no
/// device manager exists to ask. It takes the entry points to discover and never connects.
const CHECK_COMMAND: (&str, &str) = ("app/src/check.rs", "entry_point(");

fn rust_files(dir: &Path, files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|e| e == "rs") {
            files.push(path);
        }
    }
}

/// `file: text` for each forbidden call in the sources of the crates under `crates`.
fn offenders(crates: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(crates) else {
        return vec![format!("cannot read {}", crates.display())];
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if OWNERS.contains(&name.as_str()) {
            continue;
        }
        let mut files = Vec::new();
        rust_files(&entry.path().join("src"), &mut files);
        for file in files {
            let text = fs::read_to_string(&file).unwrap_or_default();
            let shown = file.to_string_lossy().replace('\\', "/");
            for call in FORBIDDEN.iter().filter(|call| text.contains(*call)) {
                if shown.ends_with(CHECK_COMMAND.0) && *call == CHECK_COMMAND.1 {
                    continue;
                }
                found.push(format!("{}: {call}", file.display()));
            }
        }
    }
    found
}

#[test]
fn no_crate_but_the_device_manager_opens_devices() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let found = offenders(&crates);
    assert!(
        found.is_empty(),
        "devices opened outside swr-device:\n{}",
        found.join("\n")
    );
}

#[test]
fn the_check_finds_a_connect_call() {
    let root = std::env::temp_dir().join(format!("swr-ownership-{}", std::process::id()));
    let src = root.join("swr-other").join("src");
    fs::create_dir_all(&src).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(src.join("lib.rs"), "fn f(e: E, d: D) { e.connect(&d); }\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let owned = root.join("swr-device").join("src");
    fs::create_dir_all(&owned).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(owned.join("lib.rs"), "fn f() { entry_point(); }\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let found = offenders(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].ends_with(": .connect(&"));
}
