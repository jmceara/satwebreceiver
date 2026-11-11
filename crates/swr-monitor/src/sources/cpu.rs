// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU usage: the whole system, each core and this process, computed from two consecutive
//! readings of the operating system counters.

use std::time::Instant;

use sysinfo::{
    CpuRefreshKind, MINIMUM_CPU_UPDATE_INTERVAL, Pid, ProcessRefreshKind, ProcessesToUpdate,
    RefreshKind, System,
};

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Name of the usage of the whole system, percent. The degradation level is derived from it.
pub const CPU_USAGE: &str = "cpu.usage_percent";
/// Name of the share of the total CPU capacity this process uses, percent.
pub const CPU_PROCESS: &str = "cpu.process_percent";

/// Most cores reported individually; further cores count in the total only.
pub const MAX_CORES: usize = 64;

/// Names of the per-core measurements, fixed so that a reading can use `&'static str`.
const CORE_NAMES: [&str; MAX_CORES] = [
    "cpu.core0_percent",
    "cpu.core1_percent",
    "cpu.core2_percent",
    "cpu.core3_percent",
    "cpu.core4_percent",
    "cpu.core5_percent",
    "cpu.core6_percent",
    "cpu.core7_percent",
    "cpu.core8_percent",
    "cpu.core9_percent",
    "cpu.core10_percent",
    "cpu.core11_percent",
    "cpu.core12_percent",
    "cpu.core13_percent",
    "cpu.core14_percent",
    "cpu.core15_percent",
    "cpu.core16_percent",
    "cpu.core17_percent",
    "cpu.core18_percent",
    "cpu.core19_percent",
    "cpu.core20_percent",
    "cpu.core21_percent",
    "cpu.core22_percent",
    "cpu.core23_percent",
    "cpu.core24_percent",
    "cpu.core25_percent",
    "cpu.core26_percent",
    "cpu.core27_percent",
    "cpu.core28_percent",
    "cpu.core29_percent",
    "cpu.core30_percent",
    "cpu.core31_percent",
    "cpu.core32_percent",
    "cpu.core33_percent",
    "cpu.core34_percent",
    "cpu.core35_percent",
    "cpu.core36_percent",
    "cpu.core37_percent",
    "cpu.core38_percent",
    "cpu.core39_percent",
    "cpu.core40_percent",
    "cpu.core41_percent",
    "cpu.core42_percent",
    "cpu.core43_percent",
    "cpu.core44_percent",
    "cpu.core45_percent",
    "cpu.core46_percent",
    "cpu.core47_percent",
    "cpu.core48_percent",
    "cpu.core49_percent",
    "cpu.core50_percent",
    "cpu.core51_percent",
    "cpu.core52_percent",
    "cpu.core53_percent",
    "cpu.core54_percent",
    "cpu.core55_percent",
    "cpu.core56_percent",
    "cpu.core57_percent",
    "cpu.core58_percent",
    "cpu.core59_percent",
    "cpu.core60_percent",
    "cpu.core61_percent",
    "cpu.core62_percent",
    "cpu.core63_percent",
];

/// The name of the measurement of core `index`, `None` beyond [`MAX_CORES`].
#[must_use]
pub fn core_name(index: usize) -> Option<&'static str> {
    CORE_NAMES.get(index).copied()
}

/// One reading of the CPU usage, all in percent of the capacity of what they describe.
#[derive(Debug, Clone, PartialEq)]
pub struct CpuUsage {
    /// The whole system.
    pub total_percent: f64,
    /// Each core, in the order of the system.
    pub cores: Vec<f64>,
    /// The share of the total capacity this process uses; `None` when the system does not tell.
    pub process_percent: Option<f64>,
}

/// Where the CPU usage comes from; tests give recorded values.
pub trait CpuReader: Send {
    /// Number of cores, fixed.
    fn core_count(&self) -> usize;

    /// The usage since the previous call. `Ok(None)` while the reader has no previous reading to
    /// compare with (right after the start): the measurements are `unavailable`, never zero.
    ///
    /// # Errors
    /// The system information could not be read.
    fn read(&mut self) -> Result<Option<CpuUsage>, SourceFailure>;
}

