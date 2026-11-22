// SPDX-License-Identifier: GPL-3.0-or-later

//! Driver modules, one per driver, each compiled only with its build feature.
//!
//! This is the only place that maps a [`DriverId`] to a driver module. A driver module gives the
//! registry exactly one thing, its [`DriverEntryPoint`]; nothing else of a driver is visible
//! outside its module.

use crate::contract::DriverEntryPoint;
use crate::registry::DriverId;

// A driver with a native library is also compiled for this crate's own tests, so that its logic
// runs against the mock of its library seam without the library; its `ffi` module is compiled
// only with the feature. The simulated driver has no native library and needs no such rule.
#[cfg(any(feature = "driver-airspy", test))]
mod airspy;
#[cfg(feature = "driver-file")]
pub(crate) mod file;
// The network transport of the remote sources (ADR-034, task 279): compiled with each protocol
// driver (tasks 281, 282), for tests and for the test support, which exposes it to the crate's
// integration tests.
#[cfg(any(
    feature = "driver-rtltcp",
    feature = "driver-spyserver",
    feature = "test-support",
    test
))]
pub(crate) mod net;
#[cfg(any(feature = "driver-plutosdr", test))]
mod plutosdr;
#[cfg(any(
    feature = "driver-airspy",
    feature = "driver-rtlsdr",
    feature = "driver-rtltcp",
    feature = "driver-spyserver",
    feature = "test-support",
    test
))]
mod ring;
#[cfg(any(feature = "driver-rtlsdr", test))]
mod rtlsdr;
#[cfg(feature = "driver-rtltcp")]
mod rtltcp;
#[cfg(feature = "driver-simulated")]
pub(crate) mod simulated;
#[cfg(feature = "driver-spyserver")]
mod spyserver;
#[cfg(any(feature = "driver-soapysdr", test))]
mod soapysdr;

/// Whether the driver is compiled into this binary (its feature was enabled at build time).
pub(crate) fn compiled(id: DriverId) -> bool {
    match id {
        DriverId::RtlSdr => cfg!(feature = "driver-rtlsdr"),
        DriverId::Airspy => cfg!(feature = "driver-airspy"),
        DriverId::PlutoSdr => cfg!(feature = "driver-plutosdr"),
        DriverId::SoapySdr => cfg!(feature = "driver-soapysdr"),
        DriverId::Simulated => cfg!(feature = "driver-simulated"),
        DriverId::File => cfg!(feature = "driver-file"),
        DriverId::RtlTcp => cfg!(feature = "driver-rtltcp"),
        DriverId::SpyServer => cfg!(feature = "driver-spyserver"),
    }
}

/// Entry point of a compiled driver; `None` when the driver is not compiled or not implemented.
pub(crate) fn entry_point(id: DriverId) -> Option<DriverEntryPoint> {
    #[allow(unreachable_patterns)] // the wildcard is unreachable only with every feature enabled
    match id {
        #[cfg(feature = "driver-rtlsdr")]
        DriverId::RtlSdr => rtlsdr::ENTRY_POINT,
        #[cfg(feature = "driver-airspy")]
        DriverId::Airspy => airspy::ENTRY_POINT,
        #[cfg(feature = "driver-plutosdr")]
        DriverId::PlutoSdr => plutosdr::ENTRY_POINT,
        #[cfg(feature = "driver-soapysdr")]
        DriverId::SoapySdr => soapysdr::ENTRY_POINT,
        #[cfg(feature = "driver-simulated")]
        DriverId::Simulated => simulated::ENTRY_POINT,
        #[cfg(feature = "driver-file")]
        DriverId::File => file::ENTRY_POINT,
        #[cfg(feature = "driver-rtltcp")]
        DriverId::RtlTcp => rtltcp::ENTRY_POINT,
        #[cfg(feature = "driver-spyserver")]
        DriverId::SpyServer => spyserver::ENTRY_POINT,
        _ => None,
    }
}
