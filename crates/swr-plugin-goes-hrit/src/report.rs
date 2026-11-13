// SPDX-License-Identifier: GPL-3.0-or-later

//! A statistics cell shared between a stage and its readers (tasks 081–083): the stage publishes
//! a copy of its counters once per reporting interval with `try_lock`, so the data path never
//! waits for a reader (a publication that finds the cell busy is skipped and the next one carries
//! the values); `clone_from` reuses the cell's buffers, so publishing allocates nothing once the
//! cell has held a value of the same size.

use std::sync::Mutex;
use std::time::Duration;

/// The cell.
#[derive(Debug)]
pub struct Published<T> {
    interval: Duration,
    cell: Mutex<Option<T>>,
}

impl<T: Clone> Published<T> {
    /// A cell published every `interval` of stream time (at least 10 ms).
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval: interval.max(Duration::from_millis(10)),
            cell: Mutex::new(None),
        }
    }

    /// The reporting interval.
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Stores `value` unless a reader holds the cell (stage side, never blocks).
    pub fn publish(&self, value: &T) {
        if let Ok(mut cell) = self.cell.try_lock() {
            match cell.as_mut() {
                Some(current) => current.clone_from(value),
                None => *cell = Some(value.clone()),
            }
        }
    }

    /// The latest published value; `None` before the first publication.
    #[must_use]
    pub fn snapshot(&self) -> Option<T> {
        self.cell.lock().ok().and_then(|c| c.clone())
    }
}

impl<T: Clone> Default for Published<T> {
    /// Interval of 1 s.
    fn default() -> Self {
        Self::new(Duration::from_secs(1))
    }
}

/// When to publish: every `interval` of stream time, or every `fallback` units when the units
/// carry no time.
#[derive(Debug)]
pub(crate) struct Pacer {
    interval: Duration,
    fallback: u64,
    last: Option<Duration>,
    units: u64,
}

impl Pacer {
    pub(crate) fn new(interval: Duration, fallback: u64) -> Self {
        Self {
            interval,
            fallback: fallback.max(1),
            last: None,
            units: 0,
        }
    }

    /// One unit at stream time `now`; true when a publication is due.
    pub(crate) fn tick(&mut self, now: Option<Duration>) -> bool {
        self.units += 1;
        let due = match (now, self.last) {
            (Some(now), Some(last)) => now.saturating_sub(last) >= self.interval,
            (Some(_), None) => true,
            (None, _) => self.units >= self.fallback,
        };
        if due {
            self.units = 0;
            if now.is_some() {
                self.last = now;
            }
        }
        due
    }

    pub(crate) fn reset(&mut self) {
        self.last = None;
        self.units = 0;
    }
}

/// Stream time of units: the offset of each unit's acquisition time from the first one seen.
#[derive(Debug, Default)]
pub(crate) struct StreamClock {
    epoch: Option<std::time::Instant>,
}

impl StreamClock {
    pub(crate) fn time(&mut self, at: Option<std::time::Instant>) -> Option<Duration> {
        let at = at?;
        let epoch = *self.epoch.get_or_insert(at);
        Some(at.saturating_duration_since(epoch))
    }

    pub(crate) fn reset(&mut self) {
        self.epoch = None;
    }
}
