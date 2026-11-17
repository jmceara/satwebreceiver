// SPDX-License-Identifier: GPL-3.0-or-later

//! The series of an image animation (task 221): the frames of one product in a time range and the
//! gaps between them. Pure functions: the query itself is [`swr_storage::index::series`].
//!
//! A gap is an interval in which frames of the product should have arrived and did not. It needs the
//! nominal repeat time of the product kind (from its catalog); without one nothing is a gap, because
//! the interval between two images of a continuous or variable product says nothing about a loss.

use std::time::{Duration, SystemTime};

/// An interval longer than this many repeat times between two frames is a gap.
pub const GAP_FACTOR: f64 = 1.5;
/// The longest range a series can cover.
pub const MAX_RANGE: Duration = Duration::from_hours(7 * 24);

/// An interval in which frames are missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// Start of the interval: the previous frame, or the start of the range.
    pub from: SystemTime,
    /// End of the interval: the next frame, or the end of the range (never after `now`).
    pub to: SystemTime,
    /// How many frames the nominal repeat time says should have arrived in between.
    pub missing_frames: u32,
}

/// The oldest-first `rows` limited to the newest `max` of them, and whether any was left out.
#[must_use]
pub fn keep_newest<T>(mut rows: Vec<T>, max: usize) -> (Vec<T>, bool) {
    if rows.len() <= max {
        return (rows, false);
    }
    let excess = rows.len() - max;
    rows.drain(..excess);
    (rows, true)
}

/// The gaps of a series. `frames` are the times of the frames, oldest first; the range is `[from,
/// to)` and its end counts only up to `now` (a range that reaches into the future has no missing
/// frames yet). `repeat_minutes` is the nominal repeat time of the product kind: `None` or zero gives
/// no gap. Every interval between consecutive frames, and the ones between the start of the range and
/// the first frame and between the last frame and the end, longer than [`GAP_FACTOR`] times the
/// repeat time is a gap of `round(interval / repeat) - 1` frames. A range with no frame is one gap.
#[must_use]
pub fn gaps(
    frames: &[SystemTime],
    from: SystemTime,
    to: SystemTime,
    now: SystemTime,
    repeat_minutes: Option<u32>,
) -> Vec<Gap> {
    let Some(repeat) = repeat_minutes.filter(|minutes| *minutes > 0) else {
        return Vec::new();
    };
    let repeat_seconds = f64::from(repeat) * 60.0;
    let end = to.min(now);
    let mut points = Vec::with_capacity(frames.len() + 2);
    points.push(from);
    points.extend(frames.iter().copied());
    points.push(end);
    let mut found = Vec::new();
    for pair in points.windows(2) {
        let (start, stop) = (pair[0], pair[1]);
        let Ok(interval) = stop.duration_since(start) else {
            continue;
        };
        let seconds = interval.as_secs_f64();
        if seconds <= GAP_FACTOR * repeat_seconds {
            continue;
        }
        let missing = (seconds / repeat_seconds).round() - 1.0;
        found.push(Gap {
            from: start,
            to: stop,
            // A range is at most seven days, so this never saturates for a real repeat time.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            missing_frames: missing.clamp(0.0, f64::from(u32::MAX)) as u32,
        });
    }
    found
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    fn at(minutes: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_700_000_000 + minutes * 60)
    }

    fn times(minutes: &[u64]) -> Vec<SystemTime> {
        minutes.iter().map(|m| at(*m)).collect()
    }

    #[test]
    fn frames_on_the_repeat_time_have_no_gap() {
        // Every 10 minutes from the start of the range to its end: nothing is missing.
        let frames = times(&[0, 10, 20, 30, 40, 50]);
        assert!(gaps(&frames, at(0), at(60), at(600), Some(10)).is_empty());
        // A little jitter up to 1.5 times the repeat time is not a gap.
        let late = times(&[0, 10, 25, 35]);
        assert!(gaps(&late, at(0), at(40), at(600), Some(10)).is_empty());
    }

    #[test]
    fn a_gap_in_the_middle_counts_the_frames_missing() {
        let frames = times(&[0, 10, 50, 60]);
        let found = gaps(&frames, at(0), at(70), at(600), Some(10));
        assert_eq!(
            found,
            vec![Gap {
                from: at(10),
                to: at(50),
                missing_frames: 3
            }]
        );
        // Just beyond 1.5 times the repeat time is a gap of one frame.
        let found = gaps(&times(&[0, 16]), at(0), at(26), at(600), Some(10));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].missing_frames, 1);
        // Exactly 1.5 times is not.
        assert!(gaps(&times(&[0, 15]), at(0), at(25), at(600), Some(10)).is_empty());
    }

    #[test]
    fn a_gap_at_the_start_and_at_the_end_of_the_range() {
        let frames = times(&[40, 50]);
        let found = gaps(&frames, at(0), at(100), at(600), Some(10));
        assert_eq!(
            found,
            vec![
                Gap {
                    from: at(0),
                    to: at(40),
                    missing_frames: 3
                },
                Gap {
                    from: at(50),
                    to: at(100),
                    missing_frames: 4
                },
            ]
        );
    }

    #[test]
    fn the_end_of_the_range_counts_up_to_now_only() {
        let frames = times(&[0, 10]);
        // The range reaches 100 minutes but it is minute 25 now: the last interval is 15 minutes.
        let found = gaps(&frames, at(0), at(100), at(25), Some(10));
        assert!(found.is_empty(), "{found:?}");
        let found = gaps(&frames, at(0), at(100), at(60), Some(10));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].to, at(60));
        assert_eq!(found[0].missing_frames, 4);
        // Now before the start of the range: nothing to say.
        assert!(gaps(&[], at(50), at(100), at(10), Some(10)).is_empty());
    }

    #[test]
    fn an_empty_range_is_one_gap() {
        let found = gaps(&[], at(0), at(60), at(600), Some(10));
        assert_eq!(
            found,
            vec![Gap {
                from: at(0),
                to: at(60),
                missing_frames: 5
            }]
        );
    }

    #[test]
    fn without_a_repeat_time_nothing_is_a_gap() {
        let frames = times(&[0, 500]);
        assert!(gaps(&frames, at(0), at(1000), at(2000), None).is_empty());
        assert!(gaps(&frames, at(0), at(1000), at(2000), Some(0)).is_empty());
    }

    #[test]
    fn the_newest_frames_are_kept_when_there_are_more_than_the_limit() {
        let (kept, truncated) = keep_newest(vec![1, 2, 3, 4, 5], 3);
        assert_eq!((kept, truncated), (vec![3, 4, 5], true));
        let (kept, truncated) = keep_newest(vec![1, 2, 3], 3);
        assert_eq!((kept, truncated), (vec![1, 2, 3], false));
        let (kept, truncated) = keep_newest(Vec::<u8>::new(), 3);
        assert_eq!((kept, truncated), (vec![], false));
    }
}
