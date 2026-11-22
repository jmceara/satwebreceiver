// SPDX-License-Identifier: GPL-3.0-or-later

//! `sdr.remoteSources`: receivers served over the network (`rtl_tcp`, `SpyServer`) that the device
//! manager lists as devices (task 280, ADR-034 decision 1), and the server identity stored in
//! `sdr.devices.<id>.remoteIdentity` (decision 3).

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use super::sdr::{SdrReconnect, SdrSettingValue};

/// Most entries of `sdr.remoteSources`.
pub const MAX_REMOTE_SOURCES: usize = 16;
/// Longest identifier of a remote source, in bytes (`[a-z0-9][a-z0-9-]{0,31}`).
pub const MAX_REMOTE_SOURCE_ID_BYTES: usize = 32;
/// Longest name of a remote source, in characters.
pub const MAX_REMOTE_SOURCE_NAME_CHARS: usize = 64;
/// Longest host of a remote source, in bytes (a DNS name; an IP literal is shorter).
pub const MAX_REMOTE_HOST_BYTES: usize = 253;
/// Protocols of a remote source; each is the identifier of the driver that speaks it.
pub const REMOTE_PROTOCOLS: &[&str] = &["rtltcp", "spyserver"];
/// Shortest connect timeout of a remote source, in milliseconds.
pub const MIN_REMOTE_CONNECT_TIMEOUT_MS: u64 = 1_000;
/// Longest connect timeout of a remote source, in milliseconds.
pub const MAX_REMOTE_CONNECT_TIMEOUT_MS: u64 = 30_000;
/// Default connect timeout of a remote source, in milliseconds.
pub const DEFAULT_REMOTE_CONNECT_TIMEOUT_MS: u64 = 5_000;
/// Shortest inactivity timeout of a remote source, in milliseconds.
pub const MIN_REMOTE_INACTIVITY_TIMEOUT_MS: u64 = 1_000;
/// Longest inactivity timeout of a remote source, in milliseconds.
pub const MAX_REMOTE_INACTIVITY_TIMEOUT_MS: u64 = 60_000;
/// Default inactivity timeout of a remote source, in milliseconds.
pub const DEFAULT_REMOTE_INACTIVITY_TIMEOUT_MS: u64 = 5_000;
/// Shortest reconnection interval of a remote source, in milliseconds.
pub const MIN_REMOTE_RECONNECT_INTERVAL_MS: u64 = 500;
/// Longest reconnection interval of a remote source, in milliseconds (one hour; the devices
/// on USB keep [`super::MAX_RECONNECT_INTERVAL_MS`]).
pub const MAX_REMOTE_RECONNECT_INTERVAL_MS: u64 = 3_600_000;
/// Default first reconnection interval of a remote source, in milliseconds.
pub const DEFAULT_REMOTE_RECONNECT_INITIAL_MS: u64 = 2_000;
/// Default longest reconnection interval of a remote source, in milliseconds.
pub const DEFAULT_REMOTE_RECONNECT_MAX_MS: u64 = 60_000;
/// Longest manufacturer, model or serial of a stored server identity, in bytes.
pub const MAX_REMOTE_IDENTITY_BYTES: usize = 128;
/// The kind of the device identifier of a remote source: `<protocol>:net:<source id>`.
pub const REMOTE_ID_KIND: &str = "net";

/// The value an option of a protocol takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteOptionKind {
    /// `true` or `false`.
    Bool,
    /// One of these texts.
    Choice(&'static [&'static str]),
}

/// An option a protocol declares for its sources (`options` of an entry).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteOption {
    /// The protocol that declares it.
    pub protocol: &'static str,
    /// The key, prefixed by the protocol.
    pub key: &'static str,
    /// Its value.
    pub kind: RemoteOptionKind,
}

/// The options the protocols declare (ADR-034 decision 1): `rtltcp.biasTeeFork`, the server is the
/// RTL-SDR Blog fork that powers the Bias-T (task 281); `spyserver.format`, the sample format
/// requested from a `SpyServer` (task 282).
pub const REMOTE_OPTIONS: &[RemoteOption] = &[
    RemoteOption {
        protocol: "rtltcp",
        key: "rtltcp.biasTeeFork",
        kind: RemoteOptionKind::Bool,
    },
    RemoteOption {
        protocol: "spyserver",
        key: "spyserver.format",
        kind: RemoteOptionKind::Choice(&["cu8", "cs16"]),
    },
];

