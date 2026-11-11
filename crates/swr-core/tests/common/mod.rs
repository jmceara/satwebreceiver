// SPDX-License-Identifier: GPL-3.0-or-later

//! Recorded platform samples (`tests/data/platform/*.txt`) as detection sources, and the writer
//! of the same format from the running system.
//!
//! Format: `#` comment lines; `@family`, `@architecture`, `@product`, `@simd` (space separated),
//! `@data_dir` and `@link <path> -> <target>` header lines; then `=== <path>` followed by the
//! content of that file, where `\0` stands for a NUL character.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use swr_core::{
    OsCounts, OsFamily, PlatformDescription, PlatformInfo, PlatformSources, SimdFeatures,
    SystemSources,
};

/// Every file the detection reads, besides the `queue/rotational` file of the data disk.
pub const SOURCE_FILES: [&str; 5] = [
    "/sys/firmware/devicetree/base/model",
    "/sys/firmware/devicetree/base/compatible",
    "/proc/cpuinfo",
    "/proc/meminfo",
    "/proc/self/mountinfo",
];

/// A recorded machine.
pub struct Recorded {
    pub family: OsFamily,
    pub architecture: &'static str,
    pub product: Option<String>,
    pub simd: SimdFeatures,
    pub data_dir: PathBuf,
    links: HashMap<String, String>,
    files: HashMap<String, String>,
}

fn key(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

impl Recorded {
    /// Reads `tests/data/platform/<name>.txt`.
    pub fn load(name: &str) -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/data/platform")
            .join(format!("{name}.txt"));
        let text =
            std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> Self {
        let mut recorded = Self {
            family: OsFamily::Other,
            architecture: "unknown",
            product: None,
            simd: SimdFeatures::default(),
            data_dir: PathBuf::from("/"),
            links: HashMap::new(),
            files: HashMap::new(),
        };
        let mut current: Option<(String, String)> = None;
        for line in text.lines() {
            if let Some(path) = line.strip_prefix("=== ") {
                if let Some((path, content)) = current.take() {
                    recorded.files.insert(path, content);
                }
                current = Some((path.to_owned(), String::new()));
            } else if let Some((_, content)) = current.as_mut() {
                content.push_str(&line.replace("\\0", "\0"));
                content.push('\n');
            } else if let Some(rest) = line.strip_prefix('@') {
                let (name, value) = rest.split_once(' ').unwrap_or((rest, ""));
                recorded.header(name, value.trim());
            }
        }
        if let Some((path, content)) = current {
            recorded.files.insert(path, content);
        }
        recorded
    }

    fn header(&mut self, name: &str, value: &str) {
        match name {
            "family" => {
                self.family = match value {
                    "linux" => OsFamily::Linux,
                    "windows" => OsFamily::Windows,
                    _ => OsFamily::Other,
                }
            }
            "architecture" => {
                self.architecture = match value {
                    "aarch64" => "aarch64",
                    "x86_64" => "x86_64",
                    _ => "unknown",
                }
            }
            "product" => self.product = Some(value.to_owned()),
            "simd" => {
                for feature in value.split_whitespace() {
                    match feature {
                        "neon" => self.simd.neon = true,
                        "sse4.2" => self.simd.sse4_2 = true,
                        "avx2" => self.simd.avx2 = true,
                        "avx512f" => self.simd.avx512f = true,
                        other => panic!("unknown SIMD feature {other}"),
                    }
                }
            }
            "data_dir" => self.data_dir = PathBuf::from(value),
            "link" => {
                let (from, to) = value.split_once(" -> ").expect("@link <path> -> <target>");
                self.links.insert(from.to_owned(), to.to_owned());
            }
            other => panic!("unknown header @{other}"),
        }
    }

    /// The description the detection builds from this machine.
    pub fn describe(&self) -> PlatformDescription {
        let info = PlatformInfo::new(
            Some("Debian GNU/Linux".to_owned()),
            Some("12".to_owned()),
            self.architecture,
            self.product.clone().or_else(|| {
                self.files
                    .get("/sys/firmware/devicetree/base/model")
                    .cloned()
            }),
        );
        PlatformDescription::from_sources(info, self, &self.data_dir.clone())
    }
}

impl PlatformSources for Recorded {
    fn family(&self) -> OsFamily {
        self.family
    }

    fn architecture(&self) -> &'static str {
        self.architecture
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        self.files.get(&key(path)).cloned()
    }

    fn canonical(&self, path: &Path) -> Option<PathBuf> {
        let path = key(path);
        if let Some(target) = self.links.get(&path) {
            return Some(PathBuf::from(target));
        }
        (path == key(&self.data_dir)).then(|| self.data_dir.clone())
    }

    fn simd(&self) -> SimdFeatures {
        self.simd
    }

    fn os_counts(&self) -> OsCounts {
        // A recorded Linux machine answers only through its files.
        OsCounts::default()
    }
}

/// Writes the sources of the running system in the sample format, for `data_dir`.
pub fn capture(data_dir: &Path) -> String {
    let sources = SystemSources;
    let mut out = String::from("# Captured on real hardware by the hw_ platform test.\n");
    let _ = writeln!(out, "@family {}", sources.family().name());
    let _ = writeln!(out, "@architecture {}", sources.architecture());
    if let Some(product) = PlatformInfo::detect().hardware_model() {
        let _ = writeln!(out, "@product {product}");
    }
    let simd = sources.simd().names().join(" ");
    if !simd.is_empty() {
        let _ = writeln!(out, "@simd {simd}");
    }
    let data_dir = sources
        .canonical(data_dir)
        .unwrap_or_else(|| data_dir.to_path_buf());
    let description = PlatformDescription::detect(&data_dir);
    let _ = writeln!(
        out,
        "# detected: board {}, storage {}",
        description.board().name(),
        description.storage().name()
    );
    let _ = writeln!(out, "@data_dir {}", data_dir.display());
    let mountinfo = sources
        .read_text(Path::new("/proc/self/mountinfo"))
        .unwrap_or_default();
    let mut extra = Vec::new();
    for line in mountinfo.lines() {
        if let Some(device) = line.split(' ').nth(2) {
            let link = format!("/sys/dev/block/{device}");
            if let Some(target) = sources.canonical(Path::new(&link)) {
                let _ = writeln!(out, "@link {link} -> {}", target.display());
                extra.push(target.join("queue/rotational"));
                if let Some(parent) = target.parent() {
                    extra.push(parent.join("queue/rotational"));
                }
            }
        }
    }
    let files = SOURCE_FILES.iter().map(PathBuf::from).chain(extra);
    for path in files {
        if let Some(text) = sources.read_text(&path) {
            let _ = writeln!(out, "=== {}", key(&path));
            out.push_str(&text.replace('\0', "\\0"));
            if !text.ends_with('\n') {
                out.push('\n');
            }
        }
    }
    out
}
