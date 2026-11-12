// SPDX-License-Identifier: GPL-3.0-or-later

//! The overload detector of one subscriber (`docs/modules/swr-device.md#backpressure`): fed by the
//! device worker at each snapshot with the counters of the subscriber's queue, never on the
//! acquisition thread.
//!
//! Over a sliding window (5 s by default) it keeps the queue occupancy and whether the queue lost
//! blocks. Its load is the mean occupancy over the window, or 100 % when the queue lost a block
//! within it: a queue that drops is full, and a loss of reception data is the strongest overload
//! signal there is. When the consumer catches up, the samples age out of the window and the load
//! falls by itself; the degradation controller adds its hysteresis on top.

use std::collections::VecDeque;
use std::time::Duration;

use swr_core::QueueStats;

/// Default length of the window.
pub const DEFAULT_OVERLOAD_WINDOW: Duration = Duration::from_secs(5);

/// Most samples kept, whatever the snapshot interval (a bound on the worker's memory).
const MAX_SAMPLES: usize = 600;

#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Duration,
    fill: u8,
    dropped: bool,
}

/// Occupancy and drops of one queue over a sliding window.
#[derive(Debug)]
pub(crate) struct OverloadWindow {
    span: Duration,
    samples: VecDeque<Sample>,
    /// The queue's lost count at the previous observation.
    last_lost: u64,
}

impl OverloadWindow {
    pub(crate) fn new(span: Duration) -> Self {
        Self {
            span,
            samples: VecDeque::new(),
            last_lost: 0,
        }
    }

    /// One observation at `at` (the worker's clock) of the queue's counters.
    pub(crate) fn observe(&mut self, at: Duration, stats: &QueueStats) {
        let lost = stats.lost();
        let dropped = lost > self.last_lost;
        self.last_lost = lost;
        let fill = u8::try_from(stats.fill_percent().min(100)).unwrap_or(100);
        if self.samples.len() == MAX_SAMPLES {
            self.samples.pop_front();
        }
        self.samples.push_back(Sample { at, fill, dropped });
        while self
            .samples
            .front()
            .is_some_and(|s| at.saturating_sub(s.at) > self.span)
        {
            self.samples.pop_front();
        }
    }

    /// The load, percent: 100 when the queue lost a block within the window, otherwise the mean
    /// occupancy (rounded up). `None` before the first observation.
    pub(crate) fn load(&self) -> Option<u8> {
        if self.samples.is_empty() {
            return None;
        }
        if self.dropping() {
            return Some(100);
        }
        let sum: usize = self.samples.iter().map(|s| usize::from(s.fill)).sum();
        let mean = sum.div_ceil(self.samples.len());
        Some(u8::try_from(mean.min(100)).unwrap_or(100))
    }

    /// Whether the queue lost a block within the window.
    pub(crate) fn dropping(&self) -> bool {
        self.samples.iter().any(|s| s.dropped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(len: usize, capacity: usize, dropped: u64) -> QueueStats {
        QueueStats {
            capacity,
            len,
            dropped_newest: dropped,
            ..QueueStats::default()
        }
    }

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn the_load_is_the_mean_occupancy_over_the_window() {
        let mut window = OverloadWindow::new(secs(5));
        assert_eq!(window.load(), None);
        window.observe(secs(0), &stats(0, 10, 0));
        window.observe(secs(1), &stats(5, 10, 0));
        window.observe(secs(2), &stats(10, 10, 0));
        assert_eq!(window.load(), Some(50));
        assert!(!window.dropping());
    }

    #[test]
    fn a_drop_within_the_window_is_full_load_until_it_ages_out() {
        let mut window = OverloadWindow::new(secs(5));
        window.observe(secs(0), &stats(1, 10, 0));
        window.observe(secs(1), &stats(10, 10, 3));
        assert_eq!(window.load(), Some(100));
        assert!(window.dropping());
        // The consumer caught up: no new drop, the queue is empty.
        for n in 2..=6 {
            window.observe(secs(n), &stats(0, 10, 3));
            assert_eq!(window.load(), Some(100), "at {n} s");
        }
        window.observe(secs(7), &stats(0, 10, 3));
        assert_eq!(window.load(), Some(0));
        assert!(!window.dropping());
    }

    #[test]
    fn old_samples_leave_the_window() {
        let mut window = OverloadWindow::new(secs(2));
        window.observe(secs(0), &stats(10, 10, 0));
        window.observe(secs(1), &stats(10, 10, 0));
        window.observe(secs(5), &stats(0, 10, 0));
        assert_eq!(window.load(), Some(0));
    }

    #[test]
    fn the_window_stays_bounded() {
        let mut window = OverloadWindow::new(Duration::MAX);
        for n in 0..10_000 {
            window.observe(Duration::from_millis(n), &stats(1, 10, 0));
        }
        assert!(window.samples.len() <= MAX_SAMPLES);
    }
}
