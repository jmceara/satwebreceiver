// SPDX-License-Identifier: GPL-3.0-or-later

//! The measured description of the platform: what the profile selection and the API use.

use std::path::Path;

use super::board::{self, Board};
use super::cpu::{self, SimdFeatures};
use super::info::PlatformInfo;
use super::sources::{OsFamily, PlatformSources, SystemSources};
use super::storage::{self, StorageClass};

const DEVICE_TREE_MODEL: &str = "/sys/firmware/devicetree/base/model";
const DEVICE_TREE_COMPATIBLE: &str = "/sys/firmware/devicetree/base/compatible";
const CPUINFO: &str = "/proc/cpuinfo";
const MEMINFO: &str = "/proc/meminfo";

/// Description of the platform, read once at startup. A value that cannot be determined is
/// `None` (or `Unknown`); detection never fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformDescription {
    info: PlatformInfo,
    family: OsFamily,
    board: Board,
    logical_cores: Option<usize>,
    physical_cores: Option<usize>,
    total_memory_bytes: Option<u64>,
    simd: SimdFeatures,
    storage: StorageClass,
}

impl PlatformDescription {
    /// Reads the description of the running system. `data_dir` is the data directory, whose
    /// storage class is determined. Reads files and calls the operating system: call it once at
    /// startup, never from a request handler.
    #[must_use]
    pub fn detect(data_dir: &Path) -> Self {
        Self::from_sources(PlatformInfo::detect(), &SystemSources, data_dir)
    }

    /// Builds the description from the given sources (tests give recorded files).
    #[must_use]
    pub fn from_sources(
        info: PlatformInfo,
        sources: &dyn PlatformSources,
        data_dir: &Path,
    ) -> Self {
        let family = sources.family();
        let architecture = sources.architecture();
        let os = sources.os_counts();
        let (board, cpu, memory, storage) = if family == OsFamily::Linux {
            let model = sources.read_text(Path::new(DEVICE_TREE_MODEL));
            let compatible = sources.read_text(Path::new(DEVICE_TREE_COMPATIBLE));
            let mut board = board::identify(model.as_deref(), compatible.as_deref());
            if board == Board::Unknown && info.hardware_model().is_some() {
                // A PC: the firmware product name identifies it, but no profile depends on it.
                board = Board::Other;
            }
            let cpu = sources
                .read_text(Path::new(CPUINFO))
                .map(|text| cpu::parse_cpuinfo(&text, architecture))
                .unwrap_or_default();
            let memory = sources
                .read_text(Path::new(MEMINFO))
                .and_then(|text| cpu::parse_meminfo(&text));
            (board, cpu, memory, storage::detect(sources, data_dir))
        } else {
            let board = if info.hardware_model().is_some() {
                Board::Other
            } else {
                Board::Unknown
            };
            (board, cpu::CpuInfo::default(), None, StorageClass::Unknown)
        };
        Self {
            info,
            family,
            board,
            logical_cores: cpu.logical.or(os.logical_cores),
            physical_cores: cpu.physical.or(os.physical_cores),
            total_memory_bytes: memory.or(os.total_memory_bytes),
            simd: sources.simd(),
            storage,
        }
    }

    /// A description holding only the identification and the family: every measured value is
    /// unknown until set with the `with_*` methods. For callers that build a description from
    /// known values (tests, fixed configurations).
    #[must_use]
    pub fn from_identification(info: PlatformInfo, family: OsFamily) -> Self {
        Self {
            info,
            family,
            board: Board::Unknown,
            logical_cores: None,
            physical_cores: None,
            total_memory_bytes: None,
            simd: SimdFeatures::default(),
            storage: StorageClass::Unknown,
        }
    }

    /// The same description with this board.
    #[must_use]
    pub fn with_board(mut self, board: Board) -> Self {
        self.board = board;
        self
    }

    /// The same description with these core counts.
    #[must_use]
    pub fn with_cores(mut self, logical: Option<usize>, physical: Option<usize>) -> Self {
        self.logical_cores = logical;
        self.physical_cores = physical;
        self
    }

    /// The same description with this installed memory, in bytes.
    #[must_use]
    pub fn with_memory(mut self, bytes: Option<u64>) -> Self {
        self.total_memory_bytes = bytes;
        self
    }

    /// The same description with these SIMD sets.
    #[must_use]
    pub fn with_simd(mut self, simd: SimdFeatures) -> Self {
        self.simd = simd;
        self
    }

    /// The same description with this storage class.
    #[must_use]
    pub fn with_storage(mut self, storage: StorageClass) -> Self {
        self.storage = storage;
        self
    }

    /// Operating system and hardware model identification.
    #[must_use]
    pub fn info(&self) -> &PlatformInfo {
        &self.info
    }

    /// Family of the operating system.
    #[must_use]
    pub fn family(&self) -> OsFamily {
        self.family
    }

    /// The board.
    #[must_use]
    pub fn board(&self) -> Board {
        self.board
    }

    /// Logical cores (hardware threads).
    #[must_use]
    pub fn logical_cores(&self) -> Option<usize> {
        self.logical_cores
    }

    /// Physical cores.
    #[must_use]
    pub fn physical_cores(&self) -> Option<usize> {
        self.physical_cores
    }

    /// Installed memory, in bytes.
    #[must_use]
    pub fn total_memory_bytes(&self) -> Option<u64> {
        self.total_memory_bytes
    }

    /// SIMD instruction sets detected at run time.
    #[must_use]
    pub fn simd(&self) -> SimdFeatures {
        self.simd
    }

    /// Storage class of the data directory.
    #[must_use]
    pub fn storage(&self) -> StorageClass {
        self.storage
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::sources::OsCounts;
    use std::path::PathBuf;

    struct Windows;

    impl PlatformSources for Windows {
        fn family(&self) -> OsFamily {
            OsFamily::Windows
        }
        fn architecture(&self) -> &'static str {
            "x86_64"
        }
        fn read_text(&self, _: &Path) -> Option<String> {
            Some("garbage".to_owned())
        }
        fn canonical(&self, path: &Path) -> Option<PathBuf> {
            Some(path.to_path_buf())
        }
        fn simd(&self) -> SimdFeatures {
            SimdFeatures {
                sse4_2: true,
                avx2: true,
                ..SimdFeatures::default()
            }
        }
        fn os_counts(&self) -> OsCounts {
            OsCounts {
                logical_cores: Some(16),
                physical_cores: Some(8),
                total_memory_bytes: Some(32 << 30),
            }
        }
    }

    #[test]
    fn windows_uses_operating_system_calls_only() {
        let info = PlatformInfo::new(None, None, "x86_64", Some("Precision 3660".to_owned()));
        let description = PlatformDescription::from_sources(info, &Windows, Path::new("C:\\data"));
        assert_eq!(description.family(), OsFamily::Windows);
        assert_eq!(description.board(), Board::Other);
        assert_eq!(description.logical_cores(), Some(16));
        assert_eq!(description.physical_cores(), Some(8));
        assert_eq!(description.total_memory_bytes(), Some(32 << 30));
        assert_eq!(description.simd().names(), ["sse4.2", "avx2"]);
        assert_eq!(description.storage(), StorageClass::Unknown);
    }

    #[test]
    fn detection_of_the_running_system_never_fails() {
        let description = PlatformDescription::detect(Path::new("."));
        assert_eq!(description.family(), OsFamily::current());
        assert!(description.logical_cores().is_none_or(|n| n > 0));
    }
}
