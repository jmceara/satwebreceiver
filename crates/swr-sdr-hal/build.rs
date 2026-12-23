// SPDX-License-Identifier: GPL-3.0-or-later

//! Native library search paths of the drivers (docs/modules/swr-sdr-hal.md#linking-policy).
//!
//! The linker's default search path is used; `SWR_<LIB>_LIB_DIR` adds a directory, only when the
//! driver's feature is enabled. Nothing is compiled or downloaded here.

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
        }
    }
}
