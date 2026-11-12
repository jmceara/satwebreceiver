// SPDX-License-Identifier: GPL-3.0-or-later

//! The warning conditions of a run (tasks 071 and 072): sampled by the supervisor once per window
//! from measured counters (the processing queue's, the stages', the sink's refusals) and the
//! status the stages report at a batch boundary, never per batch. Each condition enters after
//! `raise_after` windows in a row and leaves after `clear_after` windows without it (hysteresis).

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use swr_core::{PerformanceProfile, ProfileId, QueueStats};
use swr_plugin::{StageCounters, StageError, StageStatus};

use super::failure::{ErrorRecord, FailureClass};
use crate::state::{Reason, reasons};

/// Consecutive windows to enter and to leave a condition.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hysteresis {
    /// Windows in a row with the condition before it is shown (at least 1).
    pub raise_after: u32,
    /// Windows in a row without it before it is cleared (at least 1).
    pub clear_after: u32,
}

/// Thresholds of the warning conditions. Defaults per performance profile
/// ([`StatePolicy::from_profile`]); every field may be changed by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatePolicy {
    /// Sampling window (at least 10 ms).
    pub window: Duration,
    /// No block offered by the source during a window.
    pub no_input: Hysteresis,
    /// Blocks dropped at the processing queue during a window.
    pub input_drops: Hysteresis,
    /// A stage reporting the loss of its lock at the end of a window.
    pub lock_lost: Hysteresis,
    /// A stage whose data errors reach `data_error_percent` of its input in a window (task 072).
    pub data_errors: Hysteresis,
    /// Share of a stage's input units, in percent (1 to 100), found invalid in a window from
    /// which the window counts for `data_errors`.
    pub data_error_percent: u32,
    /// The product sink refusing data during a window (task 072).
    pub sink_refused: Hysteresis,
}

impl Default for StatePolicy {
    /// The defaults of every profile but the Raspberry Pi 3: a half-second window; no input for
    /// 3 s, drops in 6 windows in a row (3 s), a lost lock in 2 (1 s), half of the input invalid
    /// for 10 windows (5 s), the sink refusing in 2 (1 s).
    fn default() -> Self {
        Self {
            window: Duration::from_millis(500),
            no_input: Hysteresis {
                raise_after: 6,
                clear_after: 2,
            },
            input_drops: Hysteresis {
                raise_after: 6,
                clear_after: 10,
            },
            lock_lost: Hysteresis {
                raise_after: 2,
                clear_after: 4,
            },
            data_errors: Hysteresis {
                raise_after: 10,
                clear_after: 10,
            },
            data_error_percent: 50,
            sink_refused: Hysteresis {
                raise_after: 2,
                clear_after: 4,
            },
        }
    }
}

impl StatePolicy {
    /// The defaults of a profile. The Raspberry Pi 3, whose processing runs closest to its limit,
    /// samples every second and asks for longer streaks; the others every half second.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        match profile.id() {
            ProfileId::RaspberryPi3 => Self {
                window: Duration::from_secs(1),
                no_input: Hysteresis {
                    raise_after: 3,
                    clear_after: 2,
                },
                input_drops: Hysteresis {
                    raise_after: 5,
                    clear_after: 10,
                },
                lock_lost: Hysteresis {
                    raise_after: 2,
                    clear_after: 3,
                },
                data_errors: Hysteresis {
                    raise_after: 5,
                    clear_after: 5,
                },
                data_error_percent: 50,
                sink_refused: Hysteresis {
                    raise_after: 1,
                    clear_after: 2,
                },
            },
            ProfileId::RaspberryPi4
            | ProfileId::RaspberryPi5
            | ProfileId::LinuxComputer
            | ProfileId::WindowsComputer => Self::default(),
        }
    }

    /// The policy with every value within its limits.
    #[must_use]
    pub(crate) fn bounded(self) -> Self {
        let h = |h: Hysteresis| Hysteresis {
            raise_after: h.raise_after.max(1),
            clear_after: h.clear_after.max(1),
        };
        Self {
            window: self.window.max(Duration::from_millis(10)),
            no_input: h(self.no_input),
            input_drops: h(self.input_drops),
            lock_lost: h(self.lock_lost),
            data_errors: h(self.data_errors),
            data_error_percent: self.data_error_percent.clamp(1, 100),
            sink_refused: h(self.sink_refused),
        }
    }
}

