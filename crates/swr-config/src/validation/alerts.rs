// SPDX-License-Identifier: GPL-3.0-or-later

//! Rules of `alerts.rules`, `alerts.noise` and `alerts.channels` (tasks 311 and 318, ADR-039): a rule names a known source, a
//! condition that source accepts, a threshold inside the range of the source exactly when the
//! condition has one, and a duration only when the condition can hold for a time.

use serde_json::{Map, Value};

use super::errors::{ValidationIssue, ValidationReport, code, wrong_type};
use super::remote_sources::is_host;
use super::sdr::{boolean, child, integer, object};
use crate::descriptor::FieldDescriptor;
use crate::schema::{
    ALERT_DAYS, ALERT_RULE_KEYS, AlertCondition, AlertSeverity, AlertSource,
    MAX_ALERT_ADDRESS_BYTES, MAX_ALERT_CHAT_ID_BYTES, MAX_ALERT_FOR_SECONDS,
    MAX_ALERT_GROUPING_SECONDS, MAX_ALERT_QUIET_PERIODS, MAX_ALERT_RECIPIENTS,
    MAX_ALERT_REPEAT_MINUTES, MAX_ALERT_RULES, MAX_ALERT_TOPIC_BYTES, MAX_ALERT_URL_BYTES,
    MAX_ALERT_USERNAME_BYTES, SmtpSecurity, channel_url_problem, is_chat_id, is_email_address,
    is_identifier, is_ntfy_topic, is_secret_header_name, is_time_of_day,
};

/// `alerts.rules`.
pub(crate) fn check_rules(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let Value::Object(map) = value else {
        report.push(wrong_type(field.key, "object", value));
        return;
    };
    if map.len() > MAX_ALERT_RULES {
        report.push(
            ValidationIssue::error(field.key, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_ALERT_RULES),
        );
        return;
    }
    for (id, entry) in map {
        let path = child(field.key, id);
        if !is_identifier(id) {
            report.push(
                ValidationIssue::error(path.clone(), code::INVALID_FORMAT)
                    .with("format", "identifier"),
            );
        }
        if let Some(entry) = object(&path, entry, &ALERT_RULE_KEYS, report) {
            check_rule(&path, entry, report);
        }
    }
}

