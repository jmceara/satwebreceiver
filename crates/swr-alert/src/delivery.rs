// SPDX-License-Identifier: GPL-3.0-or-later

//! The delivery of alerts outside the station (task 318, ADR-039 decisions 5 to 7), without the
//! network: which records a channel gets, what the message says, where a connection may go, what a
//! failure is and how often it is tried again. The transports and queues belong to the application.

use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use swr_config::{AlertSeverity, AlertSource, InterfaceLanguage};

use crate::{AlertEvent, AlertRecord};

/// Version of the body of the webhook. A key may be added without a new version.
pub const WEBHOOK_VERSION: u32 = 1;

/// A way out of the station for the alerts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Channel {
    /// A JSON `POST` to one address.
    Webhook,
    /// A message of a Telegram bot to one chat.
    Telegram,
    /// A push notification to one topic of an ntfy server.
    Ntfy,
    /// An e-mail through an SMTP server.
    Email,
}

impl Channel {
    /// Every channel.
    pub const ALL: [Self; 4] = [Self::Webhook, Self::Telegram, Self::Ntfy, Self::Email];

    /// The stable name: the key in the configuration, the API and the subject of a failed delivery.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Webhook => "webhook",
            Self::Telegram => "telegram",
            Self::Ntfy => "ntfy",
            Self::Email => "email",
        }
    }

    /// The channel with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == name)
    }

    /// Name of its secret in the credential store.
    #[must_use]
    pub const fn secret_name(self) -> &'static str {
        match self {
            Self::Webhook => "alerts.webhook",
            Self::Telegram => "alerts.telegram",
            Self::Ntfy => "alerts.ntfy",
            Self::Email => "alerts.email",
        }
    }

    /// Whether the channel gets `record`: at or over its least severity, and never the alert about
    /// its own failure.
    #[must_use]
    pub fn takes(self, minimum: AlertSeverity, record: &AlertRecord) -> bool {
        record.severity >= minimum
            && !(record.source == AlertSource::AlertDeliveryFailed
                && record.subjects.iter().any(|s| &**s == self.name()))
    }
}

/// Why a message was not delivered. It never says the address or what the server answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryError {
    /// The channel has no address.
    NotConfigured,
    /// The host is only at addresses the channel may not reach.
    DestinationRefused,
    /// The host name was not found.
    HostNotFound,
    /// The connection could not be made, or was lost.
    ConnectionFailed,
    /// The certificate or the TLS exchange was refused.
    TlsFailed,
    /// No answer within the deadline.
    Timeout,
    /// The server answered with a redirect, which is not followed.
    Redirected(u16),
    /// The server refused the message.
    Rejected(u16),
    /// The server failed, or asked to wait.
    ServerFailed(u16),
    /// The SMTP server refused the user name and password, with its reply code; without one, it
    /// offers no sign-in this station knows.
    AuthenticationFailed(Option<u16>),
    /// The secret of the channel cannot be read.
    SecretUnavailable,
    /// Anything else.
    Failed,
}

impl DeliveryError {
    /// The error of an HTTP status that is not a success.
    #[must_use]
    pub const fn of_status(status: u16) -> Self {
        match status {
            300..=399 => Self::Redirected(status),
            408 | 425 | 429 | 500..=599 => Self::ServerFailed(status),
            _ => Self::Rejected(status),
        }
    }

    /// The error of an SMTP reply that is not the expected one: 4xx may pass later, 5xx will not
    /// (RFC 5321, 4.2.1), and anything else is not an SMTP server.
    #[must_use]
    pub const fn of_smtp(reply: u16) -> Self {
        match reply {
            400..=499 => Self::ServerFailed(reply),
            500..=599 => Self::Rejected(reply),
            _ => Self::Failed,
        }
    }

