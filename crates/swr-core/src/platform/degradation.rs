// SPDX-License-Identifier: GPL-3.0-or-later

//! Controlled degradation contract: the priority order of the specification as levels that
//! consumers query (`docs/architecture/data-flow.md#controlled-degradation`).
//!
//! A single controller turns the load signal into a level; consumers read the level from a shared
//! [`DegradationState`] (one atomic load) and apply the treatment of their priority in their own
//! tasks. Acquisition and the reception buffers are never degraded.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use super::profile::{Parameter, PerformanceProfile};

/// What a piece of work is, in the priority order of the specification (first = preserved
/// longest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// 1. SDR sample acquisition.
    Acquisition,
    /// 2. Preservation of the reception buffers.
    ReceptionBuffers,
    /// 3. Processing and decoding.
    Processing,
    /// 4. Storage of the received data.
    Storage,
    /// 5. Update of the operational information.
    OperationalInformation,
    /// 6. Secondary visual updates.
    SecondaryVisuals,
}

impl Priority {
    /// Every priority, preserved longest first.
    pub const ALL: [Self; 6] = [
        Self::Acquisition,
        Self::ReceptionBuffers,
        Self::Processing,
        Self::Storage,
        Self::OperationalInformation,
        Self::SecondaryVisuals,
    ];

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Acquisition => "acquisition",
            Self::ReceptionBuffers => "reception_buffers",
            Self::Processing => "processing",
            Self::Storage => "storage",
            Self::OperationalInformation => "operational_information",
            Self::SecondaryVisuals => "secondary_visuals",
        }
    }
}

/// How a consumer runs at a level. Each consumer documents what `Reduced` and `Minimal` mean
/// for it; received data is never discarded by a treatment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Treatment {
    /// Normal operation.
    Full,
    /// Lower update rate, optional work deferred.
    Reduced,
    /// Only what is needed to stay correct (state changes, no continuous updates).
    Minimal,
}

impl Treatment {
    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Reduced => "reduced",
            Self::Minimal => "minimal",
        }
    }
}

/// System load level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DegradationLevel {
    /// Below the `Elevated` threshold: everything runs normally.
    Normal,
    /// Secondary visuals reduced.
    Elevated,
    /// Secondary visuals minimal, operational information reduced.
    High,
    /// Visuals and operational information minimal; storage and processing reduced (deferred
    /// optional work only).
    Critical,
}

impl DegradationLevel {
    /// Every level, lowest first.
    pub const ALL: [Self; 4] = [Self::Normal, Self::Elevated, Self::High, Self::Critical];

    /// Stable name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Elevated => "elevated",
            Self::High => "high",
            Self::Critical => "critical",
        }
    }

    /// The treatment of work of a priority at this level. Acquisition and the reception buffers
    /// are always `Full`; a lower priority never gets a better treatment than a higher one.
    #[must_use]
    pub fn treatment(self, priority: Priority) -> Treatment {
        use Priority as P;
        use Treatment::{Full, Minimal, Reduced};
        match (self, priority) {
            (_, P::Acquisition | P::ReceptionBuffers) | (Self::Normal, _) => Full,
            (Self::Elevated, P::SecondaryVisuals) | (Self::High, P::OperationalInformation) => {
                Reduced
            }
            (Self::Elevated | Self::High, _) => match priority {
                P::SecondaryVisuals => Minimal,
                _ => Full,
            },
            (Self::Critical, P::Processing | P::Storage) => Reduced,
            (Self::Critical, _) => Minimal,
        }
    }

    fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Normal,
            1 => Self::Elevated,
            2 => Self::High,
            _ => Self::Critical,
        }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Normal => 0,
            Self::Elevated => 1,
            Self::High => 2,
            Self::Critical => 3,
        }
    }
}

/// Load thresholds, in percent, from which each level applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DegradationThresholds {
    /// `Elevated` from this load.
    pub elevated: u8,
    /// `High` from this load.
    pub high: u8,
    /// `Critical` from this load.
    pub critical: u8,
}

impl DegradationThresholds {
    /// The thresholds of a profile (its parameters `degradation*Percent`).
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        let percent = |p| u8::try_from(profile.value(p)).unwrap_or(u8::MAX);
        Self {
            elevated: percent(Parameter::DegradationElevatedPercent),
            high: percent(Parameter::DegradationHighPercent),
            critical: percent(Parameter::DegradationCriticalPercent),
        }
    }

    /// The level of a load, without hysteresis.
    #[must_use]
    pub fn level_for(&self, load_percent: u8) -> DegradationLevel {
        if load_percent >= self.critical {
            DegradationLevel::Critical
        } else if load_percent >= self.high {
            DegradationLevel::High
        } else if load_percent >= self.elevated {
            DegradationLevel::Elevated
        } else {
            DegradationLevel::Normal
        }
    }
}

