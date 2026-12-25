// SPDX-License-Identifier: GPL-3.0-or-later

//! Who may reach the server: the listen decision (NET-1, NET-2) and the `Host` and `Origin`
//! checks (NET-3, NET-4) of `docs/security/network-security.md`.
//!
//! The server listens on the configured address, which defaults to every interface
//! (`0.0.0.0`): a station runs headless on the local network. Access control does not depend on
//! the address: while no administrator exists the API is open, and the first-access flow creates
//! one (`docs/security/authentication.md`, ADR-031).
//!
//! Task 124 adds the transport: native HTTPS ([`Tls`]), the trusted reverse proxies and the
//! `Origin` scheme rule that follows from them (`docs/security/network-security.md`).

use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};

use swr_config::HttpsMode;

use crate::route::TrustedProxies;
use crate::tls::{Tls, TlsError, TlsRequest};

/// What the server listens on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListenPlan {
    address: SocketAddr,
    access: AccessPolicy,
    https: HttpsMode,
    certificate_file: String,
    private_key_file: String,
    redirect_port: Option<u16>,
    tls: Option<Tls>,
    phone_port: Option<u16>,
    phone_tls: Option<Tls>,
}

/// Decides the listen address and the access rules from the configuration.
///
/// The configured address is always used. While it is not a loopback address, `Host` headers with
/// an IP literal are accepted (DNS rebinding needs a name); a name must be in
/// `network.allowedHosts`.
///
/// With `network.https` other than `off` the plan still has to be given its certificate
/// ([`ListenPlan::prepare_tls`]); starting the server without it is an error, never a silent
/// fallback to plain HTTP.
#[must_use]
pub fn plan(network: &swr_config::Network) -> ListenPlan {
    let ip = network.listen_address;
    ListenPlan {
        address: SocketAddr::new(ip, network.port),
        access: AccessPolicy {
            allowed_hosts: network.allowed_hosts.clone(),
            allow_ip_literals: !ip.is_loopback(),
            listen_ip: Some(ip).filter(|ip| !ip.is_unspecified()),
            proxies: TrustedProxies::new(&network.trusted_proxies),
            native_tls: match network.https {
                HttpsMode::Off => None,
                // HSTS makes a browser refuse the station, with no way to click through, when the
                // certificate is replaced: only an operator's certificate carries it.
                mode => Some(NativeTls {
                    hsts: mode == HttpsMode::Files,
                }),
            },
        },
        https: network.https,
        certificate_file: network.certificate_file.clone(),
        private_key_file: network.private_key_file.clone(),
        redirect_port: (network.https != HttpsMode::Off && network.http_redirect_port != 0)
            .then_some(network.http_redirect_port),
        tls: None,
        phone_port: (network.https == HttpsMode::Off
            && !ip.is_loopback()
            && network.phone_https_port != 0
            && network.phone_https_port != network.port)
            .then_some(network.phone_https_port),
        phone_tls: None,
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

    /// Whether the server itself speaks HTTPS.
    #[must_use]
    pub fn https(&self) -> HttpsMode {
        self.https
    }

    /// The port of the plain HTTP listener that redirects to HTTPS, when there is one.
    #[must_use]
    pub fn redirect_port(&self) -> Option<u16> {
        self.redirect_port
    }

    /// Reads the operator's certificate, or loads or creates the generated one in `directory`
    /// (`<dataDir>/tls`), covering `names` (see [`crate::tls::default_names`]). Does nothing
    /// while HTTPS is off.
    pub fn prepare_tls(&mut self, directory: &Path, names: Vec<String>) -> Result<(), TlsError> {
        if self.https == HttpsMode::Off {
            return Ok(());
        }
        self.tls = Some(Tls::prepare(&TlsRequest {
            mode: self.https,
            certificate_file: self.certificate_file.clone().into(),
            private_key_file: self.private_key_file.clone().into(),
            directory: directory.to_path_buf(),
            names,
        })?);
        Ok(())
    }

    /// The port of the HTTPS address for a phone (`network.phoneHttpsPort`, ADR-047), when there is
    /// to be one: the server itself speaks plain HTTP and other computers reach it.
    #[must_use]
    pub fn phone_port(&self) -> Option<u16> {
        self.phone_port
    }

    /// Loads or creates the generated certificate of the address for a phone, the same one that
    /// `network.https` `generated` uses. Does nothing without that address. A failure leaves the
    /// station without it, and is for the caller to log: it is not a reason to stop the reception.
    pub fn prepare_phone_tls(
        &mut self,
        directory: &Path,
        names: Vec<String>,
    ) -> Result<(), TlsError> {
        if self.phone_port.is_none() {
            return Ok(());
        }
        self.phone_tls = Some(Tls::prepare(&TlsRequest {
            mode: HttpsMode::Generated,
            certificate_file: PathBuf::new(),
            private_key_file: PathBuf::new(),
            directory: directory.to_path_buf(),
            names,
        })?);
        Ok(())
    }

    /// The certificate of the address for a phone, once [`ListenPlan::prepare_phone_tls`] ran.
    #[must_use]
    pub fn phone_tls(&self) -> Option<&Tls> {
        self.phone_tls.as_ref()
    }

    /// The prepared HTTPS material, once [`ListenPlan::prepare_tls`] ran.
    #[must_use]
    pub fn tls(&self) -> Option<&Tls> {
        self.tls.as_ref()
    }
}

/// `Host` and `Origin` allow-lists, the transport and the trusted reverse proxies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessPolicy {
    allowed_hosts: Vec<String>,
    allow_ip_literals: bool,
    listen_ip: Option<IpAddr>,
    proxies: TrustedProxies,
    native_tls: Option<NativeTls>,
}

