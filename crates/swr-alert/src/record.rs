// SPDX-License-Identifier: GPL-3.0-or-later

//! What goes into the evaluation and what comes out of it.

use std::sync::Arc;
use std::time::SystemTime;

use swr_config::{AlertSeverity, AlertSource};

use crate::Trigger;

/// What a source said about a subject.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    /// The state the source names is, or is no longer, in effect (`active` rules).
    State(bool),
    /// A measured value (`above` and `below` rules).
    Value(f64),
    /// Something happened or arrived (`occurs` and `absent` rules).
    Event,
    /// The source cannot be read now. It neither fires nor clears a rule: a condition waiting for
    /// its duration starts again, and an active alert stays, without repeats, until it is read.
    Unavailable,
}

/// One reading of a source, taken now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Observation<'a> {
    /// The source.
    pub source: AlertSource,
    /// What the reading is about: a device, a pipeline, a volume or
    /// [`STATION_SUBJECT`](crate::STATION_SUBJECT). Only the first
    /// [`MAX_SUBJECT_BYTES`](crate::MAX_SUBJECT_BYTES) bytes count.
    pub subject: &'a str,
    /// The reading.
    pub reading: Reading,
}

/// Step in the life of an alert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecordKind {
    /// The alert starts.
    Raised,
    /// It is still active after the repeat interval, or its event happened again.
    Repeated,
    /// Every subject cleared; for an `occurs` rule, the event did not happen again in the interval.
    Resolved,
    /// It is no longer followed, without knowing whether it cleared: its rule was changed,
    /// disabled or removed, or its subjects were dropped at the bound.
    Withdrawn,
}

impl RecordKind {
    /// The stable name, as in the notices and the messages of the channels.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Raised => "raised",
            Self::Repeated => "repeated",
            Self::Resolved => "resolved",
            Self::Withdrawn => "withdrawn",
        }
    }
}

/// One record of an alert. It has codes and values only; texts are made from them.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertRecord {
    /// Number of the alert, the same in all its records and unique in the life of the evaluator.
    pub alert: u64,
    /// The step.
    pub kind: RecordKind,
    /// Identifier of the rule.
    pub rule: Arc<str>,
    /// Source of the rule.
    pub source: AlertSource,
    /// Condition of the rule, with its threshold.
    pub trigger: Trigger,
    /// Severity of the rule.
    pub severity: AlertSeverity,
    /// The subjects joined in the alert, at most [`MAX_LISTED_SUBJECTS`](crate::MAX_LISTED_SUBJECTS);
    /// in a repeat, those still active.
    pub subjects: Vec<Arc<str>>,
    /// How many subjects there are, listed or not.
    pub subject_count: usize,
    /// Last value read of a subject of the alert, for a rule on a value.
    pub value: Option<f64>,
    /// Times the event happened so far, for an `occurs` rule; 0 otherwise.
    pub occurrences: u32,
    /// When the condition started to hold, for the earliest subject.
    pub since: SystemTime,
    /// When the alert was raised.
    pub raised: SystemTime,
    /// When it cleared, in a [`RecordKind::Resolved`] record. Earlier than `at` when a quiet period
    /// held the record back.
    pub resolved: Option<SystemTime>,
    /// When this record was made.
    pub at: SystemTime,
}

impl AlertRecord {
    /// When the alert ended, in the record that says so.
    #[must_use]
    pub fn ended(&self) -> Option<SystemTime> {
        match self.kind {
            RecordKind::Raised | RecordKind::Repeated => None,
            RecordKind::Resolved => Some(self.resolved.unwrap_or(self.at)),
            RecordKind::Withdrawn => Some(self.at),
        }
    }
}

/// A record as the application publishes it, on a typed bus: the history, the API and the delivery
/// channels receive the same one.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertEvent {
    /// Identifier of the alert in the history, unique across runs of the application.
    pub id: Arc<str>,
    /// The record.
    pub record: AlertRecord,
}

/// What the evaluation left out, since the evaluator was made.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EvaluationCounters {
    /// Subjects dropped because their rule was at [`MAX_SUBJECTS`](crate::MAX_SUBJECTS).
    pub dropped_subjects: u64,
    /// Active alerts withdrawn because all their subjects were dropped.
    pub dropped_alerts: u64,
    /// Conditions that held for their duration and cleared while the noise settings held them
    /// back, so that no alert was raised.
    pub suppressed: u64,
}
