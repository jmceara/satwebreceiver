// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history (task 170, table `receptions`): one record for each run of a pipeline
//! that reached `Running`, with when it started and ended, why it ended, what received it, the
//! statistics taken from the real metrics, and, through `stored_files.reception`, the products it
//! produced. The history cannot be rebuilt from the files (ADR-006), so it is part of every backup:
//! the logical export ([`crate::db::export`]) covers every table.
//!
//! A statistic the pipeline does not provide is `None` (unavailable): it is stored as `NULL` and
//! never read as zero. A run left open by a crash is closed as [`EndReason::Interrupted`] at the
//! next start, with the statistics of its last checkpoint and that checkpoint as the end time
//! ([`Reception::end_is_checkpoint`]); an interrupted run that never wrote a checkpoint has no end
//! time at all.
//!
//! The writers (`*_blocking`) are for the recorder's own thread, never a runtime worker; the
//! readers are asynchronous.

use std::time::SystemTime;

use crate::db::contract::{PAGE, page_params, query, transaction};
use crate::db::value::time_from_micros;
use crate::db::{Database, DbError, DbValue};

/// Most records of one page.
pub const MAX_PAGE: u32 = 200;
/// Most values of one filter.
pub const MAX_FILTER_VALUES: usize = 20;
/// Longest text of a filter or of an end detail, in bytes.
pub const MAX_TEXT_BYTES: usize = 256;

/// Why a reception ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndReason {
    /// The operator stopped it, or its source ended normally.
    Stopped,
    /// The pipeline failed.
    Error,
    /// The application stopped unexpectedly while it ran.
    Interrupted,
}

impl EndReason {
    /// The stable name: `stopped`, `error` or `interrupted`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Stopped => "stopped",
            Self::Error => "error",
            Self::Interrupted => "interrupted",
        }
    }

    /// The reason with this name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "stopped" => Some(Self::Stopped),
            "error" => Some(Self::Error),
            "interrupted" => Some(Self::Interrupted),
            _ => None,
        }
    }
}

/// Where the samples of a reception came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
    /// A receiver.
    Device,
    /// The playback of an IQ file: not a live reception.
    Playback,
}

impl SourceKind {
    /// The stable name: `device` or `playback`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Device => "device",
            Self::Playback => "playback",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        match name {
            "device" => Some(Self::Device),
            "playback" => Some(Self::Playback),
            _ => None,
        }
    }
}

/// What the recorder knows when a reception starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewReception {
    /// The identifier, also written in `stored_files.reception` of its products.
    pub id: String,
    /// The pipeline instance.
    pub instance: String,
    /// When the pipeline reached `Running` (UTC).
    pub started: SystemTime,
    /// The satellite profile.
    pub satellite: Option<String>,
    /// The version of that profile.
    pub satellite_version: Option<u32>,
    /// The plugin.
    pub plugin: String,
    /// The version of the plugin.
    pub plugin_version: Option<String>,
    /// The pipeline of the plugin.
    pub pipeline: String,
    /// The version of that pipeline.
    pub pipeline_version: Option<String>,
    /// A receiver or an IQ file.
    pub source_kind: SourceKind,
    /// The device identifier (an IQ file is `file:sn:<name>`).
    pub source_id: String,
    /// The model the driver reports, when known.
    pub source_model: Option<String>,
    /// The serial the driver reports, when known.
    pub source_serial: Option<String>,
    /// The center frequency in use, in hertz.
    pub frequency_hz: Option<u64>,
    /// The sample rate in use, in samples per second.
    pub sample_rate_hz: Option<u64>,
    /// The predicted pass the pass gate started the reception for (task 303); `None` for a
    /// reception started otherwise.
    pub pass: Option<PassMetadata>,
}

/// The predicted pass of a gated reception (task 303): estimates from the orbital elements.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PassMetadata {
    /// The predicted rise (acquisition of signal).
    pub aos: SystemTime,
    /// The predicted set (loss of signal).
    pub los: SystemTime,
    /// The predicted maximum elevation, degrees.
    pub max_elevation_deg: f64,
}

// `PassMetadata` holds a finite elevation (a NaN is never stored): the equality is total.
impl Eq for PassMetadata {}

/// The summary of one signal indicator over a reception.
#[derive(Clone, Debug, PartialEq)]
pub struct Quality {
    /// The indicator, a stable identifier such as `mer_db`.
    pub indicator: String,
    /// How many measurements the summary has.
    pub samples: u64,
    /// The smallest.
    pub min: f64,
    /// The mean.
    pub avg: f64,
    /// The largest.
    pub max: f64,
}

