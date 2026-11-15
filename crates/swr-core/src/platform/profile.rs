// SPDX-License-Identifier: GPL-3.0-or-later

//! The performance profile catalog, the selection of a profile from the platform description and
//! the operator overrides. Values, units and justifications: `docs/requirements/platforms.md`.
//!
//! The profile is immutable once selected at startup: consumers read their sizing from it and
//! never hard-code it.

use std::collections::BTreeMap;
use std::time::Duration;

use super::board::Board;
use super::description::PlatformDescription;
use super::sources::OsFamily;

/// A profile of the catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileId {
    /// Raspberry Pi 3 (also the fallback for unknown platforms).
    RaspberryPi3,
    /// Raspberry Pi 4.
    RaspberryPi4,
    /// Raspberry Pi 5.
    RaspberryPi5,
    /// Linux `x86_64` computer.
    LinuxComputer,
    /// Windows `x86_64` computer.
    WindowsComputer,
}

impl ProfileId {
    /// Every profile, in catalog order.
    pub const ALL: [Self; 5] = [
        Self::RaspberryPi3,
        Self::RaspberryPi4,
        Self::RaspberryPi5,
        Self::LinuxComputer,
        Self::WindowsComputer,
    ];

    /// Stable name used in the API and the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::RaspberryPi3 => "raspberry_pi_3",
            Self::RaspberryPi4 => "raspberry_pi_4",
            Self::RaspberryPi5 => "raspberry_pi_5",
            Self::LinuxComputer => "linux_computer",
            Self::WindowsComputer => "windows_computer",
        }
    }

    /// Operator-facing name.
    #[must_use]
    pub fn display_name(self) -> &'static str {
        match self {
            Self::RaspberryPi3 => "Raspberry Pi 3",
            Self::RaspberryPi4 => "Raspberry Pi 4",
            Self::RaspberryPi5 => "Raspberry Pi 5",
            Self::LinuxComputer => "Linux computer",
            Self::WindowsComputer => "Windows computer",
        }
    }
}

/// Why a profile was selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionReason {
    /// The board was identified (Raspberry Pi 3, 4 or 5).
    Board,
    /// An `x86_64` computer, by its operating system.
    OperatingSystem,
    /// A Linux ARM64 board that is not identified as one of the profiled boards: the fallback.
    UnknownArm64Board,
    /// Any other platform: the fallback.
    UnsupportedPlatform,
}

impl SelectionReason {
    /// Stable name used in the API and the log.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Board => "board",
            Self::OperatingSystem => "operating_system",
            Self::UnknownArm64Board => "unknown_arm64_board",
            Self::UnsupportedPlatform => "unsupported_platform",
        }
    }

    /// Whether the selection is the conservative fallback.
    #[must_use]
    pub fn is_fallback(self) -> bool {
        matches!(self, Self::UnknownArm64Board | Self::UnsupportedPlatform)
    }
}

/// How a parameter's value is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterKind {
    /// A number with a unit.
    Number,
    /// On (`1`) or off (`0`); written `true` or `false` in the configuration and the API.
    Flag,
}

macro_rules! parameters {
    ($(
        $(#[$doc:meta])*
        $name:ident = $key:literal, $kind:ident, $unit:literal, [$min:literal, $max:literal], $pow2:literal;
    )*) => {
        /// A sizing parameter of the profiles.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Parameter {
            $($(#[$doc])* $name,)*
        }

        impl Parameter {
            /// Every parameter, in catalog order.
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];

            /// Key in the configuration (`processing.profileOverrides`) and the API.
            #[must_use]
            pub fn key(self) -> &'static str {
                match self { $(Self::$name => $key,)* }
            }

            /// How the value is read.
            #[must_use]
            pub fn kind(self) -> ParameterKind {
                match self { $(Self::$name => ParameterKind::$kind,)* }
            }

            /// Unit of the value (`flag` for flags).
            #[must_use]
            pub fn unit(self) -> &'static str {
                match self { $(Self::$name => $unit,)* }
            }

            /// Smallest value an override may set (hard limit).
            #[must_use]
            pub fn minimum(self) -> u32 {
                match self { $(Self::$name => $min,)* }
            }

            /// Largest value an override may set (hard limit).
            #[must_use]
            pub fn maximum(self) -> u32 {
                match self { $(Self::$name => $max,)* }
            }

            /// Whether the value must be a power of two.
            #[must_use]
            pub fn power_of_two(self) -> bool {
                match self { $(Self::$name => $pow2,)* }
            }
        }
    };
}

