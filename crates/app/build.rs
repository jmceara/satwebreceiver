// SPDX-License-Identifier: GPL-3.0-or-later

//! Build script of the application crate: build number, source revision and host tag (ADR-012).
//!
//! Generates `build_info.rs`, the only generated code, in `OUT_DIR`. The script reruns on every
//! compilation of the crate so that each one gets its own number; the rest of the crate stays
//! cached because only that small file changes. The number comes from `SWR_BUILD_NUMBER` or from a
//! persistent per-user counter outside the working tree (task 436).

#![allow(clippy::print_stdout, clippy::print_stderr)]

#[path = "build_support/counter.rs"]
mod counter;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

#[path = "build_support/revision.rs"]
mod revision;
#[path = "build_support/version_resource.rs"]
mod version_resource;

use counter::Source;

fn main() {
    // A path that never exists makes Cargo rerun this script on every build.
    println!("cargo:rerun-if-changed=build_support/always-rerun");
    println!("cargo:rerun-if-env-changed=SWR_BUILD_NUMBER");
    println!("cargo:rerun-if-env-changed=SWR_BUILD_NUMBER_FREEZE");
    println!("cargo:rerun-if-env-changed=SWR_BUILD_COMMIT");
    println!("cargo:rerun-if-env-changed=SWR_BUILD_COUNTER_FILE");
    println!("cargo:rerun-if-env-changed=CI");

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let root = manifest.join("..").join("..");
    let freeze = env::var("SWR_BUILD_NUMBER_FREEZE").is_ok_and(|v| v.trim() == "1");
    let number = env::var("SWR_BUILD_NUMBER").ok();

    let var = |name: &str| env::var(name).ok();
    let file = counter::counter_path(
        var("SWR_BUILD_COUNTER_FILE").as_deref(),
        var("LOCALAPPDATA").as_deref(),
        var("XDG_DATA_HOME").as_deref(),
        var("HOME").as_deref(),
        cfg!(windows),
    );
    let (build, source, warning) = counter::resolve(
        number.as_deref(),
        file.as_deref(),
        counter::legacy_floor(&root),
        freeze,
    );
    if let Some(message) = warning {
        if source == Source::Failed {
            println!("cargo:warning={message}; using build number 0");
        } else {
            println!("cargo:warning={message}");
        }
    }
    // Only a number given by a CI runner makes a `ci` build; a number allocated on the developer PC
    // and passed to an archive or cross build is still a local build.
    let ci = source == Source::Environment && env::var("CI").is_ok_and(|v| !v.trim().is_empty());
    let host_tag = if ci {
        None
    } else {
        machine_id().map(|id| counter::host_tag(&id))
    };

    let kind = if ci { "Ci" } else { "Local" };
    let tag = host_tag.map_or_else(|| "None".to_owned(), |t| format!("Some({t:?})"));
    let revision = revision(&root);
    let code = format!(
        "pub const BUILD: swr_core::BuildInfo = swr_core::BuildInfo::new(\
         env!(\"CARGO_PKG_VERSION\"), {build}, {revision:?}, swr_core::BuildKind::{kind}, {tag});\n",
    );
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default());
    windows_resources(&root, &out_dir, build, &revision);
    let out = out_dir.join("build_info.rs");
    if let Err(error) = fs::write(&out, code) {
        println!("cargo:warning=cannot write the build information: {error}");
        std::process::exit(1);
    }
}

/// File and product version of the Windows executable (task 137), the same number as `--version`, and
/// its icon (task 459).
fn windows_resources(root: &Path, out_dir: &Path, build: u64, revision: &str) {
    let msvc = env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|v| v == "msvc");
    if !msvc {
        return;
    }
    let semver = env::var("CARGO_PKG_VERSION").unwrap_or_default();
    let info = version_resource::VersionInfo {
        numbers: version_resource::numbers(&semver, build),
        text: format!("{semver}.{build} ({revision})"),
    };
    let path = out_dir.join("version.res");
    let mut resources = version_resource::res_file(&info);
    let icon = fs::read(root.join("branding/app/app.ico")).unwrap_or_default();
    let entries = version_resource::icon_entries(&icon);
    if entries.is_empty() {
        println!(
            "cargo:warning=no icon in the executable: branding/app/app.ico is missing or damaged"
        );
    }
    resources.extend(entries);
    match fs::write(&path, resources) {
        Ok(()) => println!("cargo:rustc-link-arg-bins={}", path.display()),
        Err(error) => println!("cargo:warning=no version resource: {error}"),
    }
}

/// Short commit hash with `-dirty` when the tree has changes; the `SWR_BUILD_COMMIT` variable wins
/// when valid; `unknown` without either source.
fn revision(root: &Path) -> String {
    let variable = env::var("SWR_BUILD_COMMIT").ok();
    let (text, warning) = revision::resolve(variable.as_deref(), git_revision(root));
    if let Some(message) = warning {
        println!("cargo:warning={message}");
    }
    text
}

/// Short commit hash and whether the tree has changes; `None` outside a Git checkout.
fn git_revision(root: &Path) -> Option<(String, bool)> {
    let git = |args: &[&str]| {
        Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let hash = git(&["rev-parse", "--short=7", "HEAD"]).filter(|h| !h.is_empty())?;
    let dirty = git(&["status", "--porcelain"]).is_some_and(|status| !status.is_empty());
    Some((hash, dirty))
}

/// Stable machine identifier, hashed by the caller; `None` when the platform offers none.
fn machine_id() -> Option<String> {
    if cfg!(windows) {
        let output = Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Cryptography",
                "/v",
                "MachineGuid",
            ])
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        text.lines()
            .find(|line| line.contains("MachineGuid"))
            .and_then(|line| line.split_whitespace().last())
            .map(str::to_owned)
    } else {
        ["/etc/machine-id", "/var/lib/dbus/machine-id"]
            .iter()
            .find_map(|path| fs::read_to_string(path).ok())
            .map(|id| id.trim().to_owned())
            .filter(|id| !id.is_empty())
    }
}
