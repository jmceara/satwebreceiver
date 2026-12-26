// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history resources (tasks 226 and 423): the measurement names the history
//! holds and the per-minute series of some of them, downsampled on the server so a chart of minutes or
//! of weeks never receives more than `maxPoints` points of each series.
//!
//! Times are UTC with an explicit zone (`Z`). A value the measurement did not have in a minute
//! (every sample unavailable) is `null`, never `0`; a name with nothing in the range has an empty
//! series, and the name of a measurement no longer published is listed with `current: false`.
//! Every query parameter has an explicit type and limit; an unknown, malformed or repeated one is
//! refused with the standard error format.
//!
//! The minutes come from the quality store of `swr-monitor`. The rows that were written in the
//! database before task 423 are joined to them until they expire.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::{RawQuery, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::ErrorClass;
use swr_monitor::{QualityName, QualityPoint, QualityStore};
use swr_storage::db::Database;
use swr_storage::layout::parse_utc_timestamp;
use swr_storage::quality::{self, MAX_NAME_BYTES};

use crate::error::ApiError;
use crate::products::database_failure;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the stored measurement names.
pub const QUALITY_MEASUREMENTS_PATH: &str = "/api/v1/quality/measurements";
/// Path of the series.
pub const QUALITY_SERIES_PATH: &str = "/api/v1/quality/series";

/// Most names of one series request.
pub const MAX_NAMES: usize = 12;
/// Fewest points of a series.
pub const MIN_POINTS: u32 = 10;
/// Most points of a series.
pub const MAX_POINTS: u32 = 2_000;
/// Points of a series when the request names no limit.
pub const DEFAULT_POINTS: u32 = 720;
/// The range of a request that names none of its ends.
const DEFAULT_RANGE: Duration = Duration::from_hours(1);

/// The history, for the resources.
#[derive(Clone)]
pub(crate) struct QualityServices {
    /// The rows written before task 423.
    pub(crate) database: Database,
    /// The minutes.
    pub(crate) store: QualityStore,
}

/// The points of the names of a request, in the order asked.
pub(crate) struct FoundSeries {
    /// Minutes of each point.
    pub(crate) bucket_minutes: u32,
    pub(crate) series: Vec<(String, Vec<QualityPoint>)>,
}

/// Joins two lists of points of the same buckets, both oldest first; `later` is the newer source.
fn join_points(older: Vec<QualityPoint>, later: Vec<QualityPoint>) -> Vec<QualityPoint> {
    if older.is_empty() {
        return later;
    }
    let mut points = older;
    points.extend(later);
    // Stable: of the same bucket, the point of the older source stays first.
    points.sort_by_key(|point| point.minute);
    points.dedup_by(|next, kept| {
        let same = next.minute == kept.minute;
        if same {
            kept.join(next);
        }
        same
    });
    points
}

impl QualityServices {
    /// The names of the history, sorted, with their newest minute.
    pub(crate) async fn names(&self) -> Result<Vec<QualityName>, ApiFailure> {
        let mut names = self.store.names();
        for old in quality::names(&self.database)
            .await
            .map_err(database_failure)?
        {
            match names.binary_search_by(|known| known.name.cmp(&old.name)) {
                Ok(at) => names[at].last_minute = names[at].last_minute.max(old.last_minute),
                Err(at) => names.insert(
                    at,
                    QualityName {
                        name: old.name,
                        last_minute: old.last_minute,
                    },
                ),
            }
        }
        Ok(names)
    }

    /// The points of a request.
    pub(crate) async fn find(&self, request: SeriesRequest) -> Result<FoundSeries, ApiFailure> {
        let SeriesRequest {
            names,
            from_minute,
            to_minute,
            max_points,
        } = request;
        let old = quality::query_series(&self.database, &names, from_minute, to_minute, max_points)
            .await
            .map_err(database_failure)?;
        let bucket_minutes = old.bucket_minutes;
        let store = self.store.clone();
        let minutes = tokio::task::spawn_blocking(move || {
            store.query(&names, from_minute, to_minute, bucket_minutes)
        })
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
        let series = old
            .series
            .into_iter()
            .zip(minutes)
            .map(|(old, minutes)| {
                let older = old
                    .points
                    .iter()
                    .map(|point| QualityPoint {
                        minute: point.minute,
                        min: point.min,
                        mean: point.mean,
                        max: point.max,
                        last: point.last,
                        samples: point.samples,
                        unavailable: point.unavailable,
                    })
                    .collect();
                (old.name, join_points(older, minutes))
            })
            .collect();
        Ok(FoundSeries {
            bucket_minutes,
            series,
        })
    }
}

