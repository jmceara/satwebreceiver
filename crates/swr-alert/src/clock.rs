// SPDX-License-Identifier: GPL-3.0-or-later

//! The time the evaluation reads, injected so that tests simulate it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// The clock of the evaluation. Intervals are measured with [`Clock::elapsed`], so a correction of
/// the system time neither fires nor delays an alert; records carry [`Clock::utc`].
pub trait Clock {
    /// Time elapsed since an origin of the clock; never decreases.
    fn elapsed(&self) -> Duration;
    /// The current time.
    fn utc(&self) -> SystemTime;
    /// Seconds to add to UTC now for the time zone of the station (daylight saving included).
    fn utc_offset_seconds(&self) -> i32;
}

/// One reading of the clock, shared by everything a call evaluates.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub elapsed: Duration,
    pub utc: SystemTime,
    pub local: LocalMinute,
}

impl Moment {
    pub fn read(clock: &impl Clock) -> Self {
        let utc = clock.utc();
        Self {
            elapsed: clock.elapsed(),
            utc,
            local: LocalMinute::new(utc, clock.utc_offset_seconds()),
        }
    }

    /// Whether `interval` has passed since `start`.
    pub fn passed(&self, start: Duration, interval: Duration) -> bool {
        self.elapsed.saturating_sub(start) >= interval
    }
}

/// A minute of the week at the station.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LocalMinute {
    /// Day of the week, Monday is 0.
    pub day: usize,
    /// Minute of the day.
    pub minute: u16,
}

impl LocalMinute {
    fn new(utc: SystemTime, offset_seconds: i32) -> Self {
        let seconds = match utc.duration_since(UNIX_EPOCH) {
            Ok(after) => i64::try_from(after.as_secs()).unwrap_or(0),
            // Before 1970 only on a machine without a set clock.
            Err(_) => 0,
        };
        let minutes = (seconds + i64::from(offset_seconds)).div_euclid(60);
        // 1970-01-01 was a Thursday.
        let day = (minutes.div_euclid(1_440) + 3).rem_euclid(7);
        Self {
            day: usize::try_from(day).unwrap_or(0),
            minute: u16::try_from(minutes.rem_euclid(1_440)).unwrap_or(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_local_minute_follows_the_offset_across_midnight_and_the_week() {
        // 2026-12-21 (a Monday), 01:30 UTC.
        let utc = UNIX_EPOCH + Duration::from_mins(29_963_610);
        let at = |offset| LocalMinute::new(utc, offset);
        assert_eq!(at(0), LocalMinute { day: 0, minute: 90 });
        assert_eq!(
            at(-3 * 3_600),
            LocalMinute {
                day: 6,
                minute: 1_350
            }
        );
        assert_eq!(
            at(19_800),
            LocalMinute {
                day: 0,
                minute: 420
            }
        );
        assert_eq!(
            LocalMinute::new(UNIX_EPOCH, -60),
            LocalMinute {
                day: 2,
                minute: 1_439
            }
        );
    }
}
