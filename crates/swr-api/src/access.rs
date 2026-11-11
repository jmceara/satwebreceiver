// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may reach the server: the listen decision (NET-1, NET-2, NET-8) and the `Host` and
//! `Origin` checks (NET-3, NET-4) of `docs/security/network-security.md`.

use std::net::{IpAddr, SocketAddr};

use swr_core::{Cidr, StandardState, StateReason};

use crate::error::ApiError;

/// Code of the `Warning` reason while remote access without authentication is enabled.
pub const UNAUTHENTICATED_REMOTE_REASON: &str = "network.unauthenticated_remote";

/// What the server listens on and which clients it serves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenPlan {
    address: SocketAddr,
    client_networks: Option<Vec<Cidr>>,
    access: AccessPolicy,
}

/// Decides the listen address and the access rules from the configuration.
///
/// An address that is not a loopback address is refused unless
/// `network.allowUnauthenticatedRemote` is on (the opt-in of ADR-016). With the opt-in on, only
/// clients inside `network.allowedClientNetworks` are served, and `Host` headers with an IP
/// literal are accepted.
///
/// # Errors
/// [`ApiError::ListenAddressRefused`] when the address needs the opt-in and it is off.
pub fn plan(network: &swr_config::Network) -> Result<ListenPlan, ApiError> {
    let remote = network.allow_unauthenticated_remote;
    if !network.listen_address.is_loopback() && !remote {
        return Err(ApiError::ListenAddressRefused {
            address: network.listen_address,
        });
    }
    Ok(ListenPlan {
        address: SocketAddr::new(network.listen_address, network.port),
        client_networks: remote.then(|| network.allowed_client_networks.clone()),
        access: AccessPolicy {
            allowed_hosts: network.allowed_hosts.clone(),
            allow_ip_literals: remote,
            listen_ip: Some(network.listen_address).filter(|ip| !ip.is_unspecified()),
        },
    })
}

impl ListenPlan {
    /// Address and port to bind.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Whether remote access without authentication is enabled (NET-8).
    #[must_use]
    pub fn unauthenticated_remote(&self) -> bool {
        self.client_networks.is_some()
    }

    /// Networks whose clients are served; `None` serves every client that can connect.
    #[must_use]
    pub fn client_networks(&self) -> Option<&[Cidr]> {
        self.client_networks.as_deref()
    }

    /// The `Host` and `Origin` rules.
    #[must_use]
    pub fn access(&self) -> &AccessPolicy {
        &self.access
    }

    /// State the system starts in because of this plan: `Warning` while remote access without
    /// authentication is enabled, `Running` otherwise.
    #[must_use]
    pub fn initial_state(&self) -> StandardState {
        if self.unauthenticated_remote() {
            StandardState::Warning(StateReason::new(
                UNAUTHENTICATED_REMOTE_REASON,
                "Remote access without authentication is enabled. Use it only on a network you trust.",
            ))
        } else {
            StandardState::Running
        }
    }
}

/// Whether a client address is served under the plan.
#[must_use]
pub fn client_allowed(networks: Option<&[Cidr]>, client: IpAddr) -> bool {
    networks.is_none_or(|list| list.iter().any(|net| net.contains(client)))
}

/// `Host` and `Origin` allow-lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPolicy {
    allowed_hosts: Vec<String>,
    allow_ip_literals: bool,
    listen_ip: Option<IpAddr>,
}

impl AccessPolicy {
    /// Rules of a loopback-only server with no extra host names.
    #[must_use]
    pub fn loopback() -> Self {
        Self {
            allowed_hosts: Vec::new(),
            allow_ip_literals: false,
            listen_ip: None,
        }
    }

    /// Whether the value of a `Host` header is allowed.
    ///
    /// Allowed: `localhost`, loopback addresses, the listen address, the names in
    /// `network.allowedHosts`, and any IP literal while remote access is enabled. The port is not
    /// compared: the check exists against DNS rebinding, which needs a name.
    #[must_use]
    pub fn host_allowed(&self, header: &str) -> bool {
        authority_host(header).is_some_and(|host| self.name_allowed(&host))
    }

    /// Whether the value of an `Origin` header is allowed: `http` scheme (the connection is plain
    /// HTTP) and an allowed host, with no path.
    #[must_use]
    pub fn origin_allowed(&self, header: &str) -> bool {
        let Some(authority) = header.strip_prefix("http://") else {
            return false;
        };
        authority_host(authority).is_some_and(|host| self.name_allowed(&host))
    }

    fn name_allowed(&self, host: &str) -> bool {
        if host == "localhost" || self.allowed_hosts.iter().any(|name| name == host) {
            return true;
        }
        match host.parse::<IpAddr>() {
            Ok(ip) => ip.is_loopback() || self.allow_ip_literals || self.listen_ip == Some(ip),
            Err(_) => false,
        }
    }
}

/// Lowercase host of an authority (`host`, `host:port`, `[v6]`, `[v6]:port`); `None` when the
/// text is not a plain authority (user information, path, spaces, empty host).
fn authority_host(authority: &str) -> Option<String> {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let (inside, after) = rest.split_once(']')?;
        if !(after.is_empty() || valid_port(after.strip_prefix(':')?)) {
            return None;
        }
        // Only an IPv6 address may be written in brackets.
        inside.parse::<std::net::Ipv6Addr>().ok()?;
        inside
    } else {
        let (name, port) = match authority.split_once(':') {
            Some((name, port)) => (name, Some(port)),
            None => (authority, None),
        };
        if port.is_some_and(|p| !valid_port(p)) {
            return None;
        }
        name
    };
    let plain = !host.is_empty()
        && host.len() <= 253
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'));
    plain.then(|| host.trim_end_matches('.').to_ascii_lowercase())
}

