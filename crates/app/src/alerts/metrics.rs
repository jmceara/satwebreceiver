// SPDX-License-Identifier: GPL-3.0-or-later

//! The measurements of the alert evaluation (task 313): what it holds and everything it lost.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

use super::Counters;

/// Alerts active now.
pub const ACTIVE: &str = "alerts.active";
/// Alerts raised since the start.
pub const RAISED: &str = "alerts.raised";
/// Events of the sources lost to a full queue before the evaluation read them.
pub const EVENTS_LOST: &str = "alerts.events_lost";
/// Records lost to a full queue before they were stored in the history.
pub const RECORDS_LOST: &str = "alerts.records_lost";
/// Records the database refused.
pub const RECORDS_FAILED: &str = "alerts.records_failed";
/// Subjects dropped because their rule followed too many.
pub const SUBJECTS_DROPPED: &str = "alerts.subjects_dropped";
/// Alerts that were not raised because the condition cleared while the noise settings held them.
pub const SUPPRESSED: &str = "alerts.suppressed";

/// The monitor source.
pub struct AlertSourceMetrics(pub Arc<Counters>);

impl MeasurementSource for AlertSourceMetrics {
    fn id(&self) -> &'static str {
        "alerts"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Slow
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(ACTIVE, "alerts", false),
            MeasurementSpec::new(RAISED, "alerts", false),
            MeasurementSpec::new(EVENTS_LOST, "events", false),
            MeasurementSpec::new(RECORDS_LOST, "records", false),
            MeasurementSpec::new(RECORDS_FAILED, "records", false),
            MeasurementSpec::new(SUBJECTS_DROPPED, "subjects", false),
            MeasurementSpec::new(SUPPRESSED, "alerts", false),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let counters = &self.0;
        Ok([
            (ACTIVE, &counters.active),
            (RAISED, &counters.raised),
            (EVENTS_LOST, &counters.events_lost),
            (RECORDS_LOST, &counters.records_lost),
            (RECORDS_FAILED, &counters.records_failed),
            (SUBJECTS_DROPPED, &counters.subjects_dropped),
            (SUPPRESSED, &counters.suppressed),
        ]
        .into_iter()
        .map(|(name, value)| Reading::measured(name, Value::Integer(value.load(Ordering::Relaxed))))
        .collect())
    }
}
