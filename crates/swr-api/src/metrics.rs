// SPDX-License-Identifier: GPL-3.0-or-later

//! The metrics history resources (task 406, ADR-044 decision 5): the series the station keeps in
//! memory and their history for a range, with the step chosen by the server from the tier so an
//! answer never has more than `maxPoints` points. The handlers read the memory of the history;
//! they never touch the disk or the operating system.
//!
//! Times of the answer's range are UTC with an explicit zone (`Z`); the time of a point is Unix
//! seconds, the start of its step. A moment without a value is `null`, never `0`.

use std::time::{Duration, UNIX_EPOCH};

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::ErrorClass;
use swr_monitor::{
    HistoryAnswer, MAX_QUERY_NAMES, MAX_QUERY_POINTS, MAX_SERIES, MIN_QUERY_POINTS, MetricsHistory,
    Period, Point, Query, SERIES_BYTES, SeriesHistory, SeriesInfo, Summary,
};
use swr_storage::layout::parse_utc_timestamp;

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the series list.
pub const METRICS_SERIES_PATH: &str = "/api/v1/metrics/series";
/// Path of the history.
pub const METRICS_HISTORY_PATH: &str = "/api/v1/metrics/history";

/// Points of an answer when the request names no limit.
pub const DEFAULT_POINTS: usize = 720;
/// The range of a request that names none.
const DEFAULT_RANGE_SECONDS: u64 = 6 * 3_600;
/// The longest range of a request: the retention.
const LONGEST_RANGE_SECONDS: u64 = 7 * 86_400;

pub(crate) fn history(context: &ApiContext) -> Result<&MetricsHistory, ApiFailure> {
    context
        .metrics()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

/// The problems of a query: the field, the code of the field and the message.
type Problems = Vec<(&'static str, &'static str, &'static str)>;

fn invalid(problems: Problems) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "metrics",
        "metrics.invalid_query",
        ErrorClass::InvalidInput,
        "The query is not valid.",
    );
    for (field, code, message) in problems {
        error = error.with_field(swr_core::FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        });
    }
    ApiFailure::from(error)
}

fn parameters(raw: Option<&str>) -> Result<Vec<(String, String)>, Problems> {
    crate::products::parameters(raw).map_err(|_| {
        vec![(
            "query",
            "metrics.malformed_query",
            "The query string is not valid, or a parameter is repeated.",
        )]
    })
}

// ---- the series ------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
struct ThresholdsBody {
    warning: f64,
    error: f64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesInfoBody {
    name: String,
    unit: String,
    kind: &'static str,
    provenance: &'static str,
    thresholds: Option<ThresholdsBody>,
    /// Start of the oldest point kept, UTC.
    oldest: Option<String>,
    /// Whether it is recorded now; `false` for one that only keeps its old points.
    kept: bool,
}

/// A numeric measurement that is not recorded (task 425).
#[derive(Debug, Serialize)]
struct LeftOutBody {
    name: &'static str,
    unit: &'static str,
    /// `cap` or `notSelected`.
    reason: &'static str,
}

impl From<SeriesInfo> for SeriesInfoBody {
    fn from(info: SeriesInfo) -> Self {
        Self {
            name: info.name,
            unit: info.meta.unit,
            kind: info.meta.kind.name(),
            provenance: info.meta.provenance.name(),
            thresholds: info.meta.thresholds.map(|t| ThresholdsBody {
                warning: t.warning,
                error: t.error,
            }),
            oldest: info
                .oldest
                .map(|seconds| format_time(UNIX_EPOCH + Duration::from_secs(seconds))),
            kept: true,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesListBody {
    enabled: bool,
    keep_days: u32,
    flush_minutes: u64,
    /// When the store started, UTC: the `fine` tier holds nothing older.
    started_at: String,
    /// Most series the store keeps.
    capacity: usize,
    /// Memory of one series.
    bytes_per_series: usize,
    series: Vec<SeriesInfoBody>,
    /// The numeric measurements that are not recorded.
    left_out: Vec<LeftOutBody>,
}

/// `GET /api/v1/metrics/series`: the series the store keeps, with unit, kind, provenance and
/// thresholds.
pub(crate) async fn series(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let history = history(&context)?;
    if !parameters(raw.as_deref()).map_err(invalid)?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "metrics.unknown_parameter",
            "A parameter of the query is not known.",
        )]));
    }
    let info = history.info();
    let left_out = history.left_out();
    Ok(json_response(
        StatusCode::OK,
        &SeriesListBody {
            enabled: info.settings.enabled,
            keep_days: info.settings.keep_days,
            flush_minutes: info.settings.flush_interval.as_secs() / 60,
            started_at: format_time(UNIX_EPOCH + Duration::from_secs(info.started_at)),
            capacity: MAX_SERIES,
            bytes_per_series: SERIES_BYTES,
            series: history
                .series()
                .into_iter()
                .map(|info| SeriesInfoBody {
                    kept: left_out.iter().all(|entry| entry.name != info.name),
                    ..info.into()
                })
                .collect(),
            left_out: left_out
                .iter()
                .map(|entry| LeftOutBody {
                    name: entry.name,
                    unit: entry.unit,
                    reason: entry.reason.name(),
                })
                .collect(),
        },
    ))
}

