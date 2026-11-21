// SPDX-License-Identifier: GPL-3.0-or-later

//! The device: Discovery and Connect (through the driver entry point), then the control
//! operations of an open device.

use std::borrow::Cow;
use std::fmt;

use crate::error::SdrHalError;
use crate::registry::DriverId;

use super::capabilities::Capabilities;
use super::remote::{ConnectRemoteFn, RemoteEndpoint};
use super::settings::{AgcSetting, DeviceSettings, GainMode};
use super::status::DeviceStatus;
use super::stream::StreamReader;
use super::units::{Hertz, SamplesPerSecond};
use super::validation::ValidatedDevice;

/// The 15 operations of the contract (`docs/requirements/sdr-hal.md`), named in errors and logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Operation {
    /// Enumerate the units of a driver.
    Discovery,
    /// Open one unit exclusively.
    Connect,
    /// Close the unit.
    Disconnect,
    /// Apply a complete set of settings.
    Configure,
    /// Set the center frequency.
    SetFrequency,
    /// Set the sample rate.
    SetSampleRate,
    /// Set the analog bandwidth.
    SetBandwidth,
    /// Set the gain.
    SetGain,
    /// Set the automatic gain control.
    SetAgc,
    /// Switch the Bias-T.
    SetBiasTee,
    /// Start the stream and obtain its reader.
    StartStream,
    /// Stop the stream.
    StopStream,
    /// Read samples from the stream.
    ReadSamples,
    /// Report the capabilities.
    GetCapabilities,
    /// Report the status.
    GetDeviceStatus,
}

impl Operation {
    /// Every operation, in contract order.
    pub const ALL: [Self; 15] = [
        Self::Discovery,
        Self::Connect,
        Self::Disconnect,
        Self::Configure,
        Self::SetFrequency,
        Self::SetSampleRate,
        Self::SetBandwidth,
        Self::SetGain,
        Self::SetAgc,
        Self::SetBiasTee,
        Self::StartStream,
        Self::StopStream,
        Self::ReadSamples,
        Self::GetCapabilities,
        Self::GetDeviceStatus,
    ];

    /// Stable name of the operation.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Discovery => "discovery",
            Self::Connect => "connect",
            Self::Disconnect => "disconnect",
            Self::Configure => "configure",
            Self::SetFrequency => "set_frequency",
            Self::SetSampleRate => "set_sample_rate",
            Self::SetBandwidth => "set_bandwidth",
            Self::SetGain => "set_gain",
            Self::SetAgc => "set_agc",
            Self::SetBiasTee => "set_bias_tee",
            Self::StartStream => "start_stream",
            Self::StopStream => "stop_stream",
            Self::ReadSamples => "read_samples",
            Self::GetCapabilities => "get_capabilities",
            Self::GetDeviceStatus => "get_device_status",
        }
    }
}

impl fmt::Display for Operation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A unit found by Discovery: enough to show it and to open it, nothing left open.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DeviceDescriptor {
    /// Driver that found the unit and opens it.
    pub driver: DriverId,
    /// Manufacturer, as reported by the unit or the library.
    pub manufacturer: String,
    /// Model, as reported by the unit or the library.
    pub model: String,
    /// Serial number, when the unit has one.
    pub serial: Option<String>,
    /// Connection path understood by the driver (USB bus and port, URI, file path).
    pub path: String,
    /// Whether the unit is simulated (no hardware); always shown as such.
    pub simulated: bool,
}

