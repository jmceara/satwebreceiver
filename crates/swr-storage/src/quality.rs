// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception quality history (task 226, tables `quality_minute` and `quality_series`): per
//! minute and per measurement name, the minimum, mean, maximum and last value, how many values
//! were folded and how many samples were unavailable. The recorder of the composition root writes
//! one transaction for each finished minute set ([`insert_minutes_blocking`]); the REST resources
//! read with server-side downsampling ([`query_series`]); the retention of this table is
//! [`delete_before_blocking`] (operational history, not received products: it is not in the
//! backup set, only in the logical export that covers every table).
//!
//! A value the measurement did not have is `None` (unavailable), never zero: a minute in which
//! every sample was unavailable has `samples = 0`, no value, and the count of the unavailable
//! samples.
//!
//! The writers (`*_blocking`) are for a dedicated thread, never a runtime worker; the readers are
//! asynchronous.

use crate::db::contract::{execute, query, transaction, upsert};
use crate::db::{Database, DbError, DbValue};

/// Longest measurement name, in bytes (the limit of the monitor).
pub const MAX_NAME_BYTES: usize = 64;
/// Most names of one series query.
pub const MAX_SERIES_NAMES: usize = 64;
/// Most names the list returns.
pub const MAX_NAMES: u32 = 2_000;
/// Minutes deleted in one transaction by the retention, so the writer is never held for long.
const DELETE_BATCH_MINUTES: i64 = 360;

const COLUMNS: &[&str] = &[
    "name",
    "minute",
    "min",
    "max",
    "mean",
    "last",
    "samples",
    "unavailable",
];
const KEYS: &[&str] = &["name", "minute"];

/// The aggregate of one measurement in one UTC minute.
#[derive(Clone, Debug, PartialEq)]
pub struct MinuteAggregate {
    /// The measurement name.
    pub name: String,
    /// The minute, whole minutes since the Unix epoch (UTC).
    pub minute: i64,
    /// The smallest value; `None` when no value was available.
    pub min: Option<f64>,
    /// The largest value.
    pub max: Option<f64>,
    /// The mean of the values.
    pub mean: Option<f64>,
    /// The last value.
    pub last: Option<f64>,
    /// How many values were folded.
    pub samples: u64,
    /// How many samples of the minute were unavailable.
    pub unavailable: u64,
}

fn real(value: Option<f64>) -> DbValue {
    value
        .filter(|v| v.is_finite())
        .map_or(DbValue::Null, DbValue::Real)
}

fn count(value: u64) -> DbValue {
    DbValue::Integer(i64::try_from(value).unwrap_or(i64::MAX))
}

/// Whether `name` can be stored: 1 to [`MAX_NAME_BYTES`] bytes.
#[must_use]
pub fn is_valid_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= MAX_NAME_BYTES
}

/// Writes the aggregates in **one transaction** (all or nothing); a row of the same name and
/// minute is replaced. Returns how many rows were written.
///
/// # Errors
///
/// The database error; `InvalidRequest` for a name that cannot be stored.
pub fn insert_minutes_blocking(
    database: &Database,
    rows: Vec<MinuteAggregate>,
) -> Result<u64, DbError> {
    if rows.is_empty() {
        return Ok(0);
    }
    if rows.iter().any(|row| !is_valid_name(&row.name)) {
        return Err(DbError::InvalidRequest("name"));
    }
    database.write_blocking(move |session| {
        transaction(session, |session| {
            let values: Vec<Vec<DbValue>> = rows
                .iter()
                .map(|row| {
                    vec![
                        DbValue::text(row.name.clone()),
                        DbValue::Integer(row.minute),
                        real(row.min),
                        real(row.max),
                        real(row.mean),
                        real(row.last),
                        count(row.samples),
                        count(row.unavailable),
                    ]
                })
                .collect();
            upsert(session, "quality_minute", COLUMNS, KEYS, &values)?;
            // The newest minute of each name, so the list of names needs no scan of the rows.
            let mut newest: Vec<(&str, i64)> = Vec::new();
            for row in &rows {
                match newest.iter_mut().find(|(name, _)| *name == row.name) {
                    Some(entry) => entry.1 = entry.1.max(row.minute),
                    None => newest.push((&row.name, row.minute)),
                }
            }
            let mut series: Vec<Vec<DbValue>> = Vec::with_capacity(newest.len());
            for (name, minute) in newest {
                // A minute written again (a restart within it) never moves the newest back.
                let stored = query(
                    session,
                    "SELECT last_minute FROM quality_series WHERE name = ?",
                    &[DbValue::text(name)],
                )?
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64);
                series.push(vec![
                    DbValue::text(name),
                    DbValue::Integer(stored.map_or(minute, |stored| stored.max(minute))),
                ]);
            }
            upsert(
                session,
                "quality_series",
                &["name", "last_minute"],
                &["name"],
                &series,
            )?;
            Ok(u64::try_from(rows.len()).unwrap_or(u64::MAX))
        })
    })
}