/// The CPU source.
pub struct CpuSource {
    reader: Box<dyn CpuReader>,
    cores: usize,
    thresholds: (f64, f64),
}

impl CpuSource {
    /// A source over `reader`; `thresholds` are the warning and error values of the usage.
    #[must_use]
    pub fn new(reader: Box<dyn CpuReader>, thresholds: (f64, f64)) -> Self {
        let cores = reader.core_count().min(MAX_CORES);
        Self {
            reader,
            cores,
            thresholds,
        }
    }
}

impl MeasurementSource for CpuSource {
    fn id(&self) -> &'static str {
        "cpu"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        let mut specs = vec![
            MeasurementSpec::new(CPU_USAGE, "percent", true)
                .with_thresholds(self.thresholds.0, self.thresholds.1),
            MeasurementSpec::new(CPU_PROCESS, "percent", true),
        ];
        specs.extend(
            CORE_NAMES
                .iter()
                .take(self.cores)
                .map(|name| MeasurementSpec::new(name, "percent", true)),
        );
        specs
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let Some(usage) = self.reader.read()? else {
            // Warming up: nothing to compare with yet. Missing readings are unavailable.
            return Ok(Vec::new());
        };
        let mut readings = vec![Reading::calculated(
            CPU_USAGE,
            Value::Number(clamp_percent(usage.total_percent)),
        )];
        if let Some(process) = usage.process_percent {
            readings.push(Reading::calculated(
                CPU_PROCESS,
                Value::Number(clamp_percent(process)),
            ));
        }
        for (name, core) in CORE_NAMES.iter().zip(&usage.cores).take(self.cores) {
            readings.push(Reading::calculated(
                name,
                Value::Number(clamp_percent(*core)),
            ));
        }
        Ok(readings)
    }
}

fn clamp_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, 100.0)
    } else {
        0.0
    }
}

/// The CPU usage from `sysinfo`: one `System` kept between samples, because the usage is the
/// difference between two readings.
pub struct SysinfoCpu {
    system: System,
    pid: Option<Pid>,
    cores: usize,
    last: Instant,
}

impl SysinfoCpu {
    /// A reader, or `None` when the system information cannot be started. The counters are read
    /// once here, so that the first sample after the minimum interval has a base to compare with.
    #[must_use]
    pub fn new() -> Option<Self> {
        let mut system = System::new_with_specifics(
            RefreshKind::nothing().with_cpu(CpuRefreshKind::nothing().with_usage()),
        )
        .ok()?;
        system.refresh_cpu_usage();
        let pid = sysinfo::get_current_pid().ok();
        if let Some(pid) = pid {
            system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_cpu(),
            );
        }
        let cores = system.cpus().len().max(1);
        Some(Self {
            system,
            pid,
            cores,
            last: Instant::now(),
        })
    }
}

impl CpuReader for SysinfoCpu {
    fn core_count(&self) -> usize {
        self.cores
    }

