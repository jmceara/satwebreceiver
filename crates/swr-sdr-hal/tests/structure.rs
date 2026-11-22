// SPDX-License-Identifier: GPL-3.0-or-later

//! Structural rules of `swr-sdr-hal` (docs/modules/swr-sdr-hal.md):
//!
//! - `unsafe`, `extern` blocks and linking attributes appear only in `src/drivers/<name>/ffi`
//!   (`ffi.rs` or `ffi/`), and every `unsafe` item or block there has a `// SAFETY:` comment;
//! - the crate depends on `swr-core` only;
//! - the `driver-*` features of the manifest are exactly the features of the registry's drivers.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const ROOT: &str = env!("CARGO_MANIFEST_DIR");

/// Tokens allowed only inside an `ffi` module.
const FFI_ONLY: &[&str] = &[
    "unsafe",
    "extern \"",
    "extern {",
    "#[link",
    "no_mangle",
    "export_name",
    "link_name",
];

fn rust_files(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| unreachable!("cannot read {}: {e}", dir.display()))
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|e| e == "rs") {
            found.push(path);
        }
    }
}

/// Path relative to `src/`, with `/` separators.
fn relative(path: &Path) -> String {
    let src = Path::new(ROOT).join("src");
    path.strip_prefix(&src)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Whether a path relative to `src/` is inside `drivers/<name>/ffi.rs` or `drivers/<name>/ffi/`.
fn is_ffi_path(relative: &str) -> bool {
    let parts: Vec<_> = relative.split('/').collect();
    parts.len() >= 3
        && parts[0] == "drivers"
        && (parts[2] == "ffi.rs" || (parts[2] == "ffi" && parts.len() >= 4))
}

/// The code part of a line (comments removed; string contents are not special-cased, which only
/// makes the check stricter).
fn code_of(line: &str) -> &str {
    line.find("//").map_or(line, |i| &line[..i])
}

fn has_word(code: &str, token: &str) -> bool {
    if token != "unsafe" {
        return code.contains(token);
    }
    code.match_indices("unsafe").any(|(i, _)| {
        let before = code[..i].chars().next_back();
        let after = code[i + 6..].chars().next();
        let ident = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
        !ident(before) && !ident(after)
    })
}

/// Violations of the FFI rules in one file.
fn check_file(relative: &str, text: &str) -> Vec<String> {
    let ffi = is_ffi_path(relative);
    let lines: Vec<_> = text.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        let code = code_of(line);
        for token in FFI_ONLY {
            if has_word(code, token) && !ffi {
                found.push(format!(
                    "{relative}:{}: `{token}` outside drivers/<name>/ffi",
                    index + 1
                ));
            }
        }
        if ffi && has_word(code, "unsafe") && !code.contains("allow(unsafe_code)") {
            let start = index.saturating_sub(3);
            let justified = lines[start..=index]
                .iter()
                .any(|l| l.trim_start().starts_with("// SAFETY:") || l.contains("// SAFETY:"));
            if !justified {
                found.push(format!(
                    "{relative}:{}: `unsafe` without a `// SAFETY:` comment",
                    index + 1
                ));
            }
        }
    }
    found
}

#[test]
fn ffi_and_unsafe_code_stay_in_ffi_modules() {
    let mut files = Vec::new();
    rust_files(&Path::new(ROOT).join("src"), &mut files);
    assert!(files.len() >= 8, "source tree not found");
    let violations: Vec<_> = files
        .iter()
        .flat_map(|path| {
            let text = fs::read_to_string(path)
                .unwrap_or_else(|e| unreachable!("cannot read {}: {e}", path.display()));
            check_file(&relative(path), &text)
        })
        .collect();
    assert!(violations.is_empty(), "{violations:#?}");
}

