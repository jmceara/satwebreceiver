// SPDX-License-Identifier: GPL-3.0-or-later

//! Events of the device list and of connection management, published on the `swr-core` event
//! bus. Each subscription has its own bounded queue (`EventBus::subscribe`); publishing never
//! waits for a subscriber.

use std::sync::Arc;
use std::time::Duration;

use swr_core::StateReason;
use swr_sdr_hal::contract::{Capabilities, DeviceSettings, DeviceStatus};

use crate::bias_tee::BiasTeeStatus;
use crate::identity::{DeviceEntry, DeviceId};
use crate::lifecycle::{DeviceState, Lifecycle};
use crate::remote::RemoteIdentity;
use crate::stream::StreamStats;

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

/// A change of a device under connection management, published on its own bus so that the
/// periodic [`StatusSnapshot`]s never push a state change out of a subscriber's queue.
#[derive(Clone, Debug, PartialEq)]
pub enum ConnectionEvent {
    /// The life-cycle state changed; `current` carries the reason for `Reconnecting`, `Lost` and
    /// `Failed`.
    StateChanged {
        /// The device.
        id: DeviceId,
        /// State before the change.
        previous: Lifecycle,
        /// State after the change.
        current: DeviceState,
    },
    /// Settings were applied to the device (a command, or re-applied after a reconnection).
    SettingsChanged {
        /// The device.
        id: DeviceId,
        /// The complete settings now applied, as reported by the driver.
        settings: Arc<DeviceSettings>,
    },
    /// The capabilities of the device changed: a new revision after a setting (for example the
    /// bandwidths after the sample rate), or other capabilities reported after a reconnection.
    /// Not published for the first capabilities of a connection.
    CapabilitiesChanged {
        /// The device.
        id: DeviceId,
        /// The capabilities now reported by the driver, at their current revision.
        capabilities: Arc<Capabilities>,
    },
    /// An automatic reconnection attempt was made.
    ReconnectAttempt {
        /// The device.
        id: DeviceId,
        /// Number of the attempt since the device was lost, from 1.
        attempt: u32,
        /// `None` when the device is connected again; otherwise why the attempt failed.
        failure: Option<StateReason>,
        /// Wait before the next attempt, after a failure.
        next_in: Option<Duration>,
    },
    /// A remote source now serves another receiver, compatible with its stored settings, and was
    /// accepted with the warning `device.identity_changed` (ADR-034 decision 3).
    IdentityChanged {
        /// The device.
        id: DeviceId,
        /// The identity stored before.
        previous: RemoteIdentity,
        /// The identity now served, stored.
        current: RemoteIdentity,
    },
    /// A finite source (an IQ file played back) delivered its last sample: the stream stopped,
    /// the device stays connected (task 065).
    StreamEnded {
        /// The device.
        id: DeviceId,
    },
}

impl ConnectionEvent {
    /// Identifier of the device the event is about.
    #[must_use]
    pub fn id(&self) -> &DeviceId {
        match self {
            Self::StateChanged { id, .. }
            | Self::SettingsChanged { id, .. }
            | Self::CapabilitiesChanged { id, .. }
            | Self::ReconnectAttempt { id, .. }
            | Self::IdentityChanged { id, .. }
            | Self::StreamEnded { id } => id,
        }
    }

    /// Stable name of the kind: `state_changed`, `settings_changed`, `capabilities_changed`,
    /// `reconnect_attempt`, `identity_changed` or `stream_ended`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::StateChanged { .. } => "state_changed",
            Self::SettingsChanged { .. } => "settings_changed",
            Self::CapabilitiesChanged { .. } => "capabilities_changed",
            Self::ReconnectAttempt { .. } => "reconnect_attempt",
            Self::IdentityChanged { .. } => "identity_changed",
            Self::StreamEnded { .. } => "stream_ended",
        }
    }
}

/// The status of an owned device, published at the configured rate.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusSnapshot {
    /// The device.
    pub id: DeviceId,
    /// Life-cycle state and reason.
    pub state: DeviceState,
    /// Settings applied, when configured.
    pub settings: Option<DeviceSettings>,
    /// Counters of the stream consumer since the device was connected.
    pub stream: StreamStats,
    /// Status reported by the driver, while the device is open.
    pub device: Option<DeviceStatus>,
    /// The Bias-T: support and limits, state with its provenance (unknown while the device is
    /// not open) and the operator's stored choice. Unlike `device`, never claims a measurement
    /// the unit did not make.
    pub bias_tee: BiasTeeStatus,
    /// Reconnection attempts since the device was last lost; 0 when it was not.
    pub reconnect_attempts: u32,
    /// Time of the snapshot on the manager's clock.
    pub at: Duration,
}
