// SPDX-License-Identifier: GPL-3.0-or-later

//! Age of orbital elements. The age counts from the **epoch** of the elements (the instant they
//! describe), not from the moment they were fetched: a freshly downloaded set can still be old.

use std::time::{Duration, SystemTime};

/// Whether the age of a set of elements is within the operator's threshold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgeState {
    /// The epoch is within the threshold.
    Fresh,
    /// The epoch is older than the threshold (`Warning` state in the interface): positions
    /// calculated from it can be off.
    Warning,
}

impl AgeState {
    /// Canonical name, as the API writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fresh => "fresh",
            Self::Warning => "warning",
        }
    }
}

/// How long before `now` the epoch was; zero when the epoch is not in the past.
#[must_use]
pub fn epoch_age(epoch: SystemTime, now: SystemTime) -> Duration {
    now.duration_since(epoch).unwrap_or(Duration::ZERO)
}

/// The state of an age against a threshold in days: `Warning` when the age is **greater than** the
/// threshold.
#[must_use]
pub fn age_state(age: Duration, warn_after_days: u64) -> AgeState {
    if age > Duration::from_secs(warn_after_days.saturating_mul(86_400)) {
        AgeState::Warning
    } else {
        AgeState::Fresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn the_age_counts_from_the_epoch_and_never_goes_negative() {
        let epoch = UNIX_EPOCH + Duration::from_secs(1_000);
        assert_eq!(
            epoch_age(epoch, epoch + Duration::from_secs(90)),
            Duration::from_secs(90)
        );
        assert_eq!(epoch_age(epoch, UNIX_EPOCH), Duration::ZERO);
    }

    #[test]
    fn the_threshold_is_exclusive() {
        let day = Duration::from_secs(86_400);
        assert_eq!(age_state(day * 7, 7), AgeState::Fresh);
        assert_eq!(
            age_state(day * 7 + Duration::from_secs(1), 7),
            AgeState::Warning
        );
        assert_eq!(age_state(Duration::ZERO, 1), AgeState::Fresh);
        assert_eq!(AgeState::Warning.name(), "warning");
    }
}
