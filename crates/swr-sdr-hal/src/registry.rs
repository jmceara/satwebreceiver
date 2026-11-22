// SPDX-License-Identifier: GPL-3.0-or-later

//! Driver registry: the static list of every driver this project knows.
//!
//! Plain data plus the build features of this binary. The registry opens no device, loads no
//! library and does no I/O; there is no dynamic loading. A driver whose feature was not enabled
//! is listed with the standard state `Unsupported`, never hidden. A compiled driver that does not
//! provide its entry point yet is `Not Implemented`.

use swr_core::StandardState;

use crate::contract::DriverEntryPoint;
use crate::drivers;
use crate::error::SdrHalError;

/// Identifier of a known driver.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DriverId {
    /// RTL-SDR (librtlsdr).
    RtlSdr,
    /// Airspy and Airspy Mini (libairspy).
    Airspy,
    /// `PlutoSDR` (libiio).
    PlutoSdr,
    /// Optional `SoapySDR` driver for additional devices.
    SoapySdr,
    /// Simulated driver (no hardware).
    Simulated,
    /// IQ file source: plays recordings (task 065).
    File,
    /// `rtl_tcp` client: an RTL-SDR served over the network (task 281, ADR-034).
    RtlTcp,
    /// `SpyServer` client: a receiver served by Airspy `SpyServer` (task 282, ADR-034).
    SpyServer,
}

impl DriverId {
    /// Every known driver, in registry order.
    pub const ALL: [DriverId; 8] = [
        Self::RtlSdr,
        Self::Airspy,
        Self::PlutoSdr,
        Self::SoapySdr,
        Self::Simulated,
        Self::File,
        Self::RtlTcp,
        Self::SpyServer,
    ];

    /// Stable identifier used by the configuration and the API.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        self.info().id
    }

    /// The identifier with this name, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.as_str() == name)
    }

    /// Static description of the driver.
    #[must_use]
    pub fn info(self) -> &'static DriverInfo {
        match self {
            Self::RtlSdr => &RTLSDR,
            Self::Airspy => &AIRSPY,
            Self::PlutoSdr => &PLUTOSDR,
            Self::SoapySdr => &SOAPYSDR,
            Self::Simulated => &SIMULATED,
            Self::File => &FILE,
            Self::RtlTcp => &RTLTCP,
            Self::SpyServer => &SPYSERVER,
        }
    }
}

/// Static description of a driver. No numeric device specification lives here: those belong to
/// the device documents (`docs/hardware/`).
#[derive(Debug, PartialEq, Eq)]
pub struct DriverInfo {
    /// Stable identifier (`rtlsdr`, `airspy`, …).
    pub id: &'static str,
    /// Name shown to the operator.
    pub display_name: &'static str,
    /// Devices the driver covers.
    pub devices: &'static [&'static str],
    /// Build feature that compiles the driver in.
    pub feature: &'static str,
    /// Native library the driver links to; `None` for a pure Rust driver.
    pub library: Option<&'static str>,
    /// Whether Discovery may run while one of the driver's units is streaming without disturbing
    /// it. `false` until the driver's task verifies otherwise; the device manager then postpones
    /// the driver's scan while one of its units streams.
    pub discovery_while_streaming: bool,
    /// Whether the driver is an alternative path to units a native driver may also report
    /// (`SoapySDR`). When both report the same unit, the device manager keeps the native one.
    pub alternative: bool,
}

static RTLSDR: DriverInfo = DriverInfo {
    id: "rtlsdr",
    display_name: "RTL-SDR",
    devices: &["RTL-SDR Blog V3"],
    feature: "driver-rtlsdr",
    library: Some("librtlsdr"),
    discovery_while_streaming: false,
    alternative: false,
};

static AIRSPY: DriverInfo = DriverInfo {
    id: "airspy",
    display_name: "Airspy",
    devices: &["Airspy", "Airspy Mini"],
    feature: "driver-airspy",
    library: Some("libairspy"),
    discovery_while_streaming: false,
    alternative: false,
};

static PLUTOSDR: DriverInfo = DriverInfo {
    id: "plutosdr",
    display_name: "PlutoSDR",
    devices: &["PlutoSDR"],
    feature: "driver-plutosdr",
    library: Some("libiio"),
    discovery_while_streaming: false,
    alternative: false,
};

static SOAPYSDR: DriverInfo = DriverInfo {
    id: "soapysdr",
    display_name: "SoapySDR",
    devices: &["Devices with an installed SoapySDR module"],
    feature: "driver-soapysdr",
    library: Some("SoapySDR"),
    discovery_while_streaming: false,
    alternative: true,
};

static SIMULATED: DriverInfo = DriverInfo {
    id: "simulated",
    display_name: "Simulated SDR",
    devices: &["Simulated device (no hardware)"],
    feature: "driver-simulated",
    library: None,
    discovery_while_streaming: true,
    alternative: false,
};

