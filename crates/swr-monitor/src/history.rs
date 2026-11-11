// SPDX-License-Identifier: GPL-3.0-or-later

//! Fixed-size history of one measurement: a ring that never grows.

use std::collections::VecDeque;
use std::time::SystemTime;

/// One entry of a history.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HistoryPoint {
    /// When the sample was taken.
    pub time: SystemTime,
    /// The value; `None` when the measurement was unavailable.
    pub value: Option<f64>,
}

/// A ring of the most recent points.
#[derive(Debug)]
pub struct History {
    points: VecDeque<HistoryPoint>,
    capacity: usize,
}

impl History {
    /// A ring that keeps at most `capacity` points (at least one). The memory is reserved once.
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let capacity = capacity.max(1);
        Self {
            points: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Adds a point, dropping the oldest when the ring is full.
    pub fn push(&mut self, point: HistoryPoint) {
        if self.points.len() == self.capacity {
            self.points.pop_front();
        }
        self.points.push_back(point);
    }

    /// The points, oldest first.
    #[must_use]
    pub fn points(&self) -> Vec<HistoryPoint> {
        self.points.iter().copied().collect()
    }

    /// Number of points kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.points.len()
    }

    /// Whether no point is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// The most points the ring keeps.
    #[must_use]
    pub fn capacity(&self) -> usize {
        self.capacity
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn point(second: u64, value: f64) -> HistoryPoint {
        HistoryPoint {
            time: UNIX_EPOCH + Duration::from_secs(second),
            value: Some(value),
        }
    }

    #[test]
    fn keeps_only_the_newest_points_in_order() {
        let mut history = History::new(3);
        for i in 0..10_u32 {
            history.push(point(u64::from(i), f64::from(i)));
        }
        let kept: Vec<_> = history.points().iter().map(|p| p.value).collect();
        assert_eq!(kept, [Some(7.0), Some(8.0), Some(9.0)]);
        assert_eq!(history.len(), 3);
        assert_eq!(history.capacity(), 3);
    }

    #[test]
    fn capacity_is_at_least_one() {
        let mut history = History::new(0);
        assert!(history.is_empty());
        history.push(point(1, 1.0));
        history.push(point(2, 2.0));
        assert_eq!(history.len(), 1);
    }
}
