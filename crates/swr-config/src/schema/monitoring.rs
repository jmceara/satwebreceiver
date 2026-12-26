// SPDX-License-Identifier: GPL-3.0-or-later

//! `monitoring` section (task 226): the reception quality history. The monitor itself keeps only
//! a short in-memory ring per measurement; the quality history stores per-minute aggregates of the
//! numeric measurements whose name starts with one of the configured prefixes, for a number of
//! days (`docs/modules/app.md`, "Quality history"). More options join the section with the tasks
//! that implement them.

use serde::Serialize;
use serde_json::Value;

/// Default number of days the per-minute aggregates are kept.
pub const DEFAULT_QUALITY_KEEP_DAYS: u32 = 30;
/// Fewest accepted days.
pub const MIN_QUALITY_KEEP_DAYS: u32 = 1;
/// Most accepted days.
pub const MAX_QUALITY_KEEP_DAYS: u32 = 365;
/// Most prefixes.
pub const MAX_QUALITY_PREFIXES: usize = 16;
/// Longest prefix, in characters (printable ASCII, so also bytes).
pub const MAX_QUALITY_PREFIX_BYTES: usize = 64;

/// The measurement names the history records by default: the pipeline and the reception
/// measurements of `docs/modules/swr-monitor.md`.
pub const DEFAULT_QUALITY_PREFIXES: [&str; 2] = ["pipeline.", "reception."];

/// Whether `prefix` is acceptable: 1 to [`MAX_QUALITY_PREFIX_BYTES`] printable ASCII characters
/// (the space to the tilde).
#[must_use]
pub fn is_quality_prefix(prefix: &str) -> bool {
    !prefix.is_empty()
        && prefix.len() <= MAX_QUALITY_PREFIX_BYTES
        && prefix.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

/// `monitoring.qualityHistory`: the reception quality history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityHistory {
    /// Whether the history is recorded. Disabled: nothing is written and the quality resources
    /// serve what is already stored.
    pub enabled: bool,
    /// A measurement is recorded when its name starts with one of these.
    pub prefixes: Vec<String>,
    /// Days the per-minute aggregates are kept.
    pub keep_days: u32,
}

impl Default for QualityHistory {
    fn default() -> Self {
        Self {
            enabled: true,
            prefixes: DEFAULT_QUALITY_PREFIXES
                .iter()
                .map(|p| (*p).to_owned())
                .collect(),
            keep_days: DEFAULT_QUALITY_KEEP_DAYS,
        }
    }
}

/// Default minutes between two writes of the metrics history to the disk.
pub const DEFAULT_METRICS_FLUSH_MINUTES: u32 = 10;
/// Fewest accepted minutes between two writes.
pub const MIN_METRICS_FLUSH_MINUTES: u32 = 5;
/// Most accepted minutes between two writes.
pub const MAX_METRICS_FLUSH_MINUTES: u32 = 1_440;
/// Default days of the metrics history, and the most accepted.
pub const DEFAULT_METRICS_KEEP_DAYS: u32 = 7;
/// Fewest accepted days of the metrics history.
pub const MIN_METRICS_KEEP_DAYS: u32 = 1;
/// Most accepted days of the metrics history.
pub const MAX_METRICS_KEEP_DAYS: u32 = 7;

/// Most entries of `monitoring.metricsHistory.series`: the series the store holds.
pub const MAX_METRICS_SERIES: usize = 96;
/// Longest entry of `monitoring.metricsHistory.series`, in bytes.
pub const MAX_METRICS_SERIES_BYTES: usize = 64;

/// Whether `text` can name a measurement, or a group of them when it ends with a point.
#[must_use]
pub fn is_metrics_series(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_METRICS_SERIES_BYTES
        && !text.starts_with('.')
        && text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.')
}

/// `monitoring.metricsHistory` (task 406, ADR-044): the time series of the metrics, kept in RAM
/// and written to the data tree only after `flushMinutes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsHistory {
    /// Whether the series are recorded. Disabled: nothing is sampled or written.
    pub enabled: bool,
    /// Minutes between two writes to the disk; a crash loses at most this much.
    pub flush_minutes: u32,
    /// Days the series are kept.
    pub keep_days: u32,
    /// The measurements to keep (task 425): names, or prefixes that end with a point. Absent: the
    /// first ones to appear, up to the cap.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series: Option<Vec<String>>,
}

impl Default for MetricsHistory {
    fn default() -> Self {
        Self {
            enabled: true,
            flush_minutes: DEFAULT_METRICS_FLUSH_MINUTES,
            keep_days: DEFAULT_METRICS_KEEP_DAYS,
            series: None,
        }
    }
}

