// SPDX-License-Identifier: GPL-3.0-or-later

//! Device Manager (layer 2).
//!
//! The only crate that calls the Discovery of the SDR drivers. It keeps one device list for every
//! driver of the registry, identifies each device (manufacturer, model, serial, driver, connection
//! path), detects plugged and removed devices by itself on a dedicated thread and publishes each
//! change on the event bus. Opening and owning devices is task 038. Rules and contract:
//! `docs/modules/swr-device.md`.
//!
//! - [`DeviceManager`]: the list (a snapshot replaced atomically), scans that never overlap,
//!   device usage, manual rescan.
//! - [`DiscoveryService`]: the discovery thread, a [`swr_core::Service`].
//! - [`DriverSource`]: a driver as discovery sees it (from the registry, or a stub in tests).
//! - [`DeviceEvent`], [`DeviceEntry`], [`DeviceId`]: what the list and its events carry.

mod discovery;
mod events;
mod identity;
mod service;
mod source;

pub use discovery::{
    DEFAULT_SCAN_TIMEOUT, DISCOVERY_TIMEOUT_CODE, DeviceList, DeviceManager, DiscoverySettings,
    DriverStatus, MAX_DEVICES_PER_DRIVER, ScanReport, Usage,
};
pub use events::DeviceEvent;
pub use identity::{DeviceEntry, DeviceId};
pub use service::{DiscoveryService, THREAD_NAME};
pub use source::DriverSource;

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
///
/// `Not Implemented` until devices can be opened and acquired from (task 038 onward): discovery
/// alone lists devices but gives the rest of the system no samples.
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
