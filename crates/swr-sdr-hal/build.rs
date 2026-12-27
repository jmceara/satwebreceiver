// SPDX-License-Identifier: GPL-3.0-or-later

//! Native library search paths of the drivers (docs/modules/swr-sdr-hal.md#linking-policy).
//!
//! The linker's default search path is used; `SWR_<LIB>_LIB_DIR` adds a directory, only when the
//! driver's feature is enabled. A librtlsdr built from source on Linux is in `/usr/local/lib`,
//! which the linker Rust uses on `x86_64` does not search by itself: it is added for a native build
//! that finds it there. Nothing is compiled or downloaded here.

use std::env;

/// Driver feature (as Cargo exposes it to build scripts) and the variable naming its library
/// directory. Each driver task that links a library adds its line.
const LIBRARIES: &[(&str, &str)] = &[
    ("CARGO_FEATURE_DRIVER_AIRSPY", "SWR_AIRSPY_LIB_DIR"),
    ("CARGO_FEATURE_DRIVER_RTLSDR", "SWR_RTLSDR_LIB_DIR"),
    ("CARGO_FEATURE_DRIVER_SOAPYSDR", "SWR_SOAPYSDR_LIB_DIR"),
];

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    for (feature, variable) in LIBRARIES {
        println!("cargo:rerun-if-env-changed={variable}");
        if env::var_os(feature).is_none() {
            continue;
        }
        if let Some(dir) = env::var_os(variable).filter(|d| !d.is_empty()) {
            println!("cargo:rustc-link-search=native={}", dir.to_string_lossy());
        } else if *feature == "CARGO_FEATURE_DRIVER_RTLSDR" && built_from_source_on_linux() {
            println!("cargo:rustc-link-search=native={LOCAL_LIB}");
        }
    }
}

/// Where `scripts/install-rtlsdr-blog.sh` installs the library.
const LOCAL_LIB: &str = "/usr/local/lib";

/// Whether this is a native Linux build on a computer that has librtlsdr in [`LOCAL_LIB`].
fn built_from_source_on_linux() -> bool {
    env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "linux")
        && env::var_os("HOST") == env::var_os("TARGET")
        && std::path::Path::new(LOCAL_LIB)
            .join("librtlsdr.so")
            .exists()
}
