// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history as a table for export (task 351, format `swr.receptions` version 1 of
//! [ADR-040](../../../docs/architecture/decisions/ADR-040-export-and-integration-hooks.md)): the
//! columns and the row of a [`Reception`], written by [`crate::table`].
//!
//! Left out on purpose: the source identifier (it holds the whole serial) and the rise, set and
//! maximum elevation of a predicted pass (a few of them give the position of the station). The
//! serial is exported masked, by the function the caller passes. A statistic the pipeline did not
//! provide is empty, never zero; a reception in progress has `inProgress` true and no end.

use std::time::SystemTime;

use crate::layout::utc_timestamp;
use crate::receptions::{EndReason, Reception, SourceKind};
use crate::table::{Cell, TableSpec};

/// The format name and the columns of the reception export, version 1. A new column goes at the
/// end and keeps the version.
pub const RECEPTIONS_TABLE: TableSpec = TableSpec {
    format: "swr.receptions",
    version: 1,
    columns: &[
        "id",
        "instance",
        "startedAtUtc",
        "endedAtUtc",
        "endedAtIsCheckpoint",
        "inProgress",
        "durationSeconds",
        "endReason",
        "endDetail",
        "lastCheckpointAtUtc",
        "satellite",
        "satelliteVersion",
        "plugin",
        "pluginVersion",
        "pipeline",
        "pipelineVersion",
        "sourceKind",
        "sourceModel",
        "sourceSerialMasked",
        "frequencyHz",
        "sampleRateHz",
        "passGated",
        "packetsReceived",
        "packetsLost",
        "decodingErrors",
        "filesReconstructed",
        "imagesReceived",
        "sampleLoss",
        "bufferOverruns",
        "qualityIndicator",
        "qualitySamples",
        "qualityMin",
        "qualityAvg",
        "qualityMax",
        "productCount",
    ],
};

/// RFC 3339 in UTC to the millisecond, as the API writes it (`2026-12-23T10:00:00.250Z`).
fn millisecond_timestamp(time: SystemTime) -> String {
    let millis = time
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.subsec_millis());
    let seconds = utc_timestamp(time);
    format!("{}.{millis:03}Z", seconds.trim_end_matches('Z'))
}

fn time(value: Option<SystemTime>) -> Cell {
    Cell::time(value.map(millisecond_timestamp))
}

