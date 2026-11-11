// SPDX-License-Identifier: GPL-3.0-or-later

//! Network ranges (CIDR) used by the access rules of the Web API and by the configuration.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// An IP network: an address and a prefix length, for example `192.168.0.0/16`.
///
/// The address is always stored with its host bits cleared, so equal networks compare equal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cidr {
    network: IpAddr,
    prefix: u8,
}

/// A text that is not a network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CidrParseError;

impl fmt::Display for CidrParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a network in CIDR notation, for example 192.168.0.0/16")
    }
}

impl std::error::Error for CidrParseError {}

impl Cidr {
    /// Creates a network. `None` when the prefix is longer than the address allows.
    #[must_use]
    pub fn new(address: IpAddr, prefix: u8) -> Option<Self> {
        let max = match address {
            IpAddr::V4(_) => 32,
            IpAddr::V6(_) => 128,
        };
        if prefix > max {
            return None;
        }
        let network = match address {
            IpAddr::V4(v4) => IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask_v4(prefix))),
            IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask_v6(prefix))),
        };
        Some(Self { network, prefix })
    }

    /// First address of the network.
    #[must_use]
    pub fn network(&self) -> IpAddr {
        self.network
    }

    /// Prefix length in bits.
    #[must_use]
    pub fn prefix(&self) -> u8 {
        self.prefix
    }

    /// Whether `address` belongs to the network. An IPv4 address written in the IPv6 mapped form
    /// is compared as the IPv4 address it stands for.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        match (self.network, address.to_canonical()) {
            (IpAddr::V4(net), IpAddr::V4(addr)) => {
                u32::from(net) == u32::from(addr) & mask_v4(self.prefix)
            }
            (IpAddr::V6(net), IpAddr::V6(addr)) => {
                u128::from(net) == u128::from(addr) & mask_v6(self.prefix)
            }
            _ => false,
        }
    }
}

fn mask_v4(prefix: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)
}

fn mask_v6(prefix: u8) -> u128 {
    u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0)
}

impl FromStr for Cidr {
    type Err = CidrParseError;

    /// Parses `address/prefix`. A bare address is the network of one address.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (text, None),
        };
        let address: IpAddr = address.parse().map_err(|_| CidrParseError)?;
        let prefix = match prefix {
            Some(prefix) => {
                if prefix.is_empty() || !prefix.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(CidrParseError);
                }
                prefix.parse::<u8>().map_err(|_| CidrParseError)?
            }
            None => match address {
                IpAddr::V4(_) => 32,
                IpAddr::V6(_) => 128,
            },
        };
        Self::new(address, prefix).ok_or(CidrParseError)
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.network, self.prefix)
    }
}

/// Networks accepted when `network.allowedClientNetworks` is not set: loopback, private and
/// link-local ranges of IPv4 and IPv6.
pub const DEFAULT_CLIENT_NETWORKS: [&str; 8] = [
    "127.0.0.0/8",
    "::1/128",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "169.254.0.0/16",
    "fc00::/7",
    "fe80::/10",
];

/// [`DEFAULT_CLIENT_NETWORKS`] as networks.
#[must_use]
pub fn default_client_networks() -> Vec<Cidr> {
    DEFAULT_CLIENT_NETWORKS
        .iter()
        .filter_map(|text| text.parse().ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cidr(text: &str) -> Cidr {
        text.parse().unwrap()
    }

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn parses_and_clears_host_bits() {
        assert_eq!(cidr("192.168.1.77/16").to_string(), "192.168.0.0/16");
        assert_eq!(cidr("10.0.0.1").to_string(), "10.0.0.1/32");
        assert_eq!(cidr("::1").to_string(), "::1/128");
        assert_eq!(cidr("fe80::1/10").to_string(), "fe80::/10");
        assert_eq!(cidr("0.0.0.0/0").prefix(), 0);
    }

    #[test]
    fn rejects_malformed_networks() {
        for text in [
            "",
            "/8",
            "10.0.0.0/",
            "10.0.0.0/33",
            "::/129",
            "10.0.0/8",
            "10.0.0.0/-1",
            "10.0.0.0/8/8",
            "10.0.0.0/+8",
            "host/8",
            "10.0.0.0/ 8",
            "10.0.0.0/256",
        ] {
            assert!(text.parse::<Cidr>().is_err(), "{text:?}");
        }
    }

    #[test]
    fn contains_matches_the_prefix() {
        let lan = cidr("192.168.0.0/16");
        assert!(lan.contains(ip("192.168.255.255")));
        assert!(!lan.contains(ip("192.169.0.1")));
        assert!(cidr("0.0.0.0/0").contains(ip("8.8.8.8")));
        assert!(cidr("10.1.2.3/32").contains(ip("10.1.2.3")));
        assert!(!cidr("10.1.2.3/32").contains(ip("10.1.2.4")));
        assert!(cidr("fc00::/7").contains(ip("fd12:3456::1")));
        assert!(!cidr("fc00::/7").contains(ip("2001:db8::1")));
    }

    #[test]
    fn families_do_not_mix_except_for_the_mapped_form() {
        assert!(!cidr("192.168.0.0/16").contains(ip("::1")));
        assert!(!cidr("::/0").contains(ip("192.168.1.1")));
        assert!(cidr("192.168.0.0/16").contains(ip("::ffff:192.168.1.5")));
        assert!(!cidr("192.168.0.0/16").contains(ip("::ffff:8.8.8.8")));
    }

    #[test]
    fn defaults_cover_loopback_and_private_ranges_only() {
        let defaults = default_client_networks();
        assert_eq!(defaults.len(), DEFAULT_CLIENT_NETWORKS.len());
        for inside in [
            "127.0.0.1",
            "::1",
            "10.2.3.4",
            "172.31.0.1",
            "192.168.0.10",
            "fd00::1",
        ] {
            assert!(defaults.iter().any(|n| n.contains(ip(inside))), "{inside}");
        }
        for outside in ["8.8.8.8", "172.32.0.1", "2001:db8::1", "100.64.0.1"] {
            assert!(
                !defaults.iter().any(|n| n.contains(ip(outside))),
                "{outside}"
            );
        }
    }
}
