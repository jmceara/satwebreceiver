// SPDX-License-Identifier: GPL-3.0-or-later

//! The log resources (task 156): the history of the log files, the export, the diagnostic bundle
//! and the intake of the interface's own errors. The live stream is the `logs.entries` channel
//! (`ws/logs.rs`).
//!
//! * `GET /api/v1/logs` — a page of the matching entries, newest first, from the rotated files
//!   (from the recent-entries buffer when file output is off). Filters: `from`, `to` (RFC 3339 in
//!   UTC), `category` (names, comma-separated), `level` (the least severe wanted), `q` (text),
//!   `offset`, `limit`.
//! * `GET /api/v1/logs/export` — the same filters, oldest first, as `format=text` or
//!   `format=jsonl`, at most [`EXPORT_MAX_BYTES`] long.
//! * `GET /api/v1/logs/bundle` — one `.tar` archive for a support request: the recent entries, the
//!   version, platform and profile, and the effective configuration with every secret replaced
//!   by whether it is set.
//! * `POST /api/v1/logs/frontend` — an error of the interface, written to the `Frontend`
//!   category; at most [`INTAKE_LIMIT`] per [`INTAKE_WINDOW`] for the whole application.
//!
//! Entries of the `Security` category are left out of every answer unless the requester holds
//! `logs.security`. Every entry read from a file passes through the redaction of the logging
//! system again before it leaves the process.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use axum::extract::{Extension, RawQuery, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use swr_auth::{Permission, PermissionSet, Principal, Subject};
use swr_core::{ErrorClass, FieldError};
use swr_logging::query::{
    self, ExportFormat, Filter, MAX_LIMIT, MAX_OFFSET, MAX_TEXT_CHARS, Page, sortable_time,
};
use swr_logging::{Category, Entry, RecentBuffer, level_from_name, level_name};

use crate::error::ApiError;
use crate::json::JsonBody;
use crate::products::decode;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the log history.
pub const LOGS_PATH: &str = "/api/v1/logs";
/// Path of the log export.
pub const LOGS_EXPORT_PATH: &str = "/api/v1/logs/export";
/// Path of the diagnostic bundle.
pub const LOGS_BUNDLE_PATH: &str = "/api/v1/logs/bundle";
/// Path of the intake of the interface's errors.
pub const LOGS_FRONTEND_PATH: &str = "/api/v1/logs/frontend";

/// Entries of a page when the request does not say.
pub const DEFAULT_LIMIT: usize = 100;
/// Longest export, in bytes.
pub const EXPORT_MAX_BYTES: usize = 8 * 1024 * 1024;
/// Entries of the diagnostic bundle.
pub const BUNDLE_ENTRIES: usize = 2000;
/// Longest time one read of the files may take.
const READ_BUDGET: Duration = Duration::from_secs(5);
/// Interface errors accepted per window.
pub const INTAKE_LIMIT: u32 = 20;
/// The window of [`INTAKE_LIMIT`].
pub const INTAKE_WINDOW: Duration = Duration::from_secs(60);
/// Longest text of a message from the interface, in characters.
const MAX_REPORT_MESSAGE: usize = 512;
/// Longest component name from the interface, in characters.
const MAX_REPORT_COMPONENT: usize = 64;
/// Longest detail (a stack) from the interface, in characters; the log keeps the first 256.
const MAX_REPORT_DETAIL: usize = 2000;
/// Longest address from the interface, in characters.
const MAX_REPORT_URL: usize = 256;
/// Most parameters of a query string.
const MAX_PARAMETERS: usize = 12;

/// The logging system as the resources see it.
#[derive(Clone)]
pub(crate) struct LogServices {
    pub(crate) buffer: Arc<RecentBuffer>,
    directory: Option<PathBuf>,
    intake: Arc<Mutex<Intake>>,
}

impl LogServices {
    pub(crate) fn new(buffer: Arc<RecentBuffer>, directory: Option<PathBuf>) -> Self {
        Self {
            buffer,
            directory,
            intake: Arc::new(Mutex::new(Intake {
                started: Instant::now(),
                accepted: 0,
            })),
        }
    }
}

