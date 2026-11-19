// SPDX-License-Identifier: GPL-3.0-or-later

//! The antenna alignment log (task 114, table `alignment_log`): the readings an operator records
//! while aligning an antenna. Each entry holds the azimuth, elevation and skew the operator
//! entered (any of them may be left out), free notes, the SDR device and satellite profile it was
//! taken with, and the signal values read at that moment, the two sources kept apart: the
//! spectrum estimate (SNR and channel power of the selected band) and the decoder metrics of a
//! running pipeline. A value a source did not have is `None`, never zero. Since migration 13
//! (task 260) an entry also keeps the receiver gain the device reported as applied, as compact
//! JSON text the API writes and reads; the store only bounds its length.
//!
//! The log is bounded ([`MAX_ENTRIES`]): a full log refuses a new entry until one is deleted, so
//! nothing is dropped silently. The station location is never stored here.

use std::time::SystemTime;

use crate::db::contract::{execute, query, transaction};
use crate::db::value::{micros_from_time, time_from_micros};
use crate::db::{Database, DbError, DbValue};

/// Most entries the log holds.
pub const MAX_ENTRIES: u32 = 1_000;
/// Longest notes text, in bytes.
pub const MAX_NOTES_BYTES: usize = 2_000;
/// Longest device or satellite identifier, in bytes.
pub const MAX_NAME_BYTES: usize = 256;
/// Longest gain text (compact JSON), in bytes.
pub const MAX_GAIN_BYTES: usize = 2_048;

/// The spectrum estimate recorded with an entry.
#[derive(Clone, Debug, PartialEq)]
pub struct SpectrumReading {
    /// Signal-to-noise ratio of the band, decibels.
    pub snr_db: f64,
    /// Channel power of the band, dBFS.
    pub channel_power_dbfs: f64,
    /// The level of the indicator (`none`, `weak`, `usable` or `good`).
    pub level: String,
}

/// The decoder metrics recorded with an entry; each is `None` when the pipeline did not publish it.
#[derive(Clone, Debug, PartialEq)]
pub struct DecoderReading {
    /// Channel symbol error rate, percent (an estimate).
    pub channel_error_rate_percent: Option<f64>,
    /// Mean input level, dBFS (an estimate).
    pub signal_level_dbfs: Option<f64>,
}

/// An entry to store.
#[derive(Clone, Debug, PartialEq)]
pub struct NewEntry {
    /// When the reading was recorded.
    pub recorded_at: SystemTime,
    /// The SDR device the reading was taken with.
    pub device: Option<String>,
    /// The satellite profile the antenna was pointed at.
    pub satellite: Option<String>,
    /// Azimuth entered by the operator, degrees.
    pub azimuth_deg: Option<f64>,
    /// Elevation entered by the operator, degrees.
    pub elevation_deg: Option<f64>,
    /// Skew entered by the operator, degrees.
    pub skew_deg: Option<f64>,
    /// Free notes.
    pub notes: String,
    /// The spectrum estimate at that moment.
    pub spectrum: Option<SpectrumReading>,
    /// The decoder metrics at that moment.
    pub decoder: Option<DecoderReading>,
    /// The receiver gain the device reported as applied at that moment (compact JSON); `None`
    /// when no device was named or it had no applied settings.
    pub gain: Option<String>,
}

/// A stored entry.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Identifier, increasing with the order of recording.
    pub id: i64,
    /// What was stored.
    pub entry: NewEntry,
}

/// Why an entry was not stored.
#[derive(Debug)]
pub enum RecordError {
    /// The log holds [`MAX_ENTRIES`] entries.
    Full,
    /// The database failed.
    Database(DbError),
}

impl From<DbError> for RecordError {
    fn from(error: DbError) -> Self {
        Self::Database(error)
    }
}

fn real(value: Option<f64>) -> DbValue {
    value
        .filter(|v| v.is_finite())
        .map_or(DbValue::Null, DbValue::Real)
}

fn optional_text(value: Option<&String>) -> DbValue {
    value.map_or(DbValue::Null, |text| DbValue::text(text.clone()))
}

/// Whether the fields of `entry` can be stored: the lengths are within the limits and every number
/// is finite.
#[must_use]
pub fn is_valid(entry: &NewEntry) -> bool {
    let name_ok = |name: &Option<String>| {
        name.as_ref()
            .is_none_or(|name| !name.is_empty() && name.len() <= MAX_NAME_BYTES)
    };
    let finite = |value: Option<f64>| value.is_none_or(f64::is_finite);
    name_ok(&entry.device)
        && name_ok(&entry.satellite)
        && entry.notes.len() <= MAX_NOTES_BYTES
        && entry
            .gain
            .as_ref()
            .is_none_or(|g| !g.is_empty() && g.len() <= MAX_GAIN_BYTES)
        && finite(entry.azimuth_deg)
        && finite(entry.elevation_deg)
        && finite(entry.skew_deg)
        && entry
            .spectrum
            .as_ref()
            .is_none_or(|s| s.snr_db.is_finite() && s.channel_power_dbfs.is_finite())
        && entry
            .decoder
            .as_ref()
            .is_none_or(|d| finite(d.channel_error_rate_percent) && finite(d.signal_level_dbfs))
}

