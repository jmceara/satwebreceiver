// SPDX-License-Identifier: GPL-3.0-or-later

//! Device contract of the SDR-HAL, version [`CONTRACT_VERSION`].
//!
//! The 15 operations of `docs/requirements/sdr-hal.md`: Discovery and Connect through the
//! [`DriverEntryPoint`] of a driver (a remote source through `connect_remote` and a
//! [`RemoteEndpoint`], contract 1.2); Disconnect, Configure, the setters, `StartStream`,
//! `StopStream`, `GetCapabilities` and `GetDeviceStatus` on a [`Device`]; `ReadSamples` on its
//! [`StreamReader`].
//! Semantics, concurrency rules and versioning: `docs/modules/swr-sdr-hal.md#device-contract`.
//!
//! The traits are synchronous and object-safe, so every driver is handled alike through
//! `Box<dyn Device>`: one dynamic call per block, none per sample. Contract types carry no HTTP or
//! JSON concern. The sample types are those of `swr-core`, shared with `swr-dsp`.
//!
//! A control thread opens and configures a unit; the acquisition thread owns the reader:
//!
//! ```
//! use std::time::Duration;
//!
//! use swr_sdr_hal::contract::{Cu8, DeviceSettings, SampleBuffer, StreamError, StreamReader};
//! use swr_sdr_hal::{DeviceDescriptor, DriverEntryPoint, SdrHalError};
//!
//! /// Control side: open by descriptor, apply a complete set, start the stream.
//! fn open(
//!     entry: &DriverEntryPoint,
//!     unit: &DeviceDescriptor,
//!     settings: &DeviceSettings,
//! ) -> Result<(Box<dyn swr_sdr_hal::Device>, Box<dyn StreamReader>), SdrHalError> {
//!     let mut device = entry.connect(unit)?;
//!     let applied = device.configure(settings)?;
//!     assert_eq!(applied.format, settings.format);
//!     let reader = device.start_stream()?;
//!     Ok((device, reader))
//! }
//!
//! /// Acquisition side: one dynamic call per block into a reused buffer; nothing allocates.
//! fn acquire(reader: &mut dyn StreamReader, block: &mut [Cu8]) -> u64 {
//!     let mut lost = 0;
//!     loop {
//!         match reader.read(SampleBuffer::from(&mut *block), Duration::from_millis(100)) {
//!             Ok(info) => lost += info.samples_lost.unwrap_or(0),
//!             Err(StreamError::Timeout) => {}
//!             Err(_) => return lost,
//!         }
//!     }
//! }
//! # let _ = (open, acquire);
//! ```

mod capabilities;
mod device;
mod remote;
mod settings;
mod status;
mod stream;
mod units;
mod validation;

pub use capabilities::{
    BiasTeeSupport, Capabilities, GainModel, GainPreset, GainScale, GainStage, SettingDescriptor,
    SettingKind, StreamFormat, StreamingChanges,
};
pub use device::{ConnectFn, Device, DeviceDescriptor, DiscoverFn, DriverEntryPoint, Operation};
#[cfg(any(
    feature = "driver-rtltcp",
    feature = "driver-spyserver",
    feature = "test-support",
    test
))]
pub(crate) use remote::bare_host;
pub use remote::{ConnectRemoteFn, RemoteEndpoint};
pub use settings::{
    AgcSetting, DeviceSetting, DeviceSettings, GainLevel, GainMode, SettingValue, StageGain,
};
pub use status::{
    BiasTeeOrigin, BiasTeeState, ConnectionState, DeviceStatus, LossCounter, LossOrigin,
    StreamState, TEMPERATURE_INTERVAL, TemperatureReading, TemperatureSampler,
};
pub use stream::{ReadInfo, SampleBuffer, StreamError, StreamReader};
pub use swr_core::{Cf32, Cs16, Cu8, SampleFormat};
pub use units::{Celsius, Decibels, Hertz, RangeValue, SamplesPerSecond, ValueRange, ValueSet};
pub use validation::{
    Command, MALFORMED_CAPABILITIES_CODE, check_agc, check_bandwidth, check_capabilities,
    check_device_settings, check_format, check_frequency, check_gain, check_rate, validate,
    validate_settings,
};

/// Version of the device contract (`major.minor`). The major changes with any incompatible change
/// of a trait or type of this module; the minor with a compatible addition.
pub const CONTRACT_VERSION: &str = "1.3";