parameters! {
    /// Samples per acquisition block.
    BlockSizeSamples = "blockSizeSamples", Number, "samples", [1024, 1_048_576], true;
    /// Blocks of the reusable block pool, per streaming device.
    PoolBlockCount = "poolBlockCount", Number, "blocks", [8, 1024], false;
    /// Capacity of the queue from acquisition to the signal segment.
    ProcessingQueueCapacity = "processingQueueCapacity", Number, "blocks", [2, 1024], false;
    /// Capacity of the lossy queue of each tap subscriber (spectrum, IQ recorder).
    TapQueueCapacity = "tapQueueCapacity", Number, "blocks", [1, 256], false;
    /// Capacity of the queue from the signal segment to the decode segment.
    DecodeQueueCapacity = "decodeQueueCapacity", Number, "blocks", [1, 1024], false;
    /// Capacity of the queue from the decode segment to the storage writer.
    ProductQueueCapacity = "productQueueCapacity", Number, "products", [1, 1024], false;
    /// Whether the signal and decode segments of a pipeline share one thread.
    MergePipelineSegments = "mergePipelineSegments", Flag, "flag", [0, 1], false;
    /// Most DSP threads all running pipelines may use together.
    DspWorkerCount = "dspWorkerCount", Number, "threads", [1, 64], false;
    /// Largest FFT size of the spectrum tap.
    FftMaxSize = "fftMaxSize", Number, "bins", [256, 65_536], true;
    /// Highest spectrum frame rate, per device.
    FftMaxFramesPerSecond = "fftMaxFramesPerSecond", Number, "frames_per_second", [1, 60], false;
    /// Image worker threads (thumbnails, enhancement, composition).
    ImageWorkerCount = "imageWorkerCount", Number, "threads", [1, 16], false;
    /// Worker threads of the asynchronous runtime.
    RuntimeWorkerThreads = "runtimeWorkerThreads", Number, "threads", [1, 64], false;
    /// Most threads of the blocking pool of the asynchronous runtime.
    RuntimeBlockingThreads = "runtimeBlockingThreads", Number, "threads", [4, 512], false;
    /// Outgoing queue of one WebSocket client.
    WsClientQueueCapacity = "wsClientQueueCapacity", Number, "messages", [8, 1024], false;
    /// Sampling interval of the system monitoring.
    MonitoringIntervalMs = "monitoringIntervalMs", Number, "ms", [500, 60_000], false;
    /// Shortest interval between two updates of a state channel of the interface.
    InterfaceUpdateIntervalMs = "interfaceUpdateIntervalMs", Number, "ms", [250, 10_000], false;
    /// CPU usage from which the dashboard shows a warning.
    CpuWarningPercent = "cpuWarningPercent", Number, "percent", [50, 99], false;
    /// CPU usage from which the dashboard shows an error.
    CpuErrorPercent = "cpuErrorPercent", Number, "percent", [60, 100], false;
    /// Memory in use from which the dashboard shows a warning.
    MemoryWarningPercent = "memoryWarningPercent", Number, "percent", [50, 99], false;
    /// Memory in use from which the dashboard shows an error.
    MemoryErrorPercent = "memoryErrorPercent", Number, "percent", [60, 100], false;
    /// Temperature from which the dashboard shows a warning.
    TemperatureWarningCelsius = "temperatureWarningCelsius", Number, "celsius", [40, 100], false;
    /// Temperature from which the dashboard shows an error.
    TemperatureErrorCelsius = "temperatureErrorCelsius", Number, "celsius", [50, 110], false;
    /// Used space of a volume from which the dashboard shows a warning.
    StorageWarningPercent = "storageWarningPercent", Number, "percent", [50, 99], false;
    /// Used space of a volume from which the dashboard shows an error.
    StorageErrorPercent = "storageErrorPercent", Number, "percent", [60, 100], false;
    /// Load from which the `Elevated` degradation level applies.
    DegradationElevatedPercent = "degradationElevatedPercent", Number, "percent", [40, 74], false;
    /// Load from which the `High` degradation level applies.
    DegradationHighPercent = "degradationHighPercent", Number, "percent", [75, 89], false;
    /// Load from which the `Critical` degradation level applies.
    DegradationCriticalPercent = "degradationCriticalPercent", Number, "percent", [90, 99], false;
    /// Read connections of the database, each on its own thread (the writer is one more).
    DatabaseReadConnections = "databaseReadConnections", Number, "connections", [1, 16], false;
    /// Capacity of each request queue of the database (reads, writes).
    DatabaseQueueCapacity = "databaseQueueCapacity", Number, "requests", [1, 1024], false;
}

