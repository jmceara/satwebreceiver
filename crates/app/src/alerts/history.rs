// SPDX-License-Identifier: GPL-3.0-or-later

//! The writer of the alert history (task 313): a low-priority thread that takes the records from
//! its own bounded queue on the alert bus and stores them. A slow database delays only this
//! thread; a full queue loses its oldest records, which are counted.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant, SystemTime};

use swr_alert::{AlertEvent, AlertRecord, RecordKind, Trigger};
use swr_core::{StopToken, Subscription};
use swr_storage::alerts::{self, AlertState, AlertUpdate, Bounds, Step};
use swr_storage::db::Database;

use super::Counters;

/// Records written in one transaction.
const BATCH: usize = 64;
/// The wait of an idle writer between two looks at the queue.
const IDLE: Duration = Duration::from_millis(500);
/// The interval at which the age of the ended alerts is checked without a new record.
const PRUNE: Duration = Duration::from_hours(1);

/// The row update of a record.
#[must_use]
pub fn update_of(event: &AlertEvent) -> AlertUpdate {
    let AlertEvent { id, record } = event;
    AlertUpdate {
        id: id.to_string(),
        rule: record.rule.to_string(),
        source: record.source.name().to_owned(),
        condition: condition_of(record).to_owned(),
        threshold: threshold_of(record.trigger),
        severity: record.severity.name().to_owned(),
        subjects: record.subjects.iter().map(ToString::to_string).collect(),
        subject_count: u32::try_from(record.subject_count).unwrap_or(u32::MAX),
        value: record.value,
        occurrences: record.occurrences,
        since: record.since,
        raised: record.raised,
        step: match record.kind {
            RecordKind::Raised => Step::Raised,
            RecordKind::Repeated => Step::Repeated(record.at),
            RecordKind::Resolved => {
                Step::Ended(AlertState::Resolved, record.resolved.unwrap_or(record.at))
            }
            RecordKind::Withdrawn => Step::Ended(AlertState::Withdrawn, record.at),
        },
    }
}

fn condition_of(record: &AlertRecord) -> &'static str {
    use swr_alert::AlertCondition as C;
    match record.trigger {
        Trigger::Active => C::Active,
        Trigger::Occurs => C::Occurs,
        Trigger::Above(_) => C::Above,
        Trigger::Below(_) => C::Below,
        Trigger::Absent(_) => C::Absent,
    }
    .name()
}

/// The threshold in the unit of the source (minutes for `absent`).
fn threshold_of(trigger: Trigger) -> Option<f64> {
    match trigger {
        Trigger::Active | Trigger::Occurs => None,
        Trigger::Above(limit) | Trigger::Below(limit) => Some(limit),
        Trigger::Absent(interval) => Some(interval.as_secs_f64() / 60.0),
    }
}

/// The body of the thread. Returns after a stop request, once the queue is empty.
pub fn run(
    database: &Database,
    records: &Subscription<AlertEvent>,
    counters: &Counters,
    bounds: Bounds,
    stop: &StopToken,
) {
    match alerts::withdraw_active_blocking(database, SystemTime::now()) {
        Ok(0) => {}
        Ok(left) => swr_logging::system!(
            info,
            alerts = left,
            "alerts left active by the previous run were withdrawn"
        ),
        Err(error) => {
            swr_logging::system!(warn, %error, "the alerts of the previous run cannot be closed");
        }
    }
    let mut next_prune = Instant::now();
    loop {
        let stopping = stop.is_stopped();
        let batch: Vec<AlertUpdate> = std::iter::from_fn(|| records.try_recv())
            .take(BATCH)
            .map(|delivery| update_of(&delivery.event))
            .collect();
        counters
            .records_lost
            .store(records.dropped_total(), Ordering::Relaxed);
        if !batch.is_empty() || Instant::now() >= next_prune {
            next_prune = Instant::now() + PRUNE;
            if let Err(error) = alerts::record_blocking(database, &batch, bounds, SystemTime::now())
            {
                let failed = u64::try_from(batch.len()).unwrap_or(u64::MAX);
                counters.records_failed.fetch_add(failed, Ordering::Relaxed);
                swr_logging::system!(
                    warn,
                    %error,
                    records = failed,
                    "alert records were not stored in the history"
                );
            }
        }
        if batch.is_empty() {
            if stopping {
                return;
            }
            let _ = stop.wait_timeout(IDLE);
        }
    }
}