fn valid_port(port: &str) -> bool {
    port.is_empty() || (port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use swr_config::Settings;

    fn network(configure: impl FnOnce(&mut swr_config::Network)) -> swr_config::Network {
        let mut network = Settings::default().network;
        configure(&mut network);
        network
    }

    #[test]
    fn default_configuration_listens_on_loopback_without_remote_rules() {
        let plan = plan(&Settings::default().network).unwrap();
        assert_eq!(
            plan.address().to_string(),
            format!("127.0.0.1:{}", swr_config::DEFAULT_PORT)
        );
        assert!(!plan.unauthenticated_remote());
        assert!(plan.client_networks().is_none());
        assert_eq!(plan.initial_state(), StandardState::Running);
    }

    #[test]
    fn non_loopback_addresses_need_the_opt_in() {
        for address in ["0.0.0.0", "192.168.1.20", "::", "fe80::1"] {
            let refused = plan(&network(|n| n.listen_address = address.parse().unwrap()));
            assert!(
                matches!(refused, Err(ApiError::ListenAddressRefused { .. })),
                "{address}"
            );
        }
        for address in ["127.0.0.1", "127.5.5.5", "::1"] {
            assert!(plan(&network(|n| n.listen_address = address.parse().unwrap())).is_ok());
        }
    }

    #[test]
    fn the_opt_in_restricts_clients_and_raises_a_warning() {
        let plan = plan(&network(|n| {
            n.listen_address = "0.0.0.0".parse().unwrap();
            n.allow_unauthenticated_remote = true;
        }))
        .unwrap();
        assert!(plan.unauthenticated_remote());
        let state = plan.initial_state();
        assert_eq!(state.name(), "Warning");
        assert_eq!(
            state.reason().map(StateReason::code),
            Some("network.unauthenticated_remote")
        );
        let networks = plan.client_networks();
        assert!(client_allowed(networks, "192.168.1.9".parse().unwrap()));
        assert!(client_allowed(networks, "::ffff:10.1.2.3".parse().unwrap()));
        assert!(client_allowed(networks, "127.0.0.1".parse().unwrap()));
        assert!(!client_allowed(networks, "8.8.8.8".parse().unwrap()));
        assert!(!client_allowed(networks, "2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn loopback_default_serves_every_client() {
        assert!(client_allowed(None, "8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn an_empty_client_list_serves_nobody() {
        let plan = plan(&network(|n| {
            n.allow_unauthenticated_remote = true;
            n.allowed_client_networks.clear();
        }))
        .unwrap();
        assert!(!client_allowed(
            plan.client_networks(),
            "127.0.0.1".parse().unwrap()
        ));
    }

    #[test]
    fn host_rule_on_loopback() {
        let policy = AccessPolicy::loopback();
        for ok in [
            "localhost",
            "localhost:8787",
            "LOCALHOST:8787",
            "localhost.",
            "127.0.0.1:8787",
            "127.0.0.1",
            "[::1]:8787",
            "[::1]",
        ] {
            assert!(policy.host_allowed(ok), "{ok}");
        }
        for bad in [
            "",
            "evil.example",
            "evil.example:8787",
            "192.168.1.5:8787",
            "localhost.evil.example",
            "evil.example#localhost",
            "user@localhost",
            "localhost/path",
            "localhost:80x",
            "localhost:123456",
            "[::1",
            "[127.0.0.1]",
            "[::1]x",
            "::1",
            " localhost",
        ] {
            assert!(!policy.host_allowed(bad), "{bad:?}");
        }
    }

    #[test]
    fn host_rule_with_names_and_remote_access() {
        let plan = plan(&network(|n| {
            n.listen_address = "192.168.1.20".parse().unwrap();
            n.allow_unauthenticated_remote = true;
            n.allowed_hosts = vec!["receiver.lan".to_owned()];
        }))
        .unwrap();
        let policy = plan.access();
        assert!(policy.host_allowed("receiver.lan:8787"));
        assert!(policy.host_allowed("RECEIVER.LAN"));
        assert!(policy.host_allowed("192.168.1.20:8787"));
        assert!(policy.host_allowed("10.9.9.9"));
        assert!(policy.host_allowed("[fd00::7]:8787"));
        assert!(!policy.host_allowed("other.lan"));
        assert!(!policy.host_allowed("receiver.lan.evil.example"));
    }

    #[test]
    fn listen_address_is_allowed_as_host_even_without_the_opt_in() {
        // Only loopback addresses can be configured without the opt-in.
        let plan = plan(&network(|n| {
            n.listen_address = "127.0.0.2".parse().unwrap();
        }))
        .unwrap();
        assert!(plan.access().host_allowed("127.0.0.2:8787"));
        assert!(!plan.access().host_allowed("10.0.0.1"));
    }

    #[test]
    fn origin_rule() {
        let policy = AccessPolicy::loopback();
        assert!(policy.origin_allowed("http://localhost:8787"));
        assert!(policy.origin_allowed("http://127.0.0.1:5173"));
        assert!(policy.origin_allowed("http://[::1]:8787"));
        for bad in [
            "",
            "null",
            "https://localhost:8787",
            "http://evil.example",
            "http://localhost.evil.example",
            "http://localhost:8787/path",
            "http://user@localhost",
            "localhost",
            "HTTP://localhost",
            "ftp://localhost",
        ] {
            assert!(!policy.origin_allowed(bad), "{bad:?}");
        }
    }
}
