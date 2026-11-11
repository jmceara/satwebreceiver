// SPDX-License-Identifier: GPL-3.0-or-later

//! System and process memory.

use sysinfo::{MemoryRefreshKind, Pid, ProcessRefreshKind, ProcessesToUpdate, RefreshKind, System};

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Installed memory, bytes.
pub const MEMORY_TOTAL: &str = "memory.total_bytes";
/// Memory in use, bytes: the installed memory minus what is available without swapping (the
/// reclaimable cache counts as available).
pub const MEMORY_USED: &str = "memory.used_bytes";
/// Memory available to programs, bytes.
pub const MEMORY_AVAILABLE: &str = "memory.available_bytes";
/// Memory in use, percent of the installed memory. The degradation level also derives from it.
pub const MEMORY_USED_PERCENT: &str = "memory.used_percent";
/// Resident memory of this process, bytes.
pub const MEMORY_PROCESS: &str = "memory.process_bytes";

/// One reading of the memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemoryUsage {
    /// Installed memory, bytes.
    pub total: u64,
    /// Memory available without swapping, bytes.
    pub available: u64,
    /// Resident memory of this process, bytes; `None` when the system does not tell.
    pub process: Option<u64>,
}

/// Where the memory figures come from; tests give recorded values.
pub trait MemoryReader: Send {
    /// A reading.
    ///
    /// # Errors
    /// The system information could not be read.
    fn read(&mut self) -> Result<MemoryUsage, SourceFailure>;
}

/// The memory source.
pub struct MemorySource {
    reader: Box<dyn MemoryReader>,
    thresholds: (f64, f64),
}

impl MemorySource {
    /// A source over `reader`; `thresholds` are the warning and error values of the memory in
    /// use, percent.
    #[must_use]
    pub fn new(reader: Box<dyn MemoryReader>, thresholds: (f64, f64)) -> Self {
        Self { reader, thresholds }
    }
}

impl MeasurementSource for MemorySource {
    fn id(&self) -> &'static str {
        "memory"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(MEMORY_TOTAL, "bytes", false),
            MeasurementSpec::new(MEMORY_USED, "bytes", true),
            MeasurementSpec::new(MEMORY_AVAILABLE, "bytes", true),
            MeasurementSpec::new(MEMORY_USED_PERCENT, "percent", true)
                .with_thresholds(self.thresholds.0, self.thresholds.1),
            MeasurementSpec::new(MEMORY_PROCESS, "bytes", true),
        ]
    }

    #[allow(clippy::cast_precision_loss)]
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let usage = self.reader.read()?;
        // A system that reports no memory is a reader that does not work, not an empty machine.
        if usage.total == 0 {
            return Err(SourceFailure::new(
                "the system reported no installed memory",
            ));
        }
        let available = usage.available.min(usage.total);
        let used = usage.total - available;
        let mut readings = vec![
            Reading::measured(MEMORY_TOTAL, Value::Integer(usage.total)),
            Reading::calculated(MEMORY_USED, Value::Integer(used)),
            Reading::measured(MEMORY_AVAILABLE, Value::Integer(available)),
            Reading::calculated(
                MEMORY_USED_PERCENT,
                Value::Number(used as f64 * 100.0 / usage.total as f64),
            ),
        ];
        if let Some(process) = usage.process {
            readings.push(Reading::measured(MEMORY_PROCESS, Value::Integer(process)));
        }
        Ok(readings)
    }
}

/// The memory figures from `sysinfo`.
pub struct SysinfoMemory {
    system: System,
    pid: Option<Pid>,
}

impl SysinfoMemory {
    /// A reader, or `None` when the system information cannot be started.
    #[must_use]
    pub fn new() -> Option<Self> {
        let system = System::new_with_specifics(
            RefreshKind::nothing().with_memory(MemoryRefreshKind::nothing().with_ram()),
        )
        .ok()?;
        Some(Self {
            system,
            pid: sysinfo::get_current_pid().ok(),
        })
    }
}

