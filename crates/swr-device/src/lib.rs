// SPDX-License-Identifier: GPL-3.0-or-later

//! Device Manager (layer 2).
//!
//! The only crate that calls the Discovery and the Connect of the SDR drivers. It keeps one device
//! list for every driver of the registry, identifies each device (manufacturer, model, serial,
//! driver, connection path), detects plugged and removed devices by itself on a dedicated thread
//! and publishes each change on the event bus. It owns every open device exclusively: one worker
//! thread per device serializes its commands, one stream lease per device hands its stream to a
//! single consumer, and a lost device is reconnected automatically. Rules and contract:
//! `docs/modules/swr-device.md`.
//!
//! - [`DeviceManager`]: the list (a snapshot replaced atomically), scans that never overlap,
//!   device usage, manual rescan.
//! - [`DiscoveryService`]: the discovery thread, a [`swr_core::Service`].
//! - [`ConnectionManager`]: Connect, Disconnect, the settings, the stream, the status and the
//!   events of the owned devices; [`ConnectionService`] connects at startup and releases at
//!   shutdown.
//! - [`StreamLease`]: the single right to read a device's stream.
//! - [`DriverSource`]: a driver as discovery sees it (from the registry, or a stub in tests).
//! - [`DeviceEvent`], [`DeviceEntry`], [`DeviceId`]: what the list and its events carry.
//! - [`RemoteSource`]: a receiver served over the network, configured in `sdr.remoteSources`,
//!   listed whether its host answers or not and reconnected without an operator (task 280).

mod acquisition;
mod bias_tee;
mod clock;
mod discovery;
mod error;
mod events;
mod identity;
mod lifecycle;
mod manager;
mod persist;
mod reconnect;
mod remote;
mod service;
mod source;
mod stream;

#[cfg(feature = "test-support")]
pub use acquisition::set_published_hook;
pub use acquisition::{
    AcquisitionSettings, AcquisitionState, AcquisitionStatus, ConsumerClass, DEFAULT_BLOCK_SAMPLES,
    DEFAULT_LOSS_LOG_INTERVAL, DEFAULT_MAX_SUBSCRIBERS, DEFAULT_OVERLOAD_WINDOW,
    DEFAULT_POOL_BLOCKS, DEFAULT_READ_TIMEOUT, DEFAULT_TIMING_TOLERANCE, DEFAULT_TIMING_WINDOW,
    SubscriberSpec, SubscriberStatus,
};
pub use bias_tee::{
    BiasTeeCapability, BiasTeeLimits, BiasTeeReading, BiasTeeRefusal, BiasTeeStatus, ChangeOrigin,
    Provenance,
};
pub use clock::{Clock, ManualClock, SystemClock};
pub use discovery::{
    DEFAULT_SCAN_TIMEOUT, DISCOVERY_TIMEOUT_CODE, DeviceList, DeviceManager, DiscoverySettings,
    DriverStatus, MAX_DEVICES_PER_DRIVER, ScanReport, Usage,
};
pub use error::{
    ABSENT_CODE, AMBIGUOUS_CODE, CONSUMER_OVERLOADED_CODE, ConnectionError, ERROR_CODES,
    IDENTITY_CHANGED_CODE, IDENTITY_INCOMPATIBLE_CODE, NOT_RESPONDING_CODE,
    REMOTE_SOURCE_IN_USE_CODE, STREAM_FAILED_CODE,
};
pub use events::{ConnectionEvent, DeviceEvent, StatusSnapshot};
pub use identity::{DeviceEntry, DeviceId, RemoteListing};
pub use lifecycle::{DeviceState, Lifecycle, RECONNECTING_CODE};
pub use manager::{
    CachedCapabilities, ConnectionManager, ConnectionSettings, DEFAULT_COMMAND_QUEUE,
    DEFAULT_COMMAND_TIMEOUT, DEFAULT_MAX_CONNECTED, DEFAULT_OPEN_TIMEOUT, DEFAULT_POLL_INTERVAL,
    DEFAULT_STATUS_INTERVAL, DeviceStore, MIN_STATUS_INTERVAL, MISSING_SCANS_FOR_LOSS,
    StoredDevice,
};
pub use persist::ConfigDeviceStore;
pub use reconnect::{
    DEFAULT_INITIAL_INTERVAL, DEFAULT_MAX_INTERVAL, MAX_INTERVAL, MIN_INTERVAL, ReconnectPolicy,
};
pub use remote::{
    MAX_REMOTE_INTERVAL, REMOTE_OPEN_MARGIN, RemoteIdentity, RemoteSource, RemoteSourceProvider,
    Retry, StaticRemoteSources, retry_of, retry_of_error, retry_of_reason,
};
pub use service::{
    ConnectionService, DiscoveryService, RELEASE_TIMEOUT, STARTUP_THREAD_NAME, THREAD_NAME,
};
pub use source::DriverSource;
pub use stream::{LeaseError, StreamLease, StreamStats};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
///
/// `Not Implemented` until the acquisition stage (task 056): devices are discovered, connected
/// and streamed, but their samples only reach the built-in drain consumer, so the rest of the
/// system receives none.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-device",
        "Device Manager",
        2,
        StandardState::NotImplemented,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_not_implemented_in_layer_two() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-device");
        assert_eq!(d.layer(), 2);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
