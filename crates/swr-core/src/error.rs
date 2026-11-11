// SPDX-License-Identifier: GPL-3.0-or-later

//! The common error model (`docs/architecture/core-concepts.md#error-model`).
//!
//! Every error that leaves a module converts into [`Error`]. The crate knows nothing about HTTP:
//! the Web API maps each [`ErrorClass`] to a status.

use std::error::Error as StdError;
use std::fmt;

/// Class of an error; the only thing the API maps to a status. Names are a stable contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorClass {
    /// The input is not valid.
    InvalidInput,
    /// The requested thing does not exist.
    NotFound,
    /// The request conflicts with the current state.
    Conflict,
    /// The caller is not allowed to do this.
    NotPermitted,
    /// The caller is not authenticated.
    NotAuthenticated,
    /// The feature does not exist yet in this version.
    NotImplemented,
    /// The hardware or platform does not support this.
    Unsupported,
    /// Try again later.
    TemporarilyUnavailable,
    /// A configured or hard limit was exceeded.
    ResourceLimitExceeded,
    /// Unexpected failure.
    Internal,
}

impl ErrorClass {
    /// Every class.
    pub const ALL: [Self; 10] = [
        Self::InvalidInput,
        Self::NotFound,
        Self::Conflict,
        Self::NotPermitted,
        Self::NotAuthenticated,
        Self::NotImplemented,
        Self::Unsupported,
        Self::TemporarilyUnavailable,
        Self::ResourceLimitExceeded,
        Self::Internal,
    ];

    /// Machine-readable name, identical in every language.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid_input",
            Self::NotFound => "not_found",
            Self::Conflict => "conflict",
            Self::NotPermitted => "not_permitted",
            Self::NotAuthenticated => "not_authenticated",
            Self::NotImplemented => "not_implemented",
            Self::Unsupported => "unsupported",
            Self::TemporarilyUnavailable => "temporarily_unavailable",
            Self::ResourceLimitExceeded => "resource_limit_exceeded",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validation problem of one input field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldError {
    /// Name of the field.
    pub field: String,
    /// Error code of the field problem.
    pub code: &'static str,
    /// Safe message.
    pub message: String,
}

/// Whether `code` has the form `<module>.<snake_case_name>` for the given module.
#[must_use]
pub fn is_valid_code(module: &str, code: &str) -> bool {
    let Some(name) = code
        .strip_prefix(module)
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return false;
    };
    name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// The common error.
///
/// `Display` is the safe operator message only. The internal detail and the cause chain are
/// reachable through [`Error::log_detail`], for the log.
pub struct Error {
    module: &'static str,
    code: &'static str,
    class: ErrorClass,
    message: String,
    detail: Option<String>,
    fields: Vec<FieldError>,
    retry_after_seconds: Option<u32>,
    source: Option<Box<dyn StdError + Send + Sync>>,
}

impl Error {
    /// Creates an error. `message` is shown to the operator: it must contain no path, internal
    /// identifier or secret. `code` must be `<module>.<snake_case_name>` and never reused.
    #[must_use]
    pub fn new(
        module: &'static str,
        code: &'static str,
        class: ErrorClass,
        message: impl Into<String>,
    ) -> Self {
        debug_assert!(is_valid_code(module, code), "invalid error code {code}");
        Self {
            module,
            code,
            class,
            message: message.into(),
            detail: None,
            fields: Vec::new(),
            retry_after_seconds: None,
            source: None,
        }
    }

    /// Tells the caller how long to wait before trying again, when that is known. Meaningful for
    /// the `TemporarilyUnavailable` and `ResourceLimitExceeded` classes.
    #[must_use]
    pub fn with_retry_after_seconds(mut self, seconds: u32) -> Self {
        self.retry_after_seconds = Some(seconds);
        self
    }

    /// Adds internal detail, for the log only.
    #[must_use]
    pub fn with_detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Adds the underlying cause, kept in the chain for the log only.
    #[must_use]
    pub fn with_source(mut self, source: impl StdError + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(source));
        self
    }

    /// Adds a field validation problem.
    #[must_use]
    pub fn with_field(mut self, field: FieldError) -> Self {
        self.fields.push(field);
        self
    }