/// The option `key` of `protocol`, when the protocol declares it.
#[must_use]
pub fn remote_option(protocol: &str, key: &str) -> Option<&'static RemoteOption> {
    REMOTE_OPTIONS
        .iter()
        .find(|option| option.protocol == protocol && option.key == key)
}

/// One entry of `sdr.remoteSources`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrRemoteSource {
    /// Identifier, a slug unique in the list; the device is `<protocol>:net:<id>`.
    pub id: String,
    /// Name shown to the operator, 1 to 64 characters.
    pub name: String,
    /// Protocol, one of [`REMOTE_PROTOCOLS`].
    pub protocol: String,
    /// DNS name, IPv4 literal or IPv6 literal (with or without brackets).
    pub host: String,
    /// TCP port of the server.
    pub port: u16,
    /// Limit of name resolution and connection together, in milliseconds.
    pub connect_timeout_ms: u64,
    /// Silence after which a connected source is lost, in milliseconds.
    pub inactivity_timeout_ms: u64,
    /// Reconnection policy of the source (the only one: `sdr.devices.<id>` has none).
    pub reconnect: SdrReconnect,
    /// Protocol options by key, only those the protocol declares.
    pub options: BTreeMap<String, SdrSettingValue>,
}

impl SdrRemoteSource {
    /// A source with the default timeouts, reconnection policy and no option.
    #[must_use]
    pub fn new(id: &str, name: &str, protocol: &str, host: &str, port: u16) -> Self {
        Self {
            id: id.to_owned(),
            name: name.to_owned(),
            protocol: protocol.to_owned(),
            host: host.to_owned(),
            port,
            connect_timeout_ms: DEFAULT_REMOTE_CONNECT_TIMEOUT_MS,
            inactivity_timeout_ms: DEFAULT_REMOTE_INACTIVITY_TIMEOUT_MS,
            reconnect: default_remote_reconnect(),
            options: BTreeMap::new(),
        }
    }

    /// The device identifier of the source: `<protocol>:net:<id>`.
    #[must_use]
    pub fn device_id(&self) -> String {
        format!("{}:{REMOTE_ID_KIND}:{}", self.protocol, self.id)
    }
}

/// The reconnection policy of a remote source without one: on, 2 s, at most 60 s.
#[must_use]
pub fn default_remote_reconnect() -> SdrReconnect {
    SdrReconnect {
        enabled: true,
        initial_interval_ms: DEFAULT_REMOTE_RECONNECT_INITIAL_MS,
        max_interval_ms: DEFAULT_REMOTE_RECONNECT_MAX_MS,
    }
}

/// Whether a device identifier names a remote source (`<driver>:net:<source id>`).
#[must_use]
pub fn is_remote_device_id(id: &str) -> bool {
    id.split(':').nth(1) == Some(REMOTE_ID_KIND)
}

/// Whether `text` is a source identifier: `[a-z0-9][a-z0-9-]{0,31}`.
#[must_use]
pub fn is_remote_source_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_REMOTE_SOURCE_ID_BYTES
        && !text.starts_with('-')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The last server identity seen on a remote source (ADR-034 decision 3): the manufacturer, model
/// and serial its driver reports once connected. Written only when it changes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdrRemoteIdentity {
    /// Manufacturer reported by the server (may be empty).
    pub manufacturer: String,
    /// Model reported by the server (may be empty).
    pub model: String,
    /// Serial reported by the server, when it has one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub serial: Option<String>,
}

/// The entries of `sdr.remoteSources` from a value that passed validation; `None` when it does not
/// have the expected shape.
pub(crate) fn remote_sources_from_value(value: &Value) -> Option<Vec<SdrRemoteSource>> {
    value
        .as_array()?
        .iter()
        .map(|entry| source_from_value(entry.as_object()?))
        .collect()
}