fn check_rule(path: &str, entry: &Map<String, Value>, report: &mut ValidationReport) {
    let source = choice(
        &child(path, "source"),
        entry.get("source"),
        true,
        &AlertSource::ALL.map(AlertSource::name),
        report,
    )
    .and_then(AlertSource::from_name);
    // Without a known source every condition is accepted here: the source is the problem to report.
    let conditions: Vec<&str> = source.map_or_else(
        || AlertCondition::ALL.map(AlertCondition::name).to_vec(),
        |s| s.spec().conditions.iter().map(|c| c.name()).collect(),
    );
    let condition = choice(
        &child(path, "condition"),
        entry.get("condition"),
        true,
        &conditions,
        report,
    )
    .and_then(AlertCondition::from_name);
    if let (Some(source), Some(condition)) = (source, condition) {
        check_threshold(
            &child(path, "threshold"),
            entry.get("threshold"),
            source,
            condition,
            report,
        );
    }
    if let Some(value) = entry.get("forSeconds") {
        let holds = condition.is_none_or(AlertCondition::has_duration);
        let maximum = if holds { MAX_ALERT_FOR_SECONDS } else { 0 };
        integer(
            &child(path, "forSeconds"),
            value,
            0,
            u64::from(maximum),
            report,
        );
    }
    choice(
        &child(path, "severity"),
        entry.get("severity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let enabled = child(path, "enabled");
    boolean(&enabled, entry.get("enabled"), report);
    let connected = source.is_none_or(AlertSource::is_connected);
    if entry.get("enabled") == Some(&Value::Bool(true)) && !connected {
        // Nothing reads this source yet (every source is read since task 314).
        report.push(ValidationIssue::warning(enabled, code::NOT_IMPLEMENTED));
    }
}

fn check_threshold(
    path: &str,
    value: Option<&Value>,
    source: AlertSource,
    condition: AlertCondition,
    report: &mut ValidationReport,
) {
    let spec = source.spec();
    match value {
        None | Some(Value::Null) => {
            if condition.has_threshold() {
                report.push(ValidationIssue::error(path, code::REQUIRED));
            }
        }
        Some(_) if !condition.has_threshold() => report.push(
            ValidationIssue::error(path, code::NOT_ALLOWED_VALUE)
                .with("reason", "condition_without_threshold"),
        ),
        Some(value) => match value.as_f64() {
            None => report.push(wrong_type(path, "number", value)),
            Some(n) if !(spec.minimum..=spec.maximum).contains(&n) => report.push(
                ValidationIssue::error(path, code::OUT_OF_RANGE)
                    .with("minimum", spec.minimum)
                    .with("maximum", spec.maximum),
            ),
            Some(_) => {}
        },
    }
}

/// `alerts.noise`.
pub(crate) fn check_noise(field: &FieldDescriptor, value: &Value, report: &mut ValidationReport) {
    let path = field.key;
    let keys = [
        "repeatIntervalMinutes",
        "groupingSeconds",
        "quietPeriods",
        "quietMinimumSeverity",
    ];
    let Some(entry) = object(path, value, &keys, report) else {
        return;
    };
    for (key, maximum) in [
        ("repeatIntervalMinutes", MAX_ALERT_REPEAT_MINUTES),
        ("groupingSeconds", MAX_ALERT_GROUPING_SECONDS),
    ] {
        if let Some(value) = entry.get(key) {
            integer(&child(path, key), value, 0, u64::from(maximum), report);
        }
    }
    choice(
        &child(path, "quietMinimumSeverity"),
        entry.get("quietMinimumSeverity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let at = child(path, "quietPeriods");
    match entry.get("quietPeriods") {
        None => {}
        Some(Value::Array(items)) if items.len() > MAX_ALERT_QUIET_PERIODS => report.push(
            ValidationIssue::error(at, code::TOO_MANY_ITEMS)
                .with("maxItems", MAX_ALERT_QUIET_PERIODS),
        ),
        Some(Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                check_period(&format!("{at}[{index}]"), item, report);
            }
        }
        Some(other) => report.push(wrong_type(&at, "array", other)),
    }
}

/// `alerts.channels`: an address the transport can use, and one present when the channel is on.
pub(crate) fn check_channels(
    field: &FieldDescriptor,
    value: &Value,
    report: &mut ValidationReport,
) {
    let Some(entry) = object(
        field.key,
        value,
        &["webhook", "telegram", "ntfy", "email"],
        report,
    ) else {
        return;
    };
    check_telegram(entry, field.key, report);
    check_ntfy(entry, field.key, report);
    check_email(entry, field.key, report);
    let path = child(field.key, "webhook");
    let keys = [
        "enabled",
        "url",
        "allowPrivate",
        "minimumSeverity",
        "headerName",
    ];
    let Some(entry) = entry
        .get("webhook")
        .and_then(|webhook| object(&path, webhook, &keys, report))
    else {
        return;
    };
    for key in ["enabled", "allowPrivate"] {
        boolean(&child(&path, key), entry.get(key), report);
    }
    choice(
        &child(&path, "minimumSeverity"),
        entry.get("minimumSeverity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let at = child(&path, "url");
    match entry.get("url") {
        None | Some(Value::Null) => {
            if entry.get("enabled") == Some(&Value::Bool(true)) {
                report.push(ValidationIssue::error(at, code::REQUIRED));
            }
        }
        Some(Value::String(url)) => match channel_url_problem(url) {
            None => {}
            Some("too_long") => report.push(
                ValidationIssue::error(at, code::TOO_LONG).with("maxLength", MAX_ALERT_URL_BYTES),
            ),
            Some(reason) => report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT)
                    .with("format", "url")
                    .with("reason", reason),
            ),
        },
        Some(other) => report.push(wrong_type(&at, "string", other)),
    }
    let at = child(&path, "headerName");
    match entry.get("headerName") {
        None => {}
        Some(Value::String(name)) if is_secret_header_name(name) => {}
        Some(Value::String(_)) => report
            .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "header_name")),
        Some(other) => report.push(wrong_type(&at, "string", other)),
    }
}

#[allow(clippy::too_many_lines)]
fn check_email(channels: &Map<String, Value>, parent: &str, report: &mut ValidationReport) {
    let path = child(parent, "email");
    let keys = [
        "enabled",
        "host",
        "port",
        "security",
        "username",
        "from",
        "to",
        "allowPrivate",
        "minimumSeverity",
    ];
    let Some(entry) = channels
        .get("email")
        .and_then(|v| object(&path, v, &keys, report))
    else {
        return;
    };
    for key in ["enabled", "allowPrivate"] {
        boolean(&child(&path, key), entry.get(key), report);
    }
    choice(
        &child(&path, "minimumSeverity"),
        entry.get("minimumSeverity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let security = choice(
        &child(&path, "security"),
        entry.get("security"),
        false,
        &SmtpSecurity::NAMES,
        report,
    );
    if let Some(port) = entry.get("port") {
        integer(&child(&path, "port"), port, 1, u64::from(u16::MAX), report);
    }
    let enabled = entry.get("enabled") == Some(&Value::Bool(true));
    let text = |key: &str,
                required: bool,
                maximum: usize,
                valid: fn(&str) -> bool,
                format: &str,
                report: &mut ValidationReport| {
        let at = child(&path, key);
        match entry.get(key) {
            None | Some(Value::Null) => {
                if required {
                    report.push(ValidationIssue::error(at, code::REQUIRED));
                }
                false
            }
            Some(Value::String(text)) => {
                if text.len() > maximum {
                    report.push(
                        ValidationIssue::error(at, code::TOO_LONG).with("maxLength", maximum),
                    );
                } else if !valid(text) {
                    report.push(
                        ValidationIssue::error(at, code::INVALID_FORMAT).with("format", format),
                    );
                }
                true
            }
            Some(other) => {
                report.push(wrong_type(&at, "string", other));
                true
            }
        }
    };
    text("host", enabled, 253, is_host, "host", report);
    text(
        "from",
        enabled,
        MAX_ALERT_ADDRESS_BYTES,
        is_email_address,
        "email",
        report,
    );
    let signs_in = text(
        "username",
        false,
        MAX_ALERT_USERNAME_BYTES,
        |name| !name.is_empty() && !name.chars().any(char::is_control),
        "username",
        report,
    );
    // A connection without protection carries no password and stays inside.
    if security == Some("none") {
        if signs_in {
            report.push(
                ValidationIssue::error(child(&path, "username"), code::INVALID_FORMAT)
                    .with("format", "username")
                    .with("reason", "no_tls"),
            );
        }
        if entry.get("allowPrivate") != Some(&Value::Bool(true)) {
            report.push(
                ValidationIssue::error(child(&path, "security"), code::NOT_ALLOWED_VALUE)
                    .with("allowed", ["tls", "starttls"]),
            );
        }
    }
    check_recipients(&child(&path, "to"), entry.get("to"), enabled, report);
}

fn check_recipients(
    at: &str,
    value: Option<&Value>,
    required: bool,
    report: &mut ValidationReport,
) {
    let items = match value {
        None => &[][..],
        Some(Value::Array(items)) => items,
        Some(other) => return report.push(wrong_type(at, "array", other)),
    };
    if items.is_empty() && required {
        report.push(ValidationIssue::error(at, code::REQUIRED));
    }
    if items.len() > MAX_ALERT_RECIPIENTS {
        report.push(
            ValidationIssue::error(at, code::TOO_MANY_ITEMS).with("maxItems", MAX_ALERT_RECIPIENTS),
        );
        return;
    }
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}[{index}]");
        match item {
            Value::String(text) if is_email_address(text) => {}
            Value::String(_) => report
                .push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "email")),
            other => report.push(wrong_type(&at, "string", other)),
        }
    }
}

