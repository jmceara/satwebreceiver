// SPDX-License-Identifier: GPL-3.0-or-later

//! Where a request really came from, with the reverse proxy in mind (task 124,
//! `docs/security/network-security.md#reverse-proxy`).
//!
//! The server sees the address of the TCP peer. Behind a reverse proxy that address is the
//! proxy's, and the proxy tells the rest in headers: `Forwarded` (RFC 7239) or `X-Forwarded-For`,
//! `-Proto` and `-Host`. A header is worth what the sender is worth, so these are read **only**
//! when the peer is in `network.trustedProxies`; from anyone else they are ignored (and their
//! presence still stops the request from counting as "the machine itself").
//!
//! The client is the first address, reading `X-Forwarded-For` from the right, that is not a trusted
//! proxy itself: a client that writes its own `X-Forwarded-For` is read past, because the proxy
//! appended the real address after it. Scheme and host come from the **last** value of the header
//! (the one the nearest proxy wrote).

use std::net::{IpAddr, SocketAddr};

use axum::http::{HeaderMap, header::HeaderName};
use swr_core::Cidr;

use crate::access::AccessPolicy;

/// Most addresses of a forwarding chain that are read (from the right).
const MAX_CHAIN: usize = 64;
/// Longest forwarded host or scheme that is kept, in bytes.
const MAX_FORWARDED_TEXT: usize = 300;

/// Request headers a reverse proxy adds: a request that carries one did not come from the machine
/// itself, whatever its peer address.
const FORWARDING_HEADERS: [&str; 5] = [
    "forwarded",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-proto",
    "x-real-ip",
];

/// The reverse proxies whose forwarding headers are honored (`network.trustedProxies`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrustedProxies {
    networks: Vec<Cidr>,
}

impl TrustedProxies {
    /// The proxies listed in the configuration. An entry that is not a network is skipped: the
    /// validation of the configuration refused it already.
    #[must_use]
    pub fn new(entries: &[String]) -> Self {
        Self {
            networks: entries
                .iter()
                .filter_map(|entry| entry.trim().parse::<Cidr>().ok())
                .collect(),
        }
    }

    /// Whether no proxy is trusted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.networks.is_empty()
    }

    /// Whether `address` is a trusted proxy.
    #[must_use]
    pub fn contains(&self, address: IpAddr) -> bool {
        self.networks
            .iter()
            .any(|network| network.contains(address))
    }
}

/// How one request reached the server: set on every request by the outermost layer.
#[derive(Debug, Clone)]
#[allow(clippy::struct_excessive_bools)] // Independent facts about one request.
pub struct RequestRoute {
    peer: Option<IpAddr>,
    client: Option<IpAddr>,
    trusted_proxy: bool,
    forwarded_client: bool,
    forwarding_headers: bool,
    secure: bool,
    host: Option<String>,
}

impl RequestRoute {
    /// A request with no connection information (a test, or a request that did not arrive on a
    /// socket): plain HTTP, no client address.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            peer: None,
            client: None,
            trusted_proxy: false,
            forwarded_client: false,
            forwarding_headers: false,
            secure: false,
            host: None,
        }
    }

    /// Reads the connection and the headers of a request against the access policy.
    #[must_use]
    pub fn resolve(policy: &AccessPolicy, peer: Option<SocketAddr>, headers: &HeaderMap) -> Self {
        let forwarding_headers = FORWARDING_HEADERS
            .iter()
            .any(|name| headers.contains_key(*name));
        let peer = peer.map(|peer| peer.ip().to_canonical());
        let trusted_proxy = peer.is_some_and(|peer| policy.trusted_proxies().contains(peer));
        let mut route = Self {
            peer,
            client: peer,
            trusted_proxy,
            forwarded_client: false,
            forwarding_headers,
            secure: policy.native_tls(),
            host: None,
        };
        if !trusted_proxy {
            return route;
        }
        let forwarded = forwarded_elements(headers);
        let chain = chain_of(&forwarded, headers);
        if let Some(client) = client_of(&chain, policy.trusted_proxies()) {
            route.client = Some(client);
            route.forwarded_client = true;
        }
        route.secure |= scheme_of(&forwarded, headers).is_some_and(|scheme| scheme == "https");
        route.host = host_of(&forwarded, headers);
        route
    }

    /// The address to log and to throttle by: the client a trusted proxy reported, else the
    /// address of the connection.
    #[must_use]
    pub fn client(&self) -> Option<IpAddr> {
        self.client
    }

    /// The client address as text, `unknown` when there is none.
    #[must_use]
    pub fn client_text(&self) -> String {
        self.client
            .map_or_else(|| "unknown".to_owned(), |client| client.to_string())
    }

    /// Whether the request reached the server over HTTPS: natively, or through a trusted proxy
    /// that said so.
    #[must_use]
    pub fn secure(&self) -> bool {
        self.secure
    }

    /// Whether something in front of the server passed the request on: a trusted proxy, or any other
    /// that says so in a forwarding header. The other ports of the station are not at that address.
    #[must_use]
    pub fn passed_on(&self) -> bool {
        self.trusted_proxy || self.forwarding_headers
    }

    /// The host a trusted proxy forwarded (`X-Forwarded-Host`), if any.
    #[must_use]
    pub fn forwarded_host(&self) -> Option<&str> {
        self.host.as_deref()
    }

    /// Whether the request comes from the machine itself.
    ///
    /// From a client that is not a trusted proxy: the peer is loopback and no forwarding header is
    /// present (a proxy on the same host that is **not** trusted would otherwise make every client
    /// look local). From a trusted proxy: only when the proxy reported a client address and that
    /// address is loopback; a proxy that reports none makes every client unknown, so none is
    /// local. Without connection information it is not.
    #[must_use]
    pub fn is_local(&self) -> bool {
        let Some(peer) = self.peer else {
            return false;
        };
        if self.trusted_proxy {
            self.forwarded_client && self.client.is_some_and(|client| client.is_loopback())
        } else {
            peer.is_loopback() && !self.forwarding_headers
        }
    }
}