/// The row of a reception, in the order of [`RECEPTIONS_TABLE`]. `mask_serial` turns the serial
/// the driver reported into what may be shown.
#[must_use]
pub fn reception_row(reception: &Reception, mask_serial: &dyn Fn(&str) -> String) -> Vec<Cell> {
    let open = &reception.open;
    let stats = &reception.statistics;
    let quality = stats.quality.as_ref();
    // The length is known only for a reception that has an end; a clock that went back is unknown.
    let duration = reception
        .ended
        .and_then(|ended| ended.duration_since(open.started).ok())
        .map(|d| d.as_secs_f64());
    vec![
        Cell::Text(open.id.clone()),
        Cell::Text(open.instance.clone()),
        time(Some(open.started)),
        time(reception.ended),
        Cell::Bool(reception.end_is_checkpoint),
        Cell::Bool(reception.in_progress()),
        Cell::real(duration),
        Cell::text(reception.end_reason.map(EndReason::name)),
        Cell::text(reception.end_detail.as_deref()),
        time(reception.last_checkpoint),
        Cell::text(open.satellite.as_deref()),
        Cell::unsigned(open.satellite_version.map(u64::from)),
        Cell::Text(open.plugin.clone()),
        Cell::text(open.plugin_version.as_deref()),
        Cell::Text(open.pipeline.clone()),
        Cell::text(open.pipeline_version.as_deref()),
        Cell::Text(
            match open.source_kind {
                SourceKind::Device => "device",
                SourceKind::Playback => "playback",
            }
            .to_owned(),
        ),
        Cell::text(open.source_model.as_deref()),
        open.source_serial
            .as_deref()
            .map_or(Cell::Empty, |serial| Cell::Text(mask_serial(serial))),
        Cell::unsigned(open.frequency_hz),
        Cell::unsigned(open.sample_rate_hz),
        Cell::Bool(open.pass.is_some()),
        Cell::unsigned(stats.packets_received),
        Cell::unsigned(stats.packets_lost),
        Cell::unsigned(stats.decoding_errors),
        Cell::unsigned(stats.files_reconstructed),
        Cell::unsigned(stats.images_received),
        Cell::unsigned(stats.sample_loss),
        Cell::unsigned(stats.buffer_overruns),
        Cell::text(quality.map(|q| q.indicator.as_str())),
        Cell::unsigned(quality.map(|q| q.samples)),
        Cell::real(quality.map(|q| q.min)),
        Cell::real(quality.map(|q| q.avg)),
        Cell::real(quality.map(|q| q.max)),
        Cell::Unsigned(reception.products),
    ]
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::receptions::{NewReception, PassMetadata, Quality, Statistics};

    fn reception() -> Reception {
        let started = SystemTime::UNIX_EPOCH + Duration::from_hours(500_000);
        Reception {
            open: NewReception {
                id: "r1".to_owned(),
                instance: "inst".to_owned(),
                started,
                satellite: Some("NOAA 19".to_owned()),
                satellite_version: Some(2),
                plugin: "apt".to_owned(),
                plugin_version: None,
                pipeline: "apt-main".to_owned(),
                pipeline_version: Some("1.0".to_owned()),
                source_kind: SourceKind::Device,
                source_id: "airspy:sn:SECRETSERIAL1234".to_owned(),
                source_model: Some("Airspy Mini".to_owned()),
                source_serial: Some("SECRETSERIAL1234".to_owned()),
                frequency_hz: Some(137_100_000),
                sample_rate_hz: None,
                pass: Some(PassMetadata {
                    aos: started,
                    los: started + Duration::from_secs(600),
                    max_elevation_deg: 55.5,
                }),
            },
            ended: Some(started + Duration::from_secs(600)),
            end_reason: Some(EndReason::Stopped),
            end_detail: None,
            end_is_checkpoint: false,
            last_checkpoint: None,
            statistics: Statistics {
                packets_lost: Some(0),
                quality: Some(Quality {
                    indicator: "snr_db".to_owned(),
                    samples: 10,
                    min: -1.5,
                    avg: 4.0,
                    max: 9.0,
                }),
                ..Statistics::default()
            },
            products: 3,
        }
    }

    fn cell(row: &[Cell], name: &str) -> Cell {
        let index = RECEPTIONS_TABLE
            .columns
            .iter()
            .position(|c| *c == name)
            .expect("column");
        row[index].clone()
    }

    #[test]
    fn the_row_matches_the_columns_and_leaves_out_the_station_data() {
        let row = reception_row(&reception(), &|s| format!("***{}", &s[s.len() - 4..]));
        assert_eq!(row.len(), RECEPTIONS_TABLE.columns.len());
        assert_eq!(
            cell(&row, "sourceSerialMasked"),
            Cell::Text("***1234".to_owned())
        );
        assert_eq!(cell(&row, "passGated"), Cell::Bool(true));
        for name in RECEPTIONS_TABLE.columns {
            assert!(
                !name.contains("sourceId") && !name.contains("elevation") && *name != "aos",
                "{name}"
            );
        }
        assert_eq!(
            cell(&row, "startedAtUtc"),
            Cell::Time("2027-01-15T08:00:00.000Z".to_owned())
        );
        let text = format!("{row:?}");
        assert!(!text.contains("SECRETSERIAL"), "{text}");
        assert!(!text.contains("55.5"), "{text}");
    }

    #[test]
    fn unknown_is_empty_and_zero_is_zero() {
        let row = reception_row(&reception(), &|s| s.to_owned());
        assert_eq!(cell(&row, "packetsLost"), Cell::Unsigned(0));
        assert_eq!(cell(&row, "packetsReceived"), Cell::Empty);
        assert_eq!(cell(&row, "sampleRateHz"), Cell::Empty);
        assert_eq!(cell(&row, "pluginVersion"), Cell::Empty);
        assert_eq!(cell(&row, "qualityMin"), Cell::Real(-1.5));
        assert_eq!(cell(&row, "durationSeconds"), Cell::Real(600.0));
        assert_eq!(cell(&row, "endReason"), Cell::Text("stopped".to_owned()));
    }

    #[test]
    fn a_reception_in_progress_is_marked_and_has_no_end_or_duration() {
        let mut running = reception();
        running.ended = None;
        running.end_reason = None;
        let row = reception_row(&running, &|s| s.to_owned());
        assert_eq!(cell(&row, "inProgress"), Cell::Bool(true));
        assert_eq!(cell(&row, "endedAtUtc"), Cell::Empty);
        assert_eq!(cell(&row, "endReason"), Cell::Empty);
        assert_eq!(cell(&row, "durationSeconds"), Cell::Empty);
    }
}
