// SPDX-License-Identifier: GPL-3.0-or-later

//! `network` section: listening address, port and the accepted host names.

use std::net::{IpAddr, Ipv4Addr};

use serde::Serialize;

/// Default listening port. 8787 was the first default; it moved because that port is commonly
/// taken by other local services. The operator changes it with `network.port`.
pub const DEFAULT_PORT: u16 = 8790;

/// `network` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    /// Listening address (an IP address, not a host name). Any address is accepted here; the
    /// server listens on an address that is not a loopback address only while authentication is
    /// active (`docs/security/network-security.md`).
    pub listen_address: IpAddr,
    /// Listening port, 1 to 65535.
    pub port: u16,
    /// Host names, besides the loopback names, accepted in the `Host` header.
    pub allowed_hosts: Vec<String>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            listen_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: DEFAULT_PORT,
            allowed_hosts: Vec::new(),
        }
    }
}