/// One condition with its hysteresis.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Condition {
    active: bool,
    streak: u32,
    began: Option<SystemTime>,
}

impl Condition {
    /// Feeds one window; whether the condition is shown.
    pub(crate) fn sample(&mut self, present: bool, rule: Hysteresis, now: SystemTime) -> bool {
        if present && self.began.is_none() {
            self.began = Some(now);
        }
        if present == self.active {
            self.streak = 0;
        } else {
            self.streak += 1;
            let needed = if present {
                rule.raise_after
            } else {
                rule.clear_after
            };
            if self.streak >= needed {
                self.active = present;
                self.streak = 0;
            }
        }
        if !present && !self.active {
            self.began = None;
        }
        self.active
    }

    pub(crate) fn active(&self) -> bool {
        self.active
    }

    fn reason(&self, (code, key): (&'static str, &'static str), now: SystemTime) -> Reason {
        Reason::new(code, key).since_time(self.began.unwrap_or(now))
    }
}

/// What the units publish for each stage: at the boundary after a sample request (status and the
/// stage's counters), and on each failure (task 072).
#[derive(Debug, Default)]
pub(crate) struct StageProbe {
    status: AtomicU8,
    units_in: AtomicU64,
    units_out: AtomicU64,
    data_errors: AtomicU64,
    /// Units refused before the stage: beyond its input's bound.
    oversized: AtomicU64,
    recoverable: AtomicU64,
    /// The last failure that is not a data error (rare: written once per failure).
    last: Mutex<Option<ErrorRecord>>,
}

impl StageProbe {
    pub(crate) fn store(&self, status: StageStatus, counters: StageCounters) {
        let code = match status {
            StageStatus::LockLost => 1,
            _ => 0,
        };
        self.status.store(code, Ordering::Relaxed);
        self.units_in.store(counters.units_in, Ordering::Relaxed);
        self.units_out.store(counters.units_out, Ordering::Relaxed);
        self.data_errors
            .store(counters.data_errors, Ordering::Relaxed);
    }

    pub(crate) fn oversized(&self) {
        self.oversized.fetch_add(1, Ordering::Relaxed);
    }

    /// A failure of the stage: counted (recoverable here; fatal and panics by the supervisor
    /// from the run's fault) and kept as the last one.
    pub(crate) fn record(&self, class: FailureClass, error: StageError) {
        if class == FailureClass::Recoverable {
            self.recoverable.fetch_add(1, Ordering::Relaxed);
        }
        *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(ErrorRecord {
            class,
            code: error.code.to_owned(),
            message: error.message.to_owned(),
            time: SystemTime::now(),
        });
    }

    pub(crate) fn status(&self) -> StageStatus {
        match self.status.load(Ordering::Relaxed) {
            1 => StageStatus::LockLost,
            _ => StageStatus::Nominal,
        }
    }

    pub(crate) fn counters(&self) -> StageCounters {
        StageCounters {
            units_in: self.units_in.load(Ordering::Relaxed),
            units_out: self.units_out.load(Ordering::Relaxed),
            data_errors: self.data_errors.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn oversized_count(&self) -> u64 {
        self.oversized.load(Ordering::Relaxed)
    }

    pub(crate) fn recoverable_count(&self) -> u64 {
        self.recoverable.load(Ordering::Relaxed)
    }

    pub(crate) fn last(&self) -> Option<ErrorRecord> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

/// One stage in a window: its status, its input units and its invalid ones (the engine's
/// oversized refusals included), both cumulative since the start of the run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StageSample {
    pub(crate) status: StageStatus,
    pub(crate) units: u64,
    pub(crate) invalid: u64,
}

impl StageSample {
    pub(crate) fn of(probe: &StageProbe) -> Self {
        let counters = probe.counters();
        let oversized = probe.oversized_count();
        Self {
            status: probe.status(),
            units: counters.units_in + oversized,
            invalid: counters.data_errors + oversized,
        }
    }
}

/// The conditions of one run.
#[derive(Debug)]
pub(crate) struct Watch {
    policy: StatePolicy,
    last_source: Option<QueueStats>,
    last_stages: Vec<StageSample>,
    last_refusals: u64,
    no_input: Condition,
    input_drops: Condition,
    sink_refused: Condition,
    lock: Vec<Condition>,
    data: Vec<Condition>,
}

/// One window of measurements.
pub(crate) struct Window<'a> {
    pub(crate) source: Option<QueueStats>,
    pub(crate) stages: &'a [StageSample],
    pub(crate) sink_refusals: u64,
    pub(crate) running: bool,
}

impl Watch {
    pub(crate) fn new(policy: StatePolicy, stages: usize) -> Self {
        Self {
            policy: policy.bounded(),
            last_source: None,
            last_stages: vec![StageSample::default(); stages],
            last_refusals: 0,
            no_input: Condition::default(),
            input_drops: Condition::default(),
            sink_refused: Condition::default(),
            lock: vec![Condition::default(); stages],
            data: vec![Condition::default(); stages],
        }
    }

