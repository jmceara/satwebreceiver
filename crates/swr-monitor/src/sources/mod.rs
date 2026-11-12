// SPDX-License-Identifier: GPL-3.0-or-later

//! The measurement sources of the host: CPU, memory and temperature (task 032).

mod cpu;
mod memory;
mod storage;
mod temperature;
mod threads;

pub use cpu::{
    CPU_PROCESS, CPU_USAGE, CpuReader, CpuSource, CpuUsage, MAX_CORES, SysinfoCpu, core_name,
};
pub use memory::{
    MEMORY_AVAILABLE, MEMORY_PROCESS, MEMORY_TOTAL, MEMORY_USED, MEMORY_USED_PERCENT, MemoryReader,
    MemorySource, MemoryUsage, SysinfoMemory,
};
pub use storage::{
    Category, MAX_VOLUMES, STORAGE_HYSTERESIS_PERCENT, StorageCategory, StorageSettings,
    StorageSource, SysinfoVolumes, VolumeInfo, VolumeReader, Walk, WalkBudget, next_level,
    volume_mount_name, volume_of, volume_percent_name, without_verbatim_prefix,
};
pub use temperature::{
    LinuxThermal, TEMPERATURE_CPU, TEMPERATURE_THROTTLED, TemperatureSource, ThermalFs,
    cpu_temperature, parse_millidegrees, parse_throttled,
};
pub use threads::{
    ProcThreads, THREAD_ROLE_MEASUREMENTS, ThreadCpuSource, ThreadReader, ThreadTicks, parse_stat,
    role_of,
};

use std::path::PathBuf;

use swr_core::{EventBus, Parameter, PerformanceProfile, StorageThresholdCrossed};

use crate::source::MeasurementSource;

/// The sources of the running system, with the thresholds of the performance profile (and its
/// overrides). A reader that cannot start (the system information is not available) is left out:
/// its measurements do not exist, they are not invented.
#[must_use]
pub fn system_sources(profile: &PerformanceProfile) -> Vec<Box<dyn MeasurementSource>> {
    let pair = |warning: Parameter, error: Parameter| {
        (
            f64::from(profile.value(warning)),
            f64::from(profile.value(error)),
        )
    };
    let mut sources: Vec<Box<dyn MeasurementSource>> = Vec::new();
    if let Some(reader) = SysinfoCpu::new() {
        sources.push(Box::new(CpuSource::new(
            Box::new(reader),
            pair(Parameter::CpuWarningPercent, Parameter::CpuErrorPercent),
        )));
    }
    if let Some(reader) = SysinfoMemory::new() {
        sources.push(Box::new(MemorySource::new(
            Box::new(reader),
            pair(
                Parameter::MemoryWarningPercent,
                Parameter::MemoryErrorPercent,
            ),
        )));
    }
    sources.push(Box::new(TemperatureSource::new(
        Box::new(LinuxThermal),
        pair(
            Parameter::TemperatureWarningCelsius,
            Parameter::TemperatureErrorCelsius,
        ),
    )));
    // CPU time per thread role (task 066): `unavailable` where `/proc/self/task` does not exist.
    sources.push(Box::new(ThreadCpuSource::new(Box::new(ProcThreads::new()))));
    sources
}

/// The storage source: the volumes that hold `roots` and the space used by each category, with the
/// thresholds of the profile. `None` when the system cannot list its volumes or no directory is
/// configured. Crossing a threshold publishes on `events`.
#[must_use]
pub fn storage_source(
    profile: &PerformanceProfile,
    roots: &[PathBuf],
    categories: Vec<StorageCategory>,
    events: Option<EventBus<StorageThresholdCrossed>>,
) -> Option<Box<dyn MeasurementSource>> {
    if roots.is_empty() {
        return None;
    }
    let thresholds = (
        f64::from(profile.value(Parameter::StorageWarningPercent)),
        f64::from(profile.value(Parameter::StorageErrorPercent)),
    );
    let reader = SysinfoVolumes::new()?;
    Some(Box::new(StorageSource::new(
        Box::new(reader),
        roots,
        categories,
        StorageSettings::new(thresholds),
        events,
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_core::{ProfileId, ProfileOverrides, SelectionReason};

    fn thresholds(sources: &[Box<dyn MeasurementSource>], name: &str) -> Option<(f64, f64)> {
        sources
            .iter()
            .flat_map(|s| s.specs())
            .find(|spec| spec.name == name)
            .and_then(|spec| spec.thresholds)
            .map(|t| (t.warning, t.error))
    }

    #[test]
    fn the_thresholds_come_from_the_profile_and_follow_its_overrides() {
        let profile =
            PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, Some(4));
        let sources = system_sources(&profile);
        assert_eq!(thresholds(&sources, CPU_USAGE), Some((80.0, 95.0)));
        assert_eq!(
            thresholds(&sources, MEMORY_USED_PERCENT),
            Some((80.0, 92.0))
        );
        assert_eq!(thresholds(&sources, TEMPERATURE_CPU), Some((70.0, 80.0)));

        let mut overrides = ProfileOverrides::new();
        overrides
            .set(Parameter::TemperatureWarningCelsius, 60)
            .unwrap();
        overrides
            .set(Parameter::TemperatureErrorCelsius, 75)
            .unwrap();
        let sources = system_sources(&profile.with_overrides(&overrides));
        assert_eq!(thresholds(&sources, TEMPERATURE_CPU), Some((60.0, 75.0)));
    }

    #[test]
    fn the_names_of_every_source_are_valid_and_unique() {
        let profile = PerformanceProfile::catalog(
            ProfileId::LinuxComputer,
            SelectionReason::OperatingSystem,
            Some(8),
        );
        let mut names: Vec<_> = system_sources(&profile)
            .iter()
            .flat_map(|s| s.specs())
            .map(|spec| spec.name)
            .collect();
        assert!(names.iter().all(|n| crate::is_valid_name(n)));
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
    }
}
