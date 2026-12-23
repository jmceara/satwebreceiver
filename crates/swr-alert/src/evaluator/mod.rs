// SPDX-License-Identifier: GPL-3.0-or-later

//! The evaluation of the rules (task 312): observations and the passing of time in, alert records
//! out. No thread, storage or network.

mod state;
#[cfg(test)]
mod tests;

use std::time::Duration;

use swr_config::{Alerts, MAX_ALERT_RULES};

use crate::clock::{Clock, Moment};
use crate::noise::Noise;
use crate::record::{AlertRecord, EvaluationCounters, Observation};
use crate::rule::enabled_rules;
use state::{RuleState, Step};

/// Most subjects followed for one rule. An active alert has at least one subject of its own, so
/// this also bounds the active alerts of a rule; a rule at the bound never affects another.
pub const MAX_SUBJECTS: usize = 64;
/// Longest subject, in bytes; a longer one is cut.
pub const MAX_SUBJECT_BYTES: usize = 256;
/// Most subjects listed in a record.
pub const MAX_LISTED_SUBJECTS: usize = 16;
/// Subject of a source that speaks for the whole station, and of every `absent` rule.
pub const STATION_SUBJECT: &str = "station";

/// Evaluates the enabled rules.
///
/// [`Evaluator::observe`] takes each reading and [`Evaluator::tick`] the passing of time: the
/// caller ticks about once a second, or durations, groups and repeats are late by as much.
#[derive(Debug)]
pub struct Evaluator<C> {
    clock: C,
    noise: Noise,
    rules: Vec<RuleState>,
    counters: EvaluationCounters,
    last_alert: u64,
}

impl<C: Clock> Evaluator<C> {
    /// An evaluator of the enabled rules, with nothing active. An `absent` rule counts from now.
    #[must_use]
    pub fn new(clock: C, alerts: &Alerts) -> Self {
        let mut evaluator = Self {
            clock,
            noise: Noise::new(&alerts.noise),
            rules: Vec::new(),
            counters: EvaluationCounters::default(),
            last_alert: 0,
        };
        evaluator.reload(alerts, &mut Vec::new());
        evaluator
    }

    /// Takes the rules and noise settings of a changed configuration. A rule that is the same
    /// keeps its state and its alerts; the alerts of one that changed or left are withdrawn.
    ///
    /// A new or changed rule knows nothing yet: the caller observes the current states again.
    pub fn reload(&mut self, alerts: &Alerts, out: &mut Vec<AlertRecord>) {
        let now = Moment::read(&self.clock);
        self.noise = Noise::new(&alerts.noise);
        let mut old = std::mem::take(&mut self.rules);
        for rule in enabled_rules(alerts).into_iter().take(MAX_ALERT_RULES) {
            let state = match old.iter().position(|s| s.rule == rule) {
                Some(at) => old.swap_remove(at),
                None => RuleState::new(rule, now.elapsed),
            };
            self.rules.push(state);
        }
        for state in &old {
            state.withdraw_all(&now, out);
        }
    }

    /// Evaluates one reading and adds the records it makes to `out`.
    pub fn observe(&mut self, observation: &Observation<'_>, out: &mut Vec<AlertRecord>) {
        let subject = cut(observation.subject);
        self.each(
            out,
            |state| state.rule.source == observation.source,
            |state, step| state.observe(subject, observation.reading, step),
        );
    }

    /// Evaluates what depends only on time and adds the records it makes to `out`.
    pub fn tick(&mut self, out: &mut Vec<AlertRecord>) {
        self.each(out, |_| true, |_, _| {});
    }

    /// What was left out so far.
    #[must_use]
    pub fn counters(&self) -> EvaluationCounters {
        self.counters
    }

    /// Alerts raised and not finished, at most [`MAX_SUBJECTS`] per rule.
    #[must_use]
    pub fn active_alerts(&self) -> usize {
        self.rules.iter().map(RuleState::alert_count).sum()
    }

    /// Subjects followed now, at most [`MAX_SUBJECTS`] per rule.
    #[must_use]
    pub fn followed_subjects(&self) -> usize {
        self.rules.iter().map(RuleState::subject_count).sum()
    }

    fn each(
        &mut self,
        out: &mut Vec<AlertRecord>,
        applies: impl Fn(&RuleState) -> bool,
        apply: impl Fn(&mut RuleState, &mut Step<'_>),
    ) {
        let mut step = Step {
            now: Moment::read(&self.clock),
            noise: &self.noise,
            counters: &mut self.counters,
            last_alert: &mut self.last_alert,
            out,
        };
        for state in self.rules.iter_mut().filter(|s| applies(s)) {
            apply(state, &mut step);
            state.advance(&mut step);
        }
    }
}

impl Noise {
    /// Whether a subject may be the reason of another notice.
    fn may_notify(&self, last: Option<Duration>, now: &Moment) -> bool {
        match (last, self.interval) {
            (Some(last), Some(interval)) => now.passed(last, interval),
            _ => true,
        }
    }
}

/// The subject within its bound, cut between characters.
fn cut(subject: &str) -> &str {
    let mut end = subject.len().min(MAX_SUBJECT_BYTES);
    while !subject.is_char_boundary(end) {
        end -= 1;
    }
    &subject[..end]
}