    pub(crate) fn window(&self) -> Duration {
        self.policy.window
    }

    /// Feeds one window.
    pub(crate) fn sample(&mut self, window: &Window<'_>, now: SystemTime) {
        if let Some(stats) = window.source {
            let (offered, lost) = match self.last_source {
                Some(last) => (
                    stats.offered.saturating_sub(last.offered),
                    stats.lost().saturating_sub(last.lost()),
                ),
                // The first window has no reference: nothing is concluded from it.
                None => (1, 0),
            };
            self.no_input
                .sample(offered == 0, self.policy.no_input, now);
            self.input_drops
                .sample(lost > 0, self.policy.input_drops, now);
            self.last_source = Some(stats);
        }
        let refusals = window.sink_refusals.saturating_sub(self.last_refusals);
        self.sink_refused
            .sample(refusals > 0, self.policy.sink_refused, now);
        self.last_refusals = window.sink_refusals;
        let percent = u64::from(self.policy.data_error_percent);
        for (n, sample) in window.stages.iter().enumerate() {
            let previous = self.last_stages.get(n).copied().unwrap_or_default();
            let units = sample.units.saturating_sub(previous.units);
            let invalid = sample.invalid.saturating_sub(previous.invalid);
            let lost = window.running && sample.status == StageStatus::LockLost;
            if let Some(condition) = self.lock.get_mut(n) {
                condition.sample(lost, self.policy.lock_lost, now);
            }
            let failing = units > 0 && invalid.saturating_mul(100) >= percent * units;
            if let Some(condition) = self.data.get_mut(n) {
                condition.sample(failing, self.policy.data_errors, now);
            }
            if let Some(slot) = self.last_stages.get_mut(n) {
                *slot = *sample;
            }
        }
    }

    /// The pipeline's own warning, if any (no input first: drops need input; then the sink).
    pub(crate) fn pipeline_warning(&self, now: SystemTime) -> Option<Reason> {
        if self.no_input.active() {
            Some(self.no_input.reason(reasons::NO_INPUT, now))
        } else if self.input_drops.active() {
            Some(self.input_drops.reason(reasons::INPUT_DROPS, now))
        } else if self.sink_refused.active() {
            Some(self.sink_refused.reason(reasons::SINK_REFUSED, now))
        } else {
            None
        }
    }

