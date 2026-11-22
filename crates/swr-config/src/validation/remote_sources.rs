// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `sdr.remoteSources` (task 280, ADR-034 decision 1): at most 16 entries, each with a
//! unique slug, a name, a known protocol, a host that is a DNS name or an IP literal and nothing
//! else, a port, the timeouts and the reconnection policy inside their limits, and only the
//! options its protocol declares (`docs/operations/configuration.md#remote-sdr-sources`).

use std::net::{Ipv4Addr, Ipv6Addr};

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::sdr::{boolean, child, integer, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    MAX_REMOTE_CONNECT_TIMEOUT_MS, MAX_REMOTE_HOST_BYTES, MAX_REMOTE_INACTIVITY_TIMEOUT_MS,
    MAX_REMOTE_RECONNECT_INTERVAL_MS, MAX_REMOTE_SOURCE_ID_BYTES, MAX_REMOTE_SOURCE_NAME_CHARS,
    MAX_REMOTE_SOURCES, MIN_REMOTE_CONNECT_TIMEOUT_MS, MIN_REMOTE_INACTIVITY_TIMEOUT_MS,
    MIN_REMOTE_RECONNECT_INTERVAL_MS, REMOTE_PROTOCOLS, RemoteOptionKind, default_remote_reconnect,
    is_remote_source_id, remote_option,
};

const KEYS: [&str; 9] = [
    "id",
    "name",
    "protocol",
    "host",
    "port",
    "connectTimeoutMs",
    "inactivityTimeoutMs",
    "reconnect",
    "options",
];

/// `sdr.remoteSources`.
pub(crate) fn check(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let at = field.key;
    let Value::Array(items) = value else {
        report.push(wrong_type(at, "array", value));
        return;
    };
    if items.len() > MAX_REMOTE_SOURCES {
        report.push(
            ValidationIssue::error(at, code::TOO_MANY_ITEMS).with("maxItems", MAX_REMOTE_SOURCES),
        );
        return;
    }
    let mut seen: Vec<&str> = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}.{index}");
        let Some(entry) = object(&at, item, &KEYS, report) else {
            continue;
        };
        if let Some(id) = check_id(&at, entry, report) {
            if seen.contains(&id) {
                report.push(ValidationIssue::error(
                    child(&at, "id"),
                    code::DUPLICATE_ENTRY,
                ));
            }
            seen.push(id);
        }
        check_name(&at, entry, report);
        let protocol = check_protocol(&at, entry, report);
        check_host(&at, entry, report);
        match entry.get("port") {
            None => report.push(ValidationIssue::error(child(&at, "port"), code::REQUIRED)),
            Some(v) => {
                integer(&child(&at, "port"), v, 1, u64::from(u16::MAX), report);
            }
        }
        if let Some(v) = entry.get("connectTimeoutMs") {
            integer(
                &child(&at, "connectTimeoutMs"),
                v,
                MIN_REMOTE_CONNECT_TIMEOUT_MS,
                MAX_REMOTE_CONNECT_TIMEOUT_MS,
                report,
            );
        }
        if let Some(v) = entry.get("inactivityTimeoutMs") {
            integer(
                &child(&at, "inactivityTimeoutMs"),
                v,
                MIN_REMOTE_INACTIVITY_TIMEOUT_MS,
                MAX_REMOTE_INACTIVITY_TIMEOUT_MS,
                report,
            );
        }
        if let Some(v) = entry.get("reconnect") {
            check_reconnect(&child(&at, "reconnect"), v, report);
        }
        if let Some(v) = entry.get("options") {
            check_options(&child(&at, "options"), v, protocol, report);
        }
    }
}

fn check_id<'a>(
    at: &str,
    entry: &'a Map<String, Value>,
    report: &mut ValidationReport,
) -> Option<&'a str> {
    let path = child(at, "id");
    match entry.get("id") {
        None => {
            report.push(ValidationIssue::error(path, code::REQUIRED));
            None
        }
        Some(v) => match v.as_str() {
            Some(id) if is_remote_source_id(id) => Some(id),
            Some(_) => {
                report.push(
                    ValidationIssue::error(path, code::INVALID_FORMAT)
                        .with("format", "remote_source_identifier")
                        .with("maxLength", MAX_REMOTE_SOURCE_ID_BYTES),
                );
                None
            }
            None => {
                report.push(wrong_type(&path, "string", v));
                None
            }
        },
    }
}

fn check_name(at: &str, entry: &Map<String, Value>, report: &mut ValidationReport) {
    let path = child(at, "name");
    match entry.get("name") {
        None => report.push(ValidationIssue::error(path, code::REQUIRED)),
        Some(v) => match v.as_str() {
            Some(name) if name.chars().count() > MAX_REMOTE_SOURCE_NAME_CHARS => report.push(
                ValidationIssue::error(path, code::TOO_LONG)
                    .with("maxLength", MAX_REMOTE_SOURCE_NAME_CHARS),
            ),
            Some(name) if name.trim().is_empty() || name.chars().any(char::is_control) => {
                report.push(
                    ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "name"),
                );
            }
            Some(_) => {}
            None => report.push(wrong_type(&path, "string", v)),
        },
    }
}