// ---- the history -----------------------------------------------------------------------------

/// A validated history request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct HistoryRequest {
    pub(crate) names: Vec<String>,
    pub(crate) from: u64,
    pub(crate) to: u64,
    pub(crate) max_points: usize,
    pub(crate) compare: bool,
}

fn range_seconds(range: &str) -> Option<u64> {
    match range {
        "15m" => Some(15 * 60),
        "1h" => Some(3_600),
        "6h" => Some(6 * 3_600),
        "24h" => Some(24 * 3_600),
        "7d" => Some(LONGEST_RANGE_SECONDS),
        _ => None,
    }
}

fn seconds_of(time: std::time::SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The request a query describes, at `now` (Unix seconds).
#[allow(clippy::too_many_lines)]
pub(crate) fn parse_history(raw: Option<&str>, now: u64) -> Result<HistoryRequest, Problems> {
    let mut names: Option<Vec<String>> = None;
    let (mut from, mut to, mut range) = (None, None, None);
    let mut max_points = DEFAULT_POINTS;
    let mut compare = false;
    let mut problems: Problems = Vec::new();
    for (name, value) in parameters(raw)? {
        let value = value.as_str();
        match name.as_str() {
            "names" => {
                let list: Vec<String> = value.split(',').map(str::to_owned).collect();
                if list.len() > MAX_QUERY_NAMES {
                    problems.push(("names", "metrics.too_many_names", "At most 24 names."));
                } else if !list.iter().all(|n| swr_monitor::is_valid_name(n)) {
                    problems.push((
                        "names",
                        "metrics.invalid_name",
                        "A name is lowercase letters, digits, _ and . of at most 64 characters.",
                    ));
                } else if (1..list.len()).any(|i| list[..i].contains(&list[i])) {
                    problems.push(("names", "metrics.invalid_name", "A name is repeated."));
                } else {
                    names = Some(list);
                }
            }
            "range" => match range_seconds(value) {
                Some(seconds) => range = Some(seconds),
                None => problems.push((
                    "range",
                    "metrics.invalid_range",
                    "Use 15m, 1h, 6h, 24h or 7d.",
                )),
            },
            "from" | "to" => match parse_utc_timestamp(value) {
                Some(time) if name == "from" => from = Some(seconds_of(time)),
                Some(time) => to = Some(seconds_of(time)),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "metrics.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "maxPoints" => match value.parse::<usize>() {
                Ok(n) if (MIN_QUERY_POINTS..=MAX_QUERY_POINTS).contains(&n) => max_points = n,
                _ => problems.push((
                    "maxPoints",
                    "metrics.invalid_points",
                    "Use a number from 10 to 2000.",
                )),
            },
            "compare" => {
                if value == "previous" {
                    compare = true;
                } else {
                    problems.push(("compare", "metrics.invalid_compare", "Use previous."));
                }
            }
            _ => problems.push((
                "query",
                "metrics.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if names.is_none() && !problems.iter().any(|(field, _, _)| *field == "names") {
        problems.push((
            "names",
            "metrics.missing_names",
            "Name 1 to 24 measurements.",
        ));
    }
    let (start, end) = match (range, from, to) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            problems.push((
                "range",
                "metrics.invalid_range",
                "Use range, or from and to, not both.",
            ));
            (now, now)
        }
        (Some(seconds), None, None) => (now.saturating_sub(seconds), now),
        (None, Some(from), to) => (from, to.unwrap_or(now)),
        (None, None, Some(_)) => {
            problems.push(("from", "metrics.invalid_time", "to needs from."));
            (now, now)
        }
        (None, None, None) => (now.saturating_sub(DEFAULT_RANGE_SECONDS), now),
    };
    if problems.is_empty() {
        if end <= start {
            problems.push(("to", "metrics.invalid_time", "to must be after from."));
        } else if end - start > LONGEST_RANGE_SECONDS {
            problems.push((
                "from",
                "metrics.range_too_long",
                "The range is longer than the 7 days the history is kept.",
            ));
        }
    }
    match names {
        Some(names) if problems.is_empty() => Ok(HistoryRequest {
            names,
            from: start,
            to: end,
            max_points,
            compare,
        }),
        _ => Err(problems),
    }
}

#[derive(Debug, Serialize)]
struct PointBody(u64, Option<f64>, Option<f64>, Option<f64>, Option<f64>);

impl From<&Point> for PointBody {
    fn from(point: &Point) -> Self {
        match point.stats {
            Some(s) => Self(
                point.time,
                Some(s.min),
                Some(s.mean),
                Some(s.max),
                Some(s.last),
            ),
            None => Self(point.time, None, None, None, None),
        }
    }
}

#[derive(Debug, Serialize)]
struct SummaryBody {
    min: Option<f64>,
    mean: Option<f64>,
    max: Option<f64>,
    change: Option<f64>,
}

impl From<Summary> for SummaryBody {
    fn from(summary: Summary) -> Self {
        Self {
            min: summary.min,
            mean: summary.mean,
            max: summary.max,
            change: summary.change,
        }
    }
}

#[derive(Debug, Serialize)]
struct PeriodBody {
    points: Vec<PointBody>,
    summary: SummaryBody,
}

impl From<Period> for PeriodBody {
    fn from(period: Period) -> Self {
        Self {
            points: period.points.iter().map(Into::into).collect(),
            summary: period.summary.into(),
        }
    }
}

#[derive(Debug, Serialize)]
struct LatestBody {
    time: u64,
    value: f64,
}

#[derive(Debug, Serialize)]
struct SeriesHistoryBody {
    name: String,
    unit: String,
    kind: Option<&'static str>,
    points: Vec<PointBody>,
    latest: Option<LatestBody>,
    summary: SummaryBody,
    previous: Option<PeriodBody>,
}

impl From<SeriesHistory> for SeriesHistoryBody {
    fn from(series: SeriesHistory) -> Self {
        Self {
            name: series.name,
            unit: series.unit,
            kind: series.kind.map(swr_monitor::MeasurementKind::name),
            points: series.points.iter().map(Into::into).collect(),
            latest: series.latest.map(|l| LatestBody {
                time: l.time,
                value: l.value,
            }),
            summary: series.summary.into(),
            previous: series.previous.map(Into::into),
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct HistoryBody {
    from: String,
    to: String,
    step_seconds: u64,
    tier: &'static str,
    series: Vec<SeriesHistoryBody>,
}

impl From<HistoryAnswer> for HistoryBody {
    fn from(answer: HistoryAnswer) -> Self {
        Self {
            from: format_time(UNIX_EPOCH + Duration::from_secs(answer.from)),
            to: format_time(UNIX_EPOCH + Duration::from_secs(answer.to)),
            step_seconds: answer.step_seconds,
            tier: answer.tier.name(),
            series: answer.series.into_iter().map(Into::into).collect(),
        }
    }
}

/// `GET /api/v1/metrics/history`: the history of 1 to 24 series for a range.
pub(crate) async fn history_of(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let history = history(&context)?;
    let request = parse_history(raw.as_deref(), history.now()).map_err(invalid)?;
    let names: Vec<&str> = request.names.iter().map(String::as_str).collect();
    let answer = history.query(&Query {
        names: &names,
        from: request.from,
        to: request.to,
        max_points: request.max_points,
        compare: request.compare,
    });
    Ok(json_response(StatusCode::OK, &HistoryBody::from(answer)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn parse(query: &str) -> Result<HistoryRequest, Problems> {
        parse_history(Some(query), NOW)
    }

    fn fields(problems: &Problems) -> Vec<&'static str> {
        problems.iter().map(|(field, _, _)| *field).collect()
    }

    #[test]
    fn a_range_and_names_are_enough() {
        let request = parse("names=cpu.usage_percent,memory.used_percent&range=1h").unwrap();
        assert_eq!(request.names.len(), 2);
        assert_eq!((request.from, request.to), (NOW - 3_600, NOW));
        assert_eq!(request.max_points, DEFAULT_POINTS);
        assert!(!request.compare);
        let default = parse("names=a").unwrap();
        assert_eq!(default.to - default.from, 6 * 3_600);
        for (text, seconds) in [
            ("15m", 900),
            ("6h", 21_600),
            ("24h", 86_400),
            ("7d", 604_800),
        ] {
            let request = parse(&format!("names=a&range={text}")).unwrap();
            assert_eq!(request.to - request.from, seconds, "{text}");
        }
    }

    #[test]
    fn a_zoom_names_both_ends() {
        let request =
            parse("names=a&from=2027-01-15T08:00:00Z&to=2027-01-15T09:00:00Z&maxPoints=100&compare=previous")
                .unwrap();
        assert_eq!(request.to - request.from, 3_600);
        assert_eq!(request.max_points, 100);
        assert!(request.compare);
        // Only `from`: up to now.
        let open = parse("names=a&from=2027-01-15T08:00:00Z");
        assert!(open.is_err() || open.unwrap().to == NOW);
    }

    #[test]
    fn every_bad_parameter_is_named() {
        for (query, field) in [
            ("range=1h", "names"),
            ("names=", "names"),
            ("names=A", "names"),
            ("names=a,a", "names"),
            ("names=a&range=2h", "range"),
            ("names=a&range=1h&from=2027-01-15T08:00:00Z", "range"),
            ("names=a&to=2027-01-15T08:00:00Z", "from"),
            ("names=a&from=yesterday", "from"),
            (
                "names=a&from=2027-01-15T09:00:00Z&to=2027-01-15T08:00:00Z",
                "to",
            ),
            (
                "names=a&from=2027-01-01T00:00:00Z&to=2027-01-20T00:00:00Z",
                "from",
            ),
            ("names=a&maxPoints=5", "maxPoints"),
            ("names=a&maxPoints=2001", "maxPoints"),
            ("names=a&maxPoints=x", "maxPoints"),
            ("names=a&compare=next", "compare"),
            ("names=a&extra=1", "query"),
            ("names=a&names=b", "query"),
        ] {
            let problems = parse(query).unwrap_err();
            assert!(fields(&problems).contains(&field), "{query}: {problems:?}");
        }
    }

    #[test]
    fn at_most_twenty_four_names() {
        let names: Vec<String> = (0..24).map(|i| format!("m.s{i}")).collect();
        assert!(parse(&format!("names={}", names.join(","))).is_ok());
        let more: Vec<String> = (0..25).map(|i| format!("m.s{i}")).collect();
        let problems = parse(&format!("names={}", more.join(","))).unwrap_err();
        assert_eq!(problems[0].1, "metrics.too_many_names");
    }
}
