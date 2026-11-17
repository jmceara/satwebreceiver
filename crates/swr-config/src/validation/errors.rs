// SPDX-License-Identifier: GPL-3.0-or-later

//! The result of validating a document: one issue per offending field, each with the JSON path,
//! a stable code, the parameters of the rule and a severity. The backend produces no translated
//! text (`docs/modules/swr-config.md#validation-issue-codes`).

use serde::Serialize;
use serde_json::{Map, Value};

/// Most issues kept in one report; further ones are counted as truncation. An error is never
/// lost: [`ValidationReport::has_errors`] stays accurate after the limit.
pub const MAX_ISSUES: usize = 100;

/// Stable issue codes (never renumbered, never reused).
pub mod code {
    /// The text is not valid JSON.
    pub const MALFORMED_JSON: &str = "config.malformed_json";
    /// The document is larger than the limit.
    pub const DOCUMENT_TOO_LARGE: &str = "config.document_too_large";
    /// A value has the wrong JSON type.
    pub const INVALID_TYPE: &str = "config.invalid_type";
    /// A key is not part of the schema.
    pub const UNKNOWN_KEY: &str = "config.unknown_key";
    /// The schema version is not the supported one.
    pub const UNSUPPORTED_VERSION: &str = "config.unsupported_schema_version";
    /// A number is outside its limits.
    pub const OUT_OF_RANGE: &str = "config.out_of_range";
    /// A text is not one of the accepted values.
    pub const NOT_ALLOWED_VALUE: &str = "config.not_allowed_value";
    /// A text is longer than its limit.
    pub const TOO_LONG: &str = "config.too_long";
    /// A list has more entries than its limit.
    pub const TOO_MANY_ITEMS: &str = "config.too_many_items";
    /// A text does not have the required format.
    pub const INVALID_FORMAT: &str = "config.invalid_format";
    /// A path has a `..` component.
    pub const PATH_TRAVERSAL: &str = "config.path_traversal";
    /// A path is not normalized (it has a `.` component).
    pub const PATH_NOT_NORMALIZED: &str = "config.path_not_normalized";
    /// A path is not absolute.
    pub const PATH_NOT_ABSOLUTE: &str = "config.path_not_absolute";
    /// A path names a location that cannot be used.
    pub const PATH_FORBIDDEN: &str = "config.path_forbidden";
    /// A non-local listening address needs the explicit opt-in.
    pub const REMOTE_REQUIRES_OPT_IN: &str = "config.remote_requires_opt_in";
    /// Remote access is on but no client network is allowed.
    pub const NO_CLIENT_NETWORKS: &str = "config.no_client_networks";
    /// A warning threshold is not reached before the critical one.
    pub const THRESHOLD_ORDER: &str = "config.threshold_order";
    /// An identifier appears twice in a list.
    pub const DUPLICATE_ENTRY: &str = "config.duplicate_entry";
    /// A reference names an entry that does not exist.
    pub const UNKNOWN_REFERENCE: &str = "config.unknown_reference";
    /// A number must be a power of two.
    pub const NOT_POWER_OF_TWO: &str = "config.not_power_of_two";
    /// The value names something that does not exist in this version.
    pub const NOT_IMPLEMENTED: &str = "config.not_implemented";
    /// The option must have a value in this combination of options.
    pub const REQUIRED: &str = "config.required";
    /// Two retention policies select the same files with the same kind of criterion.
    pub const RETENTION_CONFLICT: &str = "config.retention_conflict";
    /// A retention policy is created disabled and enabled only after its preview.
    pub const RETENTION_ENABLE_REQUIRES_PREVIEW: &str = "config.retention_enable_requires_preview";
}

/// Every issue code, in documentation order.
pub const ISSUE_CODES: &[&str] = &[
    code::MALFORMED_JSON,
    code::DOCUMENT_TOO_LARGE,
    code::INVALID_TYPE,
    code::UNKNOWN_KEY,
    code::UNSUPPORTED_VERSION,
    code::OUT_OF_RANGE,
    code::NOT_ALLOWED_VALUE,
    code::TOO_LONG,
    code::TOO_MANY_ITEMS,
    code::INVALID_FORMAT,
    code::PATH_TRAVERSAL,
    code::PATH_NOT_NORMALIZED,
    code::PATH_NOT_ABSOLUTE,
    code::PATH_FORBIDDEN,
    code::REMOTE_REQUIRES_OPT_IN,
    code::NO_CLIENT_NETWORKS,
    code::THRESHOLD_ORDER,
    code::DUPLICATE_ENTRY,
    code::UNKNOWN_REFERENCE,
    code::NOT_POWER_OF_TWO,
    code::NOT_IMPLEMENTED,
    code::REQUIRED,
    code::RETENTION_CONFLICT,
    code::RETENTION_ENABLE_REQUIRES_PREVIEW,
];

/// Whether an issue blocks the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueSeverity {
    /// The document is rejected.
    Error,
    /// The document is accepted; the caller is told.
    Warning,
}

/// One problem of a document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationIssue {
    /// JSON path of the field, `section.option` or `section.option[index]`; empty for the document.
    pub path: String,
    /// Stable code, see [`code`].
    pub code: &'static str,
    /// Parameters of the rule (limits, allowed values). Never the offending value.
    pub params: Map<String, Value>,
    /// Severity.
    pub severity: IssueSeverity,
}

impl ValidationIssue {
    /// An error at `path`.
    #[must_use]
    pub fn error(path: impl Into<String>, code: &'static str) -> Self {
        Self::new(path.into(), code, IssueSeverity::Error)
    }

