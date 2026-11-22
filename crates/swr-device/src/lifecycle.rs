// SPDX-License-Identifier: GPL-3.0-or-later

//! Life cycle of a device under connection management and its mapping to the standard states
//! (`docs/modules/swr-device.md#life-cycle`).

use std::fmt;

use swr_core::{StandardState, StateReason};

/// Code of the reason of a device waiting for automatic reconnection.
pub const RECONNECTING_CODE: &str = "device.reconnecting";

/// Where a device is in its life cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Lifecycle {
    /// Listed by discovery and not owned: never connected, disconnected by the operator, or a
    /// reconnection cancelled.
    Detected,
    /// Being opened by its worker.
    Connecting,
    /// Open, no stream.
    Connected,
    /// Open and streaming to the holder of its stream lease.
    Streaming,
    /// Lost unexpectedly; waiting for the same device to come back (automatic reconnection).
    Reconnecting,
    /// Lost unexpectedly with automatic reconnection off; the operator connects it again.
    Lost,
    /// Opening failed (busy, permission, driver error), or a driver call did not return in time.
    Failed,
}

impl Lifecycle {
    /// Every state, in life-cycle order.
    pub const ALL: [Self; 7] = [
        Self::Detected,
        Self::Connecting,
        Self::Connected,
        Self::Streaming,
        Self::Reconnecting,
        Self::Lost,
        Self::Failed,
    ];

    /// Stable `snake_case` name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Detected => "detected",
            Self::Connecting => "connecting",
            Self::Connected => "connected",
            Self::Streaming => "streaming",
            Self::Reconnecting => "reconnecting",
            Self::Lost => "lost",
            Self::Failed => "failed",
        }
    }

    /// Whether the manager owns the device in this state (a worker holds it or waits to get it
    /// back). An owned device counts against the limit of connected devices.
    #[must_use]
    pub fn is_owned(self) -> bool {
        matches!(
            self,
            Self::Connecting | Self::Connected | Self::Streaming | Self::Reconnecting
        )
    }

    /// Whether the life cycle may go from `self` to `to`. Staying in the same state is not a
    /// transition.
    #[must_use]
    pub fn can_become(self, to: Self) -> bool {
        use Lifecycle::{Connected, Connecting, Detected, Failed, Lost, Reconnecting, Streaming};
        let allowed = match self {
            Detected | Lost => matches!(to, Connecting | Detected),
            // A remote source whose first open meets a network failure waits for its server
            // (task 280, ADR-034 decision 4).
            Connecting => matches!(to, Connected | Failed | Detected | Reconnecting),
            Connected => matches!(to, Streaming | Detected | Reconnecting | Lost | Failed),
            Streaming => matches!(to, Connected | Detected | Reconnecting | Lost | Failed),
            Reconnecting => matches!(to, Connected | Streaming | Detected | Failed),
            // A call that did not return in time recovers to where the worker really is.
            Failed => matches!(
                to,
                Connecting | Connected | Streaming | Reconnecting | Lost | Detected
            ),
        };
        allowed && self != to
    }
}

impl fmt::Display for Lifecycle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// The life-cycle state of a device with the reason of its last change, when it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceState {
    /// Life-cycle state.
    pub lifecycle: Lifecycle,
    /// Why the device is in this state: always present for `Reconnecting`, `Lost` and `Failed`.
    pub reason: Option<StateReason>,
}

impl DeviceState {
    /// A state without reason.
    #[must_use]
    pub fn new(lifecycle: Lifecycle) -> Self {
        Self {
            lifecycle,
            reason: None,
        }
    }

    /// A state with its reason.
    #[must_use]
    pub fn with_reason(lifecycle: Lifecycle, reason: StateReason) -> Self {
        Self {
            lifecycle,
            reason: Some(reason),
        }
    }