#[test]
fn the_checker_recognizes_violations_and_allowed_places() {
    assert!(is_ffi_path("drivers/rtlsdr/ffi.rs"));
    assert!(is_ffi_path("drivers/rtlsdr/ffi/mod.rs"));
    assert!(!is_ffi_path("drivers/rtlsdr/mod.rs"));
    assert!(!is_ffi_path("drivers/ffi.rs"));
    assert!(!is_ffi_path("registry.rs"));

    let unsafe_block = "fn f() {\n    unsafe { g() }\n}\n";
    assert_eq!(check_file("registry.rs", unsafe_block).len(), 1);
    assert_eq!(check_file("drivers/rtlsdr/mod.rs", unsafe_block).len(), 1);
    // Inside ffi but without justification.
    assert_eq!(check_file("drivers/rtlsdr/ffi.rs", unsafe_block).len(), 1);
    let justified = "fn f() {\n    // SAFETY: g has no preconditions.\n    unsafe { g() }\n}\n";
    assert_eq!(
        check_file("drivers/rtlsdr/ffi.rs", justified),
        Vec::<String>::new()
    );

    assert_eq!(check_file("lib.rs", "unsafe extern \"C\" {}\n").len(), 2);
    assert_eq!(check_file("lib.rs", "#[link(name = \"x\")]\n").len(), 1);
    // Comments and identifiers that merely contain the word are not code.
    let comment_and_identifier = "// unsafe only in ffi\nlet unsafe_count = 1;\n";
    assert_eq!(
        check_file("lib.rs", comment_and_identifier),
        Vec::<String>::new()
    );
}

/// The `[dependencies]` and `[features]` tables of the manifest, as key lists.
fn manifest_table(name: &str) -> Vec<String> {
    let manifest = fs::read_to_string(Path::new(ROOT).join("Cargo.toml"))
        .unwrap_or_else(|e| unreachable!("cannot read the manifest: {e}"));
    let header = format!("[{name}]");
    let mut inside = false;
    let mut keys = Vec::new();
    for line in manifest.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            inside = line == header;
            continue;
        }
        if inside
            && !line.starts_with('#')
            && let Some((key, _)) = line.split_once('=')
        {
            keys.push(key.trim().trim_end_matches(".workspace").to_owned());
        }
    }
    keys
}

#[test]
fn the_crate_depends_on_swr_core_only() {
    assert_eq!(manifest_table("dependencies"), ["swr-core"]);
}

#[test]
fn driver_features_match_the_registry() {
    let declared: BTreeSet<_> = manifest_table("features")
        .into_iter()
        .filter(|f| f.starts_with("driver-"))
        .collect();
    let expected: BTreeSet<_> = swr_sdr_hal::DriverId::ALL
        .iter()
        .map(|id| id.info().feature.to_owned())
        .collect();
    assert_eq!(declared, expected);
}

/// The network transport (task 279) and the network drivers (tasks 281, 282): `std::net` only, and
/// every thread they start is named (`swr-net-<n>`, `swr-resolve`), so none is started with the
/// bare `thread::spawn`.
#[test]
fn the_network_transport_names_its_threads() {
    let mut files = Vec::new();
    rust_files(&Path::new(ROOT).join("src/drivers/net"), &mut files);
    assert!(files.len() >= 4, "network transport not found");
    let transport = files.len();
    rust_files(&Path::new(ROOT).join("src/drivers/rtltcp"), &mut files);
    assert!(files.len() >= transport + 4, "rtl_tcp driver not found");
    let rtltcp = files.len();
    rust_files(&Path::new(ROOT).join("src/drivers/spyserver"), &mut files);
    assert!(files.len() >= rtltcp + 5, "SpyServer driver not found");
    for path in files {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|e| unreachable!("cannot read {}: {e}", path.display()));
        for (index, line) in text.lines().enumerate() {
            let code = code_of(line);
            assert!(
                !code.contains("thread::spawn"),
                "{}:{}: unnamed thread",
                relative(&path),
                index + 1
            );
        }
    }
}