/// The statistics of a reception, copied from the metrics: `None` is unavailable.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Statistics {
    /// Packets received.
    pub packets_received: Option<u64>,
    /// Packets lost.
    pub packets_lost: Option<u64>,
    /// Decoding errors.
    pub decoding_errors: Option<u64>,
    /// Files reconstructed.
    pub files_reconstructed: Option<u64>,
    /// Images received.
    pub images_received: Option<u64>,
    /// Samples lost by the acquisition during the reception.
    pub sample_loss: Option<u64>,
    /// Buffer overruns of the acquisition during the reception.
    pub buffer_overruns: Option<u64>,
    /// The summary of the signal indicator, when the pipeline measures one.
    pub quality: Option<Quality>,
    /// The link quality summary of the pass as JSON text, written by a plugin that measures its
    /// link (task 310): its shape and version belong to the plugin. `None` is unavailable.
    pub link_summary: Option<String>,
}

/// A stored reception.
#[derive(Clone, Debug, PartialEq)]
pub struct Reception {
    /// What was known at the start.
    pub open: NewReception,
    /// When it ended; `None` while it runs, and for an interrupted run with no checkpoint.
    pub ended: Option<SystemTime>,
    /// Why it ended; `None` while it runs.
    pub end_reason: Option<EndReason>,
    /// A safe message of an error end.
    pub end_detail: Option<String>,
    /// `ended` is the last checkpoint of an interrupted run, not a measured end.
    pub end_is_checkpoint: bool,
    /// The last time the statistics were written.
    pub last_checkpoint: Option<SystemTime>,
    /// The statistics: final once ended, the last checkpoint while it runs.
    pub statistics: Statistics,
    /// How many products it produced.
    pub products: u64,
}

impl Reception {
    /// Whether it is still running.
    #[must_use]
    pub fn in_progress(&self) -> bool {
        self.end_reason.is_none()
    }
}

const COLUMNS: &str = "r.id, r.instance, r.started_at, r.ended_at, r.end_reason, r.end_detail, \
    r.end_is_checkpoint, r.last_checkpoint_at, r.satellite, r.satellite_version, r.plugin, \
    r.plugin_version, r.pipeline, r.pipeline_version, r.source_kind, r.source_id, r.source_model, \
    r.source_serial, r.frequency_hz, r.sample_rate_hz, r.packets_received, r.packets_lost, \
    r.decoding_errors, r.files_reconstructed, r.images_received, r.sample_loss, r.buffer_overruns, \
    r.quality_indicator, r.quality_samples, r.quality_min, r.quality_avg, r.quality_max, \
    (SELECT count(*) FROM stored_files f WHERE f.reception = r.id AND f.area = 'products' \
     AND f.parent_id IS NULL), r.pass_aos_at, r.pass_los_at, r.pass_max_elevation_deg, \
    r.link_summary";

fn optional_text(value: Option<&String>) -> DbValue {
    value.map_or(DbValue::Null, |text| DbValue::text(text.clone()))
}

fn optional_count(value: Option<u64>) -> DbValue {
    value.map_or(DbValue::Null, |n| {
        DbValue::Integer(i64::try_from(n).unwrap_or(i64::MAX))
    })
}

fn finite(value: f64) -> DbValue {
    if value.is_finite() {
        DbValue::Real(value)
    } else {
        DbValue::Null
    }
}

impl Reception {
    #[allow(clippy::too_many_lines, reason = "one line for each column")]
    fn from_row(row: &[DbValue]) -> Option<Self> {
        let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
        let integer = |i: usize| row.get(i).and_then(DbValue::as_i64);
        let count = |i: usize| integer(i).and_then(|n| u64::try_from(n).ok());
        let time = |i: usize| integer(i).map(time_from_micros);
        let real = |i: usize| row.get(i).and_then(DbValue::as_f64);
        let quality = text(27).and_then(|indicator| {
            Some(Quality {
                indicator,
                samples: count(28)?,
                min: real(29)?,
                avg: real(30)?,
                max: real(31)?,
            })
        });
        Some(Self {
            open: NewReception {
                id: text(0)?,
                instance: text(1)?,
                started: time(2)?,
                satellite: text(8),
                satellite_version: integer(9).and_then(|n| u32::try_from(n).ok()),
                plugin: text(10)?,
                plugin_version: text(11),
                pipeline: text(12)?,
                pipeline_version: text(13),
                source_kind: SourceKind::from_name(row.get(14)?.as_str()?)?,
                source_id: text(15)?,
                source_model: text(16),
                source_serial: text(17),
                frequency_hz: count(18),
                sample_rate_hz: count(19),
                pass: match (time(33), time(34), real(35)) {
                    (Some(aos), Some(los), Some(max_elevation_deg)) => Some(PassMetadata {
                        aos,
                        los,
                        max_elevation_deg,
                    }),
                    _ => None,
                },
            },
            ended: time(3),
            end_reason: text(4).and_then(|name| EndReason::from_name(&name)),
            end_detail: text(5),
            end_is_checkpoint: integer(6) == Some(1),
            last_checkpoint: time(7),
            statistics: Statistics {
                packets_received: count(20),
                packets_lost: count(21),
                decoding_errors: count(22),
                files_reconstructed: count(23),
                images_received: count(24),
                sample_loss: count(25),
                buffer_overruns: count(26),
                quality,
                link_summary: text(36),
            },
            products: count(32).unwrap_or(0),
        })
    }
}