    fn read(&mut self) -> Result<Option<CpuUsage>, SourceFailure> {
        // Readings closer than the minimum interval would repeat the previous values.
        if self.last.elapsed() < MINIMUM_CPU_UPDATE_INTERVAL {
            return Ok(None);
        }
        self.last = Instant::now();
        self.system.refresh_cpu_usage();
        let process = self.pid.and_then(|pid| {
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_cpu(),
            );
            // The usage of a process is in percent of one core; the total capacity is all cores.
            #[allow(clippy::cast_precision_loss)]
            let cores = self.cores as f64;
            self.system
                .process(pid)
                .map(|p| f64::from(p.cpu_usage()) / cores)
        });
        Ok(Some(CpuUsage {
            total_percent: f64::from(self.system.global_cpu_usage()),
            cores: self
                .system
                .cpus()
                .iter()
                .map(|cpu| f64::from(cpu.usage()))
                .collect(),
            process_percent: process,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Provenance;
    use std::time::Duration;

    type Script = Vec<Result<Option<CpuUsage>, SourceFailure>>;

    struct Scripted {
        cores: usize,
        readings: Script,
    }

    impl CpuReader for Scripted {
        fn core_count(&self) -> usize {
            self.cores
        }
        fn read(&mut self) -> Result<Option<CpuUsage>, SourceFailure> {
            self.readings.remove(0)
        }
    }

    fn source(cores: usize, readings: Script) -> CpuSource {
        CpuSource::new(Box::new(Scripted { cores, readings }), (80.0, 95.0))
    }

    fn usage(total: f64, cores: &[f64], process: Option<f64>) -> CpuUsage {
        CpuUsage {
            total_percent: total,
            cores: cores.to_vec(),
            process_percent: process,
        }
    }

    #[test]
    fn declares_the_total_the_process_and_one_measurement_per_core_with_thresholds() {
        let specs = source(4, vec![]).specs();
        let names: Vec<_> = specs.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "cpu.usage_percent",
                "cpu.process_percent",
                "cpu.core0_percent",
                "cpu.core1_percent",
                "cpu.core2_percent",
                "cpu.core3_percent"
            ]
        );
        let total = specs[0].thresholds.unwrap();
        assert_eq!((total.warning, total.error), (80.0, 95.0));
        assert!(specs[2].thresholds.is_none());
        assert!(specs.iter().all(|s| s.history && s.unit == "percent"));
    }

    #[test]
    fn the_core_names_are_unique_well_formed_and_bounded() {
        assert_eq!(core_name(0), Some("cpu.core0_percent"));
        assert_eq!(core_name(63), Some("cpu.core63_percent"));
        assert_eq!(core_name(64), None);
        let mut names = CORE_NAMES.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), MAX_CORES);
        assert!(CORE_NAMES.iter().all(|n| crate::is_valid_name(n)));
    }

    #[test]
    fn reports_calculated_values_for_each_core() {
        let mut cpu = source(2, vec![Ok(Some(usage(37.5, &[20.0, 55.0], Some(4.25))))]);
        let readings = cpu.sample().unwrap();
        let get = |name: &str| readings.iter().find(|r| r.name == name).unwrap();
        assert_eq!(get("cpu.usage_percent").value, Some(Value::Number(37.5)));
        assert_eq!(get("cpu.usage_percent").provenance, Provenance::Calculated);
        assert_eq!(get("cpu.process_percent").value, Some(Value::Number(4.25)));
        assert_eq!(get("cpu.core1_percent").value, Some(Value::Number(55.0)));
    }

    #[test]
    fn while_warming_up_there_is_no_reading_not_a_zero() {
        let mut cpu = source(2, vec![Ok(None)]);
        assert_eq!(cpu.sample().unwrap(), Vec::new());
    }

    #[test]
    fn a_process_the_system_does_not_report_is_left_out() {
        let mut cpu = source(1, vec![Ok(Some(usage(10.0, &[10.0], None)))]);
        let readings = cpu.sample().unwrap();
        assert!(readings.iter().all(|r| r.name != "cpu.process_percent"));
    }

    #[test]
    fn values_are_kept_inside_zero_and_one_hundred() {
        let mut cpu = source(1, vec![Ok(Some(usage(180.0, &[f64::NAN], Some(-3.0))))]);
        let readings = cpu.sample().unwrap();
        let values: Vec<_> = readings.iter().map(|r| r.value.clone().unwrap()).collect();
        assert_eq!(
            values,
            [Value::Number(100.0), Value::Number(0.0), Value::Number(0.0)]
        );
    }

    #[test]
    fn a_failing_reader_is_an_error_of_the_source() {
        let mut cpu = source(1, vec![Err(SourceFailure::new("no counters"))]);
        assert!(cpu.sample().is_err());
    }

    #[test]
    fn cores_beyond_the_limit_count_in_the_total_only() {
        let source = source(MAX_CORES + 8, vec![]);
        assert_eq!(source.specs().len(), MAX_CORES + 2);
    }

    #[test]
    fn the_real_reader_reports_usage_between_zero_and_one_hundred() {
        let Some(mut reader) = SysinfoCpu::new() else {
            return;
        };
        assert!(reader.core_count() >= 1);
        // Too soon after the start: warming up.
        assert_eq!(reader.read().unwrap(), None);
        std::thread::sleep(MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(100));
        let usage = reader.read().unwrap().unwrap();
        assert!((0.0..=100.0).contains(&usage.total_percent));
        assert_eq!(usage.cores.len(), reader.core_count());
    }
}
