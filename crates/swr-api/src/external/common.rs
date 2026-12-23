// SPDX-License-Identifier: GPL-3.0-or-later

//! What the routes of the external API share: the query parser, the paging and the errors, with
//! the codes of the public contract (`external.*`), which no change of the internal API touches.

use serde::Serialize;
use swr_core::{ErrorClass, FieldError};

use crate::products::decode;
use crate::response::ApiFailure;

/// Items of a page when the request names no `limit`.
pub(super) const DEFAULT_LIMIT: u32 = 50;
/// Most items of a page.
pub(super) const MAX_LIMIT: u32 = 200;
/// Largest position a cursor can name.
const MAX_OFFSET: u64 = 10_000_000;
/// Most values of one filter.
pub(super) const MAX_FILTER_VALUES: usize = 20;
/// Most parameters of one query string.
const MAX_PARAMETERS: usize = 40;

/// The problems of a query: the field, the code of the field and the message.
pub(super) type Problems = Vec<(&'static str, &'static str, &'static str)>;

/// `400 external.invalid_query`, with a line for each field at fault.
pub(super) fn invalid(problems: Problems) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "external",
        "external.invalid_query",
        ErrorClass::InvalidInput,
        "The query is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        });
    }
    ApiFailure::from(error)
}

/// `404 external.not_found`: no such resource, or one this API does not serve.
pub(super) fn not_found() -> ApiFailure {
    ApiFailure::from(swr_core::Error::new(
        "external",
        "external.not_found",
        ErrorClass::NotFound,
        "There is no resource with this identifier.",
    ))
}

/// A parameter the route does not know.
pub(super) const UNKNOWN: (&str, &str, &str) = (
    "query",
    "external.unknown_parameter",
    "A parameter of the query is not known.",
);

/// The parameters of a query string. A name appears once, unless it is one of `repeatable`
/// (a filter, which then takes any of its values). An unknown name is refused by the caller.
pub(super) fn pairs(
    raw: Option<&str>,
    repeatable: &[&str],
) -> Result<Vec<(String, String)>, ApiFailure> {
    let malformed = || {
        invalid(vec![(
            "query",
            "external.malformed_query",
            "The query string is not valid, or a parameter is repeated.",
        )])
    };
    let mut found: Vec<(String, String)> = Vec::new();
    for pair in raw.unwrap_or_default().split('&').filter(|p| !p.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let (Some(name), Some(value)) = (decode(name), decode(value)) else {
            return Err(malformed());
        };
        let repeats = found.iter().any(|(n, _)| *n == name) && !repeatable.contains(&name.as_str());
        if found.len() >= MAX_PARAMETERS || repeats {
            return Err(malformed());
        }
        found.push((name, value));
    }
    Ok(found)
}

/// A route that takes no parameter.
pub(super) fn no_parameters(raw: Option<&str>) -> Result<(), ApiFailure> {
    if pairs(raw, &[])?.is_empty() {
        Ok(())
    } else {
        Err(invalid(vec![UNKNOWN]))
    }
}

/// A text filter: not empty, plain and bounded.
pub(super) fn plain(value: &str, longest: usize) -> Option<String> {
    (!value.is_empty() && value.len() <= longest && !value.chars().any(char::is_control))
        .then(|| value.to_owned())
}

/// One filter that may take several values.
pub(super) fn add_filter(
    values: &mut Vec<String>,
    field: &'static str,
    value: &str,
    problems: &mut Problems,
) {
    match plain(value, 128) {
        Some(value) => {
            if !values.contains(&value) {
                values.push(value);
            }
        }
        None => problems.push((
            field,
            "external.invalid_parameter",
            "A filter is plain text of 1 to 128 bytes.",
        )),
    }
}

