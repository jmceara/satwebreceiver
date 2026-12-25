// SPDX-License-Identifier: GPL-3.0-or-later

//! `network` section: listening address, port, the accepted host names, HTTPS and the trusted
//! reverse proxies (`docs/security/network-security.md`).

use std::net::{IpAddr, Ipv4Addr};

use serde::{Serialize, Serializer};

/// Default listening port. 8787 was the first default; it moved because that port is commonly
/// taken by other local services. The operator changes it with `network.port`.
pub const DEFAULT_PORT: u16 = 8790;

/// Default port of the HTTPS address for a phone.
pub const DEFAULT_PHONE_HTTPS_PORT: u16 = 8791;

/// Longest certificate or key path accepted, in bytes.
pub const MAX_TLS_PATH_BYTES: usize = 4096;

/// How the server itself speaks HTTPS (`network.https`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpsMode {
    /// Plain HTTP: the default. A reverse proxy in front may terminate HTTPS.
    Off,
    /// HTTPS with the certificate and the private key the operator provides
    /// (`network.certificateFile`, `network.privateKeyFile`).
    Files,
    /// HTTPS with a local certificate authority and a server certificate the station generates
    /// and keeps in its data directory.
    Generated,
}

impl HttpsMode {
    /// Every mode.
    pub const ALL: [Self; 3] = [Self::Off, Self::Files, Self::Generated];

    /// Every canonical name.
    pub const NAMES: [&'static str; 3] = ["off", "files", "generated"];

    /// Canonical name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => Self::NAMES[0],
            Self::Files => Self::NAMES[1],
            Self::Generated => Self::NAMES[2],
        }
    }

    /// Mode with the given name (case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|mode| mode.name().eq_ignore_ascii_case(text))
    }
}

impl Serialize for HttpsMode {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

/// `network` section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    /// Listening address (an IP address, not a host name). Defaults to every interface
    /// (`0.0.0.0`), so a headless station is reachable on the local network
    /// (`docs/security/network-security.md`).
    pub listen_address: IpAddr,
    /// Listening port, 1 to 65535.
    pub port: u16,
    /// Host names, besides the loopback names, accepted in the `Host` header.
    pub allowed_hosts: Vec<String>,
    /// Whether the server itself speaks HTTPS, and with which certificate.
    pub https: HttpsMode,
    /// Certificate chain of the operator, a PEM file (`https` is `files`); empty otherwise.
    pub certificate_file: String,
    /// Private key of the operator's certificate, a PEM file (`https` is `files`); empty
    /// otherwise.
    pub private_key_file: String,
    /// Port of a plain HTTP listener that redirects to HTTPS; 0 turns it off. Needs HTTPS.
    pub http_redirect_port: u16,
    /// Port of a second address, by HTTPS with the certificate the station generates, for a phone:
    /// a browser gives its compass and its tilt only by HTTPS (ADR-047). 0 turns it off. It is opened
    /// only while `https` is `off`, the listening address is not a loopback one and the port is not
    /// `port`; it never stops the station from starting.
    pub phone_https_port: u16,
    /// Addresses or networks (CIDR) of the reverse proxies whose forwarding headers are honored.
    pub trusted_proxies: Vec<String>,
}

impl Default for Network {
    fn default() -> Self {
        Self {
            listen_address: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
            port: DEFAULT_PORT,
            allowed_hosts: Vec::new(),
            https: HttpsMode::Off,
            certificate_file: String::new(),
            private_key_file: String::new(),
            http_redirect_port: 0,
            phone_https_port: DEFAULT_PHONE_HTTPS_PORT,
            trusted_proxies: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_modes_round_trip_by_name() {
        for name in HttpsMode::NAMES {
            assert_eq!(HttpsMode::parse(name).unwrap().name(), name);
        }
        assert_eq!(HttpsMode::parse("GENERATED"), Some(HttpsMode::Generated));
        assert_eq!(HttpsMode::parse("on"), None);
    }

    #[test]
    fn the_defaults_keep_plain_http_and_trust_no_proxy() {
        let network = Network::default();
        assert_eq!(network.https, HttpsMode::Off);
        assert_eq!(network.http_redirect_port, 0);
        assert_eq!(network.phone_https_port, 8791);
        assert_eq!(network.trusted_proxies, Vec::<String>::new());
        assert_eq!(network.certificate_file, "");
    }
}
