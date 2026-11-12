// SPDX-License-Identifier: GPL-3.0-or-later

//! Error management (task 072, `docs/modules/swr-pipeline.md#error-management`): the classes of
//! failure, the bounded recovery policy, the error records exposed for query and the
//! rate-limited notices the log turns into entries.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use swr_core::{EventBus, PerformanceProfile, ProfileId};

/// What kind of failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FailureClass {
    /// Corrupt or undecodable input, or a unit beyond the bound of the stage's input: counted,
    /// processing continues; only a sustained rate raises `Warning`.
    Data,
    /// The stage reported a recoverable failure: it is reset and the pipeline continues.
    Recoverable,
    /// The stage reported a fatal failure: the run ends and the recovery policy applies.
    Fatal,
    /// A panic inside a stage, caught at the boundary: treated as fatal.
    Panic,
    /// A stage made no progress beyond the threshold: the run is stopped and the instance turns
    /// to `Error` ("stage unresponsive").
    Stall,
    /// The product sink refused data: `Warning`, the pipeline holds through backpressure.
    Resource,
}

impl FailureClass {
    /// Every class.
    pub const ALL: [Self; 6] = [
        Self::Data,
        Self::Recoverable,
        Self::Fatal,
        Self::Panic,
        Self::Stall,
        Self::Resource,
    ];

    /// Stable name (API, log).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Data => "data",
            Self::Recoverable => "recoverable",
            Self::Fatal => "fatal",
            Self::Panic => "panic",
            Self::Stall => "stall",
            Self::Resource => "resource",
        }
    }
}

impl fmt::Display for FailureClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// One error as exposed for query: a stable code and a safe message (no payload, no path).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorRecord {
    /// Its class.
    pub class: FailureClass,
    /// Stable code (`pipeline.*` or the stage's own).
    pub code: String,
    /// Safe message.
    pub message: String,
    /// When it happened.
    pub time: SystemTime,
}

/// The error counters of one stage since the instance was created.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StageErrors {
    /// Stage identifier.
    pub stage: String,
    /// Invalid items the stage reported (`DataError`).
    pub data_errors: u64,
    /// Units refused by the engine before the stage: beyond its input's declared bound.
    pub oversized: u64,
    /// Recoverable failures (each one a reset).
    pub recoverable: u64,
    /// Fatal failures reported by the stage.
    pub fatal: u64,
    /// Panics caught at the boundary.
    pub panics: u64,
    /// Times the stage was found unresponsive.
    pub stalls: u64,
    /// Its last failure that is not a data error.
    pub last: Option<ErrorRecord>,
}

impl StageErrors {
    /// The count of `class` (`Data` counts the stage's data errors and the oversized units).
    #[must_use]
    pub fn count(&self, class: FailureClass) -> u64 {
        match class {
            FailureClass::Data => self.data_errors + self.oversized,
            FailureClass::Recoverable => self.recoverable,
            FailureClass::Fatal => self.fatal,
            FailureClass::Panic => self.panics,
            FailureClass::Stall => self.stalls,
            FailureClass::Resource => 0,
        }
    }
}

/// Where the recovery stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RecoveryView {
    /// Attempts made since the last reset of the counter (0 when none).
    pub attempt: u32,
    /// Time left before the next attempt, while waiting for it.
    pub next_attempt_in: Option<Duration>,
    /// Automatic restarts made since the instance was created.
    pub restarts: u64,
    /// Recoveries that ran out of attempts.
    pub exhausted: u64,
}

/// The errors of a pipeline, for query (API, task 074; metrics, task 073).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ErrorReport {
    /// Per stage, in execution order.
    pub stages: Vec<StageErrors>,
    /// Deliveries the product sink refused.
    pub sink_refusals: u64,
    /// Worker threads left inside a stage call that never returned (they end on their own, if
    /// ever; the limitation is documented).
    pub abandoned_threads: u64,
    /// The recovery.
    pub recovery: RecoveryView,
    /// The last failure of the pipeline that is not a data error.
    pub last: Option<(String, ErrorRecord)>,
}

/// A log notice: the first occurrence of an error, then periodic summaries with counts. Never
/// one per batch; never a payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorNotice {
    /// The first occurrence of `class` at `stage` (or at the sink, `stage` `None`).
    First {
        /// The pipeline.
        pipeline: Arc<str>,
        /// The stage, when the failure is a stage's.
        stage: Option<Arc<str>>,
        /// Its class.
        class: FailureClass,
        /// Code of the error, when known (data errors have none).
        code: Option<String>,
        /// Safe message, when known.
        message: Option<String>,
    },
    /// New occurrences since the previous notice of the same stage and class.
    Summary {
        /// The pipeline.
        pipeline: Arc<str>,
        /// The stage, when the failure is a stage's.
        stage: Option<Arc<str>>,
        /// Its class.
        class: FailureClass,
        /// Occurrences since the previous notice.
        count: u64,
        /// Occurrences since the instance was created.
        total: u64,
    },
}

/// The bounded automatic recovery and the failure thresholds. Defaults per performance profile
/// ([`RecoveryPolicy::from_profile`]); every field may be changed by the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecoveryPolicy {
    /// Automatic restarts after a fatal failure before the instance turns to `Error` (0: none).
    pub max_attempts: u32,
    /// Delay before the first attempt; it doubles at each attempt.
    pub initial_delay: Duration,
    /// Longest delay between attempts.
    pub max_delay: Duration,
    /// A run that stays `Running` this long resets the attempt counter.
    pub reset_window: Duration,
    /// No progress of a unit inside a stage call for this long makes the stage unresponsive.
    pub stall_after: Duration,
    /// Shortest interval between two summaries of the same stage and class in the log.
    pub summary_interval: Duration,
}

