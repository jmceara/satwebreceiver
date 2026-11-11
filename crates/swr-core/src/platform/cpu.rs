// SPDX-License-Identifier: GPL-3.0-or-later

//! Processor and memory: core counts from `/proc/cpuinfo`, installed memory from
//! `/proc/meminfo`, and the SIMD instruction sets detected at run time.

use std::collections::BTreeSet;

/// SIMD instruction sets relevant to the signal processing, detected at run time (never assumed
/// from the architecture).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct SimdFeatures {
    /// ARM Advanced SIMD (NEON), `aarch64`.
    pub neon: bool,
    /// SSE4.2, `x86_64`.
    pub sse4_2: bool,
    /// AVX2, `x86_64`.
    pub avx2: bool,
    /// AVX-512 Foundation, `x86_64`.
    pub avx512f: bool,
}

impl SimdFeatures {
    /// Asks the processor which instruction sets it offers.
    #[must_use]
    pub fn probe() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            Self {
                neon: false,
                sse4_2: std::arch::is_x86_feature_detected!("sse4.2"),
                avx2: std::arch::is_x86_feature_detected!("avx2"),
                avx512f: std::arch::is_x86_feature_detected!("avx512f"),
            }
        }
        #[cfg(target_arch = "aarch64")]
        {
            Self {
                neon: std::arch::is_aarch64_feature_detected!("neon"),
                ..Self::default()
            }
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            Self::default()
        }
    }

    /// Names of the detected sets, in a fixed order: `neon`, `sse4.2`, `avx2`, `avx512f`.
    #[must_use]
    pub fn names(self) -> Vec<&'static str> {
        [
            (self.neon, "neon"),
            (self.sse4_2, "sse4.2"),
            (self.avx2, "avx2"),
            (self.avx512f, "avx512f"),
        ]
        .into_iter()
        .filter_map(|(present, name)| present.then_some(name))
        .collect()
    }
}

/// Core counts read from `/proc/cpuinfo`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CpuInfo {
    /// Number of `processor` entries.
    pub logical: Option<usize>,
    /// Distinct (`physical id`, `core id`) pairs. ARM kernels publish neither field; the cores of
    /// the supported ARM processors have one thread each, so physical equals logical there.
    pub physical: Option<usize>,
}

/// Parses `/proc/cpuinfo`.
pub(crate) fn parse_cpuinfo(text: &str, architecture: &str) -> CpuInfo {
    let mut logical = 0_usize;
    let mut cores = BTreeSet::new();
    let mut package: Option<&str> = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "processor" if value.trim().parse::<usize>().is_ok() => {
                logical += 1;
                package = None;
            }
            "physical id" => package = Some(value.trim()),
            "core id" => {
                cores.insert((package.unwrap_or(""), value.trim()));
            }
            _ => {}
        }
    }
    let logical = Some(logical).filter(|n| *n > 0);
    let physical = if !cores.is_empty() {
        Some(cores.len())
    } else if architecture == "aarch64" {
        logical
    } else {
        None
    };
    CpuInfo { logical, physical }
}

/// Installed memory from `/proc/meminfo` (`MemTotal`, in KiB), in bytes.
pub(crate) fn parse_meminfo(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let rest = line.strip_prefix("MemTotal:")?;
        let mut parts = rest.split_whitespace();
        let value: u64 = parts.next()?.parse().ok()?;
        match parts.next() {
            Some("kB") => value.checked_mul(1024),
            _ => None,
        }
        .filter(|bytes| *bytes > 0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simd_names_follow_a_fixed_order() {
        let all = SimdFeatures {
            neon: true,
            sse4_2: true,
            avx2: true,
            avx512f: true,
        };
        assert_eq!(all.names(), ["neon", "sse4.2", "avx2", "avx512f"]);
        assert_eq!(SimdFeatures::default().names(), Vec::<&str>::new());
    }

    #[test]
    fn the_probe_never_reports_a_set_of_another_architecture() {
        let found = SimdFeatures::probe();
        if cfg!(target_arch = "x86_64") {
            assert!(!found.neon);
        } else {
            assert!(!found.sse4_2 && !found.avx2 && !found.avx512f);
        }
    }

    #[test]
    fn x86_cores_count_distinct_core_ids_per_package() {
        let text = "processor\t: 0\nphysical id\t: 0\ncore id\t\t: 0\n\n\
                    processor\t: 1\nphysical id\t: 0\ncore id\t\t: 0\n\n\
                    processor\t: 2\nphysical id\t: 1\ncore id\t\t: 0\n\n";
        assert_eq!(
            parse_cpuinfo(text, "x86_64"),
            CpuInfo {
                logical: Some(3),
                physical: Some(2)
            }
        );
    }

    #[test]
    fn x86_without_core_ids_has_no_physical_count() {
        let info = parse_cpuinfo("processor : 0\nprocessor : 1\n", "x86_64");
        assert_eq!(info.logical, Some(2));
        assert_eq!(info.physical, None);
    }

    #[test]
    fn empty_or_garbled_cpuinfo_is_unknown() {
        assert_eq!(parse_cpuinfo("", "aarch64"), CpuInfo::default());
        assert_eq!(
            parse_cpuinfo("processor : x\n:::\n", "aarch64"),
            CpuInfo::default()
        );
    }

    #[test]
    fn meminfo_total_is_converted_to_bytes() {
        assert_eq!(
            parse_meminfo("MemTotal:        3884512 kB\nMemFree: 1 kB\n"),
            Some(3_884_512 * 1024)
        );
        assert_eq!(parse_meminfo("MemTotal: 12\n"), None);
        assert_eq!(parse_meminfo("MemTotal: 0 kB\n"), None);
        assert_eq!(parse_meminfo("MemFree: 5 kB\n"), None);
        assert_eq!(parse_meminfo("MemTotal: 99999999999999999999 kB\n"), None);
    }
}