    /// A warning at `path`.
    #[must_use]
    pub fn warning(path: impl Into<String>, code: &'static str) -> Self {
        Self::new(path.into(), code, IssueSeverity::Warning)
    }

    fn new(path: String, code: &'static str, severity: IssueSeverity) -> Self {
        Self {
            path,
            code,
            params: Map::new(),
            severity,
        }
    }

    /// Adds a parameter of the rule.
    #[must_use]
    pub fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.params.insert(name.to_owned(), value.into());
        self
    }

    /// Whether the issue blocks the document.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.severity == IssueSeverity::Error
    }

    /// The parameters as compact JSON text, for logs and messages.
    #[must_use]
    pub fn params_text(&self) -> String {
        Value::Object(self.params.clone()).to_string()
    }

    /// Short English sentence for logs and for the `message` of the API error; the interface
    /// translates by `code`.
    #[must_use]
    pub fn message(&self) -> &'static str {
        match self.code {
            code::MALFORMED_JSON => "The text is not valid JSON.",
            code::DOCUMENT_TOO_LARGE => "The document is larger than the limit.",
            code::INVALID_TYPE => "The value has the wrong type.",
            code::UNKNOWN_KEY => "The key is not part of the configuration.",
            code::UNSUPPORTED_VERSION => "The schema version is not supported.",
            code::OUT_OF_RANGE => "The number is outside the accepted range.",
            code::NOT_ALLOWED_VALUE => "The value is not one of the accepted values.",
            code::TOO_LONG => "The text is longer than the limit.",
            code::TOO_MANY_ITEMS => "The list has more entries than the limit.",
            code::INVALID_FORMAT => "The value does not have the required format.",
            code::PATH_TRAVERSAL => "The path must not contain `..`.",
            code::PATH_NOT_NORMALIZED => "The path must not contain `.` components.",
            code::PATH_NOT_ABSOLUTE => "The path must be absolute.",
            code::PATH_FORBIDDEN => "The path names a location that cannot be used.",
            code::REMOTE_REQUIRES_OPT_IN => {
                "A listening address that is not local needs remote access to be enabled."
            }
            code::NO_CLIENT_NETWORKS => "No client network is allowed, so nobody is served.",
            code::THRESHOLD_ORDER => {
                "The warning threshold must be reached before the critical one."
            }
            code::DUPLICATE_ENTRY => "The identifier is used more than once.",
            code::UNKNOWN_REFERENCE => "The reference names an entry that does not exist.",
            code::NOT_POWER_OF_TWO => "The number must be a power of two.",
            code::NOT_IMPLEMENTED => "This choice is not available in this version.",
            code::REQUIRED => "This field is required for this choice.",
            code::RETENTION_CONFLICT => {
                "Another retention policy selects the same files with the same kind of limit."
            }
            code::RETENTION_ENABLE_REQUIRES_PREVIEW => {
                "A retention policy is enabled only after its preview is confirmed."
            }
            _ => "The value is not valid.",
        }
    }
}

/// The issues found in one document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ValidationReport {
    issues: Vec<ValidationIssue>,
    truncated: bool,
    #[serde(skip)]
    has_errors: bool,
}

impl ValidationReport {
    /// An empty report.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an issue, up to [`MAX_ISSUES`].
    pub fn push(&mut self, issue: ValidationIssue) {
        self.has_errors |= issue.is_error();
        if self.issues.len() < MAX_ISSUES {
            self.issues.push(issue);
        } else {
            self.truncated = true;
        }
    }

    /// Whether at least one error was found, even when it was not stored.
    #[must_use]
    pub fn has_errors(&self) -> bool {
        self.has_errors
    }

    /// Every stored issue, in the order found.
    #[must_use]
    pub fn issues(&self) -> &[ValidationIssue] {
        &self.issues
    }

    /// The stored errors.
    pub fn errors(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues.iter().filter(|i| i.is_error())
    }

    /// The stored warnings.
    pub fn warnings(&self) -> impl Iterator<Item = &ValidationIssue> {
        self.issues.iter().filter(|i| !i.is_error())
    }

    /// Whether issues beyond [`MAX_ISSUES`] were dropped.
    #[must_use]
    pub fn is_truncated(&self) -> bool {
        self.truncated
    }

    /// The first stored issue with the given path.
    #[must_use]
    pub fn at(&self, path: &str) -> Option<&ValidationIssue> {
        self.issues.iter().find(|i| i.path == path)
    }

    /// Consumes the report, giving the stored warnings.
    #[must_use]
    pub fn into_warnings(self) -> Vec<ValidationIssue> {
        self.issues.into_iter().filter(|i| !i.is_error()).collect()
    }

    /// One entry per stored error for logs and messages: path, code and parameters.
    #[must_use]
    pub fn summary(&self, limit: usize) -> String {
        let mut lines: Vec<String> = self
            .errors()
            .take(limit)
            .map(|issue| {
                let params = if issue.params.is_empty() {
                    String::new()
                } else {
                    format!(" {}", issue.params_text())
                };
                format!("`{}`: {}{params}", issue.path, issue.code)
            })
            .collect();
        let more = self.errors().count().saturating_sub(limit);
        if more > 0 {
            lines.push(format!("and {more} more"));
        }
        lines.join("; ")
    }
}

/// Name of the JSON type of a value, for `config.invalid_type`.
pub(crate) fn json_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// An `invalid_type` error naming the expected and the found type.
pub(crate) fn wrong_type(path: &str, expected: &str, found: &Value) -> ValidationIssue {
    ValidationIssue::error(path, code::INVALID_TYPE)
        .with("expected", expected)
        .with("found", json_type(found))
}