/// The server speaks HTTPS itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NativeTls {
    /// `Strict-Transport-Security` is sent.
    hsts: bool,
}

impl AccessPolicy {
    /// Rules of a loopback-only server with no extra host names.
    #[must_use]
    pub fn loopback() -> Self {
        Self {
            allowed_hosts: Vec::new(),
            allow_ip_literals: false,
            listen_ip: None,
            proxies: TrustedProxies::default(),
            native_tls: None,
        }
    }

    /// The same rules with these reverse proxies trusted (tests and tools; the plan reads them
    /// from `network.trustedProxies`).
    #[must_use]
    pub fn with_trusted_proxies(mut self, proxies: TrustedProxies) -> Self {
        self.proxies = proxies;
        self
    }

    /// The rules of the HTTPS address for a phone: the same hosts, the `https` origin, no HSTS (it
    /// would make the browser refuse the plain address of the same host) and no proxy in front.
    #[must_use]
    pub(crate) fn for_phone(&self) -> Self {
        Self {
            proxies: TrustedProxies::default(),
            native_tls: Some(NativeTls { hsts: false }),
            ..self.clone()
        }
    }

    /// The reverse proxies whose forwarding headers are honored.
    #[must_use]
    pub fn trusted_proxies(&self) -> &TrustedProxies {
        &self.proxies
    }

    /// Whether the server speaks HTTPS itself.
    #[must_use]
    pub fn native_tls(&self) -> bool {
        self.native_tls.is_some()
    }

    /// Whether a response carries `Strict-Transport-Security`. `secure` is whether the request
    /// reached the server over HTTPS: through a trusted proxy that said so, it is sent; natively,
    /// only with the operator's certificate.
    #[must_use]
    pub fn hsts(&self, secure: bool) -> bool {
        match self.native_tls {
            Some(native) => native.hsts,
            None => secure,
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

    /// Whether the value of an `Origin` header is allowed on a plain HTTP connection: `http`
    /// scheme and an allowed host, with no path.
    #[must_use]
    pub fn origin_allowed(&self, header: &str) -> bool {
        self.origin_allowed_for(header, false)
    }

    /// Whether the value of an `Origin` header is allowed on this transport: the scheme is the
    /// one the browser used (`https` when the request reached the server over HTTPS, natively or
    /// through a trusted proxy that said so; `http` otherwise), the host is an allowed one, and
    /// there is no path.
    #[must_use]
    pub fn origin_allowed_for(&self, header: &str, secure: bool) -> bool {
        let scheme = if secure { "https://" } else { "http://" };
        let Some(authority) = header.strip_prefix(scheme) else {
            return false;
        };
        authority_host(authority).is_some_and(|host| self.name_allowed(&host))
    }

    /// The authority of the `https` address that a plain HTTP request whose `Host` is `header` is
    /// redirected to, when the host is an allowed one: the host, and `port` unless it is 443.
    #[must_use]
    pub fn https_authority(&self, header: &str, port: u16) -> Option<String> {
        let host = authority_host(header).filter(|host| self.name_allowed(host))?;
        let host = if host.contains(':') {
            format!("[{host}]")
        } else {
            host
        };
        Some(if port == 443 {
            host
        } else {
            format!("{host}:{port}")
        })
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
        for address in [
            "0.0.0.0",
            "192.168.1.20",
            "::",
            "127.0.0.1",
            "127.5.5.5",
            "::1",
        ] {
            let configured = network(|n| n.listen_address = address.parse().unwrap());
            let plan = plan(&configured);
            assert_eq!(plan.address().ip().to_string(), address);
            assert_eq!(plan.address().port(), configured.port);
        }
    }

    #[test]
    fn the_address_for_a_phone_exists_only_where_it_is_needed() {
        let port = |configure: &dyn Fn(&mut swr_config::Network)| {
            plan(&network(|n| configure(n))).phone_port()
        };
        assert_eq!(port(&|_| ()), Some(8791));
        assert_eq!(port(&|n| n.phone_https_port = 0), None);
        assert_eq!(port(&|n| n.port = 8791), None);
        assert_eq!(port(&|n| n.https = HttpsMode::Generated), None);
        assert_eq!(
            port(&|n| n.listen_address = "127.0.0.1".parse().unwrap()),
            None
        );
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
        let plan = plan(&network(|n| {
            n.listen_address = "192.168.1.20".parse().unwrap();
            n.allowed_hosts = vec!["receiver.lan".to_owned()];
        }));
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
        let plan = plan(&network(|n| {
            n.listen_address = "127.0.0.2".parse().unwrap();
        }));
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
