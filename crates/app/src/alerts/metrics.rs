// SPDX-License-Identifier: GPL-3.0-or-later

//! The measurements of the alert evaluation (task 313): what it holds and everything it lost.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

use super::Counters;
use super::delivery::Delivery;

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

/// Alerts delivered through the external channels.
pub const DELIVERED: &str = "alerts.delivered";
/// Alerts a channel gave up after the last attempt.
pub const DELIVERIES_FAILED: &str = "alerts.deliveries_failed";
/// Records lost to the full queue of a channel.
pub const DELIVERIES_DROPPED: &str = "alerts.deliveries_dropped";

/// The monitor source.
pub struct AlertSourceMetrics(pub Arc<Counters>, pub Delivery);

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
            MeasurementSpec::new(RAISED, "alerts", false).counter(),
            MeasurementSpec::new(EVENTS_LOST, "events", false).counter(),
            MeasurementSpec::new(RECORDS_LOST, "records", false).counter(),
            MeasurementSpec::new(RECORDS_FAILED, "records", false).counter(),
            MeasurementSpec::new(SUBJECTS_DROPPED, "subjects", false).counter(),
            MeasurementSpec::new(SUPPRESSED, "alerts", false).counter(),
            MeasurementSpec::new(DELIVERED, "alerts", false).counter(),
            MeasurementSpec::new(DELIVERIES_FAILED, "alerts", false).counter(),
            MeasurementSpec::new(DELIVERIES_DROPPED, "records", false).counter(),
        ]
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let counters = &self.0;
        let [delivered, failed, dropped] = self.1.totals();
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
        .map(|(name, value)| (name, value.load(Ordering::Relaxed)))
        .chain([
            (DELIVERED, delivered),
            (DELIVERIES_FAILED, failed),
            (DELIVERIES_DROPPED, dropped),
        ])
        .map(|(name, value)| Reading::measured(name, Value::Integer(value)))
        .collect())
    }
}