/// The fixed window that limits the interface's reports.
struct Intake {
    started: Instant,
    accepted: u32,
}

impl Intake {
    fn take(&mut self, now: Instant) -> bool {
        if now.saturating_duration_since(self.started) >= INTAKE_WINDOW {
            self.started = now;
            self.accepted = 0;
        }
        if self.accepted >= INTAKE_LIMIT {
            return false;
        }
        self.accepted += 1;
        true
    }
}

fn services(context: &ApiContext) -> Result<&LogServices, ApiFailure> {
    context
        .logs()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn invalid(problems: &[(&str, &'static str, &str)]) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "logs",
        "logs.invalid_request",
        ErrorClass::InvalidInput,
        "The request is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(FieldError {
            field: (*field).to_owned(),
            code,
            message: (*message).to_owned(),
        });
    }
    ApiFailure::from(error)
}

/// Whether the requester must not see the `Security` category.
fn hides_security(context: &ApiContext, principal: Option<&Principal>) -> bool {
    let granted = match principal {
        Some(principal) => principal.role.permissions(),
        None if crate::authorization::active(context) => PermissionSet::EMPTY,
        None => Subject::Unrestricted.granted(),
    };
    !granted.contains(Permission::LogsSecurity)
}

fn internal(error: &std::io::Error) -> ApiFailure {
    swr_logging::system!(error, %error, "cannot read the log files");
    ApiFailure::api(ApiError::Internal)
}

// ---- the query ---------------------------------------------------------------------------------

struct Request {
    filter: Filter,
    offset: usize,
    limit: usize,
    format: ExportFormat,
}

const BAD_VALUE: &str = "logs.invalid_value";

#[allow(clippy::too_many_lines, reason = "one arm per documented parameter")]
fn parse_query(raw: Option<&str>, hide_security: bool) -> Result<Request, ApiFailure> {
    let mut request = Request {
        filter: Filter {
            hide_security,
            ..Filter::default()
        },
        offset: 0,
        limit: DEFAULT_LIMIT,
        format: ExportFormat::JsonLines,
    };
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let pairs: Vec<&str> = raw
        .unwrap_or_default()
        .split('&')
        .filter(|pair| !pair.is_empty())
        .collect();
    if pairs.len() > MAX_PARAMETERS {
        return Err(invalid(&[(
            "query",
            "logs.too_many_parameters",
            "There are too many parameters.",
        )]));
    }
    for pair in pairs {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(name), Some(value)) = (decode(name), decode(value)) else {
            return Err(invalid(&[(
                "query",
                "logs.malformed_query",
                "The query string is not valid.",
            )]));
        };
        if seen.contains(&name) {
            return Err(invalid(&[(
                "query",
                "logs.repeated_parameter",
                "A parameter is repeated.",
            )]));
        }
        match name.as_str() {
            "from" | "to" => {
                if sortable_time(&value).is_none() {
                    problems.push((
                        if name == "from" { "from" } else { "to" },
                        BAD_VALUE,
                        "Use a time in UTC such as 2026-11-11T10:00:00Z.",
                    ));
                } else if name == "from" {
                    request.filter.from = Some(value);
                } else {
                    request.filter.to = Some(value);
                }
            }
            "category" => {
                for item in value.split(',').filter(|item| !item.is_empty()) {
                    match Category::from_name(item) {
                        Some(category) => {
                            if !request.filter.categories.contains(&category) {
                                request.filter.categories.push(category);
                            }
                        }
                        None => {
                            problems.push(("category", BAD_VALUE, "This is not a log category."));
                        }
                    }
                }
            }
            "level" => match level_from_name(&value) {
                Some(level) => request.filter.min_level = Some(level),
                None => problems.push(("level", BAD_VALUE, "This is not a log level.")),
            },
            "q" => {
                if value.chars().count() > MAX_TEXT_CHARS || value.chars().any(char::is_control) {
                    problems.push((
                        "q",
                        BAD_VALUE,
                        "The search text is too long or not plain text.",
                    ));
                } else if !value.is_empty() {
                    request.filter.text = Some(value);
                }
            }
            "offset" => match value.parse::<usize>() {
                Ok(offset) if offset <= MAX_OFFSET => request.offset = offset,
                _ => problems.push(("offset", BAD_VALUE, "The offset is too large.")),
            },
            "limit" => match value.parse::<usize>() {
                Ok(limit) if (1..=MAX_LIMIT).contains(&limit) => request.limit = limit,
                _ => problems.push(("limit", BAD_VALUE, "The limit is out of range.")),
            },
            "format" => match value.as_str() {
                "text" => request.format = ExportFormat::Text,
                "jsonl" => request.format = ExportFormat::JsonLines,
                _ => problems.push(("format", BAD_VALUE, "Use text or jsonl.")),
            },
            _ => problems.push((
                "query",
                "logs.unknown_parameter",
                "This parameter is not known.",
            )),
        }
        seen.push(name);
    }
    if problems.is_empty() {
        Ok(request)
    } else {
        Err(invalid(&problems))
    }
}