impl Default for RecoveryPolicy {
    /// The defaults of every profile but the Raspberry Pi 3: 5 attempts, 1 s doubling to 30 s,
    /// reset after 60 s of running, unresponsive after 10 s, a summary at most every 60 s.
    fn default() -> Self {
        Self {
            max_attempts: 5,
            initial_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(30),
            reset_window: Duration::from_secs(60),
            stall_after: Duration::from_secs(10),
            summary_interval: Duration::from_secs(60),
        }
    }
}

impl RecoveryPolicy {
    /// The defaults of a profile: the Raspberry Pi 3 waits longer (2 s doubling to 60 s, reset
    /// after 120 s, unresponsive after 20 s), its stages being the slowest.
    #[must_use]
    pub fn from_profile(profile: &PerformanceProfile) -> Self {
        match profile.id() {
            ProfileId::RaspberryPi3 => Self {
                initial_delay: Duration::from_secs(2),
                max_delay: Duration::from_secs(60),
                reset_window: Duration::from_secs(120),
                stall_after: Duration::from_secs(20),
                ..Self::default()
            },
            ProfileId::RaspberryPi4
            | ProfileId::RaspberryPi5
            | ProfileId::LinuxComputer
            | ProfileId::WindowsComputer => Self::default(),
        }
    }

    /// No automatic restart: a fatal failure is `Error` at once.
    #[must_use]
    pub fn without_restart(self) -> Self {
        Self {
            max_attempts: 0,
            ..self
        }
    }

    /// The delay before attempt `attempt` (from 1): `initial_delay` doubled per attempt, capped.
    #[must_use]
    pub fn delay(&self, attempt: u32) -> Duration {
        let doublings = attempt.saturating_sub(1).min(31);
        self.initial_delay
            .saturating_mul(1 << doublings)
            .min(self.max_delay.max(self.initial_delay))
    }
}

/// Key of a rate-limited notice: the stage (index; `None` for the sink) and the class.
type NoticeKey = (Option<usize>, FailureClass);

#[derive(Debug)]
struct NoticeState {
    reported: u64,
    last: Instant,
}

/// The rate limiter of the notices: one `First` per stage and class, then at most one `Summary`
/// per `summary_interval`, carrying the count since the previous notice.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    seen: BTreeMap<NoticeKey, NoticeState>,
}

/// What [`Notices::observe`] needs for one counter.
pub(crate) struct Observed<'a> {
    pub(crate) stage: Option<(usize, &'a Arc<str>)>,
    pub(crate) class: FailureClass,
    pub(crate) total: u64,
    pub(crate) last: Option<&'a ErrorRecord>,
}

impl Notices {
    /// Compares a counter with what was reported and publishes at most one notice.
    pub(crate) fn observe(
        &mut self,
        pipeline: &Arc<str>,
        observed: &Observed<'_>,
        interval: Duration,
        now: Instant,
        bus: Option<&EventBus<ErrorNotice>>,
    ) {
        let key = (observed.stage.map(|(n, _)| n), observed.class);
        let stage = observed.stage.map(|(_, id)| Arc::clone(id));
        match self.seen.get_mut(&key) {
            None if observed.total > 0 => {
                self.seen.insert(
                    key,
                    NoticeState {
                        reported: observed.total,
                        last: now,
                    },
                );
                if let Some(bus) = bus {
                    bus.publish(ErrorNotice::First {
                        pipeline: Arc::clone(pipeline),
                        stage,
                        class: observed.class,
                        code: observed.last.map(|r| r.code.clone()),
                        message: observed.last.map(|r| r.message.clone()),
                    });
                }
            }
            Some(seen)
                if observed.total > seen.reported
                    && now.saturating_duration_since(seen.last) >= interval =>
            {
                let count = observed.total - seen.reported;
                seen.reported = observed.total;
                seen.last = now;
                if let Some(bus) = bus {
                    bus.publish(ErrorNotice::Summary {
                        pipeline: Arc::clone(pipeline),
                        stage,
                        class: observed.class,
                        count,
                        total: observed.total,
                    });
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_double_up_to_the_maximum() {
        let policy = RecoveryPolicy::default();
        let delays: Vec<u64> = (1..=7).map(|n| policy.delay(n).as_secs()).collect();
        assert_eq!(delays, [1, 2, 4, 8, 16, 30, 30]);
        assert_eq!(policy.delay(u32::MAX), policy.max_delay);
    }

    #[test]
    fn notices_are_one_first_then_periodic_summaries() {
        let bus = EventBus::new();
        let subscription = bus.subscribe(64);
        let pipeline: Arc<str> = Arc::from("p");
        let stage: Arc<str> = Arc::from("s");
        let mut notices = Notices::default();
        let start = Instant::now();
        let interval = Duration::from_secs(60);
        // A burst: the total grows every second for 10 minutes.
        for second in 0..600u64 {
            notices.observe(
                &pipeline,
                &Observed {
                    stage: Some((0, &stage)),
                    class: FailureClass::Recoverable,
                    total: (second + 1) * 1000,
                    last: None,
                },
                interval,
                start + Duration::from_secs(second),
                Some(&bus),
            );
        }
        let mut firsts = 0;
        let mut summaries = 0;
        let mut counted = 0;
        while let Some(delivery) = subscription.try_recv() {
            match delivery.event {
                ErrorNotice::First { .. } => firsts += 1,
                ErrorNotice::Summary { count, .. } => {
                    summaries += 1;
                    counted += count;
                }
            }
        }
        assert_eq!(firsts, 1);
        assert_eq!(summaries, 9);
        // Every occurrence after the first notice is in a summary, up to the last one.
        assert_eq!(counted, 541_000 - 1000);
    }
}