static FILE: DriverInfo = DriverInfo {
    id: "file",
    display_name: "IQ file",
    devices: &["SigMF recordings and raw IQ files (playback, task 065)"],
    feature: "driver-file",
    library: None,
    discovery_while_streaming: true,
    alternative: false,
};

static RTLTCP: DriverInfo = DriverInfo {
    id: "rtltcp",
    display_name: "rtl_tcp",
    devices: &["RTL-SDR served by rtl_tcp (configured remote sources)"],
    feature: "driver-rtltcp",
    library: None,
    // Discovery of a remote driver lists nothing and opens no connection (ADR-034 decision 3).
    discovery_while_streaming: true,
    alternative: false,
};

static SPYSERVER: DriverInfo = DriverInfo {
    id: "spyserver",
    display_name: "SpyServer",
    devices: &["RTL-SDR, Airspy One and Airspy HF+ served by SpyServer (configured remote sources)"],
    feature: "driver-spyserver",
    library: None,
    // Discovery of a remote driver lists nothing and opens no connection (ADR-034 decision 3).
    discovery_while_streaming: true,
    alternative: false,
};

/// A known driver as seen by this binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DriverEntry {
    id: DriverId,
    compiled: bool,
    entry_point: Option<DriverEntryPoint>,
}

impl DriverEntry {
    fn of(id: DriverId) -> Self {
        Self {
            id,
            compiled: drivers::compiled(id),
            entry_point: drivers::entry_point(id),
        }
    }

    /// Identifier of the driver.
    #[must_use]
    pub fn id(&self) -> DriverId {
        self.id
    }

    /// Static description of the driver.
    #[must_use]
    pub fn info(&self) -> &'static DriverInfo {
        self.id.info()
    }

    /// Whether the driver's feature was enabled for this binary.
    #[must_use]
    pub fn is_compiled(&self) -> bool {
        self.compiled
    }

    /// Standard state: `Unsupported` when not compiled, `Not Implemented` when compiled without
    /// an entry point, `Available` otherwise. Says nothing about connected devices.
    #[must_use]
    pub fn state(&self) -> StandardState {
        match (self.compiled, self.entry_point) {
            (false, _) => StandardState::Unsupported,
            (true, None) => StandardState::NotImplemented,
            (true, Some(_)) => StandardState::Available,
        }
    }

    /// The driver's entry point (enumeration and opening), always validated: every device it
    /// opens has a well-formed capability set and refuses, before the driver sees it, a command
    /// its capabilities do not allow (`docs/modules/swr-sdr-hal.md#capability-detection`).
    pub fn entry_point(&self) -> Result<DriverEntryPoint, SdrHalError> {
        if !self.compiled {
            return Err(SdrHalError::DriverNotCompiled);
        }
        self.entry_point
            .map(DriverEntryPoint::validated)
            .ok_or(SdrHalError::DriverNotImplemented)
    }
}

/// Every known driver, in registry order, compiled or not.
#[must_use]
pub fn known_drivers() -> [DriverEntry; 8] {
    DriverId::ALL.map(DriverEntry::of)
}