pub(crate) fn services(context: &ApiContext) -> Result<&QualityServices, ApiFailure> {
    context
        .quality()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn invalid(problems: Problems) -> ApiFailure {
    let mut error = swr_core::Error::new(
        "quality",
        "quality.invalid_query",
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

/// The problems of a query: the field, the code of the field and the message.
pub(crate) type Problems = Vec<(&'static str, &'static str, &'static str)>;

fn parameters(raw: Option<&str>) -> Result<Vec<(String, String)>, Problems> {
    crate::products::parameters(raw).map_err(|_| {
        vec![(
            "query",
            "quality.malformed_query",
            "The query string is not valid, or a parameter is repeated.",
        )]
    })
}

/// What the configuration says about the history, read at each request.
pub(crate) fn settings(context: &ApiContext) -> swr_config::QualityHistory {
    context
        .config()
        .manager
        .as_ref()
        .map_or_else(swr_config::QualityHistory::default, |manager| {
            manager
                .snapshot()
                .settings()
                .monitoring
                .quality_history
                .clone()
        })
}

// ---- the names -------------------------------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementBody {
    name: String,
    /// The unit of the measurement of the monitor; `null` when it is no longer published.
    unit: Option<&'static str>,
    /// `measured`, `calculated`, `estimate` or `unavailable` now; `null` when it is no longer
    /// published.
    provenance: Option<&'static str>,
    /// Whether the monitor publishes the measurement now.
    current: bool,
    /// The newest minute stored, UTC.
    last_stored_at: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct MeasurementsBody {
    /// `monitoring.qualityHistory.enabled`.
    enabled: bool,
    /// `monitoring.qualityHistory.keepDays`: the longest range of a series.
    keep_days: u32,
    measurements: Vec<MeasurementBody>,
}

pub(crate) fn minute_time(minute: i64) -> SystemTime {
    let seconds = u64::try_from(minute.max(0)).unwrap_or(0).saturating_mul(60);
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// `GET /api/v1/quality/measurements`: the stored names, with unit and provenance from the monitor
/// when it publishes them.
pub(crate) async fn measurements(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    if !parameters(raw.as_deref()).map_err(invalid)?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "quality.unknown_parameter",
            "A parameter of the query is not known.",
        )]));
    }
    let stored = services.names().await?;
    let snapshot = context.monitor().snapshot();
    let measurements = stored
        .into_iter()
        .map(|stored| {
            let published = snapshot.measurements.iter().find(|m| m.name == stored.name);
            MeasurementBody {
                unit: published.map(|m| m.unit),
                provenance: published.map(|m| m.provenance.name()),
                current: published.is_some(),
                last_stored_at: format_time(minute_time(stored.last_minute)),
                name: stored.name,
            }
        })
        .collect();
    let settings = settings(&context);
    Ok(json_response(
        StatusCode::OK,
        &MeasurementsBody {
            enabled: settings.enabled,
            keep_days: settings.keep_days,
            measurements,
        },
    ))
}

// ---- the series ------------------------------------------------------------------------------

/// A validated series request.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SeriesRequest {
    pub(crate) names: Vec<String>,
    pub(crate) from_minute: i64,
    pub(crate) to_minute: i64,
    pub(crate) max_points: u32,
}

fn seconds_of(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => -i64::try_from(before.duration().as_secs()).unwrap_or(i64::MAX),
    }
}

fn is_valid_name(name: &str) -> bool {
    name.len() <= MAX_NAME_BYTES && swr_monitor::is_valid_name(name)
}