    /// The warning of stage `index`, if any (a lost lock first).
    pub(crate) fn stage_warning(&self, index: usize, now: SystemTime) -> Option<Reason> {
        if let Some(c) = self.lock.get(index).filter(|c| c.active()) {
            Some(c.reason(reasons::LOCK_LOST, now))
        } else {
            self.data
                .get(index)
                .filter(|c| c.active())
                .map(|c| c.reason(reasons::DATA_ERRORS, now))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RULE: Hysteresis = Hysteresis {
        raise_after: 3,
        clear_after: 2,
    };

    #[test]
    fn a_condition_enters_and_leaves_with_hysteresis() {
        let now = SystemTime::now();
        let mut c = Condition::default();
        let shown: Vec<bool> = [
            true, true, false, true, true, true, false, true, false, false, true,
        ]
        .into_iter()
        .map(|present| c.sample(present, RULE, now))
        .collect();
        assert_eq!(
            shown,
            [
                false, false, false, false, false, true, true, true, true, false, false
            ]
        );
    }

    #[test]
    fn an_alternating_signal_never_flaps() {
        let now = SystemTime::now();
        let mut c = Condition::default();
        let mut changes = 0;
        let mut last = false;
        for n in 0..1000 {
            let shown = c.sample(n % 2 == 0, RULE, now);
            if shown != last {
                changes += 1;
                last = shown;
            }
        }
        assert_eq!(changes, 0);
    }

    fn stats(offered: u64, dropped: u64) -> QueueStats {
        QueueStats {
            offered,
            dropped_newest: dropped,
            ..QueueStats::default()
        }
    }

    fn policy() -> StatePolicy {
        StatePolicy {
            window: Duration::from_millis(100),
            no_input: RULE,
            input_drops: RULE,
            lock_lost: RULE,
            data_errors: RULE,
            data_error_percent: 50,
            sink_refused: RULE,
        }
    }

    fn feed(watch: &mut Watch, source: QueueStats, stage: StageSample, refusals: u64) {
        let stages = [stage];
        watch.sample(
            &Window {
                source: Some(source),
                stages: &stages,
                sink_refusals: refusals,
                running: true,
            },
            SystemTime::now(),
        );
    }

    fn nominal(units: u64, invalid: u64) -> StageSample {
        StageSample {
            status: StageStatus::Nominal,
            units,
            invalid,
        }
    }

    fn code(reason: Option<Reason>) -> Option<String> {
        reason.map(|r| r.code().to_owned())
    }

    #[test]
    fn no_input_and_drops_are_measured_on_the_source() {
        let now = SystemTime::now();
        let mut watch = Watch::new(policy(), 1);
        // Input flowing: nothing.
        for n in 1..=5 {
            feed(&mut watch, stats(n * 10, 0), nominal(n * 10, 0), 0);
        }
        assert!(watch.pipeline_warning(now).is_none());
        // No input for three windows: warning.
        for _ in 0..3 {
            feed(&mut watch, stats(50, 0), nominal(50, 0), 0);
        }
        assert_eq!(
            code(watch.pipeline_warning(now)),
            Some("pipeline.no_input".to_owned())
        );
        // Input back, with drops every window.
        for n in 1..=5 {
            feed(
                &mut watch,
                stats(50 + n * 10, n),
                nominal(50 + n * 10, 0),
                0,
            );
        }
        assert_eq!(
            code(watch.pipeline_warning(now)),
            Some("pipeline.input_drops".to_owned())
        );
        // A lost lock.
        for n in 1..=3 {
            let lost = StageSample {
                status: StageStatus::LockLost,
                units: 100 + n,
                invalid: 0,
            };
            feed(&mut watch, stats(200 + n, 5), lost, 0);
        }
        assert_eq!(
            code(watch.stage_warning(0, now)),
            Some("pipeline.lock_lost".to_owned())
        );
    }

    #[test]
    fn a_sustained_data_error_rate_warns_and_occasional_errors_do_not() {
        let now = SystemTime::now();
        let mut watch = Watch::new(policy(), 1);
        // One invalid unit in ten per window: below 50 %, never a warning.
        for n in 1..=20 {
            feed(&mut watch, stats(n * 10, 0), nominal(n * 10, n), 0);
        }
        assert!(watch.stage_warning(0, now).is_none());
        // Every unit invalid for three windows: warning.
        for n in 1..=3 {
            feed(
                &mut watch,
                stats(200 + n * 10, 0),
                nominal(200 + n * 10, 20 + n * 10),
                0,
            );
        }
        assert_eq!(
            code(watch.stage_warning(0, now)),
            Some("pipeline.data_errors".to_owned())
        );
        // Clean again for two windows: cleared.
        for n in 1..=2 {
            feed(
                &mut watch,
                stats(230 + n * 10, 0),
                nominal(230 + n * 10, 50),
                0,
            );
        }
        assert!(watch.stage_warning(0, now).is_none());
    }

    #[test]
    fn sink_refusals_warn_at_the_pipeline_level() {
        let now = SystemTime::now();
        let mut watch = Watch::new(policy(), 1);
        for n in 1..=3 {
            feed(&mut watch, stats(n * 10, 0), nominal(n * 10, 0), n * 4);
        }
        assert_eq!(
            code(watch.pipeline_warning(now)),
            Some("pipeline.sink_refused".to_owned())
        );
    }

    #[test]
    fn every_profile_has_bounded_defaults() {
        for id in ProfileId::ALL {
            let profile =
                PerformanceProfile::catalog(id, swr_core::SelectionReason::Board, Some(4));
            let policy = StatePolicy::from_profile(&profile);
            assert_eq!(policy, policy.bounded(), "{id:?}");
        }
    }
}