/// The statistic columns, in the order of [`statistics_values`].
const STATISTIC_SET: &str = "packets_received = ?, packets_lost = ?, decoding_errors = ?, \
    files_reconstructed = ?, images_received = ?, sample_loss = ?, buffer_overruns = ?, \
    quality_indicator = ?, quality_samples = ?, quality_min = ?, quality_avg = ?, quality_max = ?, \
    link_summary = ?";

fn statistics_values(stats: &Statistics) -> Vec<DbValue> {
    let quality = stats.quality.as_ref();
    vec![
        optional_count(stats.packets_received),
        optional_count(stats.packets_lost),
        optional_count(stats.decoding_errors),
        optional_count(stats.files_reconstructed),
        optional_count(stats.images_received),
        optional_count(stats.sample_loss),
        optional_count(stats.buffer_overruns),
        quality.map_or(DbValue::Null, |q| DbValue::text(q.indicator.clone())),
        quality.map_or(DbValue::Null, |q| optional_count(Some(q.samples))),
        quality.map_or(DbValue::Null, |q| finite(q.min)),
        quality.map_or(DbValue::Null, |q| finite(q.avg)),
        quality.map_or(DbValue::Null, |q| finite(q.max)),
        optional_text(stats.link_summary.as_ref()),
    ]
}

/// Records the start of a reception. A second record with the same identifier is refused (a
/// constraint error).
///
/// # Errors
///
/// The database error.
pub fn open_blocking(database: &Database, new: &NewReception) -> Result<(), DbError> {
    let new = new.clone();
    database.write_blocking(move |session| {
        crate::db::contract::execute(
            session,
            "INSERT INTO receptions (id, instance, started_at, satellite, satellite_version, \
             plugin, plugin_version, pipeline, pipeline_version, source_kind, source_id, \
             source_model, source_serial, frequency_hz, sample_rate_hz, pass_aos_at, \
             pass_los_at, pass_max_elevation_deg) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            &[
                DbValue::text(new.id.clone()),
                DbValue::text(new.instance.clone()),
                DbValue::from_time(new.started),
                optional_text(new.satellite.as_ref()),
                optional_count(new.satellite_version.map(u64::from)),
                DbValue::text(new.plugin.clone()),
                optional_text(new.plugin_version.as_ref()),
                DbValue::text(new.pipeline.clone()),
                optional_text(new.pipeline_version.as_ref()),
                DbValue::text(new.source_kind.name()),
                DbValue::text(new.source_id.clone()),
                optional_text(new.source_model.as_ref()),
                optional_text(new.source_serial.as_ref()),
                optional_count(new.frequency_hz),
                optional_count(new.sample_rate_hz),
                new.pass
                    .map_or(DbValue::Null, |p| DbValue::from_time(p.aos)),
                new.pass
                    .map_or(DbValue::Null, |p| DbValue::from_time(p.los)),
                new.pass
                    .map_or(DbValue::Null, |p| finite(p.max_elevation_deg)),
            ],
        )
        .map(|_| ())
    })
}

/// Writes the statistics of a reception in progress and the time they were taken. Does nothing
/// (returns `false`) for a reception that is closed or unknown.
///
/// # Errors
///
/// The database error.
pub fn checkpoint_blocking(
    database: &Database,
    id: &str,
    at: SystemTime,
    stats: &Statistics,
) -> Result<bool, DbError> {
    let id = id.to_owned();
    let mut params = vec![DbValue::from_time(at)];
    params.extend(statistics_values(stats));
    params.push(DbValue::text(id));
    database.write_blocking(move |session| {
        crate::db::contract::execute(
            session,
            &format!(
                "UPDATE receptions SET last_checkpoint_at = ?, {STATISTIC_SET} \
                 WHERE id = ? AND end_reason IS NULL"
            ),
            &params,
        )
        .map(|changed| changed > 0)
    })
}

