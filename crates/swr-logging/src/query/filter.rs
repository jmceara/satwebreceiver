// SPDX-License-Identifier: GPL-3.0-or-later

//! The filter shared by the history query, the export and the live stream, and the parsing of a
//! stored line back into an [`Entry`].

use tracing::Level;

use crate::Category;
use crate::buffer::{
    Entry, MAX_FIELD_CHARS, MAX_FIELDS, MAX_MESSAGE_CHARS, level_from_name, truncate,
};
use crate::layer::is_sensitive_name;
use swr_core::REDACTED;

/// Longest search text accepted, in characters.
pub const MAX_TEXT_CHARS: usize = 128;

/// Selection of entries. Every part that is set must match.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Filter {
    /// Oldest time, inclusive (RFC 3339 in UTC, `Z`).
    pub from: Option<String>,
    /// Newest time, inclusive (RFC 3339 in UTC, `Z`).
    pub to: Option<String>,
    /// Categories wanted; empty means every category.
    pub categories: Vec<Category>,
    /// Least severe level wanted: `warning` selects errors and warnings.
    pub min_level: Option<Level>,
    /// Words that must all appear, each in the message, a field name or a field value
    /// (case-insensitive, separated by white space).
    pub text: Option<String>,
    /// Leaves the `Security` category out (the reader does not hold `logs.security`).
    pub hide_security: bool,
}

/// A time in a form that orders as text: `YYYY-MM-DDTHH:MM:SS.fffffffff`, or `None` when the text
/// is not an RFC 3339 time in UTC.
#[must_use]
pub fn sortable_time(time: &str) -> Option<String> {
    let bytes = time.as_bytes();
    if bytes.len() < 20 || !time.is_ascii() || bytes[bytes.len() - 1] != b'Z' {
        return None;
    }
    let digits_at = |range: std::ops::Range<usize>| bytes[range].iter().all(u8::is_ascii_digit);
    let shape = digits_at(0..4)
        && bytes[4] == b'-'
        && digits_at(5..7)
        && bytes[7] == b'-'
        && digits_at(8..10)
        && matches!(bytes[10], b'T' | b't')
        && digits_at(11..13)
        && bytes[13] == b':'
        && digits_at(14..16)
        && bytes[16] == b':'
        && digits_at(17..19);
    if !shape {
        return None;
    }
    let rest = &time[19..time.len() - 1];
    let fraction = match rest.strip_prefix('.') {
        Some(digits)
            if !digits.is_empty()
                && digits.len() <= 9
                && digits.bytes().all(|b| b.is_ascii_digit()) =>
        {
            digits
        }
        None if rest.is_empty() => "",
        _ => return None,
    };
    let mut out = String::with_capacity(29);
    out.push_str(&time[..10]);
    out.push('T');
    out.push_str(&time[11..19]);
    out.push('.');
    out.push_str(fraction);
    for _ in fraction.len()..9 {
        out.push('0');
    }
    Some(out)
}

impl Filter {
    /// A filter whose time bounds and search text are prepared once for many [`Filter::matches`]
    /// calls.
    #[must_use]
    pub fn prepared(&self) -> Prepared {
        Prepared {
            filter: self.clone(),
            from: self.from.as_deref().and_then(sortable_time),
            to: self.to.as_deref().and_then(sortable_time),
            terms: self
                .text
                .as_deref()
                .map(|text| text.split_whitespace().map(str::to_lowercase).collect())
                .unwrap_or_default(),
        }
    }

    /// Whether `entry` is selected.
    #[must_use]
    pub fn matches(&self, entry: &Entry) -> bool {
        self.prepared().matches(entry)
    }
}

/// A [`Filter`] with its bounds and text normalized.
pub struct Prepared {
    filter: Filter,
    from: Option<String>,
    to: Option<String>,
    terms: Vec<String>,
}

impl Prepared {
    /// Whether `entry` is selected.
    #[must_use]
    pub fn matches(&self, entry: &Entry) -> bool {
        let filter = &self.filter;
        if filter.hide_security && entry.category == Category::Security {
            return false;
        }
        if !filter.categories.is_empty() && !filter.categories.contains(&entry.category) {
            return false;
        }
        if filter.min_level.is_some_and(|level| entry.level > level) {
            return false;
        }
        if self.from.is_some() || self.to.is_some() {
            let Some(time) = sortable_time(&entry.timestamp) else {
                return false;
            };
            if self.from.as_ref().is_some_and(|from| time < *from)
                || self.to.as_ref().is_some_and(|to| time > *to)
            {
                return false;
            }
        }
        if self.terms.is_empty() {
            return true;
        }
        let message = entry.message.to_lowercase();
        self.terms.iter().all(|term| {
            message.contains(term)
                || entry.fields.iter().any(|(key, value)| {
                    key.to_lowercase().contains(term) || value.to_lowercase().contains(term)
                })
        })
    }
}

/// The entry with every sensitive field replaced by the marker, as the logging layer does when it
/// records one. A stored line passes through it again before it leaves the process.
#[must_use]
pub fn redacted(mut entry: Entry) -> Entry {
    if let std::borrow::Cow::Owned(message) = swr_core::redact_api_tokens(&entry.message) {
        entry.message = message;
    }
    for (key, value) in &mut entry.fields {
        if is_sensitive_name(key) {
            REDACTED.clone_into(value);
        } else if let std::borrow::Cow::Owned(hidden) = swr_core::redact_api_tokens(value) {
            *value = hidden;
        }
    }
    entry
}