fn check_ntfy(
    channels: &serde_json::Map<String, Value>,
    parent: &str,
    report: &mut ValidationReport,
) {
    let path = child(parent, "ntfy");
    let keys = ["enabled", "url", "topic", "allowPrivate", "minimumSeverity"];
    let Some(entry) = channels
        .get("ntfy")
        .and_then(|v| object(&path, v, &keys, report))
    else {
        return;
    };
    for key in ["enabled", "allowPrivate"] {
        boolean(&child(&path, key), entry.get(key), report);
    }
    choice(
        &child(&path, "minimumSeverity"),
        entry.get("minimumSeverity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let enabled = entry.get("enabled") == Some(&Value::Bool(true));
    let at = child(&path, "url");
    match entry.get("url") {
        None | Some(Value::Null) => {
            if enabled {
                report.push(ValidationIssue::error(at, code::REQUIRED));
            }
        }
        Some(Value::String(url)) => match channel_url_problem(url) {
            None if url.contains('?') => report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT)
                    .with("format", "url")
                    .with("reason", "query"),
            ),
            None => {}
            Some("too_long") => report.push(
                ValidationIssue::error(at, code::TOO_LONG).with("maxLength", MAX_ALERT_URL_BYTES),
            ),
            Some(reason) => report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT)
                    .with("format", "url")
                    .with("reason", reason),
            ),
        },
        Some(other) => report.push(wrong_type(&at, "string", other)),
    }
    let at = child(&path, "topic");
    match entry.get("topic") {
        None | Some(Value::Null) => {
            if enabled {
                report.push(ValidationIssue::error(at, code::REQUIRED));
            }
        }
        Some(Value::String(topic)) if topic.len() > MAX_ALERT_TOPIC_BYTES => report.push(
            ValidationIssue::error(at, code::TOO_LONG).with("maxLength", MAX_ALERT_TOPIC_BYTES),
        ),
        Some(Value::String(topic)) if is_ntfy_topic(topic) => {}
        Some(Value::String(_)) => {
            report.push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "topic"));
        }
        Some(other) => report.push(wrong_type(&at, "string", other)),
    }
}

