// SPDX-License-Identifier: GPL-3.0-or-later

//! The messages of the WebSocket protocol (`docs/architecture/api-conventions.md#websocket`):
//! validation of what clients send and rendering of what the server sends.

use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Map, Value};
use swr_core::ErrorClass;

use crate::system::format_time;
use crate::ws::channels::is_valid_channel_name;

/// Longest client-chosen request identifier, in characters.
pub const MAX_ID_CHARS: usize = 64;

/// A request of a client, validated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientMessage {
    /// `subscribe`: start receiving a channel.
    Subscribe {
        /// Identifier chosen by the client, echoed in the answer.
        id: String,
        /// Channel name, well formed (known or not is decided by the hub).
        channel: String,
        /// Parameters of the subscription; `None` when absent, `null` or empty.
        params: Option<Map<String, Value>>,
    },
    /// `unsubscribe`: stop receiving a channel.
    Unsubscribe {
        /// Identifier chosen by the client, echoed in the answer.
        id: String,
        /// Channel name, well formed.
        channel: String,
    },
}

/// A message that was refused, with the identifier of the request when one could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    /// Identifier of the request, when the message had a valid one.
    pub id: Option<String>,
    /// Why it was refused.
    pub error: WsError,
}

/// A problem with one field of a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FieldProblem {
    /// Name of the field.
    pub field: &'static str,
    /// Stable code of the problem.
    pub code: &'static str,
    /// Safe English text.
    pub message: &'static str,
}

const FIELD_REQUIRED: &str = "api.ws_field_required";
const FIELD_INVALID: &str = "api.ws_field_invalid";

impl FieldProblem {
    pub(crate) fn required(field: &'static str) -> Self {
        Self {
            field,
            code: FIELD_REQUIRED,
            message: "This field is required.",
        }
    }

    pub(crate) fn invalid(field: &'static str) -> Self {
        Self {
            field,
            code: FIELD_INVALID,
            message: "This field is not valid.",
        }
    }
}

/// Errors of the WebSocket protocol, sent to the client in an `error` message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsError {
    /// The message is not a valid request (not JSON, not an object, bad or missing fields).
    MalformedMessage(Vec<FieldProblem>),
    /// The `type` is not one a client may send.
    UnknownType,
    /// The message has a field the protocol does not define (task 120).
    UnknownField,
    /// The connection sent messages faster than its rate (task 120).
    RateLimited,
    /// The channel does not exist.
    UnknownChannel,
    /// Binary frames are not accepted from clients.
    BinaryNotSupported,
    /// The client is subscribed to as many channels as allowed.
    SubscriptionLimit,
    /// The client is already subscribed to the channel.
    AlreadySubscribed,
    /// The client is not subscribed to the channel.
    NotSubscribed,
    /// The message is larger than the limit.
    MessageTooBig,
    /// Too many invalid messages; the connection is closing.
    TooManyViolations,
    /// A valid subscription the server cannot honor now, for a reason of another module (the
    /// device is not connected, the spectrum limit is reached, a parameter is outside the
    /// profile). Carries the error of that module as it would be in the REST API.
    Refused {
        /// Stable code of the error.
        code: &'static str,
        /// Class of the error.
        class: ErrorClass,
        /// Safe text of the error.
        message: String,
    },
}

impl WsError {
    /// The refusal of a subscription for the reason of a module's error.
    #[must_use]
    pub fn refused(error: &swr_core::Error) -> Self {
        Self::Refused {
            code: error.code(),
            class: error.class(),
            message: error.message().to_owned(),
        }
    }
}

/// Error codes of the WebSocket protocol, all in `ERROR_CODES`.
pub const WS_ERROR_CODES: &[&str] = &[
    "api.ws_malformed_message",
    "api.ws_unknown_type",
    "api.ws_unknown_field",
    "api.ws_rate_limited",
    "api.ws_unknown_channel",
    "api.ws_binary_not_supported",
    "api.ws_subscription_limit",
    "api.ws_already_subscribed",
    "api.ws_not_subscribed",
    "api.ws_message_too_big",
    "api.ws_too_many_violations",
    FIELD_REQUIRED,
    FIELD_INVALID,
];

