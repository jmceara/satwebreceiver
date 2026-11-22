// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote sources (task 280, ADR-034): receivers served over the network, configured in
//! `sdr.remoteSources`, listed by the device manager whether their host answers or not, connected
//! from their endpoint and kept connected without an operator
//! (`docs/modules/swr-device.md#remote-sources`).
//!
//! - [`RemoteSource`]: one configured source as the manager uses it (driver, endpoint, policy).
//! - [`RemoteSourceProvider`]: where the manager reads the configured sources, at each scan and
//!   at each connection, so that a saved change applies without a restart.
//! - [`RemoteIdentity`]: the server identity checked at every connection.
//! - [`retry_of`]: the one rule that says whether a failure is retried or final.

use std::sync::Mutex;
use std::time::Duration;

use swr_config::{
    REMOTE_ID_KIND, Sdr, SdrRemoteIdentity, SdrRemoteSource, SdrSettingValue, is_remote_source_id,
};
use swr_core::StateReason;
use swr_sdr_hal::contract::{DeviceSetting, RemoteEndpoint, SettingValue};
use swr_sdr_hal::{DeviceDescriptor, DriverId, SdrHalError};

use crate::identity::DeviceId;
use crate::reconnect::ReconnectPolicy;

/// Longest reconnection interval of a remote source (ADR-034 decision 4); a device on USB keeps
/// [`crate::MAX_INTERVAL`].
pub const MAX_REMOTE_INTERVAL: Duration = Duration::from_secs(3600);
/// Extra wait, beyond the connect timeout of a remote source, for its open (ADR-034 decision 6).
pub const REMOTE_OPEN_MARGIN: Duration = Duration::from_secs(5);

/// One configured remote source.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteSource {
    /// Identifier of the source in `sdr.remoteSources` (a slug).
    pub source_id: String,
    /// Name shown to the operator.
    pub name: String,
    /// Driver of the protocol; the protocol name is the driver's identifier.
    pub driver: DriverId,
    /// Where the server is and how long to wait for it.
    pub endpoint: RemoteEndpoint,
    /// Reconnection policy of the source (intervals up to [`MAX_REMOTE_INTERVAL`]).
    pub policy: ReconnectPolicy,
}

impl RemoteSource {
    /// A source with the default timeouts and reconnection policy of ADR-034 (2 s, at most 60 s).
    #[must_use]
    pub fn new(source_id: &str, driver: DriverId, host: &str, port: u16) -> Self {
        Self {
            source_id: source_id.to_owned(),
            name: source_id.to_owned(),
            driver,
            endpoint: RemoteEndpoint::new(source_id, driver, host, port),
            policy: ReconnectPolicy {
                enabled: true,
                initial_interval: Duration::from_secs(2),
                max_interval: Duration::from_secs(60),
            },
        }
    }

    /// The source of a configuration entry; `None` when its protocol has no driver in this build's
    /// registry (the drivers `rtltcp` and `spyserver` are added by tasks 281 and 282).
    #[must_use]
    pub fn from_config(entry: &SdrRemoteSource) -> Option<Self> {
        let driver = DriverId::parse(&entry.protocol)?;
        if !is_remote_source_id(&entry.id) {
            return None;
        }
        let endpoint = RemoteEndpoint {
            source_id: entry.id.clone(),
            driver,
            host: entry.host.clone(),
            port: entry.port,
            connect_timeout: Duration::from_millis(entry.connect_timeout_ms),
            inactivity_timeout: Duration::from_millis(entry.inactivity_timeout_ms),
            options: entry
                .options
                .iter()
                .filter_map(|(key, value)| {
                    let value = match value {
                        SdrSettingValue::Bool(b) => SettingValue::Bool(*b),
                        SdrSettingValue::Choice(c) => SettingValue::Choice(c.clone()),
                        SdrSettingValue::Integer(_) | SdrSettingValue::Float(_) => return None,
                    };
                    Some(DeviceSetting {
                        key: key.clone(),
                        value,
                    })
                })
                .collect(),
        };
        Some(Self {
            source_id: entry.id.clone(),
            name: entry.name.clone(),
            driver,
            endpoint,
            policy: ReconnectPolicy {
                enabled: entry.reconnect.enabled,
                initial_interval: Duration::from_millis(entry.reconnect.initial_interval_ms),
                max_interval: Duration::from_millis(entry.reconnect.max_interval_ms),
            }
            .bounded_to(MAX_REMOTE_INTERVAL),
        })
    }

