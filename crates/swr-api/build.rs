// SPDX-License-Identifier: GPL-3.0-or-later

//! Build script of the Web API: finds the built frontend (`frontend/dist/`) that is embedded in
//! the binary.
//!
//! A release build requires the frontend build and fails with a clear message without it. A
//! development build without it still works: the API is served and the root answers with a plain
//! explanation (`docs/development/build.md#frontend-embedded-in-the-binary`).

#![allow(clippy::print_stdout, clippy::print_stderr)]

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::{env, process};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PROFILE");

    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let dist = manifest.join("..").join("..").join("frontend").join("dist");
    let entry = dist.join("index.html");
    // The entry page is rewritten by every frontend build, so watching it is enough to embed a
    // new build. When it does not exist Cargo reruns the script on each build, which is cheap.
    println!("cargo:rerun-if-changed={}", entry.display());

    if entry.is_file() {
        write_embedding(&dist);
        println!("cargo:rustc-env=SWR_FRONTEND_STAMP={:016x}", stamp(&dist));
        return;
    }

    if env::var("PROFILE").is_ok_and(|profile| profile == "release") {
        eprintln!(
            "error: the frontend is not built: {} does not exist.\n\
             A release build embeds the web interface in the binary. Build it first:\n\
             \x20   cd frontend && npm ci && npm run build\n\
             (./run.sh build --release and .\\run.ps1 build -Release do this for you.)",
            entry.display()
        );
        process::exit(1);
    }

    let empty = PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("no-frontend");
    if let Err(error) = fs::create_dir_all(&empty) {
        eprintln!("error: cannot create {}: {error}", empty.display());
        process::exit(1);
    }
    println!("cargo:warning=frontend/dist is not built: the binary serves the API only");
    write_embedding(&empty);
    println!("cargo:rustc-env=SWR_FRONTEND_STAMP=none");
}

/// Writes the declaration of the embedded set, with the folder as an absolute path literal. A
/// generated file keeps the dependency on environment-variable expansion out of the graph.
fn write_embedding(folder: &Path) {
    let out =
        PathBuf::from(env::var_os("OUT_DIR").unwrap_or_default()).join("embedded_frontend.rs");
    let source = format!(
        "#[derive(RustEmbed)]\n#[folder = {:?}]\nstruct FrontendFiles;\n",
        folder.display().to_string()
    );
    if let Err(error) = fs::write(&out, source) {
        eprintln!("error: cannot write {}: {error}", out.display());
        process::exit(1);
    }
}

/// Hash of the names, sizes and modification times of the built files, so that a new frontend
/// build changes the compiler environment and the crate is compiled again.
fn stamp(dist: &Path) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut pending = vec![dist.to_path_buf()];
    let mut entries = Vec::new();
    while let Some(dir) = pending.pop() {
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in read.flatten() {
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
            } else if let Ok(meta) = entry.metadata() {
                let modified = meta.modified().ok();
                entries.push((path, meta.len(), modified));
            }
        }
    }
    entries.sort();
    entries.hash(&mut hasher);
    hasher.finish()
}
