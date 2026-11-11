// SPDX-License-Identifier: GPL-3.0-or-later

//! SDR Hardware Abstraction Layer (layer 2).
//!
//! The single device contract, the driver registry and one module per driver. Every driver is a
//! build feature; a driver that is not compiled into this binary is reported as `Unsupported`,
//! never hidden and never simulated. Structure, FFI isolation rules and linking policy:
//! `docs/modules/swr-sdr-hal.md`.
//!
//! Layout:
//!
//! - [`contract`]: the device contract, version [`CONTRACT_VERSION`]: the 15 operations
//!   ([`DriverEntryPoint`], [`Device`], [`StreamReader`]), capabilities, status and settings.
//! - [`registry`]: static list of every known driver and whether it is compiled in.
//! - `drivers/<name>`: one private module per driver, compiled only with its feature. `extern`
//!   declarations and `unsafe` code live only in `drivers/<name>/ffi`.
//! - [`testing`]: shared contract tests and helpers (task 046).
//!
//! The contract is synchronous and is called from dedicated threads; nothing here depends on an
//! asynchronous runtime.

pub mod contract;
mod drivers;
mod error;
pub mod registry;
pub mod testing;

pub use contract::{CONTRACT_VERSION, Device, DeviceDescriptor, DriverEntryPoint, StreamReader};
pub use error::{AcceptedValues, ERROR_CODES, SdrHalError};
pub use registry::{DriverEntry, DriverId, DriverInfo, find, known_drivers};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
///
/// `Not Implemented` until the device contract and a driver exist: the registry alone operates
/// no device.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-sdr-hal",
        "SDR Hardware Abstraction Layer",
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
        assert_eq!(d.id(), "swr-sdr-hal");
        assert_eq!(d.layer(), 2);
        assert_eq!(d.state(), &StandardState::NotImplemented);
    }
}