/// An error when a filter has too many values.
pub(super) fn check_filter_counts(counts: &[(&'static str, usize)], problems: &mut Problems) {
    for (field, count) in counts {
        if *count > MAX_FILTER_VALUES {
            problems.push((
                field,
                "external.invalid_parameter",
                "A filter takes at most 20 values.",
            ));
        }
    }
}

/// An RFC 3339 time in UTC with `Z`.
pub(super) fn time(
    field: &'static str,
    value: &str,
    problems: &mut Problems,
) -> Option<std::time::SystemTime> {
    let parsed = swr_storage::layout::parse_utc_timestamp(value);
    if parsed.is_none() {
        problems.push((
            field,
            "external.invalid_parameter",
            "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
        ));
    }
    parsed
}

/// `from` must be before `to`.
pub(super) fn check_range(
    from: Option<std::time::SystemTime>,
    to: Option<std::time::SystemTime>,
    problems: &mut Problems,
) {
    if let (Some(from), Some(to)) = (from, to)
        && from >= to
    {
        problems.push(("to", "external.invalid_parameter", "to must be after from."));
    }
}

/// The paging of a collection: `limit` and the opaque `cursor`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Paging {
    pub(super) limit: u32,
    pub(super) offset: u64,
}

impl Default for Paging {
    fn default() -> Self {
        Self {
            limit: DEFAULT_LIMIT,
            offset: 0,
        }
    }
}

impl Paging {
    /// Reads `limit` and `cursor`; `true` when the parameter was one of them.
    pub(super) fn read(&mut self, name: &str, value: &str, problems: &mut Problems) -> bool {
        match name {
            "limit" => match value.parse::<u32>() {
                Ok(limit) if (1..=MAX_LIMIT).contains(&limit) => self.limit = limit,
                _ => problems.push((
                    "limit",
                    "external.invalid_parameter",
                    "Use a number from 1 to 200.",
                )),
            },
            "cursor" => match decode_cursor(value) {
                Some(offset) => self.offset = offset,
                None => problems.push((
                    "cursor",
                    "external.invalid_cursor",
                    "Use the nextCursor of a previous answer.",
                )),
            },
            _ => return false,
        }
        true
    }

    /// The cursor of the next page, when the query has more than what has been read.
    pub(super) fn next(self, returned: usize, total: u64) -> Option<String> {
        let next = self.offset + u64::try_from(returned).unwrap_or(0);
        (returned > 0 && next < total && next <= MAX_OFFSET).then(|| cursor(next))
    }
}

/// The text of a cursor. Its form is not part of the contract; the client only sends it back.
fn cursor(offset: u64) -> String {
    format!("c{offset:x}")
}

fn decode_cursor(text: &str) -> Option<u64> {
    let digits = text.strip_prefix('c')?;
    (!digits.is_empty() && digits.len() <= 8 && digits.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u64::from_str_radix(digits, 16).ok())
        .flatten()
        .filter(|offset| *offset <= MAX_OFFSET)
}

/// A page of a collection (ADR-041 decision 2): `{items, nextCursor}`, with no total.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Collection<T> {
    pub(super) items: Vec<T>,
    pub(super) next_cursor: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cursor_is_read_back_and_nothing_else_is() {
        let paging = Paging::default();
        let text = paging.next(50, 120).unwrap();
        assert_eq!(decode_cursor(&text), Some(50));
        assert_eq!(
            Paging {
                limit: 50,
                offset: 50
            }
            .next(50, 100),
            None
        );
        assert_eq!(paging.next(0, 100), None);
        for bad in ["", "c", "50", "c-1", "cxyz", "c123456789", "o50", "c989681"] {
            assert_eq!(decode_cursor(bad), None, "{bad}");
        }
    }

    #[test]
    fn names_are_read_once_unless_they_are_filters() {
        assert_eq!(pairs(Some("a=1&b=2"), &[]).unwrap().len(), 2);
        assert!(pairs(Some("a=1&a=2"), &[]).is_err());
        assert_eq!(pairs(Some("a=1&a=2"), &["a"]).unwrap().len(), 2);
        assert!(pairs(Some("a=%zz"), &[]).is_err());
        assert!(pairs(Some("a=1&"), &[]).is_ok());
    }
}
