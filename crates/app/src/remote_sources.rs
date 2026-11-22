// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote SDR sources in the composition root (task 280, ADR-034): the device manager reads
//! `sdr.remoteSources` from the configuration at each scan and connection, and the configuration
//! facade refuses a save that reaches a source the manager owns.

use std::sync::Arc;

use swr_config::{ConfigManager, Settings};
use swr_device::{ConfigDeviceStore, ConnectionManager, DeviceManager, RemoteSource};

/// Gives the device manager the configured remote sources, read from the configuration at each
/// scan, and logs once the sources this build cannot list (a protocol whose driver is not in the
/// registry yet).
pub fn configure(devices: &DeviceManager, configuration: &Arc<ConfigManager>) {
    let sdr = &configuration.startup().sdr;
    for entry in &sdr.remote_sources {
        if RemoteSource::from_config(entry).is_none() {
            tracing::warn!(
                category = "SDR",
                source = entry.id.as_str(),
                protocol = entry.protocol.as_str(),
                "the remote source is not listed: this build has no driver for its protocol"
            );
        }
    }
    devices.set_remote_sources(Arc::new(ConfigDeviceStore::new(Arc::clone(configuration))));
}

/// The check of the configuration facade (ADR-034 decision 1): a change of `sdr.remoteSources`
/// that removes an owned source or changes its connection is refused with
/// `device.remote_source_in_use`; after a save the sources are listed at once.
pub struct RemoteSourcesCheck {
    connections: ConnectionManager,
}

impl RemoteSourcesCheck {
    /// The check over the device manager of the application.
    #[must_use]
    pub fn new(connections: ConnectionManager) -> Self {
        Self { connections }
    }
}

impl swr_api::SaveCheck for RemoteSourcesCheck {
    fn check(&self, current: &Settings, candidate: &Settings) -> Result<(), swr_core::Error> {
        self.connections
            .check_remote_sources(&current.sdr, &candidate.sdr)
            .map_err(swr_core::Error::from)
    }

    fn saved(&self) {
        let _ = self.connections.devices().request_rescan();
    }
}

#[cfg(test)]
mod tests {
    use swr_api::SaveCheck;
    use swr_config::SdrRemoteSource;
    use swr_device::{ConnectionSettings, DiscoverySettings, DriverSource};

    use super::*;

    #[test]
    fn a_change_nobody_owns_passes() {
        let devices = DeviceManager::new(
            DriverSource::registry(),
            DiscoverySettings::default(),
            swr_core::EventBus::new(),
        );
        let check = RemoteSourcesCheck::new(ConnectionManager::new(
            devices,
            ConnectionSettings::default(),
            None,
        ));
        let mut current = Settings::default();
        current
            .sdr
            .remote_sources
            .push(SdrRemoteSource::new("a", "A", "rtltcp", "pi", 1234));
        assert!(check.check(&current, &Settings::default()).is_ok());
    }
}
