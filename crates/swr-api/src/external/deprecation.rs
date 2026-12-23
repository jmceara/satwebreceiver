// SPDX-License-Identifier: GPL-3.0-or-later

//! The deprecation of a route of the external API (ADR-041 decision 8): the headers `Deprecation`
//! (RFC 9745), `Sunset` (RFC 8594) and `Link` with `rel="deprecation"` on every answer of the
//! route. No route is deprecated in the first version; the mechanism is here, and tested on a test
//! route, so that the first deprecation is a declaration and not a new feature.
//!
//! A route is marked with [`crate::Routes::deprecated`] right after its declaration, and the entry
//! of the endpoint reference names it with the same dates (`docs/api/INDEX.md` once task 366 exists).

use axum::http::{HeaderMap, HeaderName, HeaderValue, header};

/// What is known about the deprecation of one route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deprecation {
    /// When the route was deprecated, in seconds since the Unix epoch (UTC).
    pub since: u64,
    /// When it will be removed, in seconds since the Unix epoch, once the date is known.
    pub sunset: Option<u64>,
    /// An address (a path of the documentation, or a URL) that explains the deprecation and what
    /// replaces the route.
    pub link: Option<&'static str>,
}

/// The `Link` header is only a hint to a person or a tool, never a command: it takes plain
/// printable characters, no more than the usual length of an address.
fn link_value(link: &str) -> Option<HeaderValue> {
    let plain = !link.is_empty()
        && link.len() <= 256
        && link
            .bytes()
            .all(|b| b.is_ascii_graphic() && !matches!(b, b'<' | b'>' | b'"' | b'\\'));
    plain
        .then(|| HeaderValue::from_str(&format!("<{link}>; rel=\"deprecation\"")).ok())
        .flatten()
}

impl Deprecation {
    /// Adds the headers to an answer of the route.
    pub fn apply(&self, headers: &mut HeaderMap) {
        if let Ok(value) = HeaderValue::from_str(&format!("@{}", self.since)) {
            headers.insert(HeaderName::from_static("deprecation"), value);
        }
        if let Some(sunset) = self.sunset
            && let Ok(value) = HeaderValue::from_str(&http_date(sunset))
        {
            headers.insert(HeaderName::from_static("sunset"), value);
        }
        if let Some(value) = self.link.and_then(link_value) {
            headers.append(header::LINK, value);
        }
    }
}

const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// An `IMF-fixdate` (RFC 9110 section 5.6.7): `Sun, 06 Nov 1994 08:49:37 GMT`.
fn http_date(unix: u64) -> String {
    let days = unix / 86_400;
    let rest = unix % 86_400;
    // The civil date of a day count (the algorithm of H. Hinnant, valid from 1970 on).
    let z = days + 719_468;
    let era = z / 146_097;
    let day_of_era = z % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{}, {day:02} {} {year:04} {:02}:{:02}:{:02} GMT",
        DAYS[usize::try_from(days % 7).unwrap_or(0)],
        MONTHS[usize::try_from(month - 1).unwrap_or(0)],
        rest / 3_600,
        rest % 3_600 / 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sunset_is_an_imf_fixdate() {
        assert_eq!(http_date(0), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(http_date(784_111_777), "Sun, 06 Nov 1994 08:49:37 GMT");
        // A leap day.
        assert_eq!(http_date(1_709_210_096), "Thu, 29 Feb 2024 12:34:56 GMT");
        assert_eq!(http_date(2_000_000_000), "Wed, 18 May 2033 03:33:20 GMT");
    }

    #[test]
    fn the_headers_follow_the_rfcs() {
        let mut headers = HeaderMap::new();
        Deprecation {
            since: 1_767_225_600,
            sunset: Some(1_798_761_600),
            link: Some("/docs/api/migration#products"),
        }
        .apply(&mut headers);
        assert_eq!(headers["deprecation"], "@1767225600");
        assert_eq!(headers["sunset"], "Fri, 01 Jan 2027 00:00:00 GMT");
        assert_eq!(
            headers[header::LINK],
            "</docs/api/migration#products>; rel=\"deprecation\""
        );
    }

    #[test]
    fn a_link_that_could_break_the_header_is_left_out() {
        assert!(link_value(&"x".repeat(257)).is_none());
        for link in ["", "a b", "a>b", "a\"b", "a\nb"] {
            let mut headers = HeaderMap::new();
            Deprecation {
                since: 0,
                sunset: None,
                link: Some(link),
            }
            .apply(&mut headers);
            assert!(headers.get(header::LINK).is_none(), "{link:?}");
            assert!(headers.get("sunset").is_none());
            assert_eq!(headers["deprecation"], "@0");
        }
    }
}