fn source_from_value(entry: &Map<String, Value>) -> Option<SdrRemoteSource> {
    let text = |key: &str| Some(entry.get(key)?.as_str()?.to_owned());
    let number = |key: &str, default: u64| match entry.get(key) {
        None => Some(default),
        Some(v) => v.as_u64(),
    };
    let defaults = default_remote_reconnect();
    let reconnect = match entry.get("reconnect") {
        None => defaults,
        Some(value) => {
            let object = value.as_object()?;
            let number = |key: &str, default: u64| match object.get(key) {
                None => Some(default),
                Some(v) => v.as_u64(),
            };
            SdrReconnect {
                enabled: match object.get("enabled") {
                    None => defaults.enabled,
                    Some(v) => v.as_bool()?,
                },
                initial_interval_ms: number("initialIntervalMs", defaults.initial_interval_ms)?,
                max_interval_ms: number("maxIntervalMs", defaults.max_interval_ms)?,
            }
        }
    };
    let options = match entry.get("options") {
        None => BTreeMap::new(),
        Some(value) => value
            .as_object()?
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    Value::Bool(b) => SdrSettingValue::Bool(*b),
                    Value::String(s) => SdrSettingValue::Choice(s.clone()),
                    _ => return None,
                };
                Some((key.clone(), value))
            })
            .collect::<Option<_>>()?,
    };
    Some(SdrRemoteSource {
        id: text("id")?,
        name: text("name")?,
        protocol: text("protocol")?,
        host: text("host")?,
        port: u16::try_from(entry.get("port")?.as_u64()?).ok()?,
        connect_timeout_ms: number("connectTimeoutMs", DEFAULT_REMOTE_CONNECT_TIMEOUT_MS)?,
        inactivity_timeout_ms: number("inactivityTimeoutMs", DEFAULT_REMOTE_INACTIVITY_TIMEOUT_MS)?,
        reconnect,
        options,
    })
}

/// The stored identity of a remote source from a value that passed validation.
pub(crate) fn remote_identity_from_value(value: &Value) -> Option<SdrRemoteIdentity> {
    let object = value.as_object()?;
    Some(SdrRemoteIdentity {
        manufacturer: object.get("manufacturer")?.as_str()?.to_owned(),
        model: object.get("model")?.as_str()?.to_owned(),
        serial: match object.get("serial") {
            None | Some(Value::Null) => None,
            Some(v) => Some(v.as_str()?.to_owned()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_round_trips_and_names_its_device() {
        let mut source = SdrRemoteSource::new("roof", "Roof dish", "rtltcp", "pi.lan", 1234);
        source
            .options
            .insert("rtltcp.biasTeeFork".to_owned(), SdrSettingValue::Bool(true));
        let value = serde_json::to_value(vec![source.clone()]).unwrap();
        assert_eq!(value[0]["connectTimeoutMs"], 5_000);
        assert_eq!(value[0]["reconnect"]["initialIntervalMs"], 2_000);
        assert_eq!(
            remote_sources_from_value(&value),
            Some(vec![source.clone()])
        );
        assert_eq!(source.device_id(), "rtltcp:net:roof");
        assert!(is_remote_device_id("rtltcp:net:roof"));
        assert!(!is_remote_device_id("rtlsdr:sn:00000001"));
    }

    #[test]
    fn missing_options_take_the_remote_defaults() {
        let value = serde_json::json!([
            { "id": "a", "name": "A", "protocol": "spyserver", "host": "::1", "port": 5555 }
        ]);
        let sources = remote_sources_from_value(&value).unwrap();
        assert_eq!(
            sources[0],
            SdrRemoteSource::new("a", "A", "spyserver", "::1", 5555)
        );
        assert_eq!(sources[0].reconnect.max_interval_ms, 60_000);
    }

    #[test]
    fn identifiers_are_slugs() {
        for good in ["a", "roof-2", "0", &"a".repeat(32)] {
            assert!(is_remote_source_id(good), "{good}");
        }
        for bad in ["", "-a", "A", "a_b", "a.b", &"a".repeat(33)] {
            assert!(!is_remote_source_id(bad), "{bad}");
        }
    }
}