/// The load signal: the inputs the monitoring (task 031) and the pipeline (tasks 059, 073)
/// measure. The load is the highest known input; with no known input the level does not change.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LoadSignal {
    /// CPU utilization of the whole system, percent.
    pub cpu_percent: Option<u8>,
    /// Memory in use (without reclaimable cache), percent of the installed memory.
    pub memory_used_percent: Option<u8>,
    /// Fill of the most loaded processing queue, percent of its capacity.
    pub processing_queue_fill_percent: Option<u8>,
}

impl LoadSignal {
    /// The load, percent (at most 100), or `None` when no input is known.
    #[must_use]
    pub fn load_percent(&self) -> Option<u8> {
        self.cpu_percent
            .into_iter()
            .chain(self.memory_used_percent)
            .chain(self.processing_queue_fill_percent)
            .max()
            .map(|load| load.min(100))
    }
}

/// Marker of an unknown input in a [`LoadInput`].
const UNKNOWN_LOAD: u8 = u8::MAX;

/// A load input measured outside the controller's owner and handed to it: the fill of the most
/// loaded processing queue, measured by the device manager from the acquisition counters (task
/// 059) and read by the monitor into [`LoadSignal::processing_queue_fill_percent`]. Writing and
/// reading are one atomic operation each. Cloning shares the input.
#[derive(Debug, Clone)]
pub struct LoadInput {
    value: Arc<AtomicU8>,
}

impl Default for LoadInput {
    fn default() -> Self {
        Self {
            value: Arc::new(AtomicU8::new(UNKNOWN_LOAD)),
        }
    }
}

impl LoadInput {
    /// An input with no value yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the value, percent (above 100 is kept at 100), or `None` when unknown.
    pub fn set(&self, percent: Option<u8>) {
        let value = percent.map_or(UNKNOWN_LOAD, |p| p.min(100));
        self.value.store(value, Ordering::Relaxed);
    }

    /// The value, or `None` when unknown.
    #[must_use]
    pub fn get(&self) -> Option<u8> {
        let value = self.value.load(Ordering::Relaxed);
        (value != UNKNOWN_LOAD).then_some(value)
    }
}

/// A change of the degradation level, published by the controller's owner (the monitor) for the
/// log and the interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DegradationChanged {
    /// The level before.
    pub from: DegradationLevel,
    /// The level now.
    pub to: DegradationLevel,
    /// The signal that caused the change.
    pub signal: LoadSignal,
}

/// The current level, shared by the controller and every consumer. Reading it is one atomic
/// load, allowed in every context.
#[derive(Debug, Clone, Default)]
pub struct DegradationState {
    level: Arc<AtomicU8>,
}

impl DegradationState {
    /// The current level.
    #[must_use]
    pub fn current(&self) -> DegradationLevel {
        DegradationLevel::from_u8(self.level.load(Ordering::Relaxed))
    }

    /// The treatment of work of `priority` at the current level.
    #[must_use]
    pub fn treatment(&self, priority: Priority) -> Treatment {
        self.current().treatment(priority)
    }
}

/// Load points the load must fall below a threshold before the level goes down, so that a load
/// hovering at a threshold does not make the level flap.
pub const HYSTERESIS_PERCENT: u8 = 5;

/// Turns the load signal into the level. One controller per process, owned by its caller.
#[derive(Debug)]
pub struct DegradationController {
    thresholds: DegradationThresholds,
    level: DegradationLevel,
    state: DegradationState,
}

impl DegradationController {
    /// A controller at `Normal`.
    #[must_use]
    pub fn new(thresholds: DegradationThresholds) -> Self {
        Self {
            thresholds,
            level: DegradationLevel::Normal,
            state: DegradationState::default(),
        }
    }

    /// The shared state consumers read.
    #[must_use]
    pub fn state(&self) -> DegradationState {
        self.state.clone()
    }