impl MemoryReader for SysinfoMemory {
    fn read(&mut self) -> Result<MemoryUsage, SourceFailure> {
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        let process = self.pid.and_then(|pid| {
            self.system.refresh_processes_specifics(
                ProcessesToUpdate::Some(&[pid]),
                true,
                ProcessRefreshKind::nothing().with_memory(),
            );
            self.system.process(pid).map(sysinfo::Process::memory)
        });
        Ok(MemoryUsage {
            total: self.system.total_memory(),
            available: self.system.available_memory(),
            process,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Provenance;

    struct Fixed(Result<MemoryUsage, SourceFailure>);

    impl MemoryReader for Fixed {
        fn read(&mut self) -> Result<MemoryUsage, SourceFailure> {
            self.0.clone()
        }
    }

    fn source(usage: Result<MemoryUsage, SourceFailure>) -> MemorySource {
        MemorySource::new(Box::new(Fixed(usage)), (80.0, 92.0))
    }

    fn find<'a>(readings: &'a [Reading], name: &str) -> &'a Reading {
        readings.iter().find(|r| r.name == name).unwrap()
    }

    // A Raspberry Pi 3 with 1 GiB: 389 MiB available.
    const PI3_TOTAL: u64 = 1_022_881_792;
    const PI3_AVAILABLE: u64 = 407_896_064;

    #[test]
    fn computes_the_used_memory_and_its_percentage_from_the_total_and_the_available() {
        let mut memory = source(Ok(MemoryUsage {
            total: PI3_TOTAL,
            available: PI3_AVAILABLE,
            process: Some(31_457_280),
        }));
        let readings = memory.sample().unwrap();
        assert_eq!(
            find(&readings, MEMORY_USED).value,
            Some(Value::Integer(PI3_TOTAL - PI3_AVAILABLE))
        );
        let Some(Value::Number(percent)) = find(&readings, MEMORY_USED_PERCENT).value else {
            panic!("no percentage");
        };
        assert!((percent - 60.12).abs() < 0.01, "{percent}");
        assert_eq!(
            find(&readings, MEMORY_USED_PERCENT).provenance,
            Provenance::Calculated
        );
        assert_eq!(
            find(&readings, MEMORY_TOTAL).provenance,
            Provenance::Measured
        );
        assert_eq!(
            find(&readings, MEMORY_PROCESS).value,
            Some(Value::Integer(31_457_280))
        );
    }

    #[test]
    fn available_above_the_total_is_clamped() {
        let mut memory = source(Ok(MemoryUsage {
            total: 100,
            available: 250,
            process: None,
        }));
        let readings = memory.sample().unwrap();
        assert_eq!(find(&readings, MEMORY_USED).value, Some(Value::Integer(0)));
        assert!(readings.iter().all(|r| r.name != MEMORY_PROCESS));
    }

    #[test]
    fn no_installed_memory_is_a_failure_not_an_empty_machine() {
        let mut memory = source(Ok(MemoryUsage {
            total: 0,
            available: 0,
            process: None,
        }));
        assert!(memory.sample().is_err());
        let mut memory = source(Err(SourceFailure::new("no meminfo")));
        assert!(memory.sample().is_err());
    }

    #[test]
    fn declares_the_thresholds_on_the_percentage_only() {
        let specs = source(Err(SourceFailure::new("x"))).specs();
        for spec in &specs {
            assert_eq!(
                spec.thresholds.is_some(),
                spec.name == MEMORY_USED_PERCENT,
                "{}",
                spec.name
            );
        }
    }

    #[test]
    fn the_real_reader_reports_memory_of_this_machine() {
        let Some(mut reader) = SysinfoMemory::new() else {
            return;
        };
        let usage = reader.read().unwrap();
        assert!(usage.total > 0);
        assert!(usage.available <= usage.total);
        assert!(usage.process.is_some_and(|bytes| bytes > 0));
    }
}