/// Closes a reception in progress with its final statistics. Returns `false` when it is closed
/// already or unknown (a reception ends once).
///
/// # Errors
///
/// The database error; `InvalidRequest` for `Interrupted` (only [`recover_interrupted_blocking`]
/// closes a reception that way).
pub fn close_blocking(
    database: &Database,
    id: &str,
    ended: SystemTime,
    reason: EndReason,
    detail: Option<&str>,
    stats: &Statistics,
) -> Result<bool, DbError> {
    if reason == EndReason::Interrupted {
        return Err(DbError::InvalidRequest("end reason"));
    }
    let detail = detail.map(|text| truncate(text, MAX_TEXT_BYTES));
    let mut params = vec![
        DbValue::from_time(ended),
        DbValue::text(reason.name()),
        detail.map_or(DbValue::Null, DbValue::Text),
        DbValue::from_time(ended),
    ];
    params.extend(statistics_values(stats));
    params.push(DbValue::text(id));
    database.write_blocking(move |session| {
        crate::db::contract::execute(
            session,
            &format!(
                "UPDATE receptions SET ended_at = ?, end_reason = ?, end_detail = ?, \
                 end_is_checkpoint = 0, last_checkpoint_at = ?, {STATISTIC_SET} \
                 WHERE id = ? AND end_reason IS NULL"
            ),
            &params,
        )
        .map(|changed| changed > 0)
    })
}

/// Closes every reception left open as `Interrupted`: the end is its last checkpoint (none when it
/// never wrote one), the statistics stay those of that checkpoint. Returns how many were closed.
///
/// # Errors
///
/// The database error.
pub fn recover_interrupted_blocking(database: &Database) -> Result<u64, DbError> {
    database.write_blocking(|session| {
        transaction(session, |session| {
            crate::db::contract::execute(
                session,
                "UPDATE receptions SET end_reason = 'interrupted', ended_at = last_checkpoint_at, \
                 end_is_checkpoint = 1 WHERE end_reason IS NULL",
                &[],
            )
        })
    })
}

fn truncate(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// The `end` filter of a listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndFilter {
    /// Still running.
    InProgress,
    /// Ended for this reason.
    Ended(EndReason),
}

impl EndFilter {
    /// The filter with this name: `in_progress`, `stopped`, `error` or `interrupted`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        if name == "in_progress" {
            return Some(Self::InProgress);
        }
        EndReason::from_name(name).map(Self::Ended)
    }
}

/// A query of the history: any combination of the criteria, ordered by start time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceptionQuery {
    /// Started at or after.
    pub from: Option<SystemTime>,
    /// Started before.
    pub to: Option<SystemTime>,
    /// Satellite is one of (empty: any).
    pub satellite: Vec<String>,
    /// Pipeline is one of.
    pub pipeline: Vec<String>,
    /// End is one of.
    pub end: Vec<EndFilter>,
    /// Newest first.
    pub descending: bool,
    /// Records per page (1 to [`MAX_PAGE`]).
    pub limit: u32,
    /// Records to skip.
    pub offset: u64,
}

impl Default for ReceptionQuery {
    fn default() -> Self {
        Self {
            from: None,
            to: None,
            satellite: Vec::new(),
            pipeline: Vec::new(),
            end: Vec::new(),
            descending: true,
            limit: 50,
            offset: 0,
        }
    }
}

fn conditions(q: &ReceptionQuery) -> (String, Vec<DbValue>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut params = Vec::new();
    let mut any_of = |column: &str, values: &[String]| {
        if !values.is_empty() {
            clauses.push(format!(
                "{column} IN ({})",
                vec!["?"; values.len()].join(", ")
            ));
            params.extend(values.iter().cloned().map(DbValue::Text));
        }
    };
    any_of("r.satellite", &q.satellite);
    any_of("r.pipeline", &q.pipeline);
    if !q.end.is_empty() {
        let mut parts = Vec::new();
        let mut reasons = Vec::new();
        for end in &q.end {
            match end {
                EndFilter::InProgress => parts.push("r.end_reason IS NULL".to_owned()),
                EndFilter::Ended(reason) => reasons.push(DbValue::text(reason.name())),
            }
        }
        if !reasons.is_empty() {
            parts.push(format!(
                "r.end_reason IN ({})",
                vec!["?"; reasons.len()].join(", ")
            ));
            params.extend(reasons);
        }
        clauses.push(format!("({})", parts.join(" OR ")));
    }
    if let Some(from) = q.from {
        clauses.push("r.started_at >= ?".to_owned());
        params.push(DbValue::from_time(from));
    }
    if let Some(to) = q.to {
        clauses.push("r.started_at < ?".to_owned());
        params.push(DbValue::from_time(to));
    }
    if clauses.is_empty() {
        (String::new(), params)
    } else {
        (format!(" WHERE {}", clauses.join(" AND ")), params)
    }
}