/// A stored name with the minute of its newest row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredName {
    /// The measurement name.
    pub name: String,
    /// Its newest minute, whole minutes since the Unix epoch.
    pub last_minute: i64,
}

/// The names that have stored minutes, sorted, at most [`MAX_NAMES`].
///
/// # Errors
///
/// The database error.
pub async fn names(database: &Database) -> Result<Vec<StoredName>, DbError> {
    database
        .read(|session| {
            let rows = query(
                session,
                "SELECT name, last_minute FROM quality_series ORDER BY name LIMIT ?",
                &[DbValue::Integer(i64::from(MAX_NAMES))],
            )?;
            Ok(rows
                .rows
                .iter()
                .filter_map(|row| {
                    Some(StoredName {
                        name: row.first()?.as_str()?.to_owned(),
                        last_minute: row.get(1)?.as_i64()?,
                    })
                })
                .collect())
        })
        .await
}

/// One point of a series: a minute, or a bucket of minutes.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesPoint {
    /// The first minute of the point, whole minutes since the Unix epoch (UTC).
    pub minute: i64,
    /// The smallest value of the point.
    pub min: Option<f64>,
    /// The mean of the values, weighted by the number of samples of each minute.
    pub mean: Option<f64>,
    /// The largest value.
    pub max: Option<f64>,
    /// The last value of the last minute of the point.
    pub last: Option<f64>,
    /// How many values the point folds.
    pub samples: u64,
    /// How many samples were unavailable.
    pub unavailable: u64,
}

/// The points of one name, oldest first.
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesData {
    /// The measurement name.
    pub name: String,
    /// The points.
    pub points: Vec<SeriesPoint>,
}

/// The answer of [`query_series`].
#[derive(Clone, Debug, PartialEq)]
pub struct SeriesResult {
    /// Minutes in each point: 1 when the range has no more minutes than `max_points`.
    pub bucket_minutes: u32,
    /// One entry for each name asked for, in the order asked, with no points for a name that has
    /// none in the range.
    pub series: Vec<SeriesData>,
}

/// The minutes of each point of a range: `ceil(minutes / max_points)`, at least 1.
#[must_use]
pub fn bucket_minutes(from_minute: i64, to_minute: i64, max_points: u32) -> u32 {
    let minutes = to_minute.saturating_sub(from_minute).max(1);
    let max_points = i64::from(max_points.max(1));
    u32::try_from((minutes + max_points - 1) / max_points).unwrap_or(u32::MAX)
}

fn number(value: Option<&DbValue>) -> Option<f64> {
    match value? {
        DbValue::Real(v) => Some(*v),
        #[allow(clippy::cast_precision_loss)] // sample counts far below 2^52
        DbValue::Integer(v) => Some(*v as f64),
        _ => None,
    }
}

fn counter(value: Option<&DbValue>) -> u64 {
    value
        .and_then(DbValue::as_i64)
        .and_then(|n| u64::try_from(n).ok())
        .unwrap_or(0)
}