impl WsError {
    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::MalformedMessage(_) => "api.ws_malformed_message",
            Self::UnknownType => "api.ws_unknown_type",
            Self::UnknownField => "api.ws_unknown_field",
            Self::RateLimited => "api.ws_rate_limited",
            Self::UnknownChannel => "api.ws_unknown_channel",
            Self::BinaryNotSupported => "api.ws_binary_not_supported",
            Self::SubscriptionLimit => "api.ws_subscription_limit",
            Self::AlreadySubscribed => "api.ws_already_subscribed",
            Self::NotSubscribed => "api.ws_not_subscribed",
            Self::MessageTooBig => "api.ws_message_too_big",
            Self::TooManyViolations => "api.ws_too_many_violations",
            Self::Refused { code, .. } => code,
        }
    }

    /// Class of the error model.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self {
            Self::MalformedMessage(_)
            | Self::UnknownType
            | Self::UnknownField
            | Self::BinaryNotSupported => ErrorClass::InvalidInput,
            Self::RateLimited => ErrorClass::ResourceLimitExceeded,
            Self::UnknownChannel | Self::NotSubscribed => ErrorClass::NotFound,
            Self::AlreadySubscribed => ErrorClass::Conflict,
            Self::SubscriptionLimit | Self::MessageTooBig | Self::TooManyViolations => {
                ErrorClass::ResourceLimitExceeded
            }
            Self::Refused { class, .. } => *class,
        }
    }

    /// Whether the message counts toward closing the connection (repeated invalid input). A
    /// valid request that cannot be honored (limit, already subscribed) does not.
    #[must_use]
    pub fn is_violation(&self) -> bool {
        matches!(
            self,
            Self::MalformedMessage(_)
                | Self::UnknownType
                | Self::UnknownField
                | Self::RateLimited
                | Self::UnknownChannel
                | Self::BinaryNotSupported
        )
    }

    fn message(&self) -> &str {
        match self {
            Self::MalformedMessage(_) => "The message is not a valid request.",
            Self::UnknownType => "The message type is not known.",
            Self::UnknownField => "The message has a field that is not known.",
            Self::RateLimited => "Too many messages; slow down.",
            Self::UnknownChannel => "There is no channel with this name.",
            Self::BinaryNotSupported => "Binary messages are not accepted from clients.",
            Self::SubscriptionLimit => {
                "The client is subscribed to the largest number of channels."
            }
            Self::AlreadySubscribed => "The client is already subscribed to this channel.",
            Self::NotSubscribed => "The client is not subscribed to this channel.",
            Self::MessageTooBig => "The message is larger than the allowed size.",
            Self::TooManyViolations => "Too many invalid messages; the connection is closing.",
            Self::Refused { message, .. } => message,
        }
    }

    fn fields(&self) -> &[FieldProblem] {
        match self {
            Self::MalformedMessage(fields) => fields,
            _ => &[],
        }
    }
}

fn malformed(fields: Vec<FieldProblem>) -> WsError {
    WsError::MalformedMessage(fields)
}

/// The fields of a client message.
const KNOWN_FIELDS: [&str; 4] = ["type", "id", "channel", "params"];

/// Validates a client-chosen request identifier: 1 to [`MAX_ID_CHARS`] characters, none of them a
/// control character.
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.chars().count() <= MAX_ID_CHARS && !id.chars().any(char::is_control)
}

