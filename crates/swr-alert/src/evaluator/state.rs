// SPDX-License-Identifier: GPL-3.0-or-later

//! The state of one rule: the subjects whose condition holds, or was notified recently, and the
//! alerts raised for them.

use std::ops::Range;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use super::{MAX_LISTED_SUBJECTS, MAX_SUBJECTS, STATION_SUBJECT};
use crate::clock::Moment;
use crate::noise::Noise;
use crate::record::{AlertRecord, EvaluationCounters, Reading, RecordKind};
use crate::{Rule, Trigger};

/// What one evaluation works with.
pub(super) struct Step<'a> {
    pub now: Moment,
    pub noise: &'a Noise,
    pub counters: &'a mut EvaluationCounters,
    pub last_alert: &'a mut u64,
    pub out: &'a mut Vec<AlertRecord>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The condition holds, not yet for its duration.
    Pending { since: Duration },
    /// The rule fired; the noise settings hold the alert back.
    Waiting { since: Duration },
    /// Part of a raised alert.
    Active { alert: u64 },
    /// Cleared; kept until another notice about it is allowed.
    Idle,
}

#[derive(Debug)]
struct Subject {
    name: Arc<str>,
    phase: Phase,
    /// When the condition started to hold.
    began: SystemTime,
    last_notice: Option<Duration>,
    /// Whether the last reading was available.
    known: bool,
    value: Option<f64>,
    occurrences: u32,
}

#[derive(Debug)]
struct Alert {
    id: u64,
    subjects: Vec<Arc<str>>,
    subject_count: usize,
    since: SystemTime,
    raised: SystemTime,
    last_notice: Duration,
    resolved: Option<SystemTime>,
    value: Option<f64>,
    occurrences: u32,
    /// The event happened again since the last notice.
    recurred: bool,
}

#[derive(Debug)]
pub(super) struct RuleState {
    pub rule: Rule,
    id: Arc<str>,
    /// Oldest first.
    subjects: Vec<Subject>,
    /// Oldest first.
    alerts: Vec<Alert>,
    /// When something last arrived, for an `absent` rule.
    last_arrival: Duration,
}

impl RuleState {
    pub fn new(rule: Rule, now: Duration) -> Self {
        Self {
            id: Arc::from(rule.id.as_str()),
            rule,
            subjects: Vec::new(),
            alerts: Vec::new(),
            last_arrival: now,
        }
    }

    pub fn alert_count(&self) -> usize {
        self.alerts.len()
    }

    pub fn subject_count(&self) -> usize {
        self.subjects.len()
    }

    /// Ends every alert because the rule is no longer evaluated.
    pub fn withdraw_all(&self, now: &Moment, out: &mut Vec<AlertRecord>) {
        for alert in &self.alerts {
            let kind = match alert.resolved {
                Some(_) => RecordKind::Resolved,
                None => RecordKind::Withdrawn,
            };
            out.push(self.record(alert, kind, now));
        }
    }

    /// Applies a reading of the source of the rule; one the condition does not read is ignored.
    pub fn observe(&mut self, name: &str, reading: Reading, step: &mut Step<'_>) {
        let reading = match reading {
            Reading::Value(value) if !value.is_finite() => Reading::Unavailable,
            other => other,
        };
        match (self.rule.trigger, reading) {
            (Trigger::Absent(_), Reading::Event) => {
                self.last_arrival = step.now.elapsed;
                self.clear(STATION_SUBJECT, None, step);
            }
            (Trigger::Absent(_), Reading::Unavailable) => {
                // Not watched: the time without arrivals counts again from here, unless it is over.
                if self.is_quiescent(STATION_SUBJECT) {
                    self.last_arrival = step.now.elapsed;
                }
            }
            (_, Reading::Unavailable) => self.unavailable(name),
            (Trigger::Active, Reading::State(on)) => self.condition(name, on, None, step),
            (Trigger::Above(limit), Reading::Value(v)) => {
                self.condition(name, v > limit, Some(v), step);
            }
            (Trigger::Below(limit), Reading::Value(v)) => {
                self.condition(name, v < limit, Some(v), step);
            }
            (Trigger::Occurs, Reading::Event) => self.occurred(name, step),
            _ => {}
        }
    }

    /// Applies the passing of time.
    pub fn advance(&mut self, step: &mut Step<'_>) {
        match self.rule.trigger {
            Trigger::Absent(limit) if step.now.passed(self.last_arrival, limit) => {
                if self.is_quiescent(STATION_SUBJECT) {
                    let since = step.now.elapsed;
                    self.start(STATION_SUBJECT, Phase::Waiting { since }, step);
                }
            }
            // A state lasts until its end is reported; a value is known only when it is read.
            Trigger::Active => {
                for at in 0..self.subjects.len() {
                    self.fire_if_held(at, &step.now);
                }
            }
            _ => {}
        }
        let held = step.noise.holds(self.rule.severity, step.now.local);
        self.settle(held, step);
        if !held {
            self.raise_due(step);
            if self.is_event() && step.noise.interval.is_none() {
                self.settle(held, step);
            }
        }
        self.subjects
            .retain(|s| s.phase != Phase::Idle || !step.noise.may_notify(s.last_notice, &step.now));
    }

