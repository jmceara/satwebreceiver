// SPDX-License-Identifier: GPL-3.0-or-later

//! The local sources the platform detection reads, behind a trait so that the parsers run on
//! recorded samples in tests.
//!
//! Only local files and operating system calls: no external command, no network access.

use std::io::Read;
use std::path::{Path, PathBuf};

use super::cpu::SimdFeatures;

/// Largest text read from one source, in bytes. `/proc/cpuinfo` of a large `x86_64` machine is
/// about 1.5 KiB per logical core; anything beyond this limit is not a system file we expect.
pub(crate) const MAX_SOURCE_BYTES: u64 = 1024 * 1024;

/// Family of the operating system, as the detection rules distinguish them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsFamily {
    /// Linux: device tree, `/proc` and `/sys` are read.
    Linux,
    /// Windows: operating system calls only.
    Windows,
    /// Any other system: operating system calls only, and the fallback profile.
    Other,
}

impl OsFamily {
    /// The family of the running system.
    #[must_use]
    pub fn current() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }

    /// Stable name: `linux`, `windows` or `other`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Other => "other",
        }
    }
}

/// Counts the operating system reports through its own calls. Used on systems without `/proc`
/// and when a `/proc` file cannot be read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OsCounts {
    /// Logical cores (hardware threads).
    pub logical_cores: Option<usize>,
    /// Physical cores.
    pub physical_cores: Option<usize>,
    /// Installed memory, in bytes.
    pub total_memory_bytes: Option<u64>,
}

/// What the detection reads. The real implementation is [`SystemSources`]; tests give recorded
/// files and a fixed SIMD answer.
pub trait PlatformSources {
    /// Family of the operating system.
    fn family(&self) -> OsFamily;
    /// CPU architecture of the binary (`x86_64`, `aarch64`).
    fn architecture(&self) -> &'static str;
    /// Text of a local file, at most [`MAX_SOURCE_BYTES`]; `None` when it cannot be read.
    fn read_text(&self, path: &Path) -> Option<String>;
    /// The canonical form of a path (symbolic links resolved); `None` when it does not resolve.
    fn canonical(&self, path: &Path) -> Option<PathBuf>;
    /// SIMD instruction sets the processor offers, detected at run time.
    fn simd(&self) -> SimdFeatures;
    /// Counts from operating system calls.
    fn os_counts(&self) -> OsCounts;
}

/// The running system.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSources;

impl PlatformSources for SystemSources {
    fn family(&self) -> OsFamily {
        OsFamily::current()
    }

    fn architecture(&self) -> &'static str {
        std::env::consts::ARCH
    }

    fn read_text(&self, path: &Path) -> Option<String> {
        let file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_SOURCE_BYTES).read_to_end(&mut bytes).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn canonical(&self, path: &Path) -> Option<PathBuf> {
        std::fs::canonicalize(path).ok()
    }

    fn simd(&self) -> SimdFeatures {
        SimdFeatures::probe()
    }

    fn os_counts(&self) -> OsCounts {
        let mut system = sysinfo::System::new().ok();
        let total_memory_bytes = system.as_mut().and_then(|system| {
            system.refresh_memory();
            Some(system.total_memory()).filter(|bytes| *bytes > 0)
        });
        OsCounts {
            logical_cores: std::thread::available_parallelism().ok().map(usize::from),
            physical_cores: sysinfo::System::physical_core_count()
                .ok()
                .filter(|n| *n > 0),
            total_memory_bytes,
        }
    }
}