/// Number of parameters.
const COUNT: usize = 29;
const _: () = assert!(Parameter::ALL.len() == COUNT);

impl Parameter {
    /// The parameter with the given key (exact match).
    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.key() == key)
    }

    /// Checks a value against the hard limits.
    ///
    /// # Errors
    /// The limit the value breaks.
    pub fn check(self, value: u32) -> Result<(), LimitError> {
        if value < self.minimum() || value > self.maximum() {
            Err(LimitError::OutOfRange {
                minimum: self.minimum(),
                maximum: self.maximum(),
            })
        } else if self.power_of_two() && !value.is_power_of_two() {
            Err(LimitError::NotPowerOfTwo)
        } else {
            Ok(())
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// A value outside the hard limits of its parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LimitError {
    /// Below the minimum or above the maximum.
    OutOfRange {
        /// Smallest accepted value.
        minimum: u32,
        /// Largest accepted value.
        maximum: u32,
    },
    /// Not a power of two where one is required.
    NotPowerOfTwo,
}

/// Operator overrides of individual parameters, each inside its hard limits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileOverrides {
    values: BTreeMap<Parameter, u32>,
}

impl ProfileOverrides {
    /// No override.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets an override.
    ///
    /// # Errors
    /// The limit the value breaks; nothing is set then.
    pub fn set(&mut self, parameter: Parameter, value: u32) -> Result<(), LimitError> {
        parameter.check(value)?;
        self.values.insert(parameter, value);
        Ok(())
    }

    /// The override of a parameter.
    #[must_use]
    pub fn get(&self, parameter: Parameter) -> Option<u32> {
        self.values.get(&parameter).copied()
    }

    /// Every override, in catalog order.
    pub fn iter(&self) -> impl Iterator<Item = (Parameter, u32)> + '_ {
        self.values.iter().map(|(p, v)| (*p, *v))
    }

    /// Whether there is no override.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Number of overrides.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }
}

/// Logical cores assumed when the count is unknown: the smallest count of a supported computer.
const UNKNOWN_CORES: usize = 2;

/// The selected profile: catalog values, overrides applied on top. Immutable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerformanceProfile {
    id: ProfileId,
    reason: SelectionReason,
    profile_values: [u32; COUNT],
    overrides: ProfileOverrides,
}

impl PerformanceProfile {
    /// Selects the profile of a platform: an identified Raspberry Pi gets its own; an unknown
    /// Linux ARM64 board gets the Raspberry Pi 3 values (never those of a larger board); an
    /// `x86_64` Linux or Windows system gets the computer profile; anything else the fallback.
    #[must_use]
    pub fn select(description: &PlatformDescription) -> Self {
        let architecture = description.info().architecture();
        let (id, reason) = match (description.family(), architecture, description.board()) {
            (OsFamily::Linux, "aarch64", Board::RaspberryPi3) => {
                (ProfileId::RaspberryPi3, SelectionReason::Board)
            }
            (OsFamily::Linux, "aarch64", Board::RaspberryPi4) => {
                (ProfileId::RaspberryPi4, SelectionReason::Board)
            }
            (OsFamily::Linux, "aarch64", Board::RaspberryPi5) => {
                (ProfileId::RaspberryPi5, SelectionReason::Board)
            }
            (OsFamily::Linux, "aarch64", _) => {
                (ProfileId::RaspberryPi3, SelectionReason::UnknownArm64Board)
            }
            (OsFamily::Linux, "x86_64", _) => {
                (ProfileId::LinuxComputer, SelectionReason::OperatingSystem)
            }
            (OsFamily::Windows, "x86_64", _) => {
                (ProfileId::WindowsComputer, SelectionReason::OperatingSystem)
            }
            _ => (
                ProfileId::RaspberryPi3,
                SelectionReason::UnsupportedPlatform,
            ),
        };
        Self::catalog(id, reason, description.logical_cores())
    }