/// An entry from one stored JSON Lines line; `None` when the line is not one the writer wrote.
/// The result is redacted and bounded like a freshly recorded entry.
#[must_use]
pub fn parse_line(line: &str) -> Option<Entry> {
    let value: serde_json::Value = serde_json::from_str(line).ok()?;
    let object = value.as_object()?;
    let level = level_from_name(object.get("level")?.as_str()?)?;
    let category = Category::from_name(object.get("category")?.as_str()?)?;
    let timestamp = object.get("time")?.as_str()?.to_owned();
    let message = truncate(object.get("message")?.as_str()?, MAX_MESSAGE_CHARS);
    let fields = object
        .get("fields")
        .and_then(serde_json::Value::as_object)
        .map(|fields| {
            fields
                .iter()
                .take(MAX_FIELDS)
                .map(|(key, value)| {
                    let text = value
                        .as_str()
                        .map_or_else(|| value.to_string(), str::to_owned);
                    (key.clone(), truncate(&text, MAX_FIELD_CHARS))
                })
                .collect()
        })
        .unwrap_or_default();
    Some(redacted(Entry {
        seq: object
            .get("seq")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0),
        timestamp,
        level,
        category,
        message,
        fields,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(time: &str, level: Level, category: Category, message: &str) -> Entry {
        Entry {
            seq: 1,
            timestamp: time.to_owned(),
            level,
            category,
            message: message.to_owned(),
            fields: vec![("device".to_owned(), "Airspy".to_owned())],
        }
    }

    #[test]
    fn times_order_as_text_whatever_the_fraction() {
        let a = sortable_time("2026-11-11T00:00:00Z").unwrap();
        let b = sortable_time("2026-11-11T00:00:00.5Z").unwrap();
        let c = sortable_time("2026-11-11T00:00:01Z").unwrap();
        assert!(a < b && b < c);
        assert!(sortable_time("2026-11-11T00:00:00+01:00").is_none());
        assert!(sortable_time("yesterday").is_none());
        assert!(sortable_time("2026-11-11T00:00:00.Z").is_none());
    }

    #[test]
    fn level_is_a_minimum_severity() {
        let f = Filter {
            min_level: Some(Level::WARN),
            ..Filter::default()
        };
        assert!(f.matches(&entry(
            "2026-11-11T00:00:00Z",
            Level::ERROR,
            Category::Sdr,
            "x"
        )));
        assert!(f.matches(&entry(
            "2026-11-11T00:00:00Z",
            Level::WARN,
            Category::Sdr,
            "x"
        )));
        assert!(!f.matches(&entry(
            "2026-11-11T00:00:00Z",
            Level::INFO,
            Category::Sdr,
            "x"
        )));
    }

    #[test]
    fn categories_text_range_and_security_are_applied() {
        let e = entry(
            "2026-11-11T10:00:00Z",
            Level::INFO,
            Category::Sdr,
            "Device Opened",
        );
        let by = |f: Filter| f.matches(&e);
        assert!(by(Filter::default()));
        assert!(by(Filter {
            categories: vec![Category::Sdr, Category::Image],
            ..Filter::default()
        }));
        assert!(!by(Filter {
            categories: vec![Category::Image],
            ..Filter::default()
        }));
        assert!(by(Filter {
            text: Some("device opened".to_owned()),
            ..Filter::default()
        }));
        assert!(by(Filter {
            text: Some("AIRSPY".to_owned()),
            ..Filter::default()
        }));
        assert!(!by(Filter {
            text: Some("rtl".to_owned()),
            ..Filter::default()
        }));
        // Every word must be found, wherever it is.
        assert!(by(Filter {
            text: Some("  opened   airspy ".to_owned()),
            ..Filter::default()
        }));
        assert!(!by(Filter {
            text: Some("opened rtl".to_owned()),
            ..Filter::default()
        }));
        assert!(by(Filter {
            from: Some("2026-11-11T10:00:00Z".to_owned()),
            to: Some("2026-11-11T10:00:00Z".to_owned()),
            ..Filter::default()
        }));
        assert!(!by(Filter {
            from: Some("2026-11-11T10:00:01Z".to_owned()),
            ..Filter::default()
        }));
        let security = entry("2026-11-11T10:00:00Z", Level::WARN, Category::Security, "x");
        assert!(Filter::default().matches(&security));
        assert!(
            !Filter {
                hide_security: true,
                ..Filter::default()
            }
            .matches(&security)
        );
    }

    #[test]
    fn a_stored_line_is_parsed_and_redacted_again() {
        let line = r#"{"seq":4,"time":"2026-11-11T10:00:00Z","level":"warning","category":"Security","message":"m","fields":{"user":"ana","api_token":"abc"}}"#;
        let parsed = parse_line(line).unwrap();
        assert_eq!(parsed.seq, 4);
        assert_eq!(parsed.level, Level::WARN);
        assert_eq!(parsed.category, Category::Security);
        assert!(
            parsed
                .fields
                .contains(&("user".to_owned(), "ana".to_owned()))
        );
        assert!(
            parsed
                .fields
                .iter()
                .any(|(k, v)| k == "api_token" && v == REDACTED)
        );
        assert!(!format!("{parsed:?}").contains("abc"));
        assert!(parse_line("not json").is_none());
        assert!(parse_line(r#"{"level":"loud"}"#).is_none());
    }
}