    /// The stable code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotConfigured => "not_configured",
            Self::DestinationRefused => "destination_refused",
            Self::HostNotFound => "host_not_found",
            Self::ConnectionFailed => "connection_failed",
            Self::TlsFailed => "tls_failed",
            Self::Timeout => "timeout",
            Self::Redirected(_) => "redirected",
            Self::Rejected(_) => "rejected",
            Self::ServerFailed(_) => "server_failed",
            Self::AuthenticationFailed(_) => "authentication_failed",
            Self::SecretUnavailable => "secret_unavailable",
            Self::Failed => "failed",
        }
    }

    /// The HTTP status (for the e-mail, the SMTP reply code), when the server answered.
    #[must_use]
    pub const fn status(self) -> Option<u16> {
        match self {
            Self::Redirected(status) | Self::Rejected(status) | Self::ServerFailed(status) => {
                Some(status)
            }
            Self::AuthenticationFailed(status) => status,
            _ => None,
        }
    }

    /// Whether the same message may pass later; the others end the delivery at once.
    #[must_use]
    pub const fn is_temporary(self) -> bool {
        matches!(
            self,
            Self::HostNotFound
                | Self::ConnectionFailed
                | Self::Timeout
                | Self::ServerFailed(_)
                | Self::SecretUnavailable
        )
    }
}

/// How often a delivery is tried again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Retry {
    /// The wait after each failed attempt; after the last one the failure is final.
    pub waits: Vec<Duration>,
}

impl Default for Retry {
    /// Four attempts in about six minutes.
    fn default() -> Self {
        Self {
            waits: [15, 60, 300].map(Duration::from_secs).to_vec(),
        }
    }
}

impl Retry {
    /// The wait before the next attempt, after `attempts` were made and the last one ended in
    /// `error`; `None` when the failure is final.
    #[must_use]
    pub fn wait(&self, attempts: u32, error: DeliveryError) -> Option<Duration> {
        if !error.is_temporary() {
            return None;
        }
        let index = usize::try_from(attempts.checked_sub(1)?).ok()?;
        self.waits.get(index).copied()
    }
}

/// The end of a delivery, for the status of the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// When it ended.
    pub at: SystemTime,
    /// How many times the message was sent.
    pub attempts: u32,
    /// Whether it was a test.
    pub test: bool,
    /// Why it failed; `None` when it was delivered.
    pub error: Option<DeliveryError>,
}

/// What a channel did since the start of the application.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ChannelStatus {
    /// Whether the alerts are sent through it.
    pub enabled: bool,
    /// Whether it has what it needs to send.
    pub configured: bool,
    /// Whether it has a secret; `None` when the credential store cannot be read.
    pub secret_set: Option<bool>,
    /// Records waiting in its queue.
    pub queued: u64,
    /// Alerts delivered.
    pub delivered: u64,
    /// Alerts given up after the last attempt.
    pub failed: u64,
    /// Records lost to a full queue.
    pub dropped: u64,
    /// The last delivery that ended, tests included.
    pub last: Option<Outcome>,
}

/// Where an address is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    /// On the public network.
    Public,
    /// On this computer or in a private network: only for a channel that allows it.
    Private,
    /// Never a destination: link-local (with the metadata services of the clouds), unspecified,
    /// multicast, broadcast and reserved addresses.
    Refused,
}

impl Place {
    /// Whether a channel may connect there.
    #[must_use]
    pub const fn is_allowed(self, allow_private: bool) -> bool {
        match self {
            Self::Public => true,
            Self::Private => allow_private,
            Self::Refused => false,
        }
    }
}

/// Where `address` is. An IPv6 address that carries an IPv4 one is where that one is.
#[must_use]
pub fn place_of(address: IpAddr) -> Place {
    match address {
        IpAddr::V4(v4) => place_of_v4(v4),
        IpAddr::V6(v6) => place_of_v6(v6),
    }
}

fn place_of_v4(address: Ipv4Addr) -> Place {
    match address.octets() {
        [0 | 224..=255, ..] | [169, 254, ..] => Place::Refused,
        [10 | 127, ..]
        | [100, 64..=127, ..]
        | [172, 16..=31, ..]
        | [192, 168, ..]
        | [192, 0, 0, _]
        | [198, 18 | 19, ..] => Place::Private,
        _ => Place::Public,
    }
}

/// The metadata service of a cloud inside the private range.
const METADATA_V6: Ipv6Addr = Ipv6Addr::new(0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254);

