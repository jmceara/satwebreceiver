// SPDX-License-Identifier: GPL-3.0-or-later

//! `network` section: listening address, port and the remote access controls.

use std::net::{IpAddr, Ipv4Addr};

use serde::{Serialize, Serializer};
use swr_core::Cidr;

/// Default listening port. 8787 was the first default; it moved because that port is commonly
/// taken by other local services. The operator changes it with `network.port`.
pub const DEFAULT_PORT: u16 = 8790;

/// `network` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    /// Listening address (an IP address, not a host name).
    pub listen_address: IpAddr,
    /// Listening port, 1 to 65535.
    pub port: u16,
    /// Allows listening on an address that is not a loopback address while authentication does
    /// not exist (`docs/security/network-security.md`, control NET-8).
    pub allow_unauthenticated_remote: bool,
    /// Networks whose clients are served while `allow_unauthenticated_remote` is on.
    #[serde(serialize_with = "texts")]
    pub allowed_client_networks: Vec<Cidr>,
    /// Host names, besides the loopback names, accepted in the `Host` header.
    pub allowed_hosts: Vec<String>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            listen_address: IpAddr::V4(Ipv4Addr::LOCALHOST),
            port: DEFAULT_PORT,
            allow_unauthenticated_remote: false,
            allowed_client_networks: swr_core::default_client_networks(),
            allowed_hosts: Vec::new(),
        }
    }
}

/// A list as the texts of its items, the form the loader reads back.
fn texts<S: Serializer>(items: &[Cidr], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(items.iter().map(ToString::to_string))
}