/// An open SDR unit, obtained from Connect. Reception only: there is no transmit operation.
///
/// Rules (`docs/modules/swr-sdr-hal.md#device-contract`):
///
/// - Control operations take `&mut self`: one caller at a time, serialized by `swr-device`. The
///   device is `Send` so that it may be driven from any control thread.
/// - The [`StreamReader`] returned by `start_stream` is used on the acquisition thread, at the same
///   time as the control operations; the driver makes that safe without a lock the reader waits
///   on.
/// - Each setter returns the value actually applied, which may differ from the request by the
///   resolution of the unit; a value outside the capabilities is refused with
///   `SdrHalError::OutOfRange` and nothing changes.
/// - A setting not accepted while streaming (`Capabilities::streaming_changes`) is refused with
///   `SdrHalError::InvalidState` while a stream runs.
/// - Dropping the device stops the stream and releases the unit, like `disconnect`.
pub trait Device: Send {
    /// The descriptor the device was opened with.
    fn descriptor(&self) -> &DeviceDescriptor;

    /// `Disconnect`: stops a running stream and releases the unit. Idempotent: a second call, or a
    /// call after the unit was lost, succeeds and does nothing.
    ///
    /// # Errors
    ///
    /// `LibraryError` when the library reports a failure while closing; the unit is released
    /// anyway.
    fn disconnect(&mut self) -> Result<(), SdrHalError>;

    /// `Configure`: validates the complete set against the capabilities first and applies nothing if
    /// any value is refused; then applies it and returns the settings actually applied.
    ///
    /// # Errors
    ///
    /// `OutOfRange`, `Unsupported`, `InvalidState` (closed, or a change not allowed while
    /// streaming), `Disconnected`, `LibraryError`.
    fn configure(&mut self, settings: &DeviceSettings) -> Result<DeviceSettings, SdrHalError>;

    /// `SetFrequency`: tunes the center frequency; returns the frequency applied.
    ///
    /// # Errors
    ///
    /// As [`Device::configure`].
    fn set_frequency(&mut self, frequency: Hertz) -> Result<Hertz, SdrHalError>;

    /// `SetSampleRate`: returns the sample rate applied. May change the capabilities (revision).
    ///
    /// # Errors
    ///
    /// As [`Device::configure`].
    fn set_sample_rate(&mut self, rate: SamplesPerSecond) -> Result<SamplesPerSecond, SdrHalError>;

    /// `SetBandwidth`: `None` lets the driver choose. Returns the bandwidth applied, `None` when it is
    /// not known.
    ///
    /// # Errors
    ///
    /// `Unsupported` when the unit has no bandwidth setting; otherwise as [`Device::configure`].
    fn set_bandwidth(&mut self, bandwidth: Option<Hertz>) -> Result<Option<Hertz>, SdrHalError>;

    /// `SetGain`: overall gain, named stages or a preset. Returns the complete gain applied (every
    /// stage listed for [`GainMode::Stages`]).
    ///
    /// # Errors
    ///
    /// `Unsupported` for a mode the unit lacks; otherwise as [`Device::configure`].
    fn set_gain(&mut self, gain: &GainMode) -> Result<GainMode, SdrHalError>;

    /// `SetAGC`: returns the AGC setting applied.
    ///
    /// # Errors
    ///
    /// `Unsupported` for a unit without AGC or an unknown mode; otherwise as
    /// [`Device::configure`].
    fn set_agc(&mut self, agc: &AgcSetting) -> Result<AgcSetting, SdrHalError>;

    /// `SetBiasTee`: returns the state applied (read back when the unit allows it).
    ///
    /// # Errors
    ///
    /// `Unsupported` for a unit without Bias-T, even to switch it off; otherwise as
    /// [`Device::configure`].
    fn set_bias_tee(&mut self, enabled: bool) -> Result<bool, SdrHalError>;

    /// `StartStream`: starts the stream in the configured format and yields its single reader.
    ///
    /// # Errors
    ///
    /// `InvalidState` when not configured, closed or already streaming; `Disconnected`,
    /// `LibraryError`.
    fn start_stream(&mut self) -> Result<Box<dyn StreamReader>, SdrHalError>;

    /// `StopStream`: stops the stream; the reader then returns `StreamError::Stopped`. Succeeds and
    /// does nothing when no stream runs.
    ///
    /// # Errors
    ///
    /// `LibraryError`; the stream is considered stopped anyway.
    fn stop_stream(&mut self) -> Result<(), SdrHalError>;