    fn is_event(&self) -> bool {
        self.rule.trigger == Trigger::Occurs
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.subjects.iter().position(|s| &*s.name == name)
    }

    /// Whether the condition of a subject does not hold, as far as is known.
    fn is_quiescent(&self, name: &str) -> bool {
        self.find(name)
            .is_none_or(|at| self.subjects[at].phase == Phase::Idle)
    }

    fn condition(&mut self, name: &str, holds: bool, value: Option<f64>, step: &mut Step<'_>) {
        if !holds {
            self.clear(name, value, step);
            return;
        }
        let at = match self.find(name) {
            Some(at) if self.subjects[at].phase != Phase::Idle => at,
            _ => {
                let since = step.now.elapsed;
                self.start(name, Phase::Pending { since }, step)
            }
        };
        let subject = &mut self.subjects[at];
        subject.known = true;
        subject.value = value;
        if let Phase::Active { alert } = subject.phase
            && let Some(alert) = self.alerts.iter_mut().find(|a| a.id == alert)
        {
            alert.value = value;
        }
        self.fire_if_held(at, &step.now);
    }

    fn fire_if_held(&mut self, at: usize, now: &Moment) {
        if let Phase::Pending { since } = self.subjects[at].phase
            && now.passed(since, self.rule.hold)
        {
            self.subjects[at].phase = Phase::Waiting { since: now.elapsed };
        }
    }

    fn occurred(&mut self, name: &str, step: &mut Step<'_>) {
        let at = match self.find(name) {
            Some(at) if self.subjects[at].phase != Phase::Idle => at,
            _ => {
                let since = step.now.elapsed;
                self.start(name, Phase::Waiting { since }, step)
            }
        };
        let subject = &mut self.subjects[at];
        subject.known = true;
        if let Phase::Active { alert } = subject.phase {
            if let Some(alert) = self.alerts.iter_mut().find(|a| a.id == alert) {
                alert.occurrences = alert.occurrences.saturating_add(1);
                alert.recurred = true;
            }
        } else {
            subject.occurrences = subject.occurrences.saturating_add(1);
        }
    }

    fn unavailable(&mut self, name: &str) {
        if let Some(at) = self.find(name) {
            let subject = &mut self.subjects[at];
            subject.known = false;
            if matches!(subject.phase, Phase::Pending { .. }) {
                subject.phase = Phase::Idle;
            }
        }
    }

    /// The condition of a subject no longer holds.
    fn clear(&mut self, name: &str, value: Option<f64>, step: &mut Step<'_>) {
        let Some(at) = self.find(name) else { return };
        match std::mem::replace(&mut self.subjects[at].phase, Phase::Idle) {
            Phase::Waiting { .. } => step.counters.suppressed += 1,
            Phase::Active { alert: id } => {
                let over = !self.has_members(id);
                if let Some(alert) = self.alerts.iter_mut().find(|a| a.id == id) {
                    alert.value = value;
                    if over {
                        alert.resolved = Some(step.now.utc);
                    }
                }
            }
            Phase::Pending { .. } | Phase::Idle => {}
        }
    }

    fn has_members(&self, alert: u64) -> bool {
        self.subjects
            .iter()
            .any(|s| s.phase == Phase::Active { alert })
    }

    /// Starts to follow a subject, as the newest one, and returns its position.
    fn start(&mut self, name: &str, phase: Phase, step: &mut Step<'_>) -> usize {
        let (name, last_notice) = if let Some(at) = self.find(name) {
            let old = self.subjects.remove(at);
            (old.name, old.last_notice)
        } else {
            if self.subjects.len() >= MAX_SUBJECTS {
                self.drop_oldest(step);
            }
            (Arc::from(name), None)
        };
        self.subjects.push(Subject {
            name,
            phase,
            began: step.now.utc,
            last_notice,
            known: true,
            value: None,
            occurrences: 0,
        });
        self.subjects.len() - 1
    }

    /// Drops the oldest subject, one that cleared if there is any.
    fn drop_oldest(&mut self, step: &mut Step<'_>) {
        let at = self
            .subjects
            .iter()
            .position(|s| s.phase == Phase::Idle)
            .unwrap_or(0);
        let dropped = self.subjects.remove(at);
        step.counters.dropped_subjects += 1;
        let Phase::Active { alert: id } = dropped.phase else {
            return;
        };
        if self.has_members(id) {
            return;
        }
        if let Some(at) = self.alerts.iter().position(|a| a.id == id) {
            let alert = self.alerts.remove(at);
            step.counters.dropped_alerts += 1;
            step.out
                .push(self.record(&alert, RecordKind::Withdrawn, &step.now));
        }
    }