// ---- the history -------------------------------------------------------------------------------

fn entry_value(entry: &Entry) -> Value {
    let fields: Map<String, Value> = entry
        .fields
        .iter()
        .map(|(key, value)| (key.clone(), Value::String(value.clone())))
        .collect();
    json!({
        "seq": entry.seq,
        "time": entry.timestamp,
        "level": level_name(entry.level),
        "category": entry.category.name(),
        "message": entry.message,
        "fields": fields,
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PageBody {
    entries: Vec<Value>,
    /// Entries that matched, all of them when `complete`.
    total: u64,
    /// `false` when the time budget ended the read before the oldest file.
    complete: bool,
    /// Whether older entries follow.
    more: bool,
    offset: usize,
    limit: usize,
    /// `files` or `memory` (file output is off: only the recent entries are searched).
    source: &'static str,
    categories: Vec<&'static str>,
    levels: [&'static str; 5],
}

/// The recent entries in memory, when there are no files.
fn memory_page(buffer: &RecentBuffer, filter: &Filter, offset: usize, limit: usize) -> Page {
    let prepared = filter.prepared();
    let matching: Vec<Entry> = buffer
        .latest(usize::MAX)
        .iter()
        .rev()
        .filter(|entry| prepared.matches(entry))
        .map(|entry| query::redacted(Entry::clone(entry)))
        .collect();
    let total = matching.len() as u64;
    let entries: Vec<Entry> = matching.into_iter().skip(offset).take(limit).collect();
    let more = total > (offset + entries.len()) as u64;
    Page {
        entries,
        total,
        complete: true,
        more,
    }
}

/// The warnings and errors between `from` and `to`, newest first, as the validation report of a
/// reception carries them (task 310): time, level, category and the message scrubbed of serials,
/// addresses and secrets, without the fields. Entries of the security category are left out.
/// `None` when the logging system is not attached.
pub(crate) async fn problems_between(
    context: &ApiContext,
    from: SystemTime,
    to: SystemTime,
    limit: usize,
) -> Option<Vec<Value>> {
    let services = context.logs()?;
    let raw = format!(
        "from={}&to={}&level=warning&limit={limit}",
        format_time(from),
        format_time(to)
    );
    let request = parse_query(Some(&raw), true).ok()?;
    let page = match services.directory.clone() {
        Some(directory) => {
            let filter = request.filter;
            tokio::task::spawn_blocking(move || {
                query::search(&directory, &filter, 0, limit, READ_BUDGET)
            })
            .await
            .ok()?
            .ok()?
        }
        None => memory_page(&services.buffer, &request.filter, 0, limit),
    };
    Some(
        page.entries
            .iter()
            .map(|entry| {
                json!({
                    "time": entry.timestamp,
                    "level": level_name(entry.level),
                    "category": entry.category.name(),
                    "message": crate::validation_report::anonymize(&entry.message),
                })
            })
            .collect(),
    )
}

/// `GET /api/v1/logs`.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let hide = hides_security(&context, principal.as_ref().map(|p| &p.0));
    let request = parse_query(raw.as_deref(), hide)?;
    let (offset, limit) = (request.offset, request.limit);
    let (page, source) = match services.directory.clone() {
        Some(directory) => {
            let filter = request.filter;
            let page = tokio::task::spawn_blocking(move || {
                query::search(&directory, &filter, offset, limit, READ_BUDGET)
            })
            .await
            .map_err(|_| ApiFailure::api(ApiError::Internal))?
            .map_err(|error| internal(&error))?;
            (page, "files")
        }
        None => (
            memory_page(&services.buffer, &request.filter, offset, limit),
            "memory",
        ),
    };
    let body = PageBody {
        entries: page.entries.iter().map(entry_value).collect(),
        total: page.total,
        complete: page.complete,
        more: page.more,
        offset,
        limit,
        source,
        categories: Category::ALL.iter().map(|c| c.name()).collect(),
        levels: ["error", "warning", "information", "debug", "trace"],
    };
    Ok(json_response(StatusCode::OK, &body))
}

// ---- the export --------------------------------------------------------------------------------

fn file_stamp(time: SystemTime) -> String {
    format_time(time)
        .chars()
        .filter(|c| c.is_ascii_digit() || *c == 'T')
        .take(15)
        .collect()
}

fn download(content_type: &'static str, name: &str, bytes: Vec<u8>) -> Response {
    let mut response = Response::new(axum::body::Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static(content_type));
    if let Ok(value) = HeaderValue::from_str(&format!("attachment; filename=\"{name}\"")) {
        headers.insert(header::CONTENT_DISPOSITION, value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

/// `GET /api/v1/logs/export`: the matching entries, oldest first, as a download. The headers
/// `X-Log-Entries` and `X-Log-Truncated` say how many entries it holds and whether more matched.
pub(crate) async fn export(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let hide = hides_security(&context, principal.as_ref().map(|p| &p.0));
    let request = parse_query(raw.as_deref(), hide)?;
    let format = request.format;
    let exported = match services.directory.clone() {
        Some(directory) => {
            let filter = request.filter;
            tokio::task::spawn_blocking(move || {
                query::export(&directory, &filter, format, EXPORT_MAX_BYTES, READ_BUDGET)
            })
            .await
            .map_err(|_| ApiFailure::api(ApiError::Internal))?
            .map_err(|error| internal(&error))?
        }
        None => memory_export(&services.buffer, &request.filter, format),
    };
    let (content_type, extension) = match format {
        ExportFormat::Text => ("text/plain; charset=utf-8", "log"),
        ExportFormat::JsonLines => ("application/x-ndjson", "jsonl"),
    };
    let name = format!(
        "satwebreceiver-logs-{}.{extension}",
        file_stamp(SystemTime::now())
    );
    let mut response = download(content_type, &name, exported.bytes);
    let headers = response.headers_mut();
    headers.insert("x-log-entries", HeaderValue::from(exported.entries));
    headers.insert(
        "x-log-truncated",
        HeaderValue::from_static(if exported.truncated { "true" } else { "false" }),
    );
    Ok(response)
}

fn memory_export(buffer: &RecentBuffer, filter: &Filter, format: ExportFormat) -> query::Exported {
    let prepared = filter.prepared();
    let mut bytes = Vec::new();
    let mut entries = 0;
    let mut truncated = false;
    for entry in buffer.latest(usize::MAX) {
        if !prepared.matches(&entry) {
            continue;
        }
        let entry = query::redacted(Entry::clone(&entry));
        let line = match format {
            ExportFormat::Text => swr_logging::console_line(&entry),
            ExportFormat::JsonLines => swr_logging::json_line(&entry),
        };
        if bytes.len() + line.len() + 1 > EXPORT_MAX_BYTES {
            truncated = true;
            break;
        }
        bytes.extend_from_slice(line.as_bytes());
        bytes.push(b'\n');
        entries += 1;
    }
    query::Exported {
        bytes,
        entries,
        truncated,
    }
}

// ---- the diagnostic bundle -----------------------------------------------------------------------

/// A POSIX (ustar) archive, written by hand: the bundle is a handful of small files and a
/// dependency for it would not pay for itself.
mod tar {
    const BLOCK: usize = 512;

    fn octal(out: &mut [u8], value: u64) {
        let width = out.len() - 1;
        let text = format!("{value:0width$o}");
        out[..width].copy_from_slice(&text.as_bytes()[text.len() - width..]);
        out[width] = 0;
    }

    /// Appends one regular file.
    pub(super) fn append(archive: &mut Vec<u8>, name: &str, modified: u64, data: &[u8]) {
        let mut header = [0u8; BLOCK];
        let name = name.as_bytes();
        let length = name.len().min(100);
        header[..length].copy_from_slice(&name[..length]);
        header[100..107].copy_from_slice(b"0000644");
        header[108..115].copy_from_slice(b"0000000");
        header[116..123].copy_from_slice(b"0000000");
        octal(&mut header[124..136], data.len() as u64);
        octal(&mut header[136..148], modified);
        header[148..156].fill(b' ');
        header[156] = b'0';
        header[257..263].copy_from_slice(b"ustar\0");
        header[263..265].copy_from_slice(b"00");
        let checksum: u32 = header.iter().map(|b| u32::from(*b)).sum();
        let text = format!("{checksum:06o}");
        header[148..154].copy_from_slice(text.as_bytes());
        header[154] = 0;
        header[155] = b' ';
        archive.extend_from_slice(&header);
        archive.extend_from_slice(data);
        let padding = (BLOCK - data.len() % BLOCK) % BLOCK;
        archive.resize(archive.len() + padding, 0);
    }

    /// Ends the archive.
    pub(super) fn finish(archive: &mut Vec<u8>) {
        archive.resize(archive.len() + 2 * BLOCK, 0);
    }
}

/// Names (substrings) whose values never go into a bundle, whatever the schema says.
const SENSITIVE_KEYS: [&str; 6] = [
    "password",
    "passwd",
    "token",
    "secret",
    "api_key",
    "credential",
];

/// Prepares the configuration for a support request: the station record (its location is personal
/// data) becomes whether one is registered, the address of an alert channel (it can carry a token
/// in its path) becomes whether it is set, and any value under a sensitive name becomes whether
/// it is set. The schema marks the secrets (`mask_secrets`); this is the second barrier.
fn for_support(document: &mut Value) {
    if let Some(antenna) = document.get_mut("antenna").and_then(Value::as_object_mut)
        && let Some(station) = antenna.get_mut("station")
    {
        let registered = station.get("latitude").is_some_and(Value::is_number)
            && station.get("longitude").is_some_and(Value::is_number);
        *station = json!({ "registered": registered });
    }
    let channels = document
        .pointer_mut("/alerts/channels")
        .and_then(Value::as_object_mut);
    for channel in channels.into_iter().flat_map(|map| map.values_mut()) {
        // The address of the webhook, the chat of Telegram, the SMTP server and the addresses of the
        // e-mail name where the alerts go.
        for key in ["url", "chatId", "topic", "host", "username", "from", "to"] {
            if let Some(value) = channel.get_mut(key) {
                let set =
                    value.is_string() || value.as_array().is_some_and(|list| !list.is_empty());
                *value = json!({ "set": set });
            }
        }
    }
    strip_sensitive(document);
}

fn strip_sensitive(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, inner) in map.iter_mut() {
                let lower = key.to_ascii_lowercase().replace(['-', '_'], "");
                if SENSITIVE_KEYS
                    .iter()
                    .any(|name| lower.contains(&name.replace('_', "")))
                {
                    let set = !(inner.is_null()
                        || inner.as_str() == Some("")
                        || inner.get("set") == Some(&Value::Bool(false)));
                    *inner = json!({ "set": set });
                } else {
                    strip_sensitive(inner);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(strip_sensitive),
        _ => {}
    }
}

const BUNDLE_README: &str = "SatWebReceiver diagnostic bundle\n\
\n\
info.json    version, build, platform and performance profile\n\
config.json  the effective configuration; every secret is replaced by whether it is set\n\
logs.jsonl   the most recent log entries, oldest first, one JSON object per line\n\
\n\
The bundle holds no password, token or key. Look through it before sharing it: paths and names\n\
of devices in the log entries belong to this installation.\n";

/// The newest entries the bundle holds, oldest first, and whether the whole history was read.
async fn bundle_entries(
    services: &LogServices,
    filter: &Filter,
) -> Result<(Vec<Entry>, bool), ApiFailure> {
    if let Some(directory) = services.directory.clone() {
        let filter = filter.clone();
        return tokio::task::spawn_blocking(move || {
            query::latest(&directory, &filter, BUNDLE_ENTRIES, READ_BUDGET)
        })
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?
        .map_err(|error| internal(&error));
    }
    let prepared = filter.prepared();
    let all: Vec<Entry> = services
        .buffer
        .latest(BUNDLE_ENTRIES)
        .iter()
        .filter(|entry| prepared.matches(entry))
        .map(|entry| query::redacted(Entry::clone(entry)))
        .collect();
    Ok((all, true))
}

/// `GET /api/v1/logs/bundle`: the diagnostic bundle.
pub(crate) async fn bundle(
    State(context): State<ApiContext>,
    principal: Option<Extension<Principal>>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let hide = hides_security(&context, principal.as_ref().map(|p| &p.0));
    let filter = Filter {
        hide_security: hide,
        ..Filter::default()
    };
    let (entries, complete) = bundle_entries(services, &filter).await?;
    let now = SystemTime::now();
    let configuration = match crate::config::manager(&context) {
        Ok(manager) => {
            let mut document = crate::config::current_document(manager)?;
            crate::config::mask_secrets(&mut document, &swr_config::fields());
            for_support(&mut document);
            document
        }
        Err(_) => json!({ "available": false }),
    };
    let info = json!({
        "generatedAt": format_time(now),
        "system": context.system_info(),
        "platform": crate::platform::PlatformBody::new(context.platform()),
        "logs": {
            "entries": entries.len(),
            "complete": complete,
            "securityIncluded": !hide,
        },
    });
    let mut logs = String::new();
    for entry in &entries {
        logs.push_str(&swr_logging::json_line(entry));
        logs.push('\n');
    }
    let modified = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let pretty = |value: &Value| serde_json::to_vec_pretty(value).unwrap_or_default();
    let mut archive = Vec::new();
    tar::append(
        &mut archive,
        "README.txt",
        modified,
        BUNDLE_README.as_bytes(),
    );
    tar::append(&mut archive, "info.json", modified, &pretty(&info));
    tar::append(
        &mut archive,
        "config.json",
        modified,
        &pretty(&configuration),
    );
    tar::append(&mut archive, "logs.jsonl", modified, logs.as_bytes());
    tar::finish(&mut archive);
    let name = format!("satwebreceiver-diagnostics-{}.tar", file_stamp(now));
    swr_logging::system!(
        info,
        entries = entries.len(),
        "a diagnostic bundle was generated"
    );
    Ok(download("application/x-tar", &name, archive))
}

// ---- the intake of the interface's errors --------------------------------------------------------

/// A report of the interface.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Report {
    level: String,
    message: String,
    #[serde(default)]
    component: Option<String>,
    #[serde(default)]
    detail: Option<String>,
    #[serde(default)]
    url: Option<String>,
}

/// The text without control characters (a report cannot add lines to the console) and with the
/// value after a sensitive name (`token=...`, `"password": "..."`) replaced by the marker.
pub(crate) fn scrub(text: &str) -> String {
    const NAMES: [&str; 6] = [
        "password",
        "passwd",
        "token",
        "secret",
        "api_key",
        "credential",
    ];
    let plain: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let lower = plain.to_ascii_lowercase();
    let mut out = String::with_capacity(plain.len());
    let mut at = 0;
    while at < plain.len() {
        let hit = NAMES
            .iter()
            .filter_map(|name| lower[at..].find(name).map(|i| (at + i, name.len())))
            .min();
        let Some((start, length)) = hit else {
            out.push_str(&plain[at..]);
            break;
        };
        let after = start + length;
        out.push_str(&plain[at..after]);
        let rest = &plain[after..];
        let trimmed = rest.trim_start_matches(['"', '\'', ' ']);
        let skipped = rest.len() - trimmed.len();
        if let Some(value) = trimmed.strip_prefix(['=', ':']) {
            let value = value.trim_start_matches([' ', '"', '\'']);
            let consumed_prefix = rest.len() - value.len();
            let end = value
                .find(|c: char| c.is_whitespace() || matches!(c, '&' | ',' | ';' | '"' | '\''))
                .unwrap_or(value.len());
            out.push_str(&rest[..consumed_prefix]);
            out.push_str(swr_core::REDACTED);
            at = after + consumed_prefix + end;
        } else {
            out.push_str(&rest[..skipped]);
            at = after + skipped;
        }
    }
    out
}

/// An address without its query and fragment (they may carry a token).
fn bare_url(url: &str) -> &str {
    url.split(['?', '#']).next().unwrap_or_default()
}

/// `POST /api/v1/logs/frontend`: `204`, or `429 logs.report_rate_limited` past the limit.
pub(crate) async fn frontend(
    State(context): State<ApiContext>,
    JsonBody(report): JsonBody<Report>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let mut problems: Vec<(&str, &'static str, &str)> = Vec::new();
    if !matches!(report.level.as_str(), "error" | "warning" | "information") {
        problems.push(("level", BAD_VALUE, "Use error, warning or information."));
    }
    if report.message.trim().is_empty() || report.message.chars().count() > MAX_REPORT_MESSAGE {
        problems.push(("message", BAD_VALUE, "The message is empty or too long."));
    }
    let too_long = |value: &Option<String>, max: usize| {
        value.as_ref().is_some_and(|v| v.chars().count() > max)
    };
    if too_long(&report.component, MAX_REPORT_COMPONENT) {
        problems.push(("component", BAD_VALUE, "The component name is too long."));
    }
    if too_long(&report.detail, MAX_REPORT_DETAIL) {
        problems.push(("detail", BAD_VALUE, "The detail is too long."));
    }
    if too_long(&report.url, MAX_REPORT_URL) {
        problems.push(("url", BAD_VALUE, "The address is too long."));
    }
    if !problems.is_empty() {
        return Err(invalid(&problems));
    }
    let allowed = services
        .intake
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take(Instant::now());
    if !allowed {
        return Err(ApiFailure::from(swr_core::Error::new(
            "logs",
            "logs.report_rate_limited",
            ErrorClass::ResourceLimitExceeded,
            "Too many reports of the interface; wait a moment.",
        )));
    }
    let message = scrub(&report.message);
    let component = scrub(report.component.as_deref().unwrap_or_default());
    let detail = scrub(report.detail.as_deref().unwrap_or_default());
    let url = scrub(bare_url(report.url.as_deref().unwrap_or_default()));
    match report.level.as_str() {
        "error" => {
            swr_logging::frontend!(error, component = %component, url = %url, detail = %detail, "{message}");
        }
        "warning" => {
            swr_logging::frontend!(warn, component = %component, url = %url, detail = %detail, "{message}");
        }
        _ => {
            swr_logging::frontend!(info, component = %component, url = %url, detail = %detail, "{message}");
        }
    }
    Ok(StatusCode::NO_CONTENT.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_limits_the_reports_and_opens_again() {
        let start = Instant::now();
        let mut intake = Intake {
            started: start,
            accepted: 0,
        };
        for _ in 0..INTAKE_LIMIT {
            assert!(intake.take(start));
        }
        assert!(!intake.take(start));
        assert!(intake.take(start + INTAKE_WINDOW));
    }

    #[test]
    fn secrets_and_control_characters_are_scrubbed_from_a_report() {
        assert_eq!(scrub("a\nb\u{0}c"), "a b c");
        assert_eq!(scrub("GET /x?token=abc&y=1"), "GET /x?token=[redacted]&y=1");
        assert_eq!(
            scrub(r#"{"password": "hunter2", "n": 1}"#),
            r#"{"password": "[redacted]", "n": 1}"#
        );
        assert_eq!(
            scrub("Password: hunter2 and more"),
            "Password: [redacted] and more"
        );
        assert_eq!(scrub("the token was refreshed"), "the token was refreshed");
        assert_eq!(scrub("plain text"), "plain text");
        assert!(!scrub("api_key=AAAA secret=BBBB").contains("AAAA"));
        assert!(!scrub("api_key=AAAA secret=BBBB").contains("BBBB"));
        assert_eq!(bare_url("/images?token=abc#x"), "/images");
    }

    #[test]
    fn the_query_is_parsed_and_checked() {
        let ok = parse_query(
            Some("from=2026-11-11T10%3A00%3A00Z&category=SDR,Image&level=warning&q=open+device&offset=10&limit=50&format=text"),
            true,
        )
        .unwrap_or_else(|_| panic!("valid"));
        assert_eq!(ok.filter.categories, [Category::Sdr, Category::Image]);
        assert_eq!(ok.filter.text.as_deref(), Some("open device"));
        assert_eq!((ok.offset, ok.limit), (10, 50));
        assert_eq!(ok.format, ExportFormat::Text);
        assert!(ok.filter.hide_security);
        for bad in [
            "from=yesterday",
            "category=Nope",
            "level=loud",
            "limit=0",
            "limit=100000",
            "offset=999999",
            "format=xml",
            "other=1",
            "limit=1&limit=2",
            "q=%00",
        ] {
            assert!(parse_query(Some(bad), false).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_configuration_for_support_has_no_secret_and_no_station_location() {
        let mut document = json!({
            "antenna": { "station": { "name": "Home", "latitude": -23.55, "longitude": -46.63 }, "other": 1 },
            "network": { "port": 8787, "adminPassword": "hunter2", "nested": [{ "apiKey": "k-123", "keep": true }] },
            "auth": { "session_token": "abc", "secret": { "set": false } },
            "alerts": { "channels": { "webhook": { "enabled": true, "url": "https://h.example/T0/B1" }, "telegram": { "enabled": true, "chatId": "-1009988" }, "ntfy": { "enabled": true, "url": "https://n.example", "topic": "secrettopic77" }, "email": { "enabled": true, "host": "smtp.private77", "username": "mailuser77", "from": "from77@x.example", "to": ["to77@x.example"] } } },
        });
        for_support(&mut document);
        let text = document.to_string();
        for leaked in [
            "hunter2",
            "k-123",
            "abc",
            "23.55",
            "46.63",
            "Home",
            "h.example",
            "T0/B1",
            "1009988",
            "secrettopic77",
            "n.example",
            "private77",
            "mailuser77",
            "from77",
            "to77",
        ] {
            assert!(!text.contains(leaked), "{leaked} in {text}");
        }
        assert_eq!(
            document["antenna"]["station"],
            json!({ "registered": true })
        );
        assert_eq!(document["network"]["adminPassword"], json!({ "set": true }));
        assert_eq!(document["auth"]["secret"], json!({ "set": false }));
        assert_eq!(document["network"]["port"], 8787);
        assert_eq!(document["network"]["nested"][0]["keep"], true);
    }

    #[test]
    fn the_archive_is_a_valid_tar() {
        let mut archive = Vec::new();
        tar::append(&mut archive, "a.txt", 1_700_000_000, b"hello");
        tar::append(&mut archive, "b.txt", 1_700_000_000, &[7u8; 600]);
        tar::finish(&mut archive);
        assert_eq!(archive.len() % 512, 0);
        // First header: name, size and a checksum that matches the header.
        let header = &archive[..512];
        assert_eq!(&header[..5], b"a.txt");
        assert_eq!(&header[124..135], b"00000000005");
        let stored =
            u32::from_str_radix(std::str::from_utf8(&header[148..154]).unwrap(), 8).unwrap();
        let mut blank = header.to_vec();
        blank[148..156].fill(b' ');
        assert_eq!(stored, blank.iter().map(|b| u32::from(*b)).sum::<u32>());
        assert_eq!(&archive[512..517], b"hello");
        // The second header follows the padded data of the first.
        assert_eq!(&archive[1024..1029], b"b.txt");
        assert_eq!(&archive[1024 + 512..1024 + 512 + 600], &[7u8; 600][..]);
        assert!(archive[archive.len() - 1024..].iter().all(|b| *b == 0));
    }
}