/// Validates and decodes a text message of a client.
///
/// Total on any input: it never panics, allocates at most a few times the size of the message
/// (the message size is bounded by `max_bytes`, and JSON nesting by the parser's depth limit), and
/// never echoes any part of the input into an error. The set of fields is closed (task 120): a
/// field other than `type`, `id`, `channel` and `params` is refused with
/// [`WsError::UnknownField`], whose error does not name it.
///
/// # Errors
/// [`Rejected`] with the reason; `id` is set when the message carried a valid one.
pub fn parse_client_message(bytes: &[u8], max_bytes: usize) -> Result<ClientMessage, Rejected> {
    let refuse = |id: Option<String>, error: WsError| Rejected { id, error };
    if bytes.len() > max_bytes {
        return Err(refuse(None, WsError::MessageTooBig));
    }
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(bytes) else {
        return Err(refuse(None, malformed(Vec::new())));
    };
    let id = object
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_id(id))
        .map(str::to_owned);

    let kind = match object.get("type") {
        Some(Value::String(kind)) => kind.as_str(),
        Some(_) => return Err(refuse(id, malformed(vec![FieldProblem::invalid("type")]))),
        None => return Err(refuse(id, malformed(vec![FieldProblem::required("type")]))),
    };
    let subscribe = match kind {
        "subscribe" => true,
        "unsubscribe" => false,
        _ => return Err(refuse(id, WsError::UnknownType)),
    };
    if object
        .keys()
        .any(|key| !KNOWN_FIELDS.contains(&key.as_str()))
    {
        return Err(refuse(id, WsError::UnknownField));
    }

    let mut problems = Vec::new();
    if id.is_none() {
        problems.push(if object.contains_key("id") {
            FieldProblem::invalid("id")
        } else {
            FieldProblem::required("id")
        });
    }
    let channel = match object.get("channel") {
        Some(Value::String(channel)) if is_valid_channel_name(channel) => Some(channel.clone()),
        Some(_) => {
            problems.push(FieldProblem::invalid("channel"));
            None
        }
        None => {
            problems.push(FieldProblem::required("channel"));
            None
        }
    };
    let params = match object.get("params") {
        None | Some(Value::Null) => None,
        Some(Value::Object(params)) if params.is_empty() => None,
        Some(Value::Object(params)) if subscribe => Some(params.clone()),
        Some(_) if !subscribe => None,
        Some(_) => {
            problems.push(FieldProblem::invalid("params"));
            None
        }
    };
    let (Some(channel), true) = (channel, problems.is_empty()) else {
        return Err(refuse(id, malformed(problems)));
    };
    let Some(id) = id else {
        return Err(refuse(None, malformed(problems)));
    };
    Ok(if subscribe {
        ClientMessage::Subscribe {
            id,
            channel,
            params,
        }
    } else {
        ClientMessage::Unsubscribe { id, channel }
    })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Reply<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    id: &'a str,
    channel: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    binary_id: Option<u16>,
}

fn render<T: Serialize>(value: &T) -> String {
    // Serializing plain strings and numbers cannot fail; an empty object would be a bug the
    // client ignores rather than a panic on the server.
    serde_json::to_string(value).unwrap_or_else(|_| "{}".to_owned())
}

/// The `subscribed` message.
#[must_use]
pub fn render_subscribed(id: &str, channel: &str) -> String {
    render(&Reply {
        kind: "subscribed",
        id,
        channel,
        binary_id: None,
    })
}

/// The `subscribed` message of a binary channel: it carries the `binaryId` the channel's binary
/// frames are tagged with on this connection.
#[must_use]
pub fn render_subscribed_binary(id: &str, channel: &str, binary_id: u16) -> String {
    render(&Reply {
        kind: "subscribed",
        id,
        channel,
        binary_id: Some(binary_id),
    })
}

/// The `unsubscribed` message.
#[must_use]
pub fn render_unsubscribed(id: &str, channel: &str) -> String {
    render(&Reply {
        kind: "unsubscribed",
        id,
        channel,
        binary_id: None,
    })
}