    /// The catalog values of a profile. The computer profiles scale some values with the logical
    /// core count (an unknown count counts as 2).
    #[must_use]
    pub fn catalog(id: ProfileId, reason: SelectionReason, logical_cores: Option<usize>) -> Self {
        let cores =
            u32::try_from(logical_cores.unwrap_or(UNKNOWN_CORES).max(1)).unwrap_or(u32::MAX);
        let per = |divisor: u32, low: u32, high: u32| (cores / divisor).clamp(low, high);
        // Order: the order of `Parameter::ALL`.
        let profile_values = match id {
            ProfileId::RaspberryPi3 => [
                16_384, 32, 16, 2, 8, 16, 1, 1, 4096, 10, 1, 1, 8, 32, 5000, 500, 80, 95, 80, 92,
                70, 80, 80, 92, 60, 75, 90, 1, 16,
            ],
            ProfileId::RaspberryPi4 => [
                32_768, 64, 32, 4, 16, 32, 0, 2, 8192, 20, 2, 2, 16, 64, 2000, 250, 80, 95, 80, 92,
                70, 80, 85, 95, 65, 80, 92, 2, 32,
            ],
            ProfileId::RaspberryPi5 => [
                65_536, 96, 48, 4, 16, 32, 0, 3, 16_384, 25, 2, 2, 16, 64, 1000, 250, 80, 95, 80,
                92, 70, 80, 85, 95, 70, 80, 95, 2, 32,
            ],
            ProfileId::LinuxComputer | ProfileId::WindowsComputer => [
                65_536,
                128,
                64,
                8,
                32,
                64,
                0,
                per(2, 1, 8),
                65_536,
                30,
                per(4, 1, 4),
                per(2, 1, 4),
                32,
                64,
                1000,
                250,
                85,
                95,
                85,
                95,
                75,
                90,
                85,
                95,
                70,
                80,
                95,
                per(2, 1, 4),
                64,
            ],
        };
        Self {
            id,
            reason,
            profile_values,
            overrides: ProfileOverrides::new(),
        }
    }

    /// The same profile with the overrides applied. Called once, at startup.
    #[must_use]
    pub fn with_overrides(mut self, overrides: &ProfileOverrides) -> Self {
        self.overrides = overrides.clone();
        self
    }

    /// The profile.
    #[must_use]
    pub fn id(&self) -> ProfileId {
        self.id
    }

    /// Why it was selected.
    #[must_use]
    pub fn reason(&self) -> SelectionReason {
        self.reason
    }

    /// Whether it is the conservative fallback.
    #[must_use]
    pub fn is_fallback(&self) -> bool {
        self.reason.is_fallback()
    }

    /// The effective value: the override when there is one, the profile value otherwise.
    #[must_use]
    pub fn value(&self, parameter: Parameter) -> u32 {
        self.overrides
            .get(parameter)
            .unwrap_or_else(|| self.profile_value(parameter))
    }

    /// The value of the profile, before overrides.
    #[must_use]
    pub fn profile_value(&self, parameter: Parameter) -> u32 {
        self.profile_values[parameter.index()]
    }

    /// The effective value as a count (`usize`).
    #[must_use]
    pub fn count(&self, parameter: Parameter) -> usize {
        usize::try_from(self.value(parameter)).unwrap_or(usize::MAX)
    }

    /// The effective value of a flag.
    #[must_use]
    pub fn flag(&self, parameter: Parameter) -> bool {
        self.value(parameter) != 0
    }

    /// The effective value of a millisecond parameter as a duration.
    #[must_use]
    pub fn duration(&self, parameter: Parameter) -> Duration {
        Duration::from_millis(u64::from(self.value(parameter)))
    }

    /// Whether the effective value comes from an override.
    #[must_use]
    pub fn is_overridden(&self, parameter: Parameter) -> bool {
        self.overrides.get(parameter).is_some()
    }

    /// Whether the profile value is an estimate not yet measured on the target (Phase 13). Every
    /// value of the catalog is an estimate until the validation campaigns replace it.
    #[must_use]
    pub fn is_estimate(&self, _parameter: Parameter) -> bool {
        true
    }

