// SPDX-License-Identifier: GPL-3.0-or-later

//! The warning conditions of a run (task 071): sampled by the supervisor once per window from
//! measured counters (the processing queue's) and the status the stages report at a batch
//! boundary, never per batch. Each condition enters after `raise_after` windows in a row and
//! leaves after `clear_after` windows without it (hysteresis).

use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use swr_core::{PerformanceProfile, ProfileId, QueueStats};
use swr_plugin::{StageCounters, StageStatus};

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
}

impl Default for StatePolicy {
    /// The defaults of every profile but the Raspberry Pi 3: a half-second window; no input for
    /// 3 s, drops in 6 windows in a row (3 s), a lost lock in 2 (1 s).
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

/// What the units publish for each stage at the boundary after a sample request.
#[derive(Debug, Default)]
pub(crate) struct StageProbe {
    status: AtomicU8,
    units_in: AtomicU64,
    units_out: AtomicU64,
    data_errors: AtomicU64,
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

    pub(crate) fn status(&self) -> StageStatus {
        match self.status.load(Ordering::Relaxed) {
            1 => StageStatus::LockLost,
            _ => StageStatus::Nominal,
        }
    }

    #[allow(dead_code, reason = "read by the data-error rate of task 072")]
    pub(crate) fn counters(&self) -> StageCounters {
        StageCounters {
            units_in: self.units_in.load(Ordering::Relaxed),
            units_out: self.units_out.load(Ordering::Relaxed),
            data_errors: self.data_errors.load(Ordering::Relaxed),
        }
    }
}

/// The conditions of one run.
#[derive(Debug)]
pub(crate) struct Watch {
    policy: StatePolicy,
    last_source: Option<QueueStats>,
    no_input: Condition,
    input_drops: Condition,
    lock: Vec<Condition>,
}

impl Watch {
    pub(crate) fn new(policy: StatePolicy, stages: usize) -> Self {
        Self {
            policy: policy.bounded(),
            last_source: None,
            no_input: Condition::default(),
            input_drops: Condition::default(),
            lock: vec![Condition::default(); stages],
        }
    }

    pub(crate) fn window(&self) -> Duration {
        self.policy.window
    }

    /// Feeds one window: the source counters now, and each stage's last reported status
    /// (`None` before any report; then it counts as nominal).
    pub(crate) fn sample(
        &mut self,
        source: Option<QueueStats>,
        stages: &[StageStatus],
        running: bool,
        now: SystemTime,
    ) {
        if let Some(stats) = source {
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
        for (condition, status) in self.lock.iter_mut().zip(stages) {
            let lost = running && *status == StageStatus::LockLost;
            condition.sample(lost, self.policy.lock_lost, now);
        }
    }

    /// The pipeline's own warning, if any (no input first: drops need input).
    pub(crate) fn pipeline_warning(&self, now: SystemTime) -> Option<Reason> {
        if self.no_input.active() {
            Some(self.no_input.reason(reasons::NO_INPUT, now))
        } else if self.input_drops.active() {
            Some(self.input_drops.reason(reasons::INPUT_DROPS, now))
        } else {
            None
        }
    }

    /// The warning of stage `index`, if any.
    pub(crate) fn stage_warning(&self, index: usize, now: SystemTime) -> Option<Reason> {
        self.lock
            .get(index)
            .filter(|c| c.active())
            .map(|c| c.reason(reasons::LOCK_LOST, now))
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

    #[test]
    fn no_input_and_drops_are_measured_on_the_source() {
        let policy = StatePolicy {
            window: Duration::from_millis(100),
            no_input: RULE,
            input_drops: RULE,
            lock_lost: RULE,
        };
        let now = SystemTime::now();
        let mut watch = Watch::new(policy, 1);
        // Input flowing: nothing.
        for n in 1..=5 {
            watch.sample(Some(stats(n * 10, 0)), &[StageStatus::Nominal], true, now);
        }
        assert!(watch.pipeline_warning(now).is_none());
        // No input for three windows: warning.
        for _ in 0..3 {
            watch.sample(Some(stats(50, 0)), &[StageStatus::Nominal], true, now);
        }
        assert_eq!(
            watch.pipeline_warning(now).map(|r| r.code().to_owned()),
            Some("pipeline.no_input".to_owned())
        );
        // Input back, with drops every window.
        for n in 1..=5 {
            watch.sample(
                Some(stats(50 + n * 10, n)),
                &[StageStatus::Nominal],
                true,
                now,
            );
        }
        assert_eq!(
            watch.pipeline_warning(now).map(|r| r.code().to_owned()),
            Some("pipeline.input_drops".to_owned())
        );
        // A lost lock.
        for _ in 0..3 {
            watch.sample(Some(stats(200, 5)), &[StageStatus::LockLost], true, now);
        }
        assert_eq!(
            watch.stage_warning(0, now).map(|r| r.code().to_owned()),
            Some("pipeline.lock_lost".to_owned())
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
