// SPDX-License-Identifier: GPL-3.0-or-later

//! Metric types of the reception path (task 066, `docs/modules/swr-core.md#metrics`): counters,
//! gauges and latency histograms with fixed buckets. Updating is one or a few atomic operations,
//! allowed on every thread including acquisition; reading happens on the monitoring side.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// A count that only grows.
#[derive(Debug, Default)]
pub struct Counter {
    value: AtomicU64,
}

impl Counter {
    /// Adds `n`.
    pub fn add(&self, n: u64) {
        self.value.fetch_add(n, Ordering::Relaxed);
    }

    /// The count.
    #[must_use]
    pub fn get(&self) -> u64 {
        self.value.load(Ordering::Relaxed)
    }
}

/// A value that goes up and down (occupancy, bytes in use).
#[derive(Debug, Default)]
pub struct Gauge {
    value: AtomicU64,
}

impl Gauge {
    /// Sets the value.
    pub fn set(&self, value: u64) {
        self.value.store(value, Ordering::Relaxed);
    }

    /// The value.
    #[must_use]
    pub fn get(&self) -> u64 {
        self.value.load(Ordering::Relaxed)
    }
}

/// Upper bounds of the latency buckets, in microseconds; a last bucket holds everything above.
pub const LATENCY_BUCKETS_US: [u64; 13] = [
    100, 250, 500, 1_000, 2_500, 5_000, 10_000, 25_000, 50_000, 100_000, 250_000, 500_000,
    1_000_000,
];

/// A latency histogram with the fixed buckets of [`LATENCY_BUCKETS_US`].
#[derive(Debug, Default)]
pub struct LatencyHistogram {
    buckets: [AtomicU64; LATENCY_BUCKETS_US.len() + 1],
    count: AtomicU64,
    sum_us: AtomicU64,
    max_us: AtomicU64,
}

/// A copy of a histogram.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistogramSnapshot {
    /// Count per bucket, in the order of [`LATENCY_BUCKETS_US`], then the overflow bucket.
    pub buckets: Vec<u64>,
    /// Values recorded.
    pub count: u64,
    /// Sum of the values, microseconds.
    pub sum_us: u64,
    /// Largest value, microseconds.
    pub max_us: u64,
}

impl HistogramSnapshot {
    /// Mean, microseconds; `None` without values.
    #[must_use]
    pub fn mean_us(&self) -> Option<u64> {
        self.sum_us.checked_div(self.count)
    }

    /// The upper bound of the bucket that holds the `percent` percentile, microseconds (an upper
    /// estimate); the maximum for the overflow bucket; `None` without values.
    #[must_use]
    pub fn percentile_us(&self, percent: u64) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        let rank = (self.count * percent.min(100)).div_ceil(100).max(1);
        let mut seen = 0;
        for (index, count) in self.buckets.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return Some(
                    LATENCY_BUCKETS_US
                        .get(index)
                        .copied()
                        .unwrap_or(self.max_us),
                );
            }
        }
        Some(self.max_us)
    }

    /// The values recorded since `earlier` (a snapshot of the same histogram taken before).
    #[must_use]
    pub fn since(&self, earlier: &Self) -> Self {
        Self {
            buckets: self
                .buckets
                .iter()
                .zip(earlier.buckets.iter().chain(std::iter::repeat(&0)))
                .map(|(now, before)| now.saturating_sub(*before))
                .collect(),
            count: self.count.saturating_sub(earlier.count),
            sum_us: self.sum_us.saturating_sub(earlier.sum_us),
            max_us: self.max_us,
        }
    }
}

impl LatencyHistogram {
    /// Records one value. A few relaxed atomic operations; never allocates.
    pub fn record(&self, latency: Duration) {
        let us = u64::try_from(latency.as_micros()).unwrap_or(u64::MAX);
        let index = LATENCY_BUCKETS_US
            .iter()
            .position(|bound| us <= *bound)
            .unwrap_or(LATENCY_BUCKETS_US.len());
        self.buckets[index].fetch_add(1, Ordering::Relaxed);
        self.count.fetch_add(1, Ordering::Relaxed);
        self.sum_us.fetch_add(us, Ordering::Relaxed);
        self.max_us.fetch_max(us, Ordering::Relaxed);
    }

    /// A copy of the histogram; each field is read atomically, the set is not one snapshot.
    #[must_use]
    pub fn snapshot(&self) -> HistogramSnapshot {
        HistogramSnapshot {
            buckets: self
                .buckets
                .iter()
                .map(|b| b.load(Ordering::Relaxed))
                .collect(),
            count: self.count.load(Ordering::Relaxed),
            sum_us: self.sum_us.load(Ordering::Relaxed),
            max_us: self.max_us.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::thread;

    use super::*;

    #[test]
    fn counters_and_gauges_are_exact_under_concurrency() {
        let counter = Arc::new(Counter::default());
        let threads: Vec<_> = (0..4)
            .map(|_| {
                let counter = Arc::clone(&counter);
                thread::spawn(move || {
                    for _ in 0..100_000 {
                        counter.add(1);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap_or_else(|_| unreachable!());
        }
        assert_eq!(counter.get(), 400_000);
        let gauge = Gauge::default();
        gauge.set(7);
        assert_eq!(gauge.get(), 7);
    }

    #[test]
    fn values_land_in_their_bucket() {
        let histogram = LatencyHistogram::default();
        for us in [50, 100, 101, 999, 1_000, 2_000_000] {
            histogram.record(Duration::from_micros(us));
        }
        let snapshot = histogram.snapshot();
        assert_eq!(snapshot.buckets[0], 2, "50 and 100 µs");
        assert_eq!(snapshot.buckets[1], 1, "101 µs");
        assert_eq!(snapshot.buckets[3], 2, "999 and 1000 µs");
        assert_eq!(snapshot.buckets[LATENCY_BUCKETS_US.len()], 1, "overflow");
        assert_eq!(snapshot.count, 6);
        assert_eq!(snapshot.max_us, 2_000_000);
        assert_eq!(
            snapshot.mean_us(),
            Some((50 + 100 + 101 + 999 + 1_000 + 2_000_000) / 6)
        );
    }

    #[test]
    fn percentiles_and_differences() {
        let histogram = LatencyHistogram::default();
        for _ in 0..90 {
            histogram.record(Duration::from_millis(1));
        }
        let before = histogram.snapshot();
        for _ in 0..10 {
            histogram.record(Duration::from_millis(40));
        }
        let snapshot = histogram.snapshot();
        assert_eq!(snapshot.percentile_us(50), Some(1_000));
        assert_eq!(snapshot.percentile_us(95), Some(50_000));
        assert_eq!(snapshot.percentile_us(100), Some(50_000));
        let recent = snapshot.since(&before);
        assert_eq!(recent.count, 10);
        assert_eq!(recent.percentile_us(50), Some(50_000));
        assert_eq!(HistogramSnapshot::default().percentile_us(50), None);
        assert_eq!(HistogramSnapshot::default().mean_us(), None);
    }

    #[test]
    fn a_large_value_overflows_into_the_last_bucket_with_its_maximum() {
        let histogram = LatencyHistogram::default();
        histogram.record(Duration::from_secs(5));
        let snapshot = histogram.snapshot();
        assert_eq!(snapshot.percentile_us(99), Some(5_000_000));
    }
}
