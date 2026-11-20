// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may reach the server: the listen decision (NET-1, NET-2) and the `Host` and `Origin`
//! checks (NET-3, NET-4) of `docs/security/network-security.md`.
//!
//! Task 116 ended the exception of ADR-016 (NET-8): a non-loopback address is used only while
//! authentication is active (an enabled administrator exists); otherwise the server listens on
//! the loopback address of the same family and starts in the `Warning` state with the reason
//! [`REMOTE_REQUIRES_AUTHENTICATION_REASON`].

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use swr_core::{StandardState, StateReason};

/// Code of the `Warning` reason when a non-loopback address was configured but authentication
/// is not active, so the server listens on loopback only.
pub const REMOTE_REQUIRES_AUTHENTICATION_REASON: &str = "network.remote_requires_authentication";

/// What the server listens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenPlan {
    address: SocketAddr,
    /// The configured address that was not used, when the server fell back to loopback.
    refused: Option<IpAddr>,
    access: AccessPolicy,
}

/// Decides the listen address and the access rules from the configuration and the
/// authentication-active predicate.
///
/// A loopback address is always used. Any other address is used only when
/// `authentication_active`; otherwise the server falls back to `127.0.0.1` (or `::1` for an IPv6
/// address) on the same port. While a non-loopback address is used, `Host` headers with an IP
/// literal are accepted (DNS rebinding needs a name); a name must be in `network.allowedHosts`.
#[must_use]
pub fn plan(network: &swr_config::Network, authentication_active: bool) -> ListenPlan {
    let configured = network.listen_address;
    let remote = !configured.is_loopback();
    let (ip, refused) = if remote && !authentication_active {
        let loopback = match configured {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        };
        (loopback, Some(configured))
    } else {
        (configured, None)
    };
    let serving_remote = remote && refused.is_none();
    ListenPlan {
        address: SocketAddr::new(ip, network.port),
        refused,
        access: AccessPolicy {
            allowed_hosts: network.allowed_hosts.clone(),
            allow_ip_literals: serving_remote,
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

    /// The configured non-loopback address that is not used because authentication is not
    /// active; `None` when the configured address is used.
    #[must_use]
    pub fn refused_address(&self) -> Option<IpAddr> {
        self.refused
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

    /// State the system starts in because of this plan: `Warning` when the configured address
    /// was replaced by loopback, `Running` otherwise.
    #[must_use]
    pub fn initial_state(&self) -> StandardState {
        if self.refused.is_some() {
            StandardState::Warning(StateReason::new(
                REMOTE_REQUIRES_AUTHENTICATION_REASON,
                "The configured listen address is not used until an administrator account exists; \
                 the server listens on the local address only.",
            ))
        } else {
            StandardState::Running
        }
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
    fn default_configuration_listens_on_loopback() {
        for active in [false, true] {
            let plan = plan(&Settings::default().network, active);
            assert_eq!(
                plan.address().to_string(),
                format!("127.0.0.1:{}", swr_config::DEFAULT_PORT)
            );
            assert!(!plan.remote());
            assert!(plan.refused_address().is_none());
            assert_eq!(plan.initial_state(), StandardState::Running);
        }
    }

    #[test]
    fn a_non_loopback_address_falls_back_to_loopback_until_authentication_is_active() {
        for (address, fallback) in [
            ("0.0.0.0", "127.0.0.1"),
            ("192.168.1.20", "127.0.0.1"),
            ("::", "::1"),
            ("fe80::1", "::1"),
        ] {
            let configured = network(|n| n.listen_address = address.parse().unwrap());
            let plan = plan(&configured, false);
            assert_eq!(plan.address().ip().to_string(), fallback, "{address}");
            assert_eq!(plan.address().port(), configured.port);
            assert_eq!(plan.refused_address(), Some(address.parse().unwrap()));
            assert!(!plan.remote());
            let state = plan.initial_state();
            assert_eq!(state.name(), "Warning");
            assert_eq!(
                state.reason().map(StateReason::code),
                Some(REMOTE_REQUIRES_AUTHENTICATION_REASON)
            );
            assert!(
                !plan.access().host_allowed("10.9.9.9"),
                "no IP literal on loopback"
            );
        }
        for address in ["127.0.0.1", "127.5.5.5", "::1"] {
            let plan = plan(
                &network(|n| n.listen_address = address.parse().unwrap()),
                false,
            );
            assert_eq!(plan.address().ip().to_string(), address);
            assert!(plan.refused_address().is_none());
        }
    }

    #[test]
    fn with_authentication_active_the_configured_address_is_used() {
        let plan = plan(
            &network(|n| n.listen_address = "0.0.0.0".parse().unwrap()),
            true,
        );
        assert_eq!(plan.address().ip().to_string(), "0.0.0.0");
        assert!(plan.remote());
        assert_eq!(plan.initial_state(), StandardState::Running);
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
            true,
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
            false,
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