/// `monitoring` section.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Monitoring {
    /// The reception quality history.
    pub quality_history: QualityHistory,
    /// The time series of the metrics.
    pub metrics_history: MetricsHistory,
}

/// The `metricsHistory` object of a document that passed the field rules: a missing key takes
/// its default. `None` when a value cannot be read (the caller treats it as an error).
pub(crate) fn metrics_history_from_value(value: &Value) -> Option<MetricsHistory> {
    let object = value.as_object()?;
    let mut history = MetricsHistory::default();
    if let Some(enabled) = object.get("enabled") {
        history.enabled = enabled.as_bool()?;
    }
    if let Some(minutes) = object.get("flushMinutes") {
        history.flush_minutes = u32::try_from(minutes.as_u64()?).ok()?;
    }
    if let Some(days) = object.get("keepDays") {
        history.keep_days = u32::try_from(days.as_u64()?).ok()?;
    }
    if let Some(series) = object.get("series") {
        history.series = Some(
            series
                .as_array()?
                .iter()
                .map(|entry| entry.as_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()?,
        );
    }
    Some(history)
}

/// The `qualityHistory` object of a document that passed the field rules: a missing key takes
/// its default. `None` when a value cannot be read (the caller treats it as an error).
pub(crate) fn quality_history_from_value(value: &Value) -> Option<QualityHistory> {
    let object = value.as_object()?;
    let mut history = QualityHistory::default();
    if let Some(enabled) = object.get("enabled") {
        history.enabled = enabled.as_bool()?;
    }
    if let Some(prefixes) = object.get("prefixes") {
        history.prefixes = prefixes
            .as_array()?
            .iter()
            .map(|p| p.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()?;
    }
    if let Some(days) = object.get("keepDays") {
        history.keep_days = u32::try_from(days.as_u64()?).ok()?;
    }
    Some(history)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_is_written_with_its_keys_and_inside_the_limits() {
        assert_eq!(
            serde_json::to_value(Monitoring::default()).unwrap(),
            serde_json::json!({
                "qualityHistory": {
                    "enabled": true,
                    "prefixes": ["pipeline.", "reception."],
                    "keepDays": 30
                },
                "metricsHistory": {
                    "enabled": true,
                    "flushMinutes": 10,
                    "keepDays": 7
                }
            })
        );
        assert!(
            (MIN_QUALITY_KEEP_DAYS..=MAX_QUALITY_KEEP_DAYS).contains(&DEFAULT_QUALITY_KEEP_DAYS)
        );
        assert!(
            DEFAULT_QUALITY_PREFIXES
                .iter()
                .all(|p| is_quality_prefix(p))
        );
    }

    #[test]
    fn the_metrics_history_defaults_are_inside_the_limits_and_missing_keys_take_them() {
        let defaults = MetricsHistory::default();
        assert!(
            (MIN_METRICS_FLUSH_MINUTES..=MAX_METRICS_FLUSH_MINUTES)
                .contains(&defaults.flush_minutes)
        );
        assert!((MIN_METRICS_KEEP_DAYS..=MAX_METRICS_KEEP_DAYS).contains(&defaults.keep_days));
        let read = metrics_history_from_value(&serde_json::json!({ "flushMinutes": 30 })).unwrap();
        assert_eq!(
            (read.enabled, read.flush_minutes, read.keep_days),
            (true, 30, 7)
        );
        assert!(metrics_history_from_value(&serde_json::json!({ "keepDays": "7" })).is_none());
    }

    #[test]
    fn a_prefix_is_one_to_sixty_four_printable_ascii_characters() {
        assert!(is_quality_prefix("a"));
        assert!(is_quality_prefix("pipeline."));
        assert!(is_quality_prefix(&"x".repeat(MAX_QUALITY_PREFIX_BYTES)));
        assert!(!is_quality_prefix(""));
        assert!(!is_quality_prefix(
            &"x".repeat(MAX_QUALITY_PREFIX_BYTES + 1)
        ));
        assert!(!is_quality_prefix("tab\there"));
        assert!(!is_quality_prefix("caf\u{e9}"));
        assert!(!is_quality_prefix("new\nline"));
    }

    #[test]
    fn the_object_is_read_with_defaults_for_missing_keys() {
        let value = serde_json::json!({ "keepDays": 7 });
        let history = quality_history_from_value(&value).unwrap();
        assert_eq!(history.keep_days, 7);
        assert!(history.enabled);
        assert_eq!(history.prefixes, ["pipeline.", "reception."]);
        assert!(quality_history_from_value(&serde_json::json!({ "enabled": 1 })).is_none());
    }
}