    /// The standard state shown for the device:
    ///
    /// | Life cycle | Standard state |
    /// |---|---|
    /// | `Detected` | `Available` |
    /// | `Connecting` | `Initializing` |
    /// | `Connected` | `Stopped`; `Warning` (reason) with a warning |
    /// | `Streaming` | `Running`; `Warning` (reason) with a warning |
    /// | `Reconnecting` | `Warning` (reason) |
    /// | `Lost`, `Failed` | `Error` (reason) |
    #[must_use]
    pub fn standard(&self) -> StandardState {
        let reason = || {
            self.reason.clone().unwrap_or_else(|| {
                StateReason::new(
                    "sdr.device_disconnected",
                    "The SDR device was disconnected.",
                )
            })
        };
        match self.lifecycle {
            Lifecycle::Detected => StandardState::Available,
            Lifecycle::Connecting => StandardState::Initializing,
            // A connected device has a reason only for a warning it keeps until the operator
            // disconnects it (a remote source whose receiver changed, task 280).
            Lifecycle::Connected | Lifecycle::Streaming if self.reason.is_some() => {
                StandardState::Warning(reason())
            }
            Lifecycle::Connected => StandardState::Stopped,
            Lifecycle::Streaming => StandardState::Running,
            Lifecycle::Reconnecting => {
                StandardState::Warning(self.reason.clone().unwrap_or_else(|| {
                    StateReason::new(
                        RECONNECTING_CODE,
                        "Waiting for the SDR device to come back.",
                    )
                }))
            }
            Lifecycle::Lost | Lifecycle::Failed => StandardState::Error(reason()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_state_maps_to_its_standard_state() {
        let mapped: Vec<&str> = Lifecycle::ALL
            .iter()
            .map(|l| DeviceState::new(*l).standard().name())
            .collect();
        assert_eq!(
            mapped,
            [
                "Available",
                "Initializing",
                "Stopped",
                "Running",
                "Warning",
                "Error",
                "Error"
            ]
        );
    }

    #[test]
    fn warning_and_error_always_carry_a_reason() {
        for lifecycle in Lifecycle::ALL {
            let standard = DeviceState::new(lifecycle).standard();
            if matches!(
                standard,
                StandardState::Warning(_) | StandardState::Error(_)
            ) {
                assert!(standard.reason().is_some(), "{lifecycle}");
            }
        }
        let busy = DeviceState::with_reason(
            Lifecycle::Failed,
            StateReason::new("sdr.device_busy", "The SDR device is in use."),
        );
        assert_eq!(busy.standard().reason().unwrap().code(), "sdr.device_busy");
    }

    #[test]
    fn staying_is_not_a_transition_and_detected_never_streams_directly() {
        for lifecycle in Lifecycle::ALL {
            assert!(!lifecycle.can_become(lifecycle));
        }
        assert!(Lifecycle::Detected.can_become(Lifecycle::Connecting));
        assert!(!Lifecycle::Detected.can_become(Lifecycle::Streaming));
        assert!(!Lifecycle::Lost.can_become(Lifecycle::Streaming));
        assert!(Lifecycle::Reconnecting.can_become(Lifecycle::Streaming));
        assert!(Lifecycle::Connecting.can_become(Lifecycle::Reconnecting));
    }

    #[test]
    fn a_connected_device_with_a_warning_is_shown_as_a_warning() {
        let changed = StateReason::new("device.identity_changed", "Another receiver.");
        for lifecycle in [Lifecycle::Connected, Lifecycle::Streaming] {
            let state = DeviceState::with_reason(lifecycle, changed.clone());
            assert_eq!(state.standard(), StandardState::Warning(changed.clone()));
        }
    }

    #[test]
    fn owned_states_are_those_a_worker_holds() {
        let owned: Vec<Lifecycle> = Lifecycle::ALL
            .into_iter()
            .filter(|l| l.is_owned())
            .collect();
        assert_eq!(
            owned,
            [
                Lifecycle::Connecting,
                Lifecycle::Connected,
                Lifecycle::Streaming,
                Lifecycle::Reconnecting
            ]
        );
    }
}
