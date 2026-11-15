// SPDX-License-Identifier: GPL-3.0-or-later

//! The disk-space guard of the product store (task 087, `docs/operations/storage.md#disk-space-guard`).
//!
//! The free space of the volume of the products comes from a small contract injected by the
//! composition root ([`FreeSpace`]); the measurement is refreshed at a bounded interval and
//! adjusted by what the store writes in between, so a burst of large files cannot pass the limit
//! unseen. Near the limit the level is [`SpaceLevel::Low`] (a warning); below it a product that
//! would leave less than the minimum is refused and the level is [`SpaceLevel::Exhausted`]
//! (an error). The guard never deletes anything.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Free space, in octets, of the volume that holds a path; `None` when it cannot be measured.
pub type FreeSpace = Arc<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// Default interval between two measurements.
pub const DEFAULT_CHECK_INTERVAL: Duration = Duration::from_secs(5);

/// Where the free space stands against the minimum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpaceLevel {
    /// Not measured, or the guard is off (minimum 0): nothing is refused.
    #[default]
    Unknown,
    /// Comfortably above the minimum.
    Ok,
    /// Less than twice the minimum is left: a warning.
    Low,
    /// Less than the minimum is left: new products are refused.
    Exhausted,
}

impl SpaceLevel {
    /// Stable name used by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Ok => "ok",
            Self::Low => "low",
            Self::Exhausted => "exhausted",
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Ok => 1,
            Self::Low => 2,
            Self::Exhausted => 3,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Ok,
            2 => Self::Low,
            3 => Self::Exhausted,
            _ => Self::Unknown,
        }
    }
}

/// The part of the guard other threads read: the minimum, the last measurement and the level.
#[derive(Debug)]
pub(crate) struct SpaceShared {
    min_free: AtomicU64,
    /// Octets free at the last measurement, adjusted by what was written since; `u64::MAX` when
    /// unknown.
    free: AtomicU64,
    level: AtomicU8,
}

const UNKNOWN: u64 = u64::MAX;

impl SpaceShared {
    pub(crate) fn new(min_free_bytes: u64) -> Self {
        Self {
            min_free: AtomicU64::new(min_free_bytes),
            free: AtomicU64::new(UNKNOWN),
            level: AtomicU8::new(SpaceLevel::Unknown.code()),
        }
    }

    pub(crate) fn set_min_free(&self, bytes: u64) {
        self.min_free.store(bytes, Ordering::Relaxed);
        self.classify();
    }

    pub(crate) fn min_free(&self) -> u64 {
        self.min_free.load(Ordering::Relaxed)
    }

    pub(crate) fn free(&self) -> Option<u64> {
        match self.free.load(Ordering::Relaxed) {
            UNKNOWN => None,
            free => Some(free),
        }
    }

    pub(crate) fn level(&self) -> SpaceLevel {
        SpaceLevel::from_code(self.level.load(Ordering::Relaxed))
    }

    fn set_free(&self, free: Option<u64>) {
        self.free.store(free.unwrap_or(UNKNOWN), Ordering::Relaxed);
        self.classify();
    }

    /// Takes `written` octets off the last measurement.
    fn spend(&self, written: u64) {
        if let Some(free) = self.free() {
            self.set_free(Some(free.saturating_sub(written)));
        }
    }

    fn classify(&self) -> SpaceLevel {
        let min = self.min_free();
        let level = match self.free() {
            Some(free) if min > 0 => {
                if free < min {
                    SpaceLevel::Exhausted
                } else if free < min.saturating_mul(2) {
                    SpaceLevel::Low
                } else {
                    SpaceLevel::Ok
                }
            }
            _ => SpaceLevel::Unknown,
        };
        self.level.store(level.code(), Ordering::Relaxed);
        level
    }
}

/// The writer's side of the guard: it measures, decides and spends.
pub(crate) struct SpaceGuard {
    shared: Arc<SpaceShared>,
    free_space: Option<FreeSpace>,
    interval: Duration,
    measured: Option<Instant>,
}

impl SpaceGuard {
    pub(crate) fn new(
        shared: Arc<SpaceShared>,
        free_space: Option<FreeSpace>,
        interval: Duration,
    ) -> Self {
        Self {
            shared,
            free_space,
            interval,
            measured: None,
        }
    }

    /// Measures again when the last measurement is older than the interval. Returns the level.
    pub(crate) fn refresh(&mut self, volume_of: &Path, now: Instant) -> SpaceLevel {
        let due = self
            .measured
            .is_none_or(|at| now.saturating_duration_since(at) >= self.interval);
        if due {
            if let Some(measure) = &self.free_space {
                self.shared.set_free(measure(volume_of));
            }
            self.measured = Some(now);
        }
        self.shared.level()
    }