    /// The overrides in effect.
    #[must_use]
    pub fn overrides(&self) -> &ProfileOverrides {
        &self.overrides
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_are_unique() {
        for parameter in Parameter::ALL {
            assert_eq!(Parameter::from_key(parameter.key()), Some(*parameter));
        }
        assert_eq!(Parameter::from_key("BlockSizeSamples"), None);
        assert_eq!(Parameter::from_key(""), None);
    }

    #[test]
    fn every_catalog_value_is_inside_its_hard_limits() {
        for id in ProfileId::ALL {
            for cores in [None, Some(1), Some(2), Some(4), Some(16), Some(256)] {
                let profile = PerformanceProfile::catalog(id, SelectionReason::Board, cores);
                for parameter in Parameter::ALL {
                    let value = profile.value(*parameter);
                    assert_eq!(
                        parameter.check(value),
                        Ok(()),
                        "{} {} = {value}",
                        id.name(),
                        parameter.key()
                    );
                    if parameter.kind() == ParameterKind::Flag {
                        assert!(value <= 1);
                    }
                }
            }
        }
    }

    #[test]
    fn smaller_boards_never_get_larger_values() {
        let value =
            |id, p| PerformanceProfile::catalog(id, SelectionReason::Board, Some(4)).value(p);
        for parameter in [
            Parameter::BlockSizeSamples,
            Parameter::PoolBlockCount,
            Parameter::ProcessingQueueCapacity,
            Parameter::DspWorkerCount,
            Parameter::FftMaxSize,
            Parameter::FftMaxFramesPerSecond,
            Parameter::RuntimeBlockingThreads,
        ] {
            assert!(
                value(ProfileId::RaspberryPi3, parameter)
                    <= value(ProfileId::RaspberryPi4, parameter)
            );
            assert!(
                value(ProfileId::RaspberryPi4, parameter)
                    <= value(ProfileId::RaspberryPi5, parameter)
            );
        }
    }

    #[test]
    fn degradation_thresholds_are_ordered_in_every_profile() {
        for id in ProfileId::ALL {
            let p = PerformanceProfile::catalog(id, SelectionReason::Board, None);
            assert!(
                p.value(Parameter::DegradationElevatedPercent)
                    < p.value(Parameter::DegradationHighPercent)
                    && p.value(Parameter::DegradationHighPercent)
                        < p.value(Parameter::DegradationCriticalPercent)
            );
        }
        // The hard limits are disjoint, so any combination of overrides stays ordered.
        assert!(
            Parameter::DegradationElevatedPercent.maximum()
                < Parameter::DegradationHighPercent.minimum()
        );
        assert!(
            Parameter::DegradationHighPercent.maximum()
                < Parameter::DegradationCriticalPercent.minimum()
        );
    }

    #[test]
    fn computer_values_scale_with_the_cores() {
        let workers = |cores| {
            PerformanceProfile::catalog(
                ProfileId::LinuxComputer,
                SelectionReason::OperatingSystem,
                cores,
            )
            .value(Parameter::RuntimeWorkerThreads)
        };
        assert_eq!(workers(Some(1)), 1);
        assert_eq!(workers(None), 1);
        assert_eq!(workers(Some(6)), 3);
        assert_eq!(workers(Some(64)), 4);
        let dsp = PerformanceProfile::catalog(
            ProfileId::WindowsComputer,
            SelectionReason::OperatingSystem,
            Some(32),
        );
        assert_eq!(dsp.value(Parameter::DspWorkerCount), 8);
        assert_eq!(dsp.value(Parameter::ImageWorkerCount), 4);
    }

    #[test]
    fn limits_reject_out_of_range_and_non_powers_of_two() {
        assert_eq!(
            Parameter::FftMaxSize.check(128),
            Err(LimitError::OutOfRange {
                minimum: 256,
                maximum: 65_536
            })
        );
        assert_eq!(
            Parameter::FftMaxSize.check(3000),
            Err(LimitError::NotPowerOfTwo)
        );
        assert_eq!(Parameter::FftMaxSize.check(2048), Ok(()));
        assert!(Parameter::PoolBlockCount.check(1025).is_err());
        let mut overrides = ProfileOverrides::new();
        assert!(overrides.set(Parameter::PoolBlockCount, 7).is_err());
        assert!(overrides.is_empty());
    }

    #[test]
    fn overrides_replace_only_their_parameters() {
        let mut overrides = ProfileOverrides::new();
        overrides.set(Parameter::FftMaxSize, 2048).unwrap();
        overrides.set(Parameter::MergePipelineSegments, 0).unwrap();
        let profile =
            PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None)
                .with_overrides(&overrides);
        assert_eq!(profile.value(Parameter::FftMaxSize), 2048);
        assert_eq!(profile.profile_value(Parameter::FftMaxSize), 4096);
        assert!(profile.is_overridden(Parameter::FftMaxSize));
        assert!(!profile.flag(Parameter::MergePipelineSegments));
        assert!(!profile.is_overridden(Parameter::PoolBlockCount));
        assert_eq!(profile.value(Parameter::PoolBlockCount), 32);
        assert_eq!(
            profile.duration(Parameter::MonitoringIntervalMs),
            Duration::from_secs(5)
        );
        assert_eq!(profile.overrides().len(), 2);
    }
}