    /// `GetCapabilities`: the capabilities of the unit at their current revision.
    fn capabilities(&self) -> &Capabilities;

    /// The capabilities that apply to a complete set of settings, against which `Configure` of
    /// that set is validated as a whole. They differ from [`Device::capabilities`] only for a
    /// unit whose capabilities depend on another setting (for example bandwidths that follow
    /// the sample rate); the default is the current capabilities. Added in contract 1.1.
    fn capabilities_for(&self, settings: &DeviceSettings) -> Cow<'_, Capabilities> {
        let _ = settings;
        Cow::Borrowed(self.capabilities())
    }

    /// `GetDeviceStatus`: a snapshot of the status.
    fn status(&self) -> DeviceStatus;
}

/// Discovery of one driver: the units it can see now. Opens nothing and leaves nothing open.
pub type DiscoverFn = fn() -> Result<Vec<DeviceDescriptor>, SdrHalError>;

/// Connect: opens one unit exclusively, by the descriptor Discovery returned.
pub type ConnectFn = fn(&DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError>;

/// The one entry point a driver module hands to the registry: Discovery and Connect.
///
/// An entry point is either the driver's own (`new`) or **validated** (`validated`): Connect of a
/// validated entry point checks the capability set of the unit and wraps the device so that every
/// command is checked against the capabilities before it reaches the driver
/// (`docs/modules/swr-sdr-hal.md#capability-detection`). The registry hands out validated entry
/// points only.
///
/// A **remote** entry point (`new_remote`, contract 1.2, ADR-034) opens a receiver served over the
/// network from the [`RemoteEndpoint`] the device manager hands it: its Discovery returns nothing
/// and its Connect by descriptor is `DeviceNotFound`.
#[derive(Clone, Copy)]
pub struct DriverEntryPoint {
    discover: DiscoverFn,
    connect: ConnectFn,
    connect_remote: Option<ConnectRemoteFn>,
    validated: bool,
}

/// Discovery of a remote entry point: remote sources are configured, never discovered.
#[allow(clippy::unnecessary_wraps)] // the signature of `DiscoverFn`
fn no_units() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
    Ok(Vec::new())
}

/// Connect by descriptor of a remote entry point.
fn not_a_unit(_: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
    Err(SdrHalError::DeviceNotFound)
}

impl DriverEntryPoint {
    /// The driver's own entry point, from its two functions; not validated.
    #[must_use]
    pub const fn new(discover: DiscoverFn, connect: ConnectFn) -> Self {
        Self {
            discover,
            connect,
            connect_remote: None,
            validated: false,
        }
    }

    /// The entry point of a network driver, from its remote Connect; not validated. Added in
    /// contract 1.2.
    #[must_use]
    pub const fn new_remote(connect_remote: ConnectRemoteFn) -> Self {
        Self {
            discover: no_units,
            connect: not_a_unit,
            connect_remote: Some(connect_remote),
            validated: false,
        }
    }

    /// Whether the driver opens remote sources (`new_remote`).
    #[must_use]
    pub const fn is_remote(&self) -> bool {
        self.connect_remote.is_some()
    }

    /// The same entry point with the capability validation of the HAL. Idempotent.
    #[must_use]
    pub const fn validated(self) -> Self {
        Self {
            validated: true,
            ..self
        }
    }

    /// Whether Connect wraps the device in the capability validation of the HAL.
    #[must_use]
    pub const fn is_validated(&self) -> bool {
        self.validated
    }