/// A page of the history and the number of records that match the query.
#[derive(Clone, Debug, PartialEq)]
pub struct ReceptionPage {
    /// The records of the page.
    pub items: Vec<Reception>,
    /// How many records match the query.
    pub total: u64,
}

/// The records that match `q`, ordered by start (ties by identifier), one page.
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database, q: &ReceptionQuery) -> Result<ReceptionPage, DbError> {
    let q = q.clone();
    database
        .read(move |session| {
            let (filter, mut params) = conditions(&q);
            let total = query(
                session,
                &format!("SELECT count(*) FROM receptions r{filter}"),
                &params,
            )?;
            let total = total
                .rows
                .first()
                .and_then(|row| row.first())
                .and_then(DbValue::as_i64)
                .and_then(|n| u64::try_from(n).ok())
                .ok_or(DbError::Failed)?;
            let direction = if q.descending { "DESC" } else { "ASC" };
            params.extend(page_params(q.limit.clamp(1, MAX_PAGE), q.offset));
            let rows = query(
                session,
                &format!(
                    "SELECT {COLUMNS} FROM receptions r{filter} \
                     ORDER BY r.started_at {direction}, r.id {direction}{PAGE}"
                ),
                &params,
            )?;
            Ok(ReceptionPage {
                items: rows
                    .rows
                    .iter()
                    .filter_map(|row| Reception::from_row(row))
                    .collect(),
                total,
            })
        })
        .await
}

/// The reception with this identifier.
///
/// # Errors
///
/// The database error.
pub async fn get(database: &Database, id: &str) -> Result<Option<Reception>, DbError> {
    let id = id.to_owned();
    database
        .read(move |session| {
            let rows = query(
                session,
                &format!("SELECT {COLUMNS} FROM receptions r WHERE r.id = ?"),
                &[DbValue::text(id)],
            )?;
            Ok(rows.rows.first().and_then(|row| Reception::from_row(row)))
        })
        .await
}

/// The reception with this identifier, for a dedicated thread.
///
/// # Errors
///
/// The database error.
pub fn get_blocking(database: &Database, id: &str) -> Result<Option<Reception>, DbError> {
    let id = id.to_owned();
    database.read_blocking(move |session| {
        let rows = query(
            session,
            &format!("SELECT {COLUMNS} FROM receptions r WHERE r.id = ?"),
            &[DbValue::text(id)],
        )?;
        Ok(rows.rows.first().and_then(|row| Reception::from_row(row)))
    })
}

/// The values the history lists can be narrowed by: the satellites and the pipelines of the
/// records, sorted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    /// The satellites of the records.
    pub satellites: Vec<String>,
    /// The pipelines of the records.
    pub pipelines: Vec<String>,
}

/// The satellites and the pipelines that appear in the history.
///
/// # Errors
///
/// The database error.
pub async fn facets(database: &Database) -> Result<Facets, DbError> {
    database
        .read(|session| {
            let column = |session: &mut dyn crate::db::contract::Session, name: &str| {
                let rows = query(
                    session,
                    &format!(
                        "SELECT DISTINCT {name} FROM receptions WHERE {name} IS NOT NULL \
                         ORDER BY {name} LIMIT 200"
                    ),
                    &[],
                )?;
                Ok::<_, DbError>(
                    rows.rows
                        .iter()
                        .filter_map(|row| row.first().and_then(DbValue::as_str).map(str::to_owned))
                        .collect::<Vec<_>>(),
                )
            };
            Ok(Facets {
                satellites: column(session, "satellite")?,
                pipelines: column(session, "pipeline")?,
            })
        })
        .await
}

/// A change of the history, published when the recorder writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReceptionEvent {
    /// A reception started.
    Opened {
        /// Its identifier.
        id: String,
    },
    /// Its statistics were written.
    Checkpointed {
        /// Its identifier.
        id: String,
    },
    /// It ended.
    Closed {
        /// Its identifier.
        id: String,
    },
}
