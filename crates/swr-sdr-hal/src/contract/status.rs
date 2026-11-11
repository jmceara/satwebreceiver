// SPDX-License-Identifier: GPL-3.0-or-later

//! Status of a device, as reported by `GetDeviceStatus`.

use std::time::Instant;

use crate::error::SdrHalError;

use super::settings::DeviceSettings;
use super::units::Celsius;

/// Connection state of a device handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    /// Open and usable.
    Connected,
    /// Closed by `Disconnect`; only `Disconnect` and the read-only operations remain valid.
    Closed,
    /// The unit was lost (unplugged, USB error); the handle must be dropped and the device
    /// reopened.
    Lost,
}

/// Stream state of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    /// No stream; `StartStream` is allowed.
    Stopped,
    /// A stream reader is out and samples flow.
    Streaming,
}

/// Where a sample loss counter comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossOrigin {
    /// The library reports the loss (dropped transfers, overflow flags).
    ReportedByLibrary,
    /// The driver detects the loss itself (full buffer, sequence gap, sample count).
    DetectedByDriver,
    /// The loss cannot be observed with this unit and library; no counter is given.
    NotObservable,
}

/// A sample loss counter since the device was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossCounter {
    /// Origin of the counter.
    pub origin: LossOrigin,
    /// Loss events (gaps); `None` when not observable.
    pub events: Option<u64>,
    /// Samples lost; `None` when the count of samples is not known.
    pub samples: Option<u64>,
}

impl LossCounter {
    /// The counter of a unit whose loss cannot be observed.
    pub const NOT_OBSERVABLE: Self = Self {
        origin: LossOrigin::NotObservable,
        events: None,
        samples: None,
    };
}

/// Where a reported Bias-T state comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiasTeeOrigin {
    /// Read back from the unit.
    ReadBack,
    /// The last state commanded by the driver; the unit cannot report it.
    LastCommanded,
}

/// Bias-T state of a unit that has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiasTeeState {
    /// Whether the Bias-T is on.
    pub enabled: bool,
    /// Where the state comes from.
    pub origin: BiasTeeOrigin,
}

/// Status of a device.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceStatus {
    /// Connection state.
    pub connection: ConnectionState,
    /// Stream state.
    pub stream: StreamState,
    /// Settings actually applied; `None` until the first successful `Configure`.
    pub applied: Option<DeviceSettings>,
    /// Revision of the current capabilities.
    pub capabilities_revision: u32,
    /// Sample loss counters, one per origin; a unit whose loss cannot be observed has a single
    /// [`LossCounter::NOT_OBSERVABLE`].
    pub sample_loss: Vec<LossCounter>,
    /// Temperature, when the unit has a sensor and it was read.
    pub temperature: Option<TemperatureReading>,
    /// Bias-T state; `None` when the unit has no Bias-T.
    pub bias_tee: Option<BiasTeeState>,
    /// Last error of a device operation, if any since the device was opened.
    pub last_error: Option<SdrHalError>,
}

/// A temperature reading and when it was taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemperatureReading {
    /// Temperature.
    pub value: Celsius,
    /// Monotonic time of the reading.
    pub read_at: Instant,
}