/// The `event` message. `channel` is a validated channel name and `data` is the JSON text a
/// producer rendered; both are written as they are, so one rendering of the data serves every
/// client.
#[must_use]
pub fn render_event(channel: &str, seq: u64, time: SystemTime, dropped: u64, data: &str) -> String {
    let time = format_time(time);
    let mut text = String::with_capacity(data.len() + channel.len() + time.len() + 96);
    text.push_str("{\"type\":\"event\",\"channel\":\"");
    text.push_str(channel);
    text.push_str("\",\"seq\":");
    text.push_str(&seq.to_string());
    text.push_str(",\"time\":\"");
    text.push_str(&time);
    text.push_str("\",\"dropped\":");
    text.push_str(&dropped.to_string());
    text.push_str(",\"data\":");
    text.push_str(data);
    text.push('}');
    text
}

#[derive(Serialize)]
struct ErrorMessage<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    id: Option<&'a str>,
    error: ErrorObject<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ErrorObject<'a> {
    code: &'static str,
    class: &'static str,
    message: &'a str,
    request_id: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    fields: Vec<FieldObject>,
}

#[derive(Serialize)]
struct FieldObject {
    field: &'static str,
    code: &'static str,
    message: &'static str,
}

/// The `error` message: `id` of the request it answers (`null` when there is none), the error in
/// the format of the REST API, and the identifier of the handshake request of the connection in
/// `requestId`.
#[must_use]
pub fn render_error(id: Option<&str>, error: &WsError, request_id: &str) -> String {
    render(&ErrorMessage {
        kind: "error",
        id,
        error: ErrorObject {
            code: error.code(),
            class: error.class().as_str(),
            message: error.message(),
            request_id,
            fields: error
                .fields()
                .iter()
                .map(|f| FieldObject {
                    field: f.field,
                    code: f.code,
                    message: f.message,
                })
                .collect(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    const MAX: usize = 16 * 1024;

    fn parse(text: &str) -> Result<ClientMessage, Rejected> {
        parse_client_message(text.as_bytes(), MAX)
    }

    fn error_of(text: &str) -> WsError {
        parse(text).unwrap_err().error
    }

    #[test]
    fn valid_requests_are_decoded() {
        assert_eq!(
            parse(r#"{"type":"subscribe","id":"a1","channel":"system.status"}"#),
            Ok(ClientMessage::Subscribe {
                id: "a1".to_owned(),
                channel: "system.status".to_owned(),
                params: None
            })
        );
        assert_eq!(
            parse(r#"{"type":"unsubscribe","id":"a2","channel":"system.status"}"#),
            Ok(ClientMessage::Unsubscribe {
                id: "a2".to_owned(),
                channel: "system.status".to_owned()
            })
        );
        // An unknown field is refused, with the identifier when it was valid (task 120).
        assert_eq!(
            parse(r#"{"type":"unsubscribe","id":"a2","channel":"system.status","extra":[1,2]}"#),
            Err(Rejected {
                id: Some("a2".to_owned()),
                error: WsError::UnknownField
            })
        );
        assert!(WsError::UnknownField.is_violation());
        assert!(WsError::RateLimited.is_violation());
        // Empty and null parameters are the same as none.
        for params in ["{}", "null"] {
            let text =
                format!(r#"{{"type":"subscribe","id":"x","channel":"a.b","params":{params}}}"#);
            assert!(matches!(
                parse(&text),
                Ok(ClientMessage::Subscribe { params: None, .. })
            ));
        }
        let with = parse(r#"{"type":"subscribe","id":"x","channel":"a.b","params":{"k":1}}"#);
        assert!(matches!(
            with,
            Ok(ClientMessage::Subscribe {
                params: Some(_),
                ..
            })
        ));
    }

    #[test]
    fn anything_that_is_not_a_request_object_is_malformed() {
        for text in [
            "",
            "not json",
            "[]",
            "null",
            "42",
            "\"subscribe\"",
            "{",
            "{\"type\":",
            "\u{feff}{}",
        ] {
            assert_eq!(
                error_of(text),
                WsError::MalformedMessage(Vec::new()),
                "{text}"
            );
        }
        assert_eq!(
            parse_client_message(&[0xff, 0xfe, 0x00], MAX)
                .unwrap_err()
                .error,
            WsError::MalformedMessage(Vec::new())
        );
    }

    #[test]
    fn the_type_must_be_present_a_string_and_known() {
        assert_eq!(
            error_of("{}"),
            WsError::MalformedMessage(vec![FieldProblem::required("type")])
        );
        assert_eq!(
            error_of(r#"{"type":7}"#),
            WsError::MalformedMessage(vec![FieldProblem::invalid("type")])
        );
        for kind in ["event", "subscribed", "error", "SUBSCRIBE", "", "ping"] {
            let text = format!(r#"{{"type":"{kind}","id":"a","channel":"a.b"}}"#);
            assert_eq!(error_of(&text), WsError::UnknownType, "{kind}");
        }
        // The identifier of a refused request is still returned for the answer.
        let rejected = parse(r#"{"type":"nope","id":"keep"}"#).unwrap_err();
        assert_eq!(rejected.id.as_deref(), Some("keep"));
    }

    #[test]
    fn fields_are_validated_and_every_problem_is_listed() {
        assert_eq!(
            error_of(r#"{"type":"subscribe"}"#),
            WsError::MalformedMessage(vec![
                FieldProblem::required("id"),
                FieldProblem::required("channel")
            ])
        );
        assert_eq!(
            error_of(r#"{"type":"subscribe","id":5,"channel":["x"]}"#),
            WsError::MalformedMessage(vec![
                FieldProblem::invalid("id"),
                FieldProblem::invalid("channel")
            ])
        );
        assert_eq!(
            error_of(r#"{"type":"unsubscribe","id":"a","channel":"Not A Channel"}"#),
            WsError::MalformedMessage(vec![FieldProblem::invalid("channel")])
        );
        assert_eq!(
            error_of(r#"{"type":"subscribe","id":"a","channel":"a.b","params":[1]}"#),
            WsError::MalformedMessage(vec![FieldProblem::invalid("params")])
        );
        assert_eq!(
            error_of(r#"{"type":"subscribe","id":"a","channel":"a.b","params":"x"}"#),
            WsError::MalformedMessage(vec![FieldProblem::invalid("params")])
        );
    }

    #[test]
    fn identifiers_are_bounded_text_without_control_characters() {
        let long = "x".repeat(MAX_ID_CHARS + 1);
        let ok = "y".repeat(MAX_ID_CHARS);
        for bad in [String::new(), long, "a\u{0}b".to_owned(), "a\nb".to_owned()] {
            let text = serde_json::json!({"type":"subscribe","id":bad,"channel":"a.b"}).to_string();
            let rejected = parse(&text).unwrap_err();
            assert_eq!(
                rejected.error,
                WsError::MalformedMessage(vec![FieldProblem::invalid("id")])
            );
            assert_eq!(rejected.id, None);
        }
        let text = serde_json::json!({"type":"subscribe","id":ok,"channel":"a.b"}).to_string();
        assert!(parse(&text).is_ok());
    }

    #[test]
    fn a_message_over_the_limit_is_refused_before_it_is_parsed() {
        let padding = "x".repeat(64);
        let text = format!(
            r#"{{"type":"subscribe","id":"a","channel":"a.b","params":{{"pad":"{padding}"}}}}"#
        );
        assert!(parse_client_message(text.as_bytes(), text.len()).is_ok());
        assert_eq!(
            parse_client_message(text.as_bytes(), text.len() - 1)
                .unwrap_err()
                .error,
            WsError::MessageTooBig
        );
    }

    #[test]
    fn deep_nesting_is_refused_without_overflowing_the_stack() {
        let depth = 8_000;
        let text = format!("{}1{}", "[".repeat(depth), "]".repeat(depth));
        assert_eq!(error_of(&text), WsError::MalformedMessage(Vec::new()));
        let nested = format!(
            r#"{{"type":"subscribe","id":"a","channel":"a.b","params":{}1{}}}"#,
            "{\"k\":".repeat(depth),
            "}".repeat(depth)
        );
        assert!(parse(&nested).is_err());
    }

    #[test]
    fn errors_have_the_classes_and_violation_rules_of_the_documentation() {
        let cases = [
            (WsError::MalformedMessage(Vec::new()), "invalid_input", true),
            (WsError::UnknownType, "invalid_input", true),
            (WsError::UnknownField, "invalid_input", true),
            (WsError::RateLimited, "resource_limit_exceeded", true),
            (WsError::UnknownChannel, "not_found", true),
            (WsError::BinaryNotSupported, "invalid_input", true),
            (WsError::SubscriptionLimit, "resource_limit_exceeded", false),
            (WsError::AlreadySubscribed, "conflict", false),
            (WsError::NotSubscribed, "not_found", false),
            (WsError::MessageTooBig, "resource_limit_exceeded", false),
            (WsError::TooManyViolations, "resource_limit_exceeded", false),
        ];
        assert_eq!(cases.len() + 2, WS_ERROR_CODES.len());
        for (error, class, violation) in cases {
            assert_eq!(error.class().as_str(), class, "{}", error.code());
            assert_eq!(error.is_violation(), violation, "{}", error.code());
            assert!(WS_ERROR_CODES.contains(&error.code()));
            assert!(swr_core::is_valid_code("api", error.code()));
            assert_ne!(error.message(), "");
        }
        for code in WS_ERROR_CODES {
            assert!(swr_core::is_valid_code("api", code), "{code}");
        }
    }

    #[test]
    fn server_messages_have_the_documented_shape() {
        let value = |text: String| serde_json::from_str::<Value>(&text).unwrap();
        assert_eq!(
            value(render_subscribed("a1", "system.status")),
            serde_json::json!({"type":"subscribed","id":"a1","channel":"system.status"})
        );
        assert_eq!(
            value(render_unsubscribed("a1", "system.status")),
            serde_json::json!({"type":"unsubscribed","id":"a1","channel":"system.status"})
        );
        let time = UNIX_EPOCH + Duration::from_millis(1_794_319_387_120);
        assert_eq!(
            value(render_event(
                "system.status",
                4,
                time,
                2,
                r#"{"uptimeSeconds":9}"#
            )),
            serde_json::json!({
                "type":"event","channel":"system.status","seq":4,
                "time":"2026-11-10T14:03:07.120Z","dropped":2,
                "data":{"uptimeSeconds":9}
            })
        );
        let error = value(render_error(
            Some("a1"),
            &WsError::MalformedMessage(vec![FieldProblem::invalid("channel")]),
            "01JC9W4M7Q2V8X1N3K5T6Y0ZAB",
        ));
        assert_eq!(error["type"], "error");
        assert_eq!(error["id"], "a1");
        assert_eq!(error["error"]["code"], "api.ws_malformed_message");
        assert_eq!(error["error"]["class"], "invalid_input");
        assert_eq!(error["error"]["requestId"], "01JC9W4M7Q2V8X1N3K5T6Y0ZAB");
        assert_eq!(error["error"]["fields"][0]["field"], "channel");
        assert_eq!(error["error"]["fields"][0]["code"], "api.ws_field_invalid");
        let plain = value(render_error(None, &WsError::UnknownChannel, "r"));
        assert!(plain["id"].is_null());
        assert!(plain["error"].get("fields").is_none());
    }

    #[test]
    fn errors_never_echo_the_input() {
        let rejected =
            parse(r#"{"type":"subscribe","id":"a","channel":"<script>alert(1)</script>"}"#)
                .unwrap_err();
        let text = render_error(rejected.id.as_deref(), &rejected.error, "r");
        assert!(!text.contains("script"));
    }
}
