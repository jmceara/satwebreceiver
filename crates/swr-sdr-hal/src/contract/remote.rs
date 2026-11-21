// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote sources (contract 1.2, ADR-034): a receiver served over the network, opened from the
//! endpoint the operator configured instead of a unit found by Discovery.
//!
//! The device manager hands the endpoint at each connection (`DriverEntryPoint::connect_remote`);
//! drivers stay stateless and read no configuration.

use std::time::Duration;

use crate::error::SdrHalError;
use crate::registry::DriverId;

use super::device::{Device, DeviceDescriptor};
use super::settings::{DeviceSetting, SettingValue};

/// Connect of a remote source: opens the receiver served at the endpoint.
pub type ConnectRemoteFn = fn(&RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError>;

/// A configured remote source: where its server is and how long to wait for it.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteEndpoint {
    /// Identifier of the source in `sdr.remoteSources` (a slug); keys the resolution in flight.
    pub source_id: String,
    /// Driver of the protocol.
    pub driver: DriverId,
    /// DNS name, IPv4 literal or IPv6 literal (with or without brackets).
    pub host: String,
    /// TCP port of the server.
    pub port: u16,
    /// Limit of resolution and connection together.
    pub connect_timeout: Duration,
    /// Silence after which a connected source is lost.
    pub inactivity_timeout: Duration,
    /// Protocol options (`rtltcp.biasTeeFork`, `spyserver.format`), validated by the configuration.
    pub options: Vec<DeviceSetting>,
}

impl RemoteEndpoint {
    /// Default connect timeout (ADR-034 decision 1).
    pub const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
    /// Default inactivity timeout (ADR-034 decision 1).
    pub const DEFAULT_INACTIVITY_TIMEOUT: Duration = Duration::from_secs(5);

    /// An endpoint with the default timeouts and no option.
    #[must_use]
    pub fn new(
        source_id: impl Into<String>,
        driver: DriverId,
        host: impl Into<String>,
        port: u16,
    ) -> Self {
        Self {
            source_id: source_id.into(),
            driver,
            host: host.into(),
            port,
            connect_timeout: Self::DEFAULT_CONNECT_TIMEOUT,
            inactivity_timeout: Self::DEFAULT_INACTIVITY_TIMEOUT,
            options: Vec::new(),
        }
    }

    /// The host without the brackets of an IPv6 literal.
    #[must_use]
    pub fn bare_host(&self) -> &str {
        bare_host(&self.host)
    }

    /// `<host>:<port>`, an IPv6 literal between brackets.
    #[must_use]
    pub fn address(&self) -> String {
        let host = self.bare_host();
        if host.contains(':') {
            format!("[{host}]:{}", self.port)
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// The value of a protocol option.
    #[must_use]
    pub fn option(&self, key: &str) -> Option<&SettingValue> {
        self.options
            .iter()
            .find(|setting| setting.key == key)
            .map(|setting| &setting.value)
    }

    /// The descriptor of the source, built without I/O: manufacturer and model are empty (unknown
    /// until connected), no serial, connection path [`RemoteEndpoint::address`], not simulated.
    #[must_use]
    pub fn descriptor(&self) -> DeviceDescriptor {
        DeviceDescriptor {
            driver: self.driver,
            manufacturer: String::new(),
            model: String::new(),
            serial: None,
            path: self.address(),
            simulated: false,
        }
    }
}

/// `host` without the brackets of an IPv6 literal.
pub(crate) fn bare_host(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_is_built_without_io() {
        let mut endpoint = RemoteEndpoint::new("roof", DriverId::Simulated, "pi.lan", 1234);
        endpoint.options.push(DeviceSetting {
            key: "rtltcp.biasTeeFork".into(),
            value: SettingValue::Bool(true),
        });
        let descriptor = endpoint.descriptor();
        assert_eq!(descriptor.path, "pi.lan:1234");
        assert!(descriptor.manufacturer.is_empty() && descriptor.model.is_empty());
        assert_eq!(descriptor.serial, None);
        assert!(!descriptor.simulated);
        assert_eq!(
            endpoint.option("rtltcp.biasTeeFork"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(endpoint.option("spyserver.format"), None);
        assert_eq!(endpoint.connect_timeout, Duration::from_secs(5));
    }

    #[test]
    fn ipv6_literals_are_bracketed_once() {
        for host in ["::1", "[::1]"] {
            let endpoint = RemoteEndpoint::new("a", DriverId::Simulated, host, 5555);
            assert_eq!(endpoint.address(), "[::1]:5555");
            assert_eq!(endpoint.bare_host(), "::1");
        }
        let v4 = RemoteEndpoint::new("b", DriverId::Simulated, "127.0.0.1", 1);
        assert_eq!(v4.address(), "127.0.0.1:1");
    }
}