fn check_protocol<'a>(
    at: &str,
    entry: &'a Map<String, Value>,
    report: &mut ValidationReport,
) -> Option<&'a str> {
    let path = child(at, "protocol");
    match entry.get("protocol") {
        None => {
            report.push(ValidationIssue::error(path, code::REQUIRED));
            None
        }
        Some(v) => match v.as_str() {
            Some(p) if REMOTE_PROTOCOLS.contains(&p) => Some(p),
            Some(_) => {
                report.push(
                    ValidationIssue::error(path, code::NOT_ALLOWED_VALUE)
                        .with("allowed", REMOTE_PROTOCOLS),
                );
                None
            }
            None => {
                report.push(wrong_type(&path, "string", v));
                None
            }
        },
    }
}

fn check_host(at: &str, entry: &Map<String, Value>, report: &mut ValidationReport) {
    let path = child(at, "host");
    match entry.get("host") {
        None => report.push(ValidationIssue::error(path, code::REQUIRED)),
        Some(v) => match v.as_str() {
            Some(host) if host.len() > MAX_REMOTE_HOST_BYTES => report.push(
                ValidationIssue::error(path, code::TOO_LONG)
                    .with("maxLength", MAX_REMOTE_HOST_BYTES),
            ),
            Some(host) if !is_host(host) => report
                .push(ValidationIssue::error(path, code::INVALID_FORMAT).with("format", "host")),
            Some(_) => {}
            None => report.push(wrong_type(&path, "string", v)),
        },
    }
}

/// Whether `host` is a DNS name (RFC 1123 labels, at most 253 bytes), an IPv4 literal or an IPv6
/// literal with or without brackets: no scheme, path, user, port or anything else.
pub(crate) fn is_host(host: &str) -> bool {
    if let Some(inner) = host.strip_prefix('[') {
        return inner
            .strip_suffix(']')
            .is_some_and(|ip| ip.parse::<Ipv6Addr>().is_ok());
    }
    if host.parse::<Ipv6Addr>().is_ok() || host.parse::<Ipv4Addr>().is_ok() {
        return true;
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    if name.is_empty() || name.len() > MAX_REMOTE_HOST_BYTES {
        return false;
    }
    let labels: Vec<&str> = name.split('.').collect();
    // A name of digits and dots only is a malformed IPv4 literal, not a name.
    if labels.iter().all(|l| l.bytes().all(|b| b.is_ascii_digit())) {
        return false;
    }
    labels.iter().all(|label| {
        !label.is_empty()
            && label.len() <= 63
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

fn check_reconnect(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(map) = object(
        path,
        value,
        &["enabled", "initialIntervalMs", "maxIntervalMs"],
        report,
    ) else {
        return;
    };
    boolean(&child(path, "enabled"), map.get("enabled"), report);
    let bound = |key: &str, report: &mut ValidationReport| {
        map.get(key).and_then(|v| {
            integer(
                &child(path, key),
                v,
                MIN_REMOTE_RECONNECT_INTERVAL_MS,
                MAX_REMOTE_RECONNECT_INTERVAL_MS,
                report,
            )
        })
    };
    let defaults = default_remote_reconnect();
    let initial = bound("initialIntervalMs", report).unwrap_or(defaults.initial_interval_ms);
    let max = bound("maxIntervalMs", report);
    if max.unwrap_or(defaults.max_interval_ms) < initial {
        report.push(
            ValidationIssue::error(child(path, "maxIntervalMs"), code::OUT_OF_RANGE)
                .with("minimum", initial)
                .with("maximum", MAX_REMOTE_RECONNECT_INTERVAL_MS),
        );
    }
}

fn check_options(path: &str, value: &Value, protocol: Option<&str>, report: &mut ValidationReport) {
    let Value::Object(map) = value else {
        report.push(wrong_type(path, "object", value));
        return;
    };
    for (key, value) in map {
        let at = child(path, key);
        let Some(option) = protocol.and_then(|p| remote_option(p, key)) else {
            report.push(ValidationIssue::error(at, code::UNKNOWN_KEY));
            continue;
        };
        match option.kind {
            RemoteOptionKind::Bool => boolean(&at, Some(value), report),
            RemoteOptionKind::Choice(choices) => match value.as_str() {
                Some(text) if choices.contains(&text) => {}
                Some(_) => report.push(
                    ValidationIssue::error(at, code::NOT_ALLOWED_VALUE).with("allowed", choices),
                ),
                None => report.push(wrong_type(&at, "string", value)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::is_host;

    #[test]
    fn hosts_are_names_or_ip_literals_and_nothing_else() {
        for good in [
            "pi.lan",
            "pi-station",
            "a.b.c.example.org",
            "example.org.",
            "192.168.1.20",
            "127.0.0.1",
            "::1",
            "[::1]",
            "fe80::1",
            "[2001:db8::7]",
            "0pi",
        ] {
            assert!(is_host(good), "{good}");
        }
        for bad in [
            "",
            "http://pi.lan",
            "pi.lan:1234",
            "user@pi.lan",
            "pi.lan/path",
            "-pi.lan",
            "pi-.lan",
            "pi..lan",
            "999.1.1.1",
            "1.2.3",
            "[pi.lan]",
            "[::1",
            "pi lan",
            "pi_lan",
            &format!("{}.lan", "a".repeat(64)),
            &"a.".repeat(128),
        ] {
            assert!(!is_host(bad), "{bad}");
        }
    }
}