/// The driver with this identifier.
pub fn find(id: &str) -> Result<DriverEntry, SdrHalError> {
    DriverId::parse(id)
        .map(DriverEntry::of)
        .ok_or(SdrHalError::UnknownDriver)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Whether a feature is enabled, computed independently of `drivers::compiled`.
    fn feature_enabled(feature: &str) -> bool {
        match feature {
            "driver-rtlsdr" => cfg!(feature = "driver-rtlsdr"),
            "driver-airspy" => cfg!(feature = "driver-airspy"),
            "driver-plutosdr" => cfg!(feature = "driver-plutosdr"),
            "driver-soapysdr" => cfg!(feature = "driver-soapysdr"),
            "driver-simulated" => cfg!(feature = "driver-simulated"),
            "driver-file" => cfg!(feature = "driver-file"),
            "driver-rtltcp" => cfg!(feature = "driver-rtltcp"),
            "driver-spyserver" => cfg!(feature = "driver-spyserver"),
            other => unreachable!("unknown feature {other}"),
        }
    }

    #[test]
    fn lists_every_known_driver_once_in_order() {
        let ids: Vec<_> = known_drivers().iter().map(|d| d.info().id).collect();
        assert_eq!(
            ids,
            [
                "rtlsdr",
                "airspy",
                "plutosdr",
                "soapysdr",
                "simulated",
                "file",
                "rtltcp",
                "spyserver"
            ]
        );
        let features: BTreeSet<_> = known_drivers().iter().map(|d| d.info().feature).collect();
        assert_eq!(features.len(), 8);
    }

    #[test]
    fn only_soapysdr_is_alternative_and_only_drivers_without_usb_units_scan_while_streaming() {
        for id in DriverId::ALL {
            assert_eq!(id.info().alternative, id == DriverId::SoapySdr);
            // None touches a USB device: listing never disturbs a stream.
            assert_eq!(
                id.info().discovery_while_streaming,
                matches!(
                    id,
                    DriverId::Simulated | DriverId::File | DriverId::RtlTcp | DriverId::SpyServer
                )
            );
        }
    }

    #[test]
    fn only_the_network_drivers_are_remote() {
        for entry in known_drivers() {
            if let Ok(point) = entry.entry_point() {
                assert_eq!(
                    point.is_remote(),
                    matches!(entry.id(), DriverId::RtlTcp | DriverId::SpyServer)
                );
            }
        }
    }

    #[test]
    fn airspy_and_airspy_mini_share_one_driver() {
        assert_eq!(DriverId::Airspy.info().devices, ["Airspy", "Airspy Mini"]);
    }

    #[test]
    fn identifiers_round_trip_and_name_their_feature() {
        for id in DriverId::ALL {
            assert_eq!(DriverId::parse(id.as_str()), Some(id));
            assert_eq!(id.info().feature, format!("driver-{}", id.as_str()));
        }
        assert_eq!(DriverId::parse("RTLSDR"), None);
        assert_eq!(DriverId::parse(""), None);
    }

    #[test]
    fn only_the_simulated_file_and_network_drivers_have_no_native_library() {
        for id in DriverId::ALL {
            assert_eq!(
                id.info().library.is_none(),
                matches!(
                    id,
                    DriverId::Simulated | DriverId::File | DriverId::RtlTcp | DriverId::SpyServer
                )
            );
        }
    }

    #[test]
    fn a_driver_without_its_feature_is_unsupported_and_still_listed() {
        for entry in known_drivers() {
            let enabled = feature_enabled(entry.info().feature);
            assert_eq!(entry.is_compiled(), enabled, "{}", entry.info().id);
            if !enabled {
                assert_eq!(entry.state(), StandardState::Unsupported);
                assert_eq!(entry.entry_point(), Err(SdrHalError::DriverNotCompiled));
            }
        }
    }

    #[test]
    fn a_compiled_driver_is_available_only_with_an_entry_point() {
        // The simulated driver (task 046), the Airspy driver (task 041), the RTL-SDR driver (task
        // 040), the IQ file source (task 065), the rtl_tcp client (task 281) and the SpyServer client
        // (task 282) provide an entry point; the other native drivers are tasks 043 and 161.
        for entry in known_drivers().iter().filter(|d| d.is_compiled()) {
            if matches!(
                entry.id(),
                DriverId::Simulated
                    | DriverId::Airspy
                    | DriverId::RtlSdr
                    | DriverId::File
                    | DriverId::RtlTcp
                    | DriverId::SpyServer
            ) {
                assert_eq!(entry.state(), StandardState::Available);
                assert!(entry.entry_point().is_ok());
            } else {
                assert_eq!(entry.state(), StandardState::NotImplemented);
                assert_eq!(entry.entry_point(), Err(SdrHalError::DriverNotImplemented));
            }
        }
    }

    #[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
    fn discover_nothing() -> Result<Vec<crate::DeviceDescriptor>, SdrHalError> {
        Ok(Vec::new())
    }

    fn connect_nothing(_: &crate::DeviceDescriptor) -> Result<Box<dyn crate::Device>, SdrHalError> {
        Err(SdrHalError::DeviceNotFound)
    }

    fn stub_entry_point() -> DriverEntryPoint {
        DriverEntryPoint::new(discover_nothing, connect_nothing)
    }

    #[test]
    fn state_follows_compilation_and_entry_point() {
        let entry = |compiled, entry_point| DriverEntry {
            id: DriverId::Simulated,
            compiled,
            entry_point,
        };
        let point = Some(stub_entry_point());
        assert_eq!(entry(false, None).state(), StandardState::Unsupported);
        assert_eq!(entry(false, point).state(), StandardState::Unsupported);
        assert_eq!(entry(true, None).state(), StandardState::NotImplemented);
        assert_eq!(entry(true, point).state(), StandardState::Available);
        assert_eq!(
            entry(true, point).entry_point(),
            Ok(stub_entry_point().validated())
        );
        assert!(
            entry(true, point)
                .entry_point()
                .is_ok_and(|p| p.is_validated())
        );
    }

    #[test]
    fn find_reports_unknown_drivers() {
        assert_eq!(find("airspy").map(|d| d.id()), Ok(DriverId::Airspy));
        assert_eq!(find("hackrf"), Err(SdrHalError::UnknownDriver));
        assert_eq!(find("rtltcp").map(|d| d.id()), Ok(DriverId::RtlTcp));
        assert_eq!(find("spyserver").map(|d| d.id()), Ok(DriverId::SpyServer));
    }
}
