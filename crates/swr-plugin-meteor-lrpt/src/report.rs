// SPDX-License-Identifier: GPL-3.0-or-later

//! Report cells (task 291): where a stage publishes its estimates and counters for the monitoring
//! side. A stage publishes at most once per interval and never waits: when a reader holds the
//! cell, that publication is skipped (the next one carries newer values). A reader gets a copy and
//! the age of the last publication; a cell no stage published into is empty, never zero.

use std::sync::{Mutex, PoisonError, TryLockError};
use std::time::{Duration, Instant};

/// The shortest publication interval a cell accepts.
const MIN_INTERVAL: Duration = Duration::from_millis(10);

/// One published value of type `T` with its publication time.
#[derive(Debug)]
pub struct Report<T> {
    interval: Duration,
    value: Mutex<Option<(T, Instant)>>,
}

impl<T: Clone> Report<T> {
    /// An empty cell whose stages publish once per `interval` (at least 10 ms).
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval: interval.max(MIN_INTERVAL),
            value: Mutex::new(None),
        }
    }

    /// The publication interval.
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Stores `value` unless a reader holds the cell (stage side: never blocks).
    pub fn publish(&self, value: T) {
        let mut guard = match self.value.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return,
        };
        *guard = Some((value, Instant::now()));
    }

    /// The last value published, `None` before the first publication.
    #[must_use]
    pub fn snapshot(&self) -> Option<T> {
        self.lock().as_ref().map(|(value, _)| value.clone())
    }

    /// The time since the last publication, `None` before the first one.
    #[must_use]
    pub fn age(&self) -> Option<Duration> {
        self.lock().as_ref().map(|(_, at)| at.elapsed())
    }

    /// Forgets the value (a new reception starts).
    pub fn clear(&self) {
        *self.lock() = None;
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<(T, Instant)>> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// When a stage publishes: once per interval of its cell.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    last: Option<Instant>,
}

impl Pace {
    /// Whether `interval` has passed since the last time this returned `true` (always the first
    /// time).
    pub(crate) fn due(&mut self, interval: Duration) -> bool {
        let now = Instant::now();
        if self
            .last
            .is_some_and(|last| now.duration_since(last) < interval)
        {
            return false;
        }
        self.last = Some(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_is_empty_until_published_and_keeps_the_last_value() {
        let cell = Report::<u32>::new(Duration::ZERO);
        assert_eq!(cell.interval(), MIN_INTERVAL);
        assert_eq!(cell.snapshot(), None);
        assert_eq!(cell.age(), None);
        cell.publish(3);
        cell.publish(4);
        assert_eq!(cell.snapshot(), Some(4));
        assert!(cell.age().is_some());
        cell.clear();
        assert_eq!(cell.snapshot(), None);
    }

    #[test]
    fn publishing_skips_while_a_reader_holds_the_cell() {
        let cell = Report::<u32>::new(Duration::from_secs(1));
        cell.publish(1);
        let held = cell.lock();
        cell.publish(2);
        drop(held);
        assert_eq!(cell.snapshot(), Some(1));
    }

    #[test]
    fn the_pace_is_due_once_per_interval() {
        let mut pace = Pace::default();
        assert!(pace.due(Duration::from_secs(60)));
        assert!(!pace.due(Duration::from_secs(60)));
        assert!(pace.due(Duration::ZERO));
    }
}