    /// Discovery.
    ///
    /// # Errors
    ///
    /// `DriverUnavailable`, `PermissionDenied`, `LibraryError`.
    pub fn discover(&self) -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        (self.discover)()
    }

    /// Connect.
    ///
    /// # Errors
    ///
    /// `DeviceNotFound`, `DeviceBusy`, `PermissionDenied`, `DriverUnavailable`, `LibraryError`;
    /// for a validated entry point, `LibraryError` with the code `malformed_capabilities` when the
    /// capability set of the unit fails the sanity check (the unit is closed again).
    pub fn connect(&self, descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        let device = (self.connect)(descriptor)?;
        self.wrap(device)
    }

    /// Connect of a remote source: opens the receiver served at the endpoint, wrapped like
    /// [`DriverEntryPoint::connect`] when validated.
    ///
    /// # Errors
    ///
    /// `DeviceNotFound` for an entry point that is not remote; otherwise the network codes of
    /// ADR-034 (`NameUnresolved`, `HostUnreachable`, `ConnectionRefused`, `ConnectionTimeout`,
    /// `DeviceBusy`, `ProtocolError`, `ProtocolVersion`, `Disconnected`) and those of `connect`.
    pub fn connect_remote(
        &self,
        endpoint: &RemoteEndpoint,
    ) -> Result<Box<dyn Device>, SdrHalError> {
        let Some(connect_remote) = self.connect_remote else {
            return Err(SdrHalError::DeviceNotFound);
        };
        let device = connect_remote(endpoint)?;
        self.wrap(device)
    }

    fn wrap(&self, device: Box<dyn Device>) -> Result<Box<dyn Device>, SdrHalError> {
        if self.validated {
            ValidatedDevice::wrap(device)
        } else {
            Ok(device)
        }
    }
}

/// Two entry points are equal when they carry the same functions and the same validation. Function addresses are not
/// guaranteed unique, so this is meant for tests and diagnostics, not for identifying a driver
/// (the registry identifies drivers by [`DriverId`]).
impl PartialEq for DriverEntryPoint {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::fn_addr_eq(self.discover, other.discover)
            && std::ptr::fn_addr_eq(self.connect, other.connect)
            && match (self.connect_remote, other.connect_remote) {
                (Some(a), Some(b)) => std::ptr::fn_addr_eq(a, b),
                (a, b) => a.is_none() && b.is_none(),
            }
            && self.validated == other.validated
    }
}

impl Eq for DriverEntryPoint {}

impl fmt::Debug for DriverEntryPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriverEntryPoint")
            .field("remote", &self.is_remote())
            .field("validated", &self.validated)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_fifteen_operations_with_unique_names() {
        let mut names: Vec<_> = Operation::ALL.iter().map(|o| o.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 15);
        assert_eq!(Operation::SetAgc.to_string(), "set_agc");
    }

    fn refuse(_: &RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError> {
        Err(SdrHalError::ConnectionRefused)
    }

    #[test]
    fn a_remote_entry_point_discovers_nothing_and_connects_by_endpoint() {
        let entry = DriverEntryPoint::new_remote(refuse).validated();
        assert!(entry.is_remote() && entry.is_validated());
        assert_eq!(entry.discover(), Ok(Vec::new()));
        let endpoint = RemoteEndpoint::new("a", DriverId::Simulated, "127.0.0.1", 1);
        assert!(matches!(
            entry.connect(&endpoint.descriptor()),
            Err(SdrHalError::DeviceNotFound)
        ));
        assert!(matches!(
            entry.connect_remote(&endpoint),
            Err(SdrHalError::ConnectionRefused)
        ));
        assert_ne!(entry, DriverEntryPoint::new_remote(refuse));
        assert_eq!(entry, DriverEntryPoint::new_remote(refuse).validated());
    }

    #[test]
    fn a_local_entry_point_is_not_remote() {
        let entry = DriverEntryPoint::new(no_units, not_a_unit);
        assert!(!entry.is_remote());
        let endpoint = RemoteEndpoint::new("a", DriverId::Simulated, "127.0.0.1", 1);
        assert!(matches!(
            entry.connect_remote(&endpoint),
            Err(SdrHalError::DeviceNotFound)
        ));
        assert_ne!(entry, DriverEntryPoint::new_remote(refuse));
    }
}
