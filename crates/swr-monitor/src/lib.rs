// SPDX-License-Identifier: GPL-3.0-or-later

//! Monitoring (layer 1).
//!
//! Exclusive resource: the system information sources (CPU, memory, temperature, disk).
//!
//! Delivered: the measurement source contract with provenance, the sampling service, the bounded
//! history, the registration point other modules plug their sources into, and the general
//! information source. The individual measurements (CPU, memory, temperature, storage) are
//! sources added by later tasks.

mod error;
mod general;
mod history;
mod history_service;
mod monitor;
mod quality;
mod segment;
mod series;
mod service;
mod source;
mod sources;

pub use error::{ERROR_CODES, MonitorError};
pub use general::{
    GENERAL_ARCHITECTURE, GENERAL_HARDWARE_MODEL, GENERAL_OS, GENERAL_STATE, GENERAL_UPTIME,
    GENERAL_VERSION, GeneralFacts, GeneralSource, StateReader, UptimeReader,
};
pub use history::{History, HistoryPoint};
pub use history_service::{
    Clock, DEFAULT_FLUSH_MINUTES, FlushStatus, LeftOut, LeftOutObserver, LeftOutReason, MAX_FLUSH_MINUTES, MAX_KEEP_DAYS,
    MIN_FLUSH_MINUTES, MetricsHistory, MetricsHistoryService, MetricsInfo, MetricsSettings,
    SettingsSource, system_clock,
};
pub use quality::{
    MAX_PENDING_MINUTES, QUALITY_EXTENSION, QualityMinute, QualityName, QualityPoint, QualityStore,
};
pub use segment::{
    FORMAT_VERSION, FlushBatch, METRICS_DIR, RestoreReport, SEGMENT_EXTENSION, crc32,
};
pub use series::{
    Cell, FINE_POINTS, FINE_STEP, FIVE_POINTS, FIVE_STEP, HistoryAnswer, Latest, MAX_QUERY_NAMES,
    MAX_QUERY_POINTS, MAX_SERIES, MINUTE_POINTS, MINUTE_STEP, MIN_QUERY_POINTS, MetricsStore,
    Period, Point, Query, SERIES_BYTES, Sample, SampleMeta, SeriesHistory, SeriesInfo,
    SeriesMeta, Stats, StoreStats, Summary, Tier,
};
pub use monitor::{
    CPU_LOAD_MEASUREMENT, HISTORY_WINDOW, HistorySeries, MAX_HISTORY_POINTS, MAX_MEASUREMENTS,
    MEMORY_LOAD_MEASUREMENT, MIN_HISTORY_POINTS, MeasurementSnapshot, Monitor, MonitorSettings,
    Snapshot, SourceStatus,
};
pub use service::MonitorService;
pub use source::{
    IntervalGroup, MeasurementKind, MeasurementSource, MeasurementSpec, Provenance, Reading, SourceFailure,
    Thresholds, Value, is_valid_name,
};
pub use sources::{
    CPU_PROCESS, CPU_USAGE, Category, CpuReader, CpuSource, CpuUsage, LinuxThermal, MAX_CORES,
    MAX_VOLUMES, MEMORY_AVAILABLE, MEMORY_PROCESS, MEMORY_TOTAL, MEMORY_USED, MEMORY_USED_PERCENT,
    MemoryReader, MemorySource, MemoryUsage, ProcThreads, STORAGE_HYSTERESIS_PERCENT,
    StorageCategory, StorageSettings, StorageSource, SysinfoCpu, SysinfoMemory, SysinfoVolumes,
    TEMPERATURE_CPU, TEMPERATURE_THROTTLED, THREAD_ROLE_MEASUREMENTS, TemperatureSource, ThermalFs,
    ThreadCpuSource, ThreadReader, ThreadTicks, VolumeInfo, VolumeReader, Walk, WalkBudget,
    core_name, cpu_temperature, next_level, parse_millidegrees, parse_stat, parse_throttled,
    role_of, storage_source, system_sources, volume_mount_name, volume_of, volume_percent_name,
    without_verbatim_prefix,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-monitor", "Monitoring", 1, StandardState::Available)
}

#[cfg(test)]
mod tests;