fn place_of_v6(address: Ipv6Addr) -> Place {
    if address == Ipv6Addr::LOCALHOST {
        return Place::Private;
    }
    if address.is_unspecified() || address == METADATA_V6 {
        return Place::Refused;
    }
    let carried =
        |high: u16, low: u16| place_of_v4(Ipv4Addr::from(u32::from(high) << 16 | u32::from(low)));
    match address.segments() {
        // IPv4-mapped, IPv4-compatible, IPv4-translated and NAT64.
        [0, 0, 0, 0, 0, 0xffff | 0, high, low]
        | [0, 0, 0, 0, 0xffff, 0, high, low]
        | [0x0064, 0xff9b, 0, 0, 0, 0, high, low]
        // 6to4.
        | [0x2002, high, low, ..] => carried(high, low),
        // Local-use NAT64: the network of the station.
        [0x0064, 0xff9b, 1, ..] => Place::Private,
        [first, ..] => match first {
            0xfe80..=0xfebf | 0xff00..=0xffff => Place::Refused,
            0xfc00..=0xfdff | 0xfec0..=0xfeff => Place::Private,
            _ => Place::Public,
        },
    }
}

/// RFC 3339 in UTC, to the second.
fn time_text(time: SystemTime) -> String {
    let t = time::OffsetDateTime::from(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        t.year(),
        u8::from(t.month()),
        t.day(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

fn webhook_envelope(event: &str, test: bool, time: SystemTime, alert: Value) -> String {
    let mut body = json!({
        "version": WEBHOOK_VERSION,
        "application": "SatWebReceiver",
        "event": event,
        "test": test,
        "time": time_text(time),
    });
    body["alert"] = alert;
    body.to_string()
}

/// The body the webhook sends for a record: codes and values, documented in
/// `docs/modules/swr-alert.md`.
#[must_use]
pub fn webhook_body(event: &AlertEvent) -> String {
    let AlertEvent { id, record } = event;
    let subjects: Vec<&str> = record.subjects.iter().map(|s| &**s).collect();
    let alert = json!({
        "id": &**id,
        "rule": &*record.rule,
        "source": record.source.name(),
        "condition": record.trigger.condition().name(),
        "threshold": record.trigger.threshold(),
        "unit": record.source.spec().unit,
        "severity": record.severity.name(),
        "subjects": subjects,
        "subjectCount": record.subject_count,
        "value": record.value,
        "occurrences": record.occurrences,
        "since": time_text(record.since),
        "raised": time_text(record.raised),
        "ended": record.ended().map(time_text),
    });
    webhook_envelope(record.kind.name(), false, record.at, alert)
}

/// The body of a test: `event` is `test`, `test` is true and there is no alert, so it cannot be
/// taken for a real one.
#[must_use]
pub fn webhook_test_body(now: SystemTime) -> String {
    webhook_envelope("test", true, now, Value::Null)
}

/// Most characters of a message of Telegram (`sendMessage`, 1 to 4096 after parsing).
pub const TELEGRAM_MAX_CHARS: usize = 4_096;

/// Most subjects named in a message; the others are counted.
const TELEGRAM_SUBJECTS: usize = 10;

/// The text of a message to Telegram for a record, in the language of the interface. Plain text:
/// no markup is parsed, so no name inside it can change the message.
#[must_use]
pub fn telegram_text(event: &AlertEvent, language: InterfaceLanguage) -> String {
    let record = &event.record;
    let pt = language == InterfaceLanguage::PortugueseBrazil;
    let kind = match (record.kind.name(), pt) {
        ("raised", false) => "Alert raised",
        ("raised", true) => "Alerta disparado",
        ("repeated", false) => "Alert still active",
        ("repeated", true) => "Alerta ainda ativo",
        ("resolved", false) => "Alert resolved",
        ("resolved", true) => "Alerta resolvido",
        (_, false) => "Alert withdrawn",
        (_, true) => "Alerta retirado",
    };
    let severity = match (record.severity, pt) {
        (AlertSeverity::Information, false) => "information",
        (AlertSeverity::Information, true) => "informação",
        (AlertSeverity::Warning, false) => "warning",
        (AlertSeverity::Warning, true) => "aviso",
        (AlertSeverity::Critical, false) => "critical",
        (AlertSeverity::Critical, true) => "crítico",
    };
    let mut text = format!(
        "{kind} ({severity})\n{}: {}\n{}: {}",
        if pt { "Regra" } else { "Rule" },
        record.rule,
        if pt { "Fonte" } else { "Source" },
        record.source.name()
    );
    if let Some(value) = record.value {
        let _ = write!(text, "\n{}: {value}", if pt { "Valor" } else { "Value" });
        if let Some(unit) = record.source.spec().unit {
            let _ = write!(text, " {unit}");
        }
    }
    if !record.subjects.is_empty() {
        let shown: Vec<&str> = record
            .subjects
            .iter()
            .take(TELEGRAM_SUBJECTS)
            .map(|s| &**s)
            .collect();
        let _ = write!(
            text,
            "\n{}: {}",
            if pt { "Itens" } else { "Subjects" },
            shown.join(", ")
        );
        let more = record.subject_count.saturating_sub(shown.len());
        if more > 0 {
            let _ = write!(text, " (+{more})");
        }
    }
    let _ = write!(
        text,
        "\n{}: {}",
        if pt { "Desde" } else { "Since" },
        time_text(record.since)
    );
    clip(text)
}

/// The text of a test message.
#[must_use]
pub fn telegram_test_text(language: InterfaceLanguage) -> String {
    if language == InterfaceLanguage::PortugueseBrazil {
        "SatWebReceiver: mensagem de teste dos alertas.".to_owned()
    } else {
        "SatWebReceiver: alerts test message.".to_owned()
    }
}

fn clip(text: String) -> String {
    match text.char_indices().nth(TELEGRAM_MAX_CHARS) {
        Some((end, _)) => text[..end].to_owned(),
        None => text,
    }
}

/// Most bytes of the message of a notification: ntfy turns a longer one into an attachment.
pub const NTFY_MAX_BYTES: usize = 4_000;

/// A notification for ntfy: the headers and the message.
#[derive(Debug, PartialEq, Eq)]
pub struct NtfyMessage {
    /// Header `X-Title`: fixed ASCII text, so it is a valid header in every language.
    pub title: &'static str,
    /// Header `X-Priority`, from 1 (min) to 5 (max).
    pub priority: &'static str,
    /// Header `X-Tags`: names that ntfy shows as emojis.
    pub tags: &'static str,
    /// The body of the request: plain text in the language of the interface.
    pub text: String,
}

/// The notification of a record: the severity gives the priority (information 3, warning 4,
/// critical 5) and a tag; the text is the one of Telegram, kept under [`NTFY_MAX_BYTES`].
#[must_use]
pub fn ntfy_message(event: &AlertEvent, language: InterfaceLanguage) -> NtfyMessage {
    let record = &event.record;
    let pt = language == InterfaceLanguage::PortugueseBrazil;
    let resolved = record.kind.name() == "resolved";
    let title = match (record.kind.name(), pt) {
        ("raised", false) => "SatWebReceiver: alert raised",
        ("raised", true) => "SatWebReceiver: alerta disparado",
        ("repeated", false) => "SatWebReceiver: alert still active",
        ("repeated", true) => "SatWebReceiver: alerta ainda ativo",
        ("resolved", false) => "SatWebReceiver: alert resolved",
        ("resolved", true) => "SatWebReceiver: alerta resolvido",
        (_, false) => "SatWebReceiver: alert withdrawn",
        (_, true) => "SatWebReceiver: alerta retirado",
    };
    let (priority, tags) = match record.severity {
        AlertSeverity::Information => ("3", "information_source"),
        AlertSeverity::Warning => ("4", "warning"),
        AlertSeverity::Critical => ("5", "rotating_light"),
    };
    NtfyMessage {
        title,
        priority,
        tags: if resolved { "white_check_mark" } else { tags },
        text: clip_bytes(telegram_text(event, language)),
    }
}

/// The test notification.
#[must_use]
pub fn ntfy_test_message(language: InterfaceLanguage) -> NtfyMessage {
    NtfyMessage {
        title: "SatWebReceiver: test",
        priority: "3",
        tags: "white_check_mark",
        text: telegram_test_text(language),
    }
}

fn clip_bytes(mut text: String) -> String {
    if text.len() > NTFY_MAX_BYTES {
        let mut end = NTFY_MAX_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// The address of the topic: the server (with the path it may have) and the topic.
#[must_use]
pub fn ntfy_topic_url(server: &str, topic: &str) -> String {
    format!("{}/{topic}", server.trim_end_matches('/'))
}

/// An e-mail without its addresses, which are read at each attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailMessage {
    /// Header `Subject`: ASCII text on one line.
    pub subject: String,
    /// Header `Date` (RFC 5322).
    pub date: String,
    /// The left side of `Message-ID`: the same in every attempt of one alert, so that a mail
    /// system can tell a repeated message.
    pub id: String,
    /// The body: plain text in the language of the interface.
    pub text: String,
}

/// The e-mail of a record: the title of the notification with the rule, and the text of Telegram.
#[must_use]
pub fn email_message(event: &AlertEvent, language: InterfaceLanguage) -> EmailMessage {
    let record = &event.record;
    // Identifiers are already plain; whatever else came would not reach a header.
    let plain = |text: &str| -> String {
        text.chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            .collect()
    };
    EmailMessage {
        subject: format!(
            "{} ({})",
            ntfy_message(event, language).title,
            plain(&record.rule)
        ),
        date: mail_date(record.at),
        id: format!(
            "{}.{}.{}",
            plain(&event.id),
            record.kind.name(),
            nanoseconds(record.at)
        ),
        text: telegram_text(event, language),
    }
}

/// The test e-mail.
#[must_use]
pub fn email_test_message(language: InterfaceLanguage, now: SystemTime) -> EmailMessage {
    EmailMessage {
        subject: ntfy_test_message(language).title.to_owned(),
        date: mail_date(now),
        id: format!("test.{}", nanoseconds(now)),
        text: telegram_test_text(language),
    }
}

fn nanoseconds(time: SystemTime) -> u128 {
    time.duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos())
}

/// RFC 5322 date in UTC.
fn mail_date(time: SystemTime) -> String {
    let t = time::OffsetDateTime::from(time);
    let (day, month) = (t.weekday().to_string(), t.month().to_string());
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} +0000",
        &day[..3],
        t.day(),
        &month[..3],
        t.year(),
        t.hour(),
        t.minute(),
        t.second()
    )
}

/// The body of `sendMessage`: the chat and the text, nothing that is parsed.
#[must_use]
pub fn telegram_body(chat_id: &str, text: &str) -> String {
    json!({ "chat_id": chat_id, "text": text, "disable_web_page_preview": true }).to_string()
}

/// `parameters.retry_after` of an answer of the Bot API that refused a message for flood control.
#[must_use]
pub fn telegram_retry_after(answer: &str) -> Option<Duration> {
    let value: Value = serde_json::from_str(answer).ok()?;
    let seconds = value.get("parameters")?.get("retry_after")?.as_u64()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::{RecordKind, Trigger};

    fn event(source: AlertSource, severity: AlertSeverity, subject: &str) -> AlertEvent {
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        AlertEvent {
            id: Arc::from("18f-3"),
            record: AlertRecord {
                alert: 3,
                kind: RecordKind::Resolved,
                rule: Arc::from("hot"),
                source,
                trigger: Trigger::Above(80.0),
                severity,
                subjects: vec![Arc::from(subject)],
                subject_count: 1,
                value: Some(82.5),
                occurrences: 0,
                since: at,
                raised: at,
                resolved: Some(at + Duration::from_secs(60)),
                at: at + Duration::from_secs(90),
            },
        }
    }

    #[test]
    fn the_body_of_the_webhook_is_the_documented_one() {
        let hot = event(
            AlertSource::SystemTemperature,
            AlertSeverity::Warning,
            "station",
        );
        let body: Value = serde_json::from_str(&webhook_body(&hot)).unwrap();
        assert_eq!(
            body,
            json!({
                "version": 1, "application": "SatWebReceiver", "event": "resolved", "test": false,
                "time": "2023-11-14T22:14:50Z",
                "alert": {
                    "id": "18f-3", "rule": "hot", "source": "system.temperature",
                    "condition": "above", "threshold": 80.0, "unit": "celsius",
                    "severity": "warning", "subjects": ["station"], "subjectCount": 1,
                    "value": 82.5, "occurrences": 0, "since": "2023-11-14T22:13:20Z",
                    "raised": "2023-11-14T22:13:20Z", "ended": "2023-11-14T22:14:20Z"
                }
            })
        );
        let test: Value = serde_json::from_str(&webhook_test_body(hot.record.at)).unwrap();
        assert_eq!(
            (&test["event"], &test["test"]),
            (&json!("test"), &json!(true))
        );
        assert!(test["alert"].is_null());
    }

    #[test]
    fn a_channel_takes_its_severities_and_never_its_own_failure() {
        let takes = |event: &AlertEvent, minimum| Channel::Webhook.takes(minimum, &event.record);
        let warning = event(AlertSource::SystemCpu, AlertSeverity::Warning, "station");
        assert!(takes(&warning, AlertSeverity::Information));
        assert!(takes(&warning, AlertSeverity::Warning));
        assert!(!takes(&warning, AlertSeverity::Critical));
        let own = event(
            AlertSource::AlertDeliveryFailed,
            AlertSeverity::Critical,
            "webhook",
        );
        assert!(!takes(&own, AlertSeverity::Information));
        let other = event(
            AlertSource::AlertDeliveryFailed,
            AlertSeverity::Critical,
            "other",
        );
        assert!(takes(&other, AlertSeverity::Information));
    }

    #[test]
    fn retries_are_bounded_and_only_for_what_may_pass() {
        let retry = Retry::default();
        let waits: Vec<_> = (1..=5)
            .map(|n| retry.wait(n, DeliveryError::Timeout))
            .collect();
        assert_eq!(waits.iter().flatten().count(), 3);
        assert_eq!(waits[3], None);
        for error in [
            DeliveryError::DestinationRefused,
            DeliveryError::of_status(404),
            DeliveryError::of_status(302),
            DeliveryError::TlsFailed,
        ] {
            assert_eq!(retry.wait(1, error), None, "{error:?}");
        }
        for status in [429, 500, 503] {
            assert!(DeliveryError::of_status(status).is_temporary(), "{status}");
        }
        assert_eq!(DeliveryError::of_status(404).status(), Some(404));
    }

    #[test]
    fn every_address_has_its_place() {
        for (address, place) in [
            ("8.8.8.8", Place::Public),
            ("172.32.0.1", Place::Public),
            ("100.128.0.1", Place::Public),
            ("2606:4700::1111", Place::Public),
            ("64:ff9b::808:808", Place::Public),
            ("127.0.0.1", Place::Private),
            ("127.8.8.8", Place::Private),
            ("10.1.2.3", Place::Private),
            ("172.16.0.1", Place::Private),
            ("172.31.255.255", Place::Private),
            ("192.168.0.1", Place::Private),
            ("100.64.0.1", Place::Private),
            ("::1", Place::Private),
            ("fd12::1", Place::Private),
            ("::ffff:127.0.0.1", Place::Private),
            ("::ffff:192.168.1.1", Place::Private),
            ("64:ff9b::a00:1", Place::Private),
            ("2002:7f00:1::", Place::Private),
            ("169.254.169.254", Place::Refused),
            ("0.0.0.0", Place::Refused),
            ("224.0.0.1", Place::Refused),
            ("255.255.255.255", Place::Refused),
            ("::", Place::Refused),
            ("fe80::1", Place::Refused),
            ("ff02::1", Place::Refused),
            ("fd00:ec2::254", Place::Refused),
            ("::ffff:169.254.169.254", Place::Refused),
            ("::ffff:0.0.0.0", Place::Refused),
        ] {
            assert_eq!(place_of(address.parse().unwrap()), place, "{address}");
        }
        assert!(Place::Public.is_allowed(false));
        assert!(!Place::Private.is_allowed(false) && Place::Private.is_allowed(true));
        assert!(!Place::Refused.is_allowed(true));
    }

    #[test]
    fn the_telegram_text_is_plain_bounded_and_in_the_language() {
        let hot = event(
            AlertSource::SystemTemperature,
            AlertSeverity::Warning,
            "station",
        );
        let en = telegram_text(&hot, InterfaceLanguage::English);
        assert!(en.starts_with(
            "Alert resolved (warning)\nRule: hot\nSource: system.temperature\nValue: 82.5"
        ));
        assert!(en.contains("Subjects: station"));
        let pt = telegram_text(&hot, InterfaceLanguage::PortugueseBrazil);
        assert!(pt.starts_with("Alerta resolvido (aviso)\nRegra: hot"));
        let long = event(
            AlertSource::SystemCpu,
            AlertSeverity::Warning,
            &"é".repeat(9_000),
        );
        assert!(
            telegram_text(&long, InterfaceLanguage::English)
                .chars()
                .count()
                <= TELEGRAM_MAX_CHARS
        );
        let body: Value = serde_json::from_str(&telegram_body("-100", "x")).unwrap();
        assert_eq!(
            (&body["chat_id"], &body["text"]),
            (&json!("-100"), &json!("x"))
        );
        assert!(body.get("parse_mode").is_none());
        assert_eq!(
            telegram_retry_after(r#"{"ok":false,"error_code":429,"parameters":{"retry_after":7}}"#),
            Some(Duration::from_secs(7))
        );
        assert_eq!(telegram_retry_after("nope"), None);
    }

    #[test]
    fn the_ntfy_message_has_priority_tags_and_a_bounded_text() {
        let hot = event(
            AlertSource::SystemTemperature,
            AlertSeverity::Critical,
            "station",
        );
        let message = ntfy_message(&hot, InterfaceLanguage::English);
        assert_eq!((message.priority, message.tags), ("5", "white_check_mark"));
        assert!(message.title.is_ascii() && message.text.contains("Rule: hot"));
        let pt = ntfy_message(&hot, InterfaceLanguage::PortugueseBrazil);
        assert!(pt.title.is_ascii() && pt.text.starts_with("Alerta resolvido (crítico)"));
        let long = event(
            AlertSource::SystemCpu,
            AlertSeverity::Warning,
            &"é".repeat(9_000),
        );
        let clipped = ntfy_message(&long, InterfaceLanguage::English);
        assert!(clipped.text.len() <= NTFY_MAX_BYTES);
        assert_eq!(clipped.priority, "4");
        assert_eq!(
            ntfy_topic_url("https://n.example/base/", "t_1"),
            "https://n.example/base/t_1"
        );
    }

    #[test]
    fn the_email_has_a_one_line_subject_a_date_and_the_text_in_the_language() {
        let mut hot = event(
            AlertSource::SystemTemperature,
            AlertSeverity::Warning,
            "station",
        );
        let en = email_message(&hot, InterfaceLanguage::English);
        assert_eq!(en.subject, "SatWebReceiver: alert resolved (hot)");
        assert_eq!(en.date, "Tue, 14 Nov 2023 22:14:50 +0000");
        assert_eq!(en.id, "18f-3.resolved.1700000090000000000");
        assert!(en.text.starts_with("Alert resolved (warning)\nRule: hot"));
        assert_eq!(en, email_message(&hot, InterfaceLanguage::English));
        let pt = email_message(&hot, InterfaceLanguage::PortugueseBrazil);
        assert!(pt.subject.contains("alerta resolvido") && pt.text.contains("Regra: hot"));
        hot.record.rule = Arc::from("x\r\nBcc: é");
        let odd = email_message(&hot, InterfaceLanguage::English);
        assert_eq!(odd.subject, "SatWebReceiver: alert resolved (xBcc)");
        let test = email_test_message(InterfaceLanguage::English, hot.record.at);
        assert_eq!(test.subject, "SatWebReceiver: test");
    }

    #[test]
    fn an_smtp_reply_is_temporary_or_final() {
        assert_eq!(
            DeliveryError::of_smtp(451),
            DeliveryError::ServerFailed(451)
        );
        assert!(DeliveryError::of_smtp(451).is_temporary());
        assert_eq!(DeliveryError::of_smtp(550), DeliveryError::Rejected(550));
        assert_eq!(DeliveryError::of_smtp(200), DeliveryError::Failed);
        let refused = DeliveryError::AuthenticationFailed(Some(535));
        assert!(!refused.is_temporary());
        assert_eq!(
            (refused.code(), refused.status()),
            ("authentication_failed", Some(535))
        );
    }

    #[test]
    fn names_are_read_back() {
        for channel in Channel::ALL {
            assert_eq!(Channel::from_name(channel.name()), Some(channel));
        }
        assert_eq!(Channel::from_name("other"), None);
    }
}