/// The minutes `[from_minute, to_minute)` of each name. When the range has more minutes than
/// `max_points`, the minutes are aggregated in SQL in buckets of [`bucket_minutes`] minutes
/// counted from `from_minute` (`GROUP BY (minute - from) / bucket`): the smallest minimum, the
/// largest maximum, the mean weighted by the samples, the last value of the last minute of the
/// bucket, and the sums of the samples and of the unavailable samples. A range of `max_points`
/// minutes or fewer returns the stored minutes as they are. The number of points of a series
/// never exceeds `max_points`.
///
/// The integer division of the bucket expression truncates (the contract of every backend).
///
/// # Errors
///
/// The database error; `InvalidRequest` for an empty range, no name, too many names or
/// `max_points` of 0.
pub async fn query_series(
    database: &Database,
    names: &[String],
    from_minute: i64,
    to_minute: i64,
    max_points: u32,
) -> Result<SeriesResult, DbError> {
    if to_minute <= from_minute || max_points == 0 || names.is_empty() {
        return Err(DbError::InvalidRequest("range"));
    }
    if names.len() > MAX_SERIES_NAMES {
        return Err(DbError::InvalidRequest("names"));
    }
    let bucket = bucket_minutes(from_minute, to_minute, max_points);
    let names = names.to_vec();
    database
        .read(move |session| {
            let mut series = Vec::with_capacity(names.len());
            for name in &names {
                let points = if bucket == 1 {
                    let rows = query(
                        session,
                        "SELECT minute, min, mean, max, last, samples, unavailable \
                         FROM quality_minute WHERE name = ? AND minute >= ? AND minute < ? \
                         ORDER BY minute",
                        &[
                            DbValue::text(name.clone()),
                            DbValue::Integer(from_minute),
                            DbValue::Integer(to_minute),
                        ],
                    )?;
                    rows.rows
                        .iter()
                        .filter_map(|row| {
                            Some(SeriesPoint {
                                minute: row.first()?.as_i64()?,
                                min: number(row.get(1)),
                                mean: number(row.get(2)),
                                max: number(row.get(3)),
                                last: number(row.get(4)),
                                samples: counter(row.get(5)),
                                unavailable: counter(row.get(6)),
                            })
                        })
                        .collect()
                } else {
                    let rows = query(
                        session,
                        "SELECT x.bucket, x.lowest, x.highest, x.weighted, x.weight, \
                         x.samples, x.unavailable, t.last \
                         FROM (SELECT (minute - ?) / ? AS bucket, MIN(min) AS lowest, \
                         MAX(max) AS highest, \
                         SUM(CASE WHEN mean IS NULL THEN 0.0 ELSE mean * samples END) AS weighted, \
                         SUM(CASE WHEN mean IS NULL THEN 0 ELSE samples END) AS weight, \
                         SUM(samples) AS samples, SUM(unavailable) AS unavailable, \
                         MAX(minute) AS newest \
                         FROM quality_minute WHERE name = ? AND minute >= ? AND minute < ? \
                         GROUP BY bucket) x \
                         JOIN quality_minute t ON t.name = ? AND t.minute = x.newest \
                         ORDER BY x.bucket",
                        &[
                            DbValue::Integer(from_minute),
                            DbValue::Integer(i64::from(bucket)),
                            DbValue::text(name.clone()),
                            DbValue::Integer(from_minute),
                            DbValue::Integer(to_minute),
                            DbValue::text(name.clone()),
                        ],
                    )?;
                    rows.rows
                        .iter()
                        .filter_map(|row| {
                            let index = row.first()?.as_i64()?;
                            let weight = number(row.get(4)).unwrap_or(0.0);
                            let mean = (weight > 0.0)
                                .then(|| number(row.get(3)).map(|sum| sum / weight))
                                .flatten();
                            Some(SeriesPoint {
                                minute: from_minute + index * i64::from(bucket),
                                min: number(row.get(1)),
                                mean,
                                max: number(row.get(2)),
                                last: number(row.get(7)),
                                samples: counter(row.get(5)),
                                unavailable: counter(row.get(6)),
                            })
                        })
                        .collect()
                };
                series.push(SeriesData {
                    name: name.clone(),
                    points,
                });
            }
            Ok(SeriesResult {
                bucket_minutes: bucket,
                series,
            })
        })
        .await
}

/// Deletes the minutes before `cutoff_minute` (exclusive) in transactions of at most six hours of
/// minutes each, so the single writer is never held for long, and forgets the names whose newest
/// minute is older. Returns how many rows were deleted.
///
/// # Errors
///
/// The database error.
pub fn delete_before_blocking(database: &Database, cutoff_minute: i64) -> Result<u64, DbError> {
    let mut deleted = 0;
    loop {
        let batch = database.write_blocking(move |session| {
            let oldest = query(session, "SELECT MIN(minute) FROM quality_minute", &[])?
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64);
            let Some(oldest) = oldest.filter(|oldest| *oldest < cutoff_minute) else {
                return Ok(None);
            };
            let end = oldest
                .saturating_add(DELETE_BATCH_MINUTES)
                .min(cutoff_minute);
            execute(
                session,
                "DELETE FROM quality_minute WHERE minute < ?",
                &[DbValue::Integer(end)],
            )
            .map(Some)
        })?;
        match batch {
            Some(rows) => deleted += rows,
            None => break,
        }
    }
    database.write_blocking(move |session| {
        execute(
            session,
            "DELETE FROM quality_series WHERE last_minute < ?",
            &[DbValue::Integer(cutoff_minute)],
        )
        .map(|_| ())
    })?;
    Ok(deleted)
}