/// Stores an entry and returns its identifier (the largest one plus one).
///
/// # Errors
///
/// [`RecordError::Full`] when the log holds [`MAX_ENTRIES`] entries; the database error;
/// `InvalidRequest` for an entry that [`is_valid`] refuses.
pub async fn record(database: &Database, entry: NewEntry) -> Result<i64, RecordError> {
    if !is_valid(&entry) {
        return Err(RecordError::Database(DbError::InvalidRequest(
            "alignment entry",
        )));
    }
    let stored = database
        .write(move |session| {
            transaction(session, |session| {
                let rows = query(
                    session,
                    "SELECT COUNT(*), COALESCE(MAX(id), 0) FROM alignment_log",
                    &[],
                )?;
                let row = rows.rows.first();
                let count = row
                    .and_then(|r| r.first())
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                let largest = row
                    .and_then(|r| r.get(1))
                    .and_then(DbValue::as_i64)
                    .unwrap_or(0);
                if count >= i64::from(MAX_ENTRIES) {
                    return Ok(None);
                }
                let id = largest.saturating_add(1);
                let (snr, power, level) = entry.spectrum.as_ref().map_or(
                    (DbValue::Null, DbValue::Null, DbValue::Null),
                    |s| {
                        (
                            real(Some(s.snr_db)),
                            real(Some(s.channel_power_dbfs)),
                            DbValue::text(s.level.clone()),
                        )
                    },
                );
                let (error_rate, input_level) = entry
                    .decoder
                    .as_ref()
                    .map_or((DbValue::Null, DbValue::Null), |d| {
                        (
                            real(d.channel_error_rate_percent),
                            real(d.signal_level_dbfs),
                        )
                    });
                execute(
                    session,
                    "INSERT INTO alignment_log (id, recorded_at, device, satellite, azimuth_deg, \
                     elevation_deg, skew_deg, notes, spectrum_snr_db, spectrum_channel_power_dbfs, \
                     spectrum_level, decoder_channel_error_rate_percent, decoder_signal_level_dbfs, \
                     gain) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    &[
                        DbValue::Integer(id),
                        DbValue::Integer(micros_from_time(entry.recorded_at)),
                        optional_text(entry.device.as_ref()),
                        optional_text(entry.satellite.as_ref()),
                        real(entry.azimuth_deg),
                        real(entry.elevation_deg),
                        real(entry.skew_deg),
                        DbValue::text(entry.notes.clone()),
                        snr,
                        power,
                        level,
                        error_rate,
                        input_level,
                        optional_text(entry.gain.as_ref()),
                    ],
                )?;
                Ok(Some(id))
            })
        })
        .await?;
    stored.ok_or(RecordError::Full)
}

const SELECT: &str = "SELECT id, recorded_at, device, satellite, azimuth_deg, elevation_deg, \
                      skew_deg, notes, spectrum_snr_db, spectrum_channel_power_dbfs, \
                      spectrum_level, decoder_channel_error_rate_percent, \
                      decoder_signal_level_dbfs, gain FROM alignment_log";

fn entry_of(row: &[DbValue]) -> Option<Entry> {
    let text = |i: usize| row.get(i).and_then(DbValue::as_str).map(str::to_owned);
    let number = |i: usize| row.get(i).and_then(DbValue::as_f64);
    let spectrum = match (number(8), number(9), text(10)) {
        (Some(snr_db), Some(channel_power_dbfs), Some(level)) => Some(SpectrumReading {
            snr_db,
            channel_power_dbfs,
            level,
        }),
        _ => None,
    };
    let decoder = match (number(11), number(12)) {
        (None, None) => None,
        (channel_error_rate_percent, signal_level_dbfs) => Some(DecoderReading {
            channel_error_rate_percent,
            signal_level_dbfs,
        }),
    };
    Some(Entry {
        id: row.first()?.as_i64()?,
        entry: NewEntry {
            recorded_at: time_from_micros(row.get(1)?.as_i64()?),
            device: text(2),
            satellite: text(3),
            azimuth_deg: number(4),
            elevation_deg: number(5),
            skew_deg: number(6),
            notes: text(7).unwrap_or_default(),
            spectrum,
            decoder,
            gain: text(13),
        },
    })
}

/// The entries, newest first, at most [`MAX_ENTRIES`].
///
/// # Errors
///
/// The database error.
pub async fn list(database: &Database) -> Result<Vec<Entry>, DbError> {
    database
        .read(|session| {
            let rows = query(
                session,
                &format!("{SELECT} ORDER BY recorded_at DESC, id DESC LIMIT ?"),
                &[DbValue::Integer(i64::from(MAX_ENTRIES))],
            )?;
            Ok(rows.rows.iter().filter_map(|row| entry_of(row)).collect())
        })
        .await
}

/// Deletes an entry; `false` when there is none with that identifier.
///
/// # Errors
///
/// The database error.
pub async fn delete(database: &Database, id: i64) -> Result<bool, DbError> {
    database
        .write(move |session| {
            let removed = execute(
                session,
                "DELETE FROM alignment_log WHERE id = ?",
                &[DbValue::Integer(id)],
            )?;
            Ok(removed > 0)
        })
        .await
}
