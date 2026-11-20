// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may reach the server: the listen decision (NET-1, NET-2) and the `Host` and `Origin`
//! checks (NET-3, NET-4) of `docs/security/network-security.md`.
//!
//! The server listens on the configured address, which defaults to every interface
//! (`0.0.0.0`): a station runs headless on the local network. Access control does not depend on
//! the address: while no administrator exists the API is open, and the first-access flow creates
//! one (`docs/security/authentication.md`).

use std::net::{IpAddr, SocketAddr};

/// What the server listens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenPlan {
    address: SocketAddr,
    access: AccessPolicy,
}

/// Decides the listen address and the access rules from the configuration.
///
/// The configured address is always used. While it is not a loopback address, `Host` headers with
/// an IP literal are accepted (DNS rebinding needs a name); a name must be in
/// `network.allowedHosts`.
#[must_use]
pub fn plan(network: &swr_config::Network) -> ListenPlan {
    let ip = network.listen_address;
    ListenPlan {
        address: SocketAddr::new(ip, network.port),
        access: AccessPolicy {
            allowed_hosts: network.allowed_hosts.clone(),
            allow_ip_literals: !ip.is_loopback(),
            listen_ip: Some(ip).filter(|ip| !ip.is_unspecified()),
        },
    }
}

impl ListenPlan {
    /// Address and port to bind.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Whether the server listens on an address that is not a loopback address.
    #[must_use]
    pub fn remote(&self) -> bool {
        !self.address.ip().is_loopback()
    }

    /// The `Host` and `Origin` rules.
    #[must_use]
    pub fn access(&self) -> &AccessPolicy {
        &self.access
    }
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
    /// `network.allowedHosts`, and any IP literal while a non-loopback address is used. The port is not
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
    fn default_configuration_listens_on_every_interface() {
        let plan = plan(&Settings::default().network);
        assert_eq!(
            plan.address().to_string(),
            format!("0.0.0.0:{}", swr_config::DEFAULT_PORT)
        );
        assert!(plan.remote());
        assert!(plan.access().host_allowed("192.168.1.20:8790"));
    }

    #[test]
    fn the_configured_address_is_always_used() {
        for address in ["0.0.0.0", "192.168.1.20", "::", "127.0.0.1", "127.5.5.5", "::1"] {
            let configured = network(|n| n.listen_address = address.parse().unwrap());
            let plan = plan(&configured);
            assert_eq!(plan.address().ip().to_string(), address);
            assert_eq!(plan.address().port(), configured.port);
        }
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
    fn host_rule_with_names_and_a_remote_address() {
        let plan = plan(
            &network(|n| {
                n.listen_address = "192.168.1.20".parse().unwrap();
                n.allowed_hosts = vec!["receiver.lan".to_owned()];
            }),
        );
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
    fn a_loopback_listen_address_is_allowed_as_host() {
        let plan = plan(
            &network(|n| {
                n.listen_address = "127.0.0.2".parse().unwrap();
            }),
        );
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
