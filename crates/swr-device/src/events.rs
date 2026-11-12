// SPDX-License-Identifier: GPL-3.0-or-later

//! Events of the device list, published on the `swr-core` event bus. Each subscription has its
//! own bounded queue (`EventBus::subscribe`); publishing never waits for a subscriber.

use std::sync::Arc;

use crate::identity::{DeviceEntry, DeviceId};

/// A change of the device list. Every event carries the device identifier and its descriptor;
/// cloning copies pointers only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceEvent {
    /// A device entered the list.
    Added(Arc<DeviceEntry>),
    /// A device left the list; the entry is the last one listed.
    Removed(Arc<DeviceEntry>),
    /// A listed device changed (connection path, reported text, alternative drivers).
    Changed {
        /// The entry before the change.
        previous: Arc<DeviceEntry>,
        /// The entry now listed.
        current: Arc<DeviceEntry>,
    },
}

impl DeviceEvent {
    /// Identifier of the device the event is about.
    #[must_use]
    pub fn id(&self) -> &DeviceId {
        &self.entry().id
    }

    /// The entry the event is about: the current one, or the last one listed for a removal.
    #[must_use]
    pub fn entry(&self) -> &Arc<DeviceEntry> {
        match self {
            Self::Added(entry) | Self::Removed(entry) | Self::Changed { current: entry, .. } => {
                entry
            }
        }
    }

    /// Stable name of the kind: `added`, `removed` or `changed`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Added(_) => "added",
            Self::Removed(_) => "removed",
            Self::Changed { .. } => "changed",
        }
    }
}