    /// The sources of the `sdr` section whose protocol has a driver in this build.
    #[must_use]
    pub fn all_from_config(sdr: &Sdr) -> Vec<Self> {
        sdr.remote_sources
            .iter()
            .filter_map(Self::from_config)
            .collect()
    }

    /// Identifier of the device: `<driver>:net:<source id>`, stable when host or port change.
    #[must_use]
    pub fn device_id(&self) -> DeviceId {
        DeviceId::remote(self.driver, &self.source_id)
    }

    /// The descriptor listed for the source, built without I/O.
    #[must_use]
    pub fn descriptor(&self) -> DeviceDescriptor {
        self.endpoint.descriptor()
    }

    /// Whether a change from `self` to `other` reaches the connection of an owned source: its
    /// host, port, protocol (another identifier, so another device), timeouts or options.
    /// The name and the reconnection policy apply at once and are not such a change.
    #[must_use]
    pub fn connection_differs(&self, other: &Self) -> bool {
        self.driver != other.driver || self.endpoint != other.endpoint
    }
}

/// Where the manager reads the configured remote sources. Called at each scan and at each
/// connection attempt: an implementation is cheap and never blocks on I/O.
pub trait RemoteSourceProvider: Send + Sync + std::fmt::Debug {
    /// The configured sources, in configuration order.
    fn remote_sources(&self) -> Vec<RemoteSource>;
}

/// A fixed list of remote sources, changeable at run time (tests, and a manager without a
/// configuration).
#[derive(Debug, Default)]
pub struct StaticRemoteSources {
    sources: Mutex<Vec<RemoteSource>>,
}

impl StaticRemoteSources {
    /// A provider of `sources`.
    #[must_use]
    pub fn new(sources: Vec<RemoteSource>) -> Self {
        Self {
            sources: Mutex::new(sources),
        }
    }

    /// Replaces the list (as a saved configuration would).
    pub fn set(&self, sources: Vec<RemoteSource>) {
        *self
            .sources
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = sources;
    }
}

impl RemoteSourceProvider for StaticRemoteSources {
    fn remote_sources(&self) -> Vec<RemoteSource> {
        self.sources
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

/// The identity of the receiver a server serves (ADR-034 decision 3): the manufacturer, model
/// and serial its driver reports once connected (`rtl_tcp`: tuner type and gain count;
/// `SpyServer`: device type and serial, as the drivers of tasks 281 and 282 put them in their
/// descriptor).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RemoteIdentity {
    /// Manufacturer (may be empty).
    pub manufacturer: String,
    /// Model (may be empty).
    pub model: String,
    /// Serial, when the server reports one.
    pub serial: Option<String>,
}

impl RemoteIdentity {
    /// The identity a connected device reports.
    #[must_use]
    pub fn of(descriptor: &DeviceDescriptor) -> Self {
        Self {
            manufacturer: descriptor.manufacturer.clone(),
            model: descriptor.model.clone(),
            serial: descriptor.serial.clone(),
        }
    }

    /// As stored in `sdr.devices.<id>.remoteIdentity`.
    #[must_use]
    pub fn to_config(&self) -> SdrRemoteIdentity {
        SdrRemoteIdentity {
            manufacturer: self.manufacturer.clone(),
            model: self.model.clone(),
            serial: self.serial.clone(),
        }
    }

    /// From `sdr.devices.<id>.remoteIdentity`.
    #[must_use]
    pub fn from_config(stored: &SdrRemoteIdentity) -> Self {
        Self {
            manufacturer: stored.manufacturer.clone(),
            model: stored.model.clone(),
            serial: stored.serial.clone(),
        }
    }
}

impl std::fmt::Display for RemoteIdentity {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} {}", self.manufacturer, self.model)?;
        if let Some(serial) = &self.serial {
            write!(f, " ({serial})")?;
        }
        Ok(())
    }
}

/// What follows a failure of a remote source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Retry {
    /// A network failure (or a receiver that is not the right one): the device stays owned,
    /// `Reconnecting`, and is retried by its policy.
    Reconnect,
    /// Final: the device is `Failed` and the operator connects it again.
    Final,
}

