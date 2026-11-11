// SPDX-License-Identifier: GPL-3.0-or-later

//! The low-space notification, published by the storage monitoring on an
//! [`EventBus`](crate::EventBus) when the used space of a volume crosses a threshold.
//!
//! It lives in the core so that any module (the retention policies, the interface, the logs) can
//! subscribe without depending on the monitoring crate.

use std::sync::Arc;

/// How full a volume is, against the thresholds of the performance profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum StorageLevel {
    /// Below the warning threshold.
    Normal,
    /// At or above the warning threshold.
    Warning,
    /// At or above the error threshold.
    Error,
}

impl StorageLevel {
    /// Stable name: `normal`, `warning` or `error`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

/// The level of a volume changed. Cloning copies one pointer.
#[derive(Debug, Clone, PartialEq)]
pub struct StorageThresholdCrossed {
    volume: Arc<str>,
    from: StorageLevel,
    to: StorageLevel,
    used_percent: f64,
    available_bytes: u64,
}

impl StorageThresholdCrossed {
    /// A notification for the volume mounted at `volume` (a mount point, never a file name).
    #[must_use]
    pub fn new(
        volume: impl Into<Arc<str>>,
        from: StorageLevel,
        to: StorageLevel,
        used_percent: f64,
        available_bytes: u64,
    ) -> Self {
        Self {
            volume: volume.into(),
            from,
            to,
            used_percent,
            available_bytes,
        }
    }

    /// Mount point of the volume.
    #[must_use]
    pub fn volume(&self) -> &str {
        &self.volume
    }

    /// The level before the change.
    #[must_use]
    pub fn from(&self) -> StorageLevel {
        self.from
    }

    /// The level now.
    #[must_use]
    pub fn to(&self) -> StorageLevel {
        self.to
    }

    /// Whether the volume got fuller (the level went up).
    #[must_use]
    pub fn worsened(&self) -> bool {
        self.to > self.from
    }

    /// Space in use, percent of the volume.
    #[must_use]
    pub fn used_percent(&self) -> f64 {
        self.used_percent
    }

    /// Space available to the application, bytes.
    #[must_use]
    pub fn available_bytes(&self) -> u64 {
        self.available_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_are_ordered_and_named() {
        assert!(StorageLevel::Normal < StorageLevel::Warning);
        assert!(StorageLevel::Warning < StorageLevel::Error);
        assert_eq!(StorageLevel::Error.name(), "error");
    }

    #[test]
    fn the_notification_says_what_changed() {
        let event = StorageThresholdCrossed::new(
            "/data",
            StorageLevel::Normal,
            StorageLevel::Warning,
            86.5,
            1_000,
        );
        assert_eq!(event.volume(), "/data");
        assert!(event.worsened());
        assert_eq!(event.from(), StorageLevel::Normal);
        assert_eq!(event.to(), StorageLevel::Warning);
        assert_eq!(event.available_bytes(), 1_000);
        let recovered = StorageThresholdCrossed::new(
            "/data",
            StorageLevel::Warning,
            StorageLevel::Normal,
            70.0,
            9,
        );
        assert!(!recovered.worsened());
    }
}