/// One element of a `Forwarded` header: its `name=value` pairs, names in lower case.
type Element = Vec<(String, String)>;

/// Every element of every `Forwarded` header, in order.
fn forwarded_elements(headers: &HeaderMap) -> Vec<Element> {
    let mut elements = Vec::new();
    for value in headers.get_all(HeaderName::from_static("forwarded")) {
        let Ok(text) = value.to_str() else { continue };
        for element in split_outside_quotes(text, ',') {
            let pairs: Element = split_outside_quotes(&element, ';')
                .into_iter()
                .filter_map(|pair| {
                    let (name, value) = pair.split_once('=')?;
                    Some((name.trim().to_ascii_lowercase(), unquote(value.trim())))
                })
                .collect();
            if !pairs.is_empty() {
                elements.push(pairs);
            }
        }
    }
    elements
}

/// Splits at `separator` where it is not inside a quoted string.
fn split_outside_quotes(text: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut escaped = false;
    for c in text.chars() {
        if escaped {
            escaped = false;
            current.push(c);
        } else if quoted && c == '\\' {
            escaped = true;
            current.push(c);
        } else if c == '"' {
            quoted = !quoted;
            current.push(c);
        } else if c == separator && !quoted {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    parts.push(current);
    parts
}

fn unquote(value: &str) -> String {
    let Some(inner) = value
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
    else {
        return value.to_owned();
    };
    let mut text = String::with_capacity(inner.len());
    let mut escaped = false;
    for c in inner.chars() {
        if !escaped && c == '\\' {
            escaped = true;
        } else {
            escaped = false;
            text.push(c);
        }
    }
    text
}

/// Every comma-separated token of every header of this name, trimmed, in order.
fn list_of(headers: &HeaderMap, name: &'static str) -> Vec<String> {
    headers
        .get_all(HeaderName::from_static(name))
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
        .collect()
}

/// The forwarding chain, oldest hop first: the `for` of the `Forwarded` elements when any has
/// one, else `X-Forwarded-For`.
fn chain_of(forwarded: &[Element], headers: &HeaderMap) -> Vec<String> {
    let from_forwarded: Vec<String> = forwarded
        .iter()
        .filter_map(|element| {
            element
                .iter()
                .find(|(name, _)| name == "for")
                .map(|(_, value)| value.clone())
        })
        .collect();
    let chain = if from_forwarded.is_empty() {
        list_of(headers, "x-forwarded-for")
    } else {
        from_forwarded
    };
    let skip = chain.len().saturating_sub(MAX_CHAIN);
    chain.into_iter().skip(skip).collect()
}

/// The client of a chain: read from the right, the first address that is not a trusted proxy. When
/// every address is one, the leftmost. `None` when the nearest hop cannot be read as an address
/// (`unknown`, an obfuscated identifier): nothing is then assumed about the client.
fn client_of(chain: &[String], proxies: &TrustedProxies) -> Option<IpAddr> {
    let mut client = None;
    for entry in chain.iter().rev() {
        let address = node_address(entry)?;
        client = Some(address);
        if !proxies.contains(address) {
            break;
        }
    }
    client
}

/// The IP address of a forwarding node: `192.0.2.1`, `192.0.2.1:4711`, `2001:db8::1`,
/// `[2001:db8::1]` or `[2001:db8::1]:4711`.
fn node_address(node: &str) -> Option<IpAddr> {
    let node = node.trim();
    if let Ok(address) = node.parse::<IpAddr>() {
        return Some(address.to_canonical());
    }
    if let Ok(socket) = node.parse::<SocketAddr>() {
        return Some(socket.ip().to_canonical());
    }
    let inner = node.strip_prefix('[')?.strip_suffix(']')?;
    inner
        .parse::<IpAddr>()
        .ok()
        .map(|address| address.to_canonical())
}

/// The scheme the nearest proxy reports, in lower case.
fn scheme_of(forwarded: &[Element], headers: &HeaderMap) -> Option<String> {
    let found = forwarded
        .iter()
        .rev()
        .find_map(|element| element.iter().find(|(name, _)| name == "proto"))
        .map(|(_, value)| value.clone())
        .or_else(|| list_of(headers, "x-forwarded-proto").pop())?;
    (found.len() <= MAX_FORWARDED_TEXT).then(|| found.to_ascii_lowercase())
}

/// The host the nearest proxy reports.
fn host_of(forwarded: &[Element], headers: &HeaderMap) -> Option<String> {
    let found = forwarded
        .iter()
        .rev()
        .find_map(|element| element.iter().find(|(name, _)| name == "host"))
        .map(|(_, value)| value.clone())
        .or_else(|| list_of(headers, "x-forwarded-host").pop())?;
    (!found.is_empty() && found.len() <= MAX_FORWARDED_TEXT).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use swr_config::Settings;

    fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.append(
                HeaderName::from_bytes(name.as_bytes()).unwrap(),
                HeaderValue::from_str(value).unwrap(),
            );
        }
        map
    }

    fn policy(proxies: &[&str]) -> AccessPolicy {
        let mut network = Settings::default().network;
        network.trusted_proxies = proxies.iter().map(|p| (*p).to_owned()).collect();
        crate::plan(&network).access().clone()
    }

    #[allow(clippy::unnecessary_wraps)] // The resolver takes an optional peer.
    fn peer(text: &str) -> Option<SocketAddr> {
        Some(format!("{text}:50000").parse().unwrap())
    }

    #[test]
    fn nothing_is_honored_from_a_peer_that_is_not_a_trusted_proxy() {
        let policy = policy(&["10.0.0.1"]);
        let forwarded = headers(&[
            ("x-forwarded-for", "203.0.113.9"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "station.example"),
        ]);
        let route = RequestRoute::resolve(&policy, peer("198.51.100.7"), &forwarded);
        assert_eq!(route.client_text(), "198.51.100.7");
        assert!(!route.secure());
        assert_eq!(route.forwarded_host(), None);
        assert!(!route.is_local());
    }

    #[test]
    fn a_trusted_proxy_reports_the_client_the_scheme_and_the_host() {
        let policy = policy(&["10.0.0.1"]);
        let forwarded = headers(&[
            ("x-forwarded-for", "203.0.113.9"),
            ("x-forwarded-proto", "https"),
            ("x-forwarded-host", "station.example"),
        ]);
        let route = RequestRoute::resolve(&policy, peer("10.0.0.1"), &forwarded);
        assert_eq!(route.client_text(), "203.0.113.9");
        assert!(route.secure());
        assert_eq!(route.forwarded_host(), Some("station.example"));
        assert!(!route.is_local());
        let plain = headers(&[("x-forwarded-proto", "http")]);
        assert!(!RequestRoute::resolve(&policy, peer("10.0.0.1"), &plain).secure());
    }

    #[test]
    fn the_client_is_read_from_the_right_so_a_forged_prefix_is_ignored() {
        let policy = policy(&["10.0.0.0/8"]);
        let forged = headers(&[("x-forwarded-for", "127.0.0.1, 203.0.113.9, 10.1.1.1")]);
        let route = RequestRoute::resolve(&policy, peer("10.0.0.2"), &forged);
        assert_eq!(route.client_text(), "203.0.113.9");
        assert!(!route.is_local());
        let all_proxies = headers(&[("x-forwarded-for", "10.2.2.2, 10.1.1.1")]);
        let route = RequestRoute::resolve(&policy, peer("10.0.0.2"), &all_proxies);
        assert_eq!(route.client_text(), "10.2.2.2");
        // Several header lines are one chain.
        let lines = headers(&[
            ("x-forwarded-for", "203.0.113.9"),
            ("x-forwarded-for", "198.51.100.1"),
        ]);
        let route = RequestRoute::resolve(&policy, peer("10.0.0.2"), &lines);
        assert_eq!(route.client_text(), "198.51.100.1");
    }

    #[test]
    fn the_forwarded_header_is_read_with_quotes_ports_and_ipv6() {
        let policy = policy(&["127.0.0.1"]);
        let value =
            r#"for="[2001:db8::17]:4711";proto=https;host="station.example:8443", for=10.9.9.9"#;
        let route = RequestRoute::resolve(
            &policy,
            peer("127.0.0.1"),
            &headers(&[("forwarded", value)]),
        );
        // The nearest hop is the last element.
        assert_eq!(route.client_text(), "10.9.9.9");
        assert!(route.secure());
        assert_eq!(route.forwarded_host(), Some("station.example:8443"));
        let value = r#"for="[2001:db8::17]:4711";proto=https"#;
        let route = RequestRoute::resolve(
            &policy,
            peer("127.0.0.1"),
            &headers(&[("forwarded", value)]),
        );
        assert_eq!(route.client_text(), "2001:db8::17");
        let value = r"for=198.51.100.4:5000";
        let route = RequestRoute::resolve(
            &policy,
            peer("127.0.0.1"),
            &headers(&[("forwarded", value)]),
        );
        assert_eq!(route.client_text(), "198.51.100.4");
    }

    #[test]
    fn an_unreadable_hop_leaves_the_client_unknown_to_the_proxy_address() {
        let policy = policy(&["127.0.0.1"]);
        for value in [
            "unknown",
            "_hidden",
            "203.0.113.9, unknown",
            "not an address",
        ] {
            let route = RequestRoute::resolve(
                &policy,
                peer("127.0.0.1"),
                &headers(&[("x-forwarded-for", value)]),
            );
            assert_eq!(route.client_text(), "127.0.0.1", "{value}");
            assert!(!route.is_local(), "{value}");
        }
    }

    #[test]
    fn the_first_access_rule_stays_correct_behind_a_proxy_on_the_same_host() {
        // No proxy trusted: any forwarding header makes the request not local, as before.
        let untrusted = policy(&[]);
        let plain = RequestRoute::resolve(&untrusted, peer("127.0.0.1"), &headers(&[]));
        assert!(plain.is_local());
        for name in FORWARDING_HEADERS {
            let route = RequestRoute::resolve(
                &untrusted,
                peer("127.0.0.1"),
                &headers(&[(name, "1.2.3.4")]),
            );
            assert!(!route.is_local(), "{name}");
        }
        // Trusted same-host proxy: local only when it reports a loopback client.
        let trusted = policy(&["127.0.0.1", "::1"]);
        let remote = headers(&[("x-forwarded-for", "203.0.113.9")]);
        assert!(!RequestRoute::resolve(&trusted, peer("127.0.0.1"), &remote).is_local());
        // A trusted proxy that reports nothing makes every client unknown, so none is local.
        assert!(!RequestRoute::resolve(&trusted, peer("127.0.0.1"), &headers(&[])).is_local());
        let local = headers(&[("x-forwarded-for", "127.0.0.1")]);
        assert!(RequestRoute::resolve(&trusted, peer("127.0.0.1"), &local).is_local());
        // A remote peer is never local.
        assert!(!RequestRoute::resolve(&untrusted, peer("192.168.1.9"), &headers(&[])).is_local());
        assert!(!RequestRoute::unknown().is_local());
    }

    #[test]
    fn mapped_ipv4_peers_match_the_trusted_networks() {
        let policy = policy(&["127.0.0.1"]);
        let mapped: SocketAddr = "[::ffff:127.0.0.1]:50000".parse().unwrap();
        let route = RequestRoute::resolve(
            &policy,
            Some(mapped),
            &headers(&[("x-forwarded-proto", "https")]),
        );
        assert!(route.secure());
    }

    #[test]
    fn long_chains_and_values_are_bounded() {
        let policy = policy(&["127.0.0.1"]);
        let chain = (0..500)
            .map(|i| format!("10.0.{}.{}", i / 250, i % 250))
            .collect::<Vec<_>>()
            .join(",");
        let route = RequestRoute::resolve(
            &policy,
            peer("127.0.0.1"),
            &headers(&[("x-forwarded-for", &chain)]),
        );
        assert_eq!(route.client_text(), "10.0.1.249");
        let host = "h".repeat(400);
        let route = RequestRoute::resolve(
            &policy,
            peer("127.0.0.1"),
            &headers(&[("x-forwarded-host", &host)]),
        );
        assert_eq!(route.forwarded_host(), None);
    }

    #[test]
    fn trusted_proxy_entries_are_networks() {
        let proxies =
            TrustedProxies::new(&["10.0.0.0/24".to_owned(), "bad".to_owned(), "::1".to_owned()]);
        assert!(proxies.contains("10.0.0.77".parse().unwrap()));
        assert!(!proxies.contains("10.0.1.1".parse().unwrap()));
        assert!(proxies.contains("::1".parse().unwrap()));
        assert!(TrustedProxies::default().is_empty());
        assert!(!proxies.is_empty());
    }
}