    /// Module of origin.
    #[must_use]
    pub fn module(&self) -> &'static str {
        self.module
    }

    /// Stable machine-readable code.
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }

    /// Class.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        self.class
    }

    /// Safe message for the operator.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }

    /// Field validation problems.
    #[must_use]
    pub fn fields(&self) -> &[FieldError] {
        &self.fields
    }

    /// Seconds to wait before trying again, when known.
    #[must_use]
    pub fn retry_after_seconds(&self) -> Option<u32> {
        self.retry_after_seconds
    }

    /// Internal detail, if any. For the log only.
    #[must_use]
    pub fn detail(&self) -> Option<&str> {
        self.detail.as_deref()
    }

    /// Texts of the cause chain, outermost first. For the log only.
    #[must_use]
    pub fn causes(&self) -> Vec<String> {
        let mut causes = Vec::new();
        let mut next: Option<&(dyn StdError + 'static)> = self
            .source
            .as_deref()
            .map(|e| e as &(dyn StdError + 'static));
        while let Some(cause) = next {
            causes.push(cause.to_string());
            next = cause.source();
        }
        causes
    }

    /// Everything the log needs: code, module, safe message, detail and cause chain.
    #[must_use]
    pub fn log_detail(&self) -> String {
        let mut text = format!("{} [{}]: {}", self.code, self.module, self.message);
        if let Some(detail) = &self.detail {
            text.push_str("; detail: ");
            text.push_str(detail);
        }
        for cause in self.causes() {
            text.push_str("; caused by: ");
            text.push_str(&cause);
        }
        text
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl fmt::Debug for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Error")
            .field("code", &self.code)
            .field("class", &self.class)
            .field("module", &self.module)
            .field("message", &self.message)
            .field("detail", &self.detail)
            .field("fields", &self.fields)
            .field("causes", &self.causes())
            .finish_non_exhaustive()
    }
}

impl StdError for Error {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.source
            .as_deref()
            .map(|e| e as &(dyn StdError + 'static))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    #[test]
    fn every_class_has_a_unique_snake_case_name() {
        let mut names: Vec<_> = ErrorClass::ALL.iter().map(|c| c.as_str()).collect();
        assert_eq!(names.len(), 10);
        for name in &names {
            assert!(is_valid_code("x", &format!("x.{name}")), "{name}");
        }
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), 10);
        assert_eq!(ErrorClass::NotImplemented.to_string(), "not_implemented");
    }

    #[test]
    fn code_format() {
        assert!(is_valid_code("config", "config.invalid_value"));
        assert!(is_valid_code("sdr", "sdr.device_busy2"));
        assert!(!is_valid_code("config", "storage.invalid_value"));
        assert!(!is_valid_code("config", "config."));
        assert!(!is_valid_code("config", "config.Invalid"));
        assert!(!is_valid_code("config", "config.2fast"));
        assert!(!is_valid_code("config", "configx.name"));
    }

    #[test]
    fn operator_message_never_contains_the_internal_detail() {
        let io_error = io::Error::new(io::ErrorKind::NotFound, "no such file /secret/path/data.db");
        let error = Error::new(
            "storage",
            "storage.read_failed",
            ErrorClass::Internal,
            "Stored data could not be read.",
        )
        .with_detail("opening /secret/path/data.db")
        .with_source(io_error);
        let shown = error.to_string();
        assert_eq!(shown, "Stored data could not be read.");
        assert!(!shown.contains("/secret"));
        assert!(!format!("{:?}", error.message()).contains("/secret"));
        let log = error.log_detail();
        assert!(log.contains("/secret/path/data.db"));
        assert!(log.starts_with("storage.read_failed [storage]:"));
    }

    #[test]
    fn cause_chain_is_preserved_outermost_first() {
        #[derive(Debug)]
        struct Outer(io::Error);
        impl fmt::Display for Outer {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("outer")
            }
        }
        impl StdError for Outer {
            fn source(&self) -> Option<&(dyn StdError + 'static)> {
                Some(&self.0)
            }
        }
        let error = Error::new("core", "core.test", ErrorClass::Internal, "x")
            .with_source(Outer(io::Error::other("inner")));
        assert_eq!(error.causes(), ["outer", "inner"]);
        assert!(StdError::source(&error).is_some());
    }

    #[test]
    fn retry_after_is_absent_unless_given() {
        let error = Error::new("core", "core.busy", ErrorClass::TemporarilyUnavailable, "x");
        assert_eq!(error.retry_after_seconds(), None);
        assert_eq!(
            error.with_retry_after_seconds(5).retry_after_seconds(),
            Some(5)
        );
    }

    #[test]
    fn fields_are_kept_for_input_validation() {
        let error = Error::new(
            "config",
            "config.invalid_value",
            ErrorClass::InvalidInput,
            "x",
        )
        .with_field(FieldError {
            field: "sampleRateSps".to_owned(),
            code: "config.out_of_range",
            message: "Out of range.".to_owned(),
        });
        assert_eq!(error.class(), ErrorClass::InvalidInput);
        assert_eq!(error.fields().len(), 1);
        assert_eq!(error.module(), "config");
        assert_eq!(error.code(), "config.invalid_value");
    }
}
