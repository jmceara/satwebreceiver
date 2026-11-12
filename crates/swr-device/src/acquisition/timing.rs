// SPDX-License-Identifier: GPL-3.0-or-later

//! Sample loss found from timing: the driver stamps the arrival of a block (`ReadInfo::received_at`)
//! and the sample rate says how many samples were due since a reference. When fewer arrived (or
//! were reported lost by the driver) than were due, beyond a tolerance, samples were lost without
//! the driver counting them.
//!
//! Only the driver's timestamps are compared, never the time the acquisition thread happened to
//! read: a late reader finds the samples buffered by the driver, which is not a loss. The
//! reference is renewed after each window so that the drift between the device clock and the
//! system clock (tens of ppm) never accumulates into a false gap; a gap shorter than the tolerance
//! is not seen by this check (the driver counters remain the primary source).

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug)]
struct Anchor {
    /// Driver time of a block's first sample.
    time: Instant,
    /// Samples accounted for since that sample (delivered or reported lost).
    accounted: u64,
}

/// Timing check of one stream. Plain data, no allocation.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TimingCheck {
    tolerance: Duration,
    window: Duration,
    anchor: Option<Anchor>,
}

impl TimingCheck {
    pub(crate) fn new(tolerance: Duration, window: Duration) -> Self {
        Self {
            tolerance,
            window,
            anchor: None,
        }
    }

    /// Forgets the reference (resumption, retune, rate change): the next timed block starts a new
    /// one.
    pub(crate) fn reset(&mut self) {
        self.anchor = None;
    }

    /// A block whose first sample arrived at `first` (driver time), holding `samples`, with
    /// `reported_lost` samples reported lost by the driver just before it, at `rate` samples per
    /// second. Returns the samples found missing before this block, if beyond the tolerance.
    pub(crate) fn observe(
        &mut self,
        first: Instant,
        samples: u64,
        reported_lost: u64,
        rate: u64,
    ) -> Option<u64> {
        if rate == 0 {
            self.anchor = None;
            return None;
        }
        let Some(anchor) = self.anchor.as_mut() else {
            self.anchor = Some(Anchor {
                time: first,
                accounted: samples,
            });
            return None;
        };
        let Some(elapsed) = first.checked_duration_since(anchor.time) else {
            // The driver's clock went backwards: start again from here.
            self.anchor = Some(Anchor {
                time: first,
                accounted: samples,
            });
            return None;
        };
        let due = samples_in(elapsed, rate);
        let accounted = anchor.accounted.saturating_add(reported_lost);
        let missing = due.saturating_sub(accounted);
        if missing > samples_in(self.tolerance, rate) {
            self.anchor = Some(Anchor {
                time: first,
                accounted: samples,
            });
            return Some(missing);
        }
        if elapsed >= self.window {
            self.anchor = Some(Anchor {
                time: first,
                accounted: samples,
            });
        } else {
            anchor.accounted = accounted.saturating_add(samples);
        }
        None
    }

    /// A block without a driver timestamp (a read that continues a driver block): its samples
    /// still count toward the reference.
    pub(crate) fn observe_untimed(&mut self, samples: u64, reported_lost: u64) {
        if let Some(anchor) = self.anchor.as_mut() {
            anchor.accounted = anchor
                .accounted
                .saturating_add(samples)
                .saturating_add(reported_lost);
        }
    }
}

/// Samples at `rate` in `duration`, rounded down.
fn samples_in(duration: Duration, rate: u64) -> u64 {
    let samples = duration.as_nanos() * u128::from(rate) / 1_000_000_000;
    u64::try_from(samples).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u64 = 1_000_000;
    const BLOCK: u64 = 10_000; // 10 ms at RATE

    fn check() -> TimingCheck {
        TimingCheck::new(Duration::from_millis(20), Duration::from_secs(10))
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn a_steady_stream_has_no_gap() {
        let start = Instant::now();
        let mut timing = check();
        for n in 0..500 {
            assert_eq!(timing.observe(start + ms(n * 10), BLOCK, 0, RATE), None);
        }
    }

    #[test]
    fn jitter_within_the_tolerance_is_not_a_gap() {
        let start = Instant::now();
        let mut timing = check();
        for n in 0..100u64 {
            let jitter = if n % 2 == 0 { ms(15) } else { ms(0) };
            assert_eq!(
                timing.observe(start + ms(n * 10) + jitter, BLOCK, 0, RATE),
                None
            );
        }
    }

    #[test]
    fn missing_samples_beyond_the_tolerance_are_found_once() {
        let start = Instant::now();
        let mut timing = check();
        assert_eq!(timing.observe(start, BLOCK, 0, RATE), None);
        assert_eq!(timing.observe(start + ms(10), BLOCK, 0, RATE), None);
        // 50 ms (5 blocks) never arrived.
        let gap = timing.observe(start + ms(70), BLOCK, 0, RATE);
        assert_eq!(gap, Some(50_000));
        assert_eq!(timing.observe(start + ms(80), BLOCK, 0, RATE), None);
    }

    #[test]
    fn samples_reported_lost_by_the_driver_are_not_counted_again() {
        let start = Instant::now();
        let mut timing = check();
        timing.observe(start, BLOCK, 0, RATE);
        timing.observe(start + ms(10), BLOCK, 0, RATE);
        assert_eq!(timing.observe(start + ms(70), BLOCK, 50_000, RATE), None);
    }

    #[test]
    fn untimed_reads_count_toward_the_reference() {
        let start = Instant::now();
        let mut timing = check();
        timing.observe(start, BLOCK / 2, 0, RATE);
        timing.observe_untimed(BLOCK / 2, 0);
        for n in 1..50u64 {
            assert_eq!(timing.observe(start + ms(n * 10), BLOCK / 2, 0, RATE), None);
            timing.observe_untimed(BLOCK / 2, 0);
        }
    }

    #[test]
    fn the_reference_is_renewed_so_that_clock_drift_does_not_accumulate() {
        // The device delivers 100 ppm fewer samples than the system clock expects: after 10 minutes
        // that is 60 ms of samples, more than the tolerance, yet no gap is reported.
        let start = Instant::now();
        let mut timing = check();
        let mut time = Duration::ZERO;
        let block_time = Duration::from_micros(10_001); // 10 ms + 100 ppm
        for _ in 0..60_000 {
            assert_eq!(timing.observe(start + time, BLOCK, 0, RATE), None);
            time += block_time;
        }
    }

    #[test]
    fn a_reset_or_a_clock_going_back_starts_a_new_reference() {
        let start = Instant::now() + ms(1_000);
        let mut timing = check();
        timing.observe(start, BLOCK, 0, RATE);
        timing.reset();
        assert_eq!(timing.observe(start + ms(500), BLOCK, 0, RATE), None);
        assert_eq!(timing.observe(start, BLOCK, 0, RATE), None);
        assert_eq!(timing.observe(start + ms(10), BLOCK, 0, RATE), None);
        assert_eq!(timing.observe(start + ms(20), BLOCK, 0, 0), None);
    }
}