/// Whether a failure of a remote source is retried (ADR-034 decision 4). The only place that
/// decides it: name not resolved, host unreachable, connection refused or timed out, server busy,
/// stream silent and connection closed are retried, and so is an incompatible receiver met by an
/// automatic connection ([`crate::IDENTITY_INCOMPATIBLE_CODE`]); a protocol error, an unsupported
/// protocol version, a driver that is not compiled or not implemented, and every other failure are
/// final.
#[must_use]
pub fn retry_of(code: &str) -> Retry {
    const RECONNECTABLE: [&str; 8] = [
        "sdr.name_unresolved",
        "sdr.host_unreachable",
        "sdr.connection_refused",
        "sdr.connection_timeout",
        "sdr.device_busy",
        "sdr.stream_silent",
        "sdr.device_disconnected",
        crate::error::IDENTITY_INCOMPATIBLE_CODE,
    ];
    if RECONNECTABLE.contains(&code) {
        Retry::Reconnect
    } else {
        Retry::Final
    }
}

/// [`retry_of`] for a driver error.
#[must_use]
pub fn retry_of_error(error: &SdrHalError) -> Retry {
    retry_of(error.code())
}

/// [`retry_of`] for a state reason.
#[must_use]
pub fn retry_of_reason(reason: &StateReason) -> Retry {
    retry_of(reason.code())
}

/// Whether `text` is the `<driver>:net:<source id>` form of an identifier.
pub(crate) fn is_remote_text(text: &str) -> bool {
    let mut parts = text.splitn(3, ':');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(_), Some(REMOTE_ID_KIND), Some(id)) if is_remote_source_id(id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_is_retried_or_final_as_decided() {
        let cases = [
            (SdrHalError::NameUnresolved, Retry::Reconnect),
            (SdrHalError::HostUnreachable, Retry::Reconnect),
            (SdrHalError::ConnectionRefused, Retry::Reconnect),
            (SdrHalError::ConnectionTimeout, Retry::Reconnect),
            (SdrHalError::DeviceBusy, Retry::Reconnect),
            (SdrHalError::StreamSilent, Retry::Reconnect),
            (SdrHalError::Disconnected, Retry::Reconnect),
            (SdrHalError::ProtocolError, Retry::Final),
            (SdrHalError::ProtocolVersion, Retry::Final),
            (SdrHalError::DriverNotCompiled, Retry::Final),
            (SdrHalError::DriverNotImplemented, Retry::Final),
            (SdrHalError::DriverUnavailable, Retry::Final),
            (SdrHalError::PermissionDenied, Retry::Final),
            (SdrHalError::DeviceNotFound, Retry::Final),
            (SdrHalError::ReadOnly, Retry::Final),
        ];
        for (error, expected) in cases {
            assert_eq!(retry_of_error(&error), expected, "{}", error.code());
        }
        assert_eq!(
            retry_of_reason(&StateReason::new(
                crate::error::IDENTITY_INCOMPATIBLE_CODE,
                "x"
            )),
            Retry::Reconnect
        );
        assert_eq!(retry_of("device.not_responding"), Retry::Final);
    }

    #[test]
    fn a_configured_source_becomes_an_endpoint_with_its_policy() {
        let mut entry = SdrRemoteSource::new("roof", "Roof", "simulated", "pi.lan", 1234);
        entry.reconnect.max_interval_ms = 3_600_000;
        entry.connect_timeout_ms = 2_000;
        entry
            .options
            .insert("rtltcp.biasTeeFork".to_owned(), SdrSettingValue::Bool(true));
        let source = RemoteSource::from_config(&entry).unwrap();
        assert_eq!(source.device_id().as_str(), "simulated:net:roof");
        assert_eq!(source.policy.max_interval, MAX_REMOTE_INTERVAL);
        assert_eq!(source.endpoint.connect_timeout, Duration::from_secs(2));
        assert_eq!(
            source.endpoint.option("rtltcp.biasTeeFork"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(source.descriptor().path, "pi.lan:1234");
        // A protocol without a driver in this build is not listed.
        let unknown = SdrRemoteSource::new("a", "A", "soapyremote", "pi", 1);
        assert_eq!(RemoteSource::from_config(&unknown), None);

        let mut moved = source.clone();
        moved.name = "Other".to_owned();
        moved.policy.enabled = false;
        assert!(!source.connection_differs(&moved));
        moved.endpoint.port = 1235;
        assert!(source.connection_differs(&moved));
    }
}