fn check_telegram(
    channels: &serde_json::Map<String, Value>,
    parent: &str,
    report: &mut ValidationReport,
) {
    let path = child(parent, "telegram");
    let Some(entry) = channels
        .get("telegram")
        .and_then(|v| object(&path, v, &["enabled", "chatId", "minimumSeverity"], report))
    else {
        return;
    };
    boolean(&child(&path, "enabled"), entry.get("enabled"), report);
    choice(
        &child(&path, "minimumSeverity"),
        entry.get("minimumSeverity"),
        false,
        &AlertSeverity::NAMES,
        report,
    );
    let at = child(&path, "chatId");
    match entry.get("chatId") {
        None | Some(Value::Null) => {
            if entry.get("enabled") == Some(&Value::Bool(true)) {
                report.push(ValidationIssue::error(at, code::REQUIRED));
            }
        }
        Some(Value::String(id)) if id.len() > MAX_ALERT_CHAT_ID_BYTES => report.push(
            ValidationIssue::error(at, code::TOO_LONG).with("maxLength", MAX_ALERT_CHAT_ID_BYTES),
        ),
        Some(Value::String(id)) if is_chat_id(id) => {}
        Some(Value::String(_)) => {
            report.push(ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "chat_id"));
        }
        Some(other) => report.push(wrong_type(&at, "string", other)),
    }
}

fn check_period(path: &str, value: &Value, report: &mut ValidationReport) {
    let Some(entry) = object(path, value, &["from", "to", "days"], report) else {
        return;
    };
    let from = time(path, entry, "from", report);
    let to = time(path, entry, "to", report);
    if from.is_some() && from == to {
        report.push(
            ValidationIssue::error(child(path, "to"), code::NOT_ALLOWED_VALUE)
                .with("reason", "same_as_from"),
        );
    }
    let at = child(path, "days");
    match entry.get("days") {
        None => {}
        Some(Value::Array(days)) if days.is_empty() => {
            report.push(ValidationIssue::error(at, code::REQUIRED));
        }
        Some(Value::Array(days)) => {
            let mut seen: Vec<&str> = Vec::new();
            for (index, day) in days.iter().enumerate() {
                let at = format!("{at}[{index}]");
                if let Some(day) = choice(&at, Some(day), true, &ALERT_DAYS, report) {
                    if seen.contains(&day) {
                        // Every repetition is an error, so the list stays bounded by the days.
                        report.push(ValidationIssue::error(at, code::DUPLICATE_ENTRY));
                    } else {
                        seen.push(day);
                    }
                }
            }
        }
        Some(other) => report.push(wrong_type(&at, "array", other)),
    }
}

fn time<'a>(
    path: &str,
    entry: &'a Map<String, Value>,
    key: &str,
    report: &mut ValidationReport,
) -> Option<&'a str> {
    let at = child(path, key);
    match entry.get(key) {
        None => report.push(ValidationIssue::error(at, code::REQUIRED)),
        Some(value) => match value.as_str() {
            Some(text) if is_time_of_day(text) => return Some(text),
            Some(_) => report.push(
                ValidationIssue::error(at, code::INVALID_FORMAT).with("format", "time_of_day"),
            ),
            None => report.push(wrong_type(&at, "string", value)),
        },
    }
    None
}

/// One of `allowed`; `None` when it is missing or refused (reported, unless it is optional).
fn choice<'a>(
    path: &str,
    value: Option<&'a Value>,
    required: bool,
    allowed: &[&str],
    report: &mut ValidationReport,
) -> Option<&'a str> {
    match value {
        None if required => report.push(ValidationIssue::error(path, code::REQUIRED)),
        None => {}
        Some(value) => match value.as_str() {
            Some(text) if allowed.contains(&text) => return Some(text),
            Some(_) => report.push(
                ValidationIssue::error(path, code::NOT_ALLOWED_VALUE).with("allowed", allowed),
            ),
            None => report.push(wrong_type(path, "string", value)),
        },
    }
    None
}