    /// Whether a product of `size` octets may be written: the space left after it must not fall
    /// below the minimum. An unknown measurement, or a minimum of 0, never refuses.
    pub(crate) fn allows(&self, size: u64) -> bool {
        let min = self.shared.min_free();
        match self.shared.free() {
            Some(free) if min > 0 => free >= min.saturating_add(size),
            _ => true,
        }
    }

    /// The free space at the last measurement, adjusted by what was written since.
    pub(crate) fn free(&self) -> Option<u64> {
        self.shared.free()
    }

    /// The minimum free space.
    pub(crate) fn min_free(&self) -> u64 {
        self.shared.min_free()
    }

    /// Accounts for `written` octets put on the volume.
    pub(crate) fn spend(&self, written: u64) {
        self.shared.spend(written);
    }

    /// Forces the next [`SpaceGuard::refresh`] to measure.
    #[cfg(test)]
    pub(crate) fn invalidate(&mut self) {
        self.measured = None;
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn guard(free: Arc<Mutex<Option<u64>>>, min: u64) -> (SpaceGuard, Arc<SpaceShared>) {
        let shared = Arc::new(SpaceShared::new(min));
        let measure: FreeSpace = Arc::new(move |_: &Path| *free.lock().unwrap());
        (
            SpaceGuard::new(Arc::clone(&shared), Some(measure), Duration::from_secs(5)),
            shared,
        )
    }

    #[test]
    fn the_level_follows_the_free_space_against_the_minimum() {
        let free = Arc::new(Mutex::new(Some(10_000)));
        let (mut guard, shared) = guard(Arc::clone(&free), 1_000);
        let path = Path::new(".");
        let t0 = Instant::now();
        assert_eq!(guard.refresh(path, t0), SpaceLevel::Ok);
        for (value, level) in [
            (1_999, SpaceLevel::Low),
            (2_000, SpaceLevel::Ok),
            (999, SpaceLevel::Exhausted),
            (0, SpaceLevel::Exhausted),
        ] {
            *free.lock().unwrap() = Some(value);
            guard.invalidate();
            assert_eq!(guard.refresh(path, t0), level, "{value}");
        }
        // Unmeasurable: nothing is refused.
        *free.lock().unwrap() = None;
        guard.invalidate();
        assert_eq!(guard.refresh(path, t0), SpaceLevel::Unknown);
        assert!(guard.allows(u64::MAX / 2));
        assert_eq!(shared.free(), None);
    }

    #[test]
    fn a_product_that_would_pass_the_minimum_is_refused() {
        let free = Arc::new(Mutex::new(Some(5_000)));
        let (mut guard, shared) = guard(free, 1_000);
        guard.refresh(Path::new("."), Instant::now());
        assert!(guard.allows(4_000));
        assert!(!guard.allows(4_001));
        // What is written is taken off the measurement until the next one.
        guard.spend(3_000);
        assert_eq!(shared.free(), Some(2_000));
        assert_eq!(shared.level(), SpaceLevel::Ok);
        assert!(guard.allows(1_000) && !guard.allows(1_001));
        // A larger minimum takes effect at once on the last measurement.
        shared.set_min_free(2_000);
        assert!(!guard.allows(1));
        assert_eq!(shared.level(), SpaceLevel::Low);
    }

    #[test]
    fn a_measurement_is_repeated_only_after_its_interval() {
        let free = Arc::new(Mutex::new(Some(10_000)));
        let (mut guard, shared) = guard(Arc::clone(&free), 1_000);
        let t0 = Instant::now();
        guard.refresh(Path::new("."), t0);
        *free.lock().unwrap() = Some(10);
        guard.refresh(Path::new("."), t0 + Duration::from_secs(4));
        assert_eq!(shared.free(), Some(10_000));
        guard.refresh(Path::new("."), t0 + Duration::from_secs(5));
        assert_eq!(shared.free(), Some(10));
        assert_eq!(shared.level(), SpaceLevel::Exhausted);
    }

    #[test]
    fn a_minimum_of_zero_turns_the_guard_off() {
        let free = Arc::new(Mutex::new(Some(0)));
        let (mut guard, _) = guard(free, 0);
        assert_eq!(
            guard.refresh(Path::new("."), Instant::now()),
            SpaceLevel::Unknown
        );
        assert!(guard.allows(u64::MAX));
    }
}