/// The request a query describes, at `now`, for a history kept `keep_days` days.
pub(crate) fn parse_series(
    raw: Option<&str>,
    now: SystemTime,
    keep_days: u32,
) -> Result<SeriesRequest, Problems> {
    let mut names: Option<Vec<String>> = None;
    let (mut from, mut to) = (None, None);
    let mut max_points = DEFAULT_POINTS;
    let mut problems: Problems = Vec::new();
    for (name, value) in parameters(raw)? {
        let value = value.as_str();
        match name.as_str() {
            "names" => {
                let list: Vec<String> = value.split(',').map(str::to_owned).collect();
                if list.len() > MAX_NAMES {
                    problems.push(("names", "quality.too_many_names", "At most 12 names."));
                } else if !list.iter().all(|n| is_valid_name(n)) {
                    problems.push((
                        "names",
                        "quality.invalid_name",
                        "A name is lowercase letters, digits, _ and . of at most 64 characters.",
                    ));
                } else if (1..list.len()).any(|i| list[..i].contains(&list[i])) {
                    problems.push(("names", "quality.invalid_name", "A name is repeated."));
                } else {
                    names = Some(list);
                }
            }
            "from" | "to" => match parse_utc_timestamp(value) {
                Some(time) if name == "from" => from = Some(time),
                Some(time) => to = Some(time),
                None => problems.push((
                    if name == "from" { "from" } else { "to" },
                    "quality.invalid_time",
                    "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
                )),
            },
            "maxPoints" => match value.parse::<u32>() {
                Ok(n) if (MIN_POINTS..=MAX_POINTS).contains(&n) => max_points = n,
                _ => problems.push((
                    "maxPoints",
                    "quality.invalid_points",
                    "Use a number from 10 to 2000.",
                )),
            },
            _ => problems.push((
                "query",
                "quality.unknown_parameter",
                "A parameter of the query is not known.",
            )),
        }
    }
    if names.is_none() && !problems.iter().any(|(field, _, _)| *field == "names") {
        problems.push((
            "names",
            "quality.missing_names",
            "Name 1 to 12 measurements.",
        ));
    }
    let to_time = to.unwrap_or(now);
    let from_time =
        from.unwrap_or_else(|| to_time.checked_sub(DEFAULT_RANGE).unwrap_or(UNIX_EPOCH));
    // The request names whole minutes: the start is rounded down and the end up.
    let from_minute = seconds_of(from_time).div_euclid(60);
    let to_minute = (seconds_of(to_time) + 59).div_euclid(60);
    if from.is_some() || to.is_some() {
        if to_minute <= from_minute {
            problems.push(("to", "quality.invalid_time", "to must be after from."));
        } else if seconds_of(to_time) - seconds_of(from_time) > i64::from(keep_days) * 86_400 {
            problems.push((
                "from",
                "quality.range_too_long",
                "The range is longer than the days the history is kept.",
            ));
        }
    }
    match names {
        Some(names) if problems.is_empty() => Ok(SeriesRequest {
            names,
            from_minute,
            to_minute,
            max_points,
        }),
        _ => Err(problems),
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesBody {
    name: String,
    /// The unit of the measurement now; `null` when it is not published.
    unit: Option<&'static str>,
    /// `[minuteStart, min, mean, max, last, samples, unavailable]`.
    points: Vec<PointBody>,
}

/// One point: the start of the minute or of the bucket (UTC), the smallest, the mean (weighted by
/// the samples), the largest and the last value (`null` without a value), the samples folded and
/// the samples that were unavailable.
#[derive(Debug, Serialize)]
struct PointBody(
    String,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    Option<f64>,
    u64,
    u64,
);

impl From<&QualityPoint> for PointBody {
    fn from(point: &QualityPoint) -> Self {
        Self(
            format_time(minute_time(point.minute)),
            point.min,
            point.mean,
            point.max,
            point.last,
            point.samples,
            point.unavailable,
        )
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SeriesAnswer {
    /// Minutes of each point: 1 when the range has at most `maxPoints` minutes.
    bucket_minutes: u32,
    series: Vec<SeriesBody>,
}

/// `GET /api/v1/quality/series?names=a,b&from=&to=&maxPoints=`.
pub(crate) async fn series(
    State(context): State<ApiContext>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let keep_days = settings(&context).keep_days;
    let request = parse_series(raw.as_deref(), SystemTime::now(), keep_days).map_err(invalid)?;
    let found = services.find(request).await?;
    let snapshot = context.monitor().snapshot();
    Ok(json_response(
        StatusCode::OK,
        &SeriesAnswer {
            bucket_minutes: found.bucket_minutes,
            series: found
                .series
                .into_iter()
                .map(|(name, points)| SeriesBody {
                    unit: snapshot
                        .measurements
                        .iter()
                        .find(|m| m.name == name)
                        .map(|m| m.unit),
                    points: points.iter().map(PointBody::from).collect(),
                    name,
                })
                .collect(),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_700_000_000;

    fn now() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(NOW)
    }

    fn fields(problems: &Problems) -> Vec<String> {
        problems
            .iter()
            .map(|(field, _, _)| (*field).to_owned())
            .collect()
    }

    #[test]
    fn the_old_rows_and_the_minutes_join_in_order_and_share_a_bucket() {
        let point = |minute, value: f64, samples| QualityPoint {
            minute,
            min: Some(value),
            mean: Some(value),
            max: Some(value),
            last: Some(value),
            samples,
            unavailable: 1,
        };
        let old = vec![point(0, 1.0, 10), point(10, 2.0, 30)];
        let new = vec![point(10, 6.0, 10), point(20, 9.0, 10)];
        let joined = join_points(old, new.clone());
        assert_eq!(
            joined.iter().map(|p| p.minute).collect::<Vec<_>>(),
            [0, 10, 20]
        );
        assert_eq!((joined[1].min, joined[1].max), (Some(2.0), Some(6.0)));
        assert_eq!((joined[1].mean, joined[1].last), (Some(3.0), Some(6.0)));
        assert_eq!((joined[1].samples, joined[1].unavailable), (40, 2));
        assert_eq!(join_points(Vec::new(), new.clone()), new);
    }

    #[test]
    fn a_request_without_a_range_is_the_last_hour() {
        let request = parse_series(Some("names=pipeline.frames_decoded"), now(), 30).unwrap();
        assert_eq!(request.max_points, DEFAULT_POINTS);
        let to = i64::try_from(NOW).unwrap();
        assert_eq!(request.to_minute, (to + 59) / 60);
        // NOW is 20 s into a minute: the hour spans 61 minute marks.
        assert_eq!(request.to_minute - request.from_minute, 61);
        assert_eq!(request.names, ["pipeline.frames_decoded"]);
    }

    #[test]
    fn the_range_is_rounded_to_whole_minutes_outward() {
        let request = parse_series(
            Some("names=a&from=2023-11-14T22:13:20Z&to=2023-11-14T22:20:01Z&maxPoints=10"),
            now(),
            30,
        )
        .unwrap();
        // 22:13:20 rounds down to 22:13, 22:20:01 up to 22:21.
        assert_eq!(request.to_minute - request.from_minute, 8);
        assert_eq!(request.max_points, 10);
    }

    #[test]
    fn every_limit_of_the_query_is_enforced() {
        let keep = 30;
        let ok = |q: &str| parse_series(Some(q), now(), keep).is_ok();
        let bad = |q: &str| parse_series(Some(q), now(), keep).unwrap_err();
        assert!(ok("names=a,b,c,d,e,f,g,h,i,j,k,l"));
        assert!(fields(&bad("names=a,b,c,d,e,f,g,h,i,j,k,l,m")).contains(&"names".to_owned()));
        assert!(fields(&bad("")).contains(&"names".to_owned()));
        assert!(fields(&bad("names=A")).contains(&"names".to_owned()));
        assert!(fields(&bad("names=a,a")).contains(&"names".to_owned()));
        assert!(fields(&bad(&format!("names={}", "a".repeat(65)))).contains(&"names".to_owned()));
        assert!(ok(&format!("names={}", "a".repeat(64))));
        assert!(ok("names=a&maxPoints=10"));
        assert!(ok("names=a&maxPoints=2000"));
        for points in ["9", "2001", "0", "-1", "x", "720.5", ""] {
            assert!(
                fields(&bad(&format!("names=a&maxPoints={points}")))
                    .contains(&"maxPoints".to_owned()),
                "{points}"
            );
        }
        for time in [
            "2023-11-14",
            "2023-11-14T22:13:20",
            "2023-11-14T22:13:20+01:00",
            "x",
        ] {
            assert!(
                fields(&bad(&format!("names=a&from={time}"))).contains(&"from".to_owned()),
                "{time}"
            );
        }
        assert!(
            fields(&bad(
                "names=a&from=2023-11-14T22:00:00Z&to=2023-11-14T22:00:00Z"
            ))
            .contains(&"to".to_owned())
        );
        assert!(
            fields(&bad(
                "names=a&from=2023-11-14T22:00:00Z&to=2023-11-14T21:00:00Z"
            ))
            .contains(&"to".to_owned())
        );
        assert!(fields(&bad("names=a&other=1")).contains(&"query".to_owned()));
        assert!(fields(&bad("names=a&names=b")).contains(&"query".to_owned()));
        // The range may be the days the history is kept, and no longer.
        assert!(ok(
            "names=a&from=2023-10-15T22:13:20Z&to=2023-11-14T22:13:20Z"
        ));
        assert!(
            fields(&bad(
                "names=a&from=2023-10-15T22:13:00Z&to=2023-11-14T22:14:00Z"
            ))
            .contains(&"from".to_owned())
        );
        assert!(
            parse_series(
                Some("names=a&from=2023-11-13T22:13:00Z&to=2023-11-14T22:14:00Z"),
                now(),
                1
            )
            .is_err()
        );
        assert!(
            parse_series(
                Some("names=a&from=2023-11-13T22:13:20Z&to=2023-11-14T22:13:20Z"),
                now(),
                1
            )
            .is_ok()
        );
    }
}