    /// Takes a new signal and returns the level. The level rises as soon as the load reaches a
    /// threshold and falls once the load is [`HYSTERESIS_PERCENT`] below it.
    pub fn update(&mut self, signal: LoadSignal) -> DegradationLevel {
        let Some(load) = signal.load_percent() else {
            return self.level;
        };
        let rising = self.thresholds.level_for(load);
        let falling = self
            .thresholds
            .level_for(load.saturating_add(HYSTERESIS_PERCENT));
        if rising > self.level {
            self.level = rising;
        } else if falling < self.level {
            self.level = falling;
        }
        self.state
            .level
            .store(self.level.as_u8(), Ordering::Relaxed);
        self.level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const THRESHOLDS: DegradationThresholds = DegradationThresholds {
        elevated: 60,
        high: 75,
        critical: 90,
    };

    #[test]
    fn a_load_input_is_unknown_until_set_and_is_capped() {
        let input = LoadInput::new();
        assert_eq!(input.get(), None);
        let shared = input.clone();
        shared.set(Some(42));
        assert_eq!(input.get(), Some(42));
        shared.set(Some(250));
        assert_eq!(input.get(), Some(100));
        shared.set(None);
        assert_eq!(input.get(), None);
    }

    fn cpu(percent: u8) -> LoadSignal {
        LoadSignal {
            cpu_percent: Some(percent),
            memory_used_percent: None,
            processing_queue_fill_percent: None,
        }
    }

    #[test]
    fn acquisition_and_buffers_are_never_degraded() {
        for level in DegradationLevel::ALL {
            assert_eq!(level.treatment(Priority::Acquisition), Treatment::Full);
            assert_eq!(level.treatment(Priority::ReceptionBuffers), Treatment::Full);
        }
    }

    #[test]
    fn lower_priorities_yield_first_and_levels_only_get_stricter() {
        for level in DegradationLevel::ALL {
            for pair in Priority::ALL.windows(2) {
                assert!(
                    level.treatment(pair[0]) <= level.treatment(pair[1]),
                    "{level:?} {pair:?}"
                );
            }
        }
        for priority in Priority::ALL {
            for pair in DegradationLevel::ALL.windows(2) {
                assert!(pair[0].treatment(priority) <= pair[1].treatment(priority));
            }
        }
        assert_eq!(
            DegradationLevel::Normal.treatment(Priority::SecondaryVisuals),
            Treatment::Full
        );
        assert_eq!(
            DegradationLevel::Elevated.treatment(Priority::SecondaryVisuals),
            Treatment::Reduced
        );
        assert_eq!(
            DegradationLevel::Elevated.treatment(Priority::OperationalInformation),
            Treatment::Full
        );
        assert_eq!(
            DegradationLevel::High.treatment(Priority::SecondaryVisuals),
            Treatment::Minimal
        );
        assert_eq!(
            DegradationLevel::High.treatment(Priority::OperationalInformation),
            Treatment::Reduced
        );
        assert_eq!(
            DegradationLevel::High.treatment(Priority::Storage),
            Treatment::Full
        );
        assert_eq!(
            DegradationLevel::Critical.treatment(Priority::Storage),
            Treatment::Reduced
        );
        assert_eq!(
            DegradationLevel::Critical.treatment(Priority::Processing),
            Treatment::Reduced
        );
        assert_eq!(
            DegradationLevel::Critical.treatment(Priority::OperationalInformation),
            Treatment::Minimal
        );
    }

    #[test]
    fn thresholds_map_the_load_to_levels() {
        assert_eq!(THRESHOLDS.level_for(0), DegradationLevel::Normal);
        assert_eq!(THRESHOLDS.level_for(59), DegradationLevel::Normal);
        assert_eq!(THRESHOLDS.level_for(60), DegradationLevel::Elevated);
        assert_eq!(THRESHOLDS.level_for(75), DegradationLevel::High);
        assert_eq!(THRESHOLDS.level_for(100), DegradationLevel::Critical);
    }

    #[test]
    fn the_load_is_the_highest_known_input() {
        let signal = LoadSignal {
            cpu_percent: Some(30),
            memory_used_percent: Some(85),
            processing_queue_fill_percent: Some(80),
        };
        assert_eq!(signal.load_percent(), Some(85));
        assert_eq!(LoadSignal::default().load_percent(), None);
        assert_eq!(cpu(250).load_percent(), Some(100));
    }

    #[test]
    fn the_level_rises_at_once_and_falls_with_hysteresis() {
        let mut controller = DegradationController::new(THRESHOLDS);
        let state = controller.state();
        assert_eq!(state.current(), DegradationLevel::Normal);
        assert_eq!(controller.update(cpu(92)), DegradationLevel::Critical);
        assert_eq!(state.current(), DegradationLevel::Critical);
        // Just under the threshold: stays.
        assert_eq!(controller.update(cpu(87)), DegradationLevel::Critical);
        // Five points under it: falls to the level the load is clearly in.
        assert_eq!(controller.update(cpu(84)), DegradationLevel::High);
        assert_eq!(controller.update(cpu(10)), DegradationLevel::Normal);
        assert_eq!(state.treatment(Priority::SecondaryVisuals), Treatment::Full);
        // An unknown load keeps the level.
        controller.update(cpu(70));
        assert_eq!(
            controller.update(LoadSignal::default()),
            DegradationLevel::Elevated
        );
    }

    #[test]
    fn thresholds_come_from_the_profile() {
        use super::super::profile::{ProfileId, SelectionReason};
        let profile =
            PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, None);
        assert_eq!(DegradationThresholds::from_profile(&profile), THRESHOLDS);
    }
}