    /// Repeats and resolves the raised alerts.
    fn settle(&mut self, held: bool, step: &mut Step<'_>) {
        let event = self.is_event();
        let mut at = 0;
        while at < self.alerts.len() {
            let id = self.alerts[at].id;
            let last_notice = self.alerts[at].last_notice;
            let interval_over = match step.noise.interval {
                Some(interval) => step.now.passed(last_notice, interval),
                None => event,
            };
            if event && interval_over && !self.alerts[at].recurred {
                self.alerts[at].resolved.get_or_insert(step.now.utc);
                for subject in &mut self.subjects {
                    if subject.phase == (Phase::Active { alert: id }) {
                        subject.phase = Phase::Idle;
                    }
                }
            }
            if self.alerts[at].resolved.is_some() {
                if held {
                    at += 1;
                } else {
                    let alert = self.alerts.remove(at);
                    step.out
                        .push(self.record(&alert, RecordKind::Resolved, &step.now));
                }
                continue;
            }
            if interval_over && !held && self.is_known(id) {
                self.repeat(at, step);
            }
            at += 1;
        }
    }

    /// Whether some subject of the alert can be read.
    fn is_known(&self, alert: u64) -> bool {
        self.subjects
            .iter()
            .any(|s| s.known && s.phase == Phase::Active { alert })
    }

    fn repeat(&mut self, at: usize, step: &mut Step<'_>) {
        let alert = &mut self.alerts[at];
        alert.last_notice = step.now.elapsed;
        alert.recurred = false;
        let phase = Phase::Active { alert: alert.id };
        let mut subjects = Vec::new();
        let mut count = 0;
        for subject in self.subjects.iter_mut().filter(|s| s.phase == phase) {
            subject.last_notice = Some(step.now.elapsed);
            count += 1;
            if subjects.len() < MAX_LISTED_SUBJECTS {
                subjects.push(Arc::clone(&subject.name));
            }
        }
        let mut record = self.record(&self.alerts[at], RecordKind::Repeated, &step.now);
        record.subjects = subjects;
        record.subject_count = count;
        step.out.push(record);
    }

    /// Raises alerts for the subjects that fired: one each without grouping, or one for all when
    /// the first of them has waited for the grouping window.
    fn raise_due(&mut self, step: &mut Step<'_>) {
        let all = 0..self.subjects.len();
        if step.noise.grouping.is_zero() {
            for at in all {
                if self.due_since(at, step).is_some() {
                    self.raise(at..at + 1, step);
                }
            }
        } else if all
            .clone()
            .filter_map(|at| self.due_since(at, step))
            .any(|since| step.now.passed(since, step.noise.grouping))
        {
            self.raise(all, step);
        }
    }

    /// When the subject fired, if it may be notified now.
    fn due_since(&self, at: usize, step: &Step<'_>) -> Option<Duration> {
        let subject = &self.subjects[at];
        match subject.phase {
            Phase::Waiting { since } if step.noise.may_notify(subject.last_notice, &step.now) => {
                Some(since)
            }
            _ => None,
        }
    }

    /// Raises one alert for the due subjects in `range`, which has at least one.
    fn raise(&mut self, range: Range<usize>, step: &mut Step<'_>) {
        *step.last_alert += 1;
        let mut alert = Alert {
            id: *step.last_alert,
            subjects: Vec::new(),
            subject_count: 0,
            since: step.now.utc,
            raised: step.now.utc,
            last_notice: step.now.elapsed,
            resolved: None,
            value: None,
            occurrences: 0,
            recurred: false,
        };
        for at in range {
            if self.due_since(at, step).is_none() {
                continue;
            }
            let subject = &mut self.subjects[at];
            subject.phase = Phase::Active { alert: alert.id };
            subject.last_notice = Some(step.now.elapsed);
            alert.subject_count += 1;
            if alert.subjects.len() < MAX_LISTED_SUBJECTS {
                alert.subjects.push(Arc::clone(&subject.name));
            }
            alert.since = alert.since.min(subject.began);
            alert.value = alert.value.or(subject.value);
            alert.occurrences = alert.occurrences.saturating_add(subject.occurrences);
        }
        step.out
            .push(self.record(&alert, RecordKind::Raised, &step.now));
        self.alerts.push(alert);
    }

    fn record(&self, alert: &Alert, kind: RecordKind, now: &Moment) -> AlertRecord {
        AlertRecord {
            alert: alert.id,
            kind,
            rule: Arc::clone(&self.id),
            source: self.rule.source,
            trigger: self.rule.trigger,
            severity: self.rule.severity,
            subjects: alert.subjects.clone(),
            subject_count: alert.subject_count,
            value: alert.value,
            occurrences: alert.occurrences,
            since: alert.since,
            raised: alert.raised,
            resolved: alert.resolved,
            at: now.utc,
        }
    }
}
