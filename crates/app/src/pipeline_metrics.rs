// SPDX-License-Identifier: GPL-3.0-or-later

//! The metrics of the pipelines as monitoring measurements (task 073): how many run, the input
//! samples they process per second and its ratio to the sample rate, the end-to-end latency, the
//! data errors, the recoveries and the well-known counters. Read from the latest snapshot of each
//! pipeline (`swr_pipeline::Controller::metrics`) on the monitoring side; the data path only
//! counts. Per stage and per link, the snapshots themselves reach the management interface (task
//! 074). `docs/modules/swr-pipeline.md#metrics`.

use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};
use swr_pipeline::{PipelineMetrics, Pipelines};
use swr_plugin::WellKnown;

/// Pipelines with a run in progress.
pub const RUNNING: &str = "pipeline.running";
/// Input samples processed per second, every running pipeline together.
pub const INPUT_RATE: &str = "pipeline.input_samples_per_second";
/// Lowest ratio of the processing rate to the sample rate among the running pipelines.
pub const PROCESSING_RATIO: &str = "pipeline.processing_ratio_percent";
/// Highest 95th percentile of the end-to-end latency among the running pipelines.
pub const LATENCY: &str = "pipeline.latency_ms";
/// Data errors of every pipeline since it was created (the stages' and the engine's refusals).
pub const DATA_ERRORS: &str = "pipeline.data_errors";
/// Automatic restarts of every pipeline since it was created.
pub const RECOVERIES: &str = "pipeline.recoveries";

/// The measurement of a well-known counter: the sum over the pipelines whose stages declare it.
#[must_use]
pub fn known_name(key: WellKnown) -> &'static str {
    match key {
        WellKnown::PacketsReceived => "pipeline.packets_received",
        WellKnown::PacketsLost => "pipeline.packets_lost",
        WellKnown::DecodingErrors => "pipeline.decoding_errors",
        WellKnown::FilesReconstructed => "pipeline.files_reconstructed",
        WellKnown::ImagesReceived => "pipeline.images_received",
        WellKnown::FramesSynchronized => "pipeline.frames_synchronized",
        WellKnown::SyncLosses => "pipeline.sync_losses",
        WellKnown::SyncSlips => "pipeline.sync_slips",
        WellKnown::MarkersWithErrors => "pipeline.markers_with_errors",
    }
}

/// The source.
pub struct PipelineSource {
    pipelines: Pipelines,
}

impl PipelineSource {
    /// A source over the application's pipelines.
    #[must_use]
    pub fn new(pipelines: Pipelines) -> Self {
        Self { pipelines }
    }
}

impl MeasurementSource for PipelineSource {
    fn id(&self) -> &'static str {
        "pipeline"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        let mut specs = vec![
            MeasurementSpec::new(RUNNING, "pipelines", false),
            MeasurementSpec::new(INPUT_RATE, "samples/s", true),
            MeasurementSpec::new(PROCESSING_RATIO, "percent", true),
            MeasurementSpec::new(LATENCY, "ms", true),
            MeasurementSpec::new(DATA_ERRORS, "errors", true).counter(),
            MeasurementSpec::new(RECOVERIES, "restarts", false).counter(),
        ];
        specs.extend(
            WellKnown::ALL
                .into_iter()
                .map(|key| MeasurementSpec::new(known_name(key), key.unit(), true).counter()),
        );
        specs
    }

    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let snapshots: Vec<PipelineMetrics> = self
            .pipelines
            .snapshots()
            .into_iter()
            .map(|(_, m)| m)
            .collect();
        Ok(readings(&snapshots))
    }
}

/// The readings of the latest snapshots of every pipeline. A value no pipeline provides is
/// `unavailable`, never zero: no rate without a running pipeline that has one, no error count
/// without a pipeline, no well-known counter without a stage that declares it.
#[must_use]
#[allow(clippy::cast_precision_loss)] // microseconds far below 2^52
pub fn readings(snapshots: &[PipelineMetrics]) -> Vec<Reading> {
    let running: Vec<_> = snapshots
        .iter()
        .filter_map(|m| m.run.as_ref())
        .filter(|r| r.running)
        .collect();
    let rates: Vec<f64> = running
        .iter()
        .filter_map(|r| r.input_samples_per_second)
        .collect();
    let ratio = running
        .iter()
        .filter_map(|r| r.processing_ratio)
        .min_by(f64::total_cmp);
    let latency = running
        .iter()
        .filter_map(|r| r.latency.map(|l| l.p95))
        .max();
    let number = |name, value: Option<f64>| {
        value.map_or_else(
            || Reading::unavailable(name),
            |v| Reading::calculated(name, Value::Number(v)),
        )
    };
    let count = |name, value: Option<u64>| {
        value.map_or_else(
            || Reading::unavailable(name),
            |v| Reading::measured(name, Value::Integer(v)),
        )
    };
    let any = !snapshots.is_empty();
    let mut out = vec![
        Reading::measured(RUNNING, Value::Integer(running.len() as u64)),
        number(INPUT_RATE, (!rates.is_empty()).then(|| rates.iter().sum())),
        number(PROCESSING_RATIO, ratio.map(|r| r * 100.0)),
        number(LATENCY, latency.map(|l| l.as_micros() as f64 / 1000.0)),
        count(
            DATA_ERRORS,
            any.then(|| {
                snapshots
                    .iter()
                    .flat_map(|m| &m.errors.stages)
                    .map(|s| s.data_errors + s.oversized)
                    .sum()
            }),
        ),
        count(
            RECOVERIES,
            any.then(|| snapshots.iter().map(|m| m.recoveries).sum()),
        ),
    ];
    for key in WellKnown::ALL {
        let values: Vec<u64> = snapshots.iter().filter_map(|m| m.known.get(key)).collect();
        out.push(count(
            known_name(key),
            (!values.is_empty()).then(|| values.iter().sum()),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use swr_monitor::Provenance;
    use swr_pipeline::{ErrorReport, LatencyMetrics, RunMetrics, StageErrors};
    use swr_plugin::KnownCounters;

    use super::*;

    /// A snapshot as a pipeline publishes it, with test values.
    fn snapshot(run: Option<RunMetrics>, known: KnownCounters, errors: u64) -> PipelineMetrics {
        PipelineMetrics {
            pipeline: "test".to_owned(),
            sequence: 1,
            time: SystemTime::now(),
            interval: Duration::from_secs(1),
            stretch: 1,
            run,
            known,
            runs: 1,
            recoveries: 1,
            discarded: 0,
            errors: ErrorReport {
                stages: vec![StageErrors {
                    stage: "a".to_owned(),
                    data_errors: errors,
                    oversized: 1,
                    ..StageErrors::default()
                }],
                ..ErrorReport::default()
            },
        }
    }

    fn run(running: bool, rate: Option<f64>, ratio: Option<f64>, p95_ms: u64) -> RunMetrics {
        RunMetrics {
            number: 1,
            started: SystemTime::now(),
            running,
            collected: true,
            window: rate.map(|_| Duration::from_secs(1)),
            input_samples: Some(0),
            input_samples_per_second: rate,
            sample_rate: Some(2e6),
            processing_ratio: ratio,
            latency: Some(LatencyMetrics {
                count: 1,
                mean: Duration::from_millis(p95_ms),
                p95: Duration::from_millis(p95_ms),
                max: Duration::from_millis(p95_ms),
            }),
            time_running: None,
            last_output: None,
            outputs: Some(0),
            discarded: 0,
            stages: Vec::new(),
            links: Vec::new(),
        }
    }

    fn value(readings: &[Reading], name: &str) -> Option<f64> {
        readings
            .iter()
            .find(|r| r.name == name)
            .and_then(|r| r.value.as_ref())
            .and_then(Value::as_f64)
    }

    #[test]
    fn names_are_valid_and_unique() {
        let specs = PipelineSource::new(Pipelines::new(
            swr_core::ThreadManager::new(),
            std::sync::Arc::new(|_: &str| -> swr_pipeline::SourceOpener {
                Box::new(|| {
                    Err(Box::new(swr_core::Error::new(
                        "pipeline",
                        "pipeline.source_unavailable",
                        swr_core::ErrorClass::TemporarilyUnavailable,
                        "no source in this test",
                    )))
                })
            }),
        ))
        .specs();
        let mut names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        assert!(
            names.iter().all(|n| swr_monitor::is_valid_name(n)),
            "{names:?}"
        );
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), specs.len());
    }

    #[test]
    fn without_pipelines_nothing_is_invented() {
        let readings = readings(&[]);
        assert_eq!(value(&readings, RUNNING), Some(0.0));
        for name in [
            INPUT_RATE,
            PROCESSING_RATIO,
            LATENCY,
            DATA_ERRORS,
            RECOVERIES,
        ] {
            let reading = readings.iter().find(|r| r.name == name).unwrap();
            assert_eq!(reading.provenance, Provenance::Unavailable, "{name}");
        }
        for key in WellKnown::ALL {
            assert_eq!(value(&readings, known_name(key)), None);
        }
    }

    #[test]
    fn running_pipelines_are_summed_and_the_worst_one_is_shown() {
        let mut known = KnownCounters::default();
        known.set(WellKnown::PacketsReceived, 7);
        let snapshots = [
            snapshot(Some(run(true, Some(1e6), Some(0.5), 30)), known, 2),
            snapshot(
                Some(run(true, Some(2e6), Some(1.0), 80)),
                KnownCounters::default(),
                3,
            ),
            // Stopped: its counters count, its window values do not.
            snapshot(Some(run(false, None, None, 500)), known, 0),
            // Never ran.
            snapshot(None, KnownCounters::default(), 0),
        ];
        let readings = readings(&snapshots);
        assert_eq!(value(&readings, RUNNING), Some(2.0));
        assert_eq!(value(&readings, INPUT_RATE), Some(3e6));
        assert_eq!(value(&readings, PROCESSING_RATIO), Some(50.0));
        assert_eq!(value(&readings, LATENCY), Some(80.0));
        // 2 + 3 data errors and one oversized refusal per pipeline.
        assert_eq!(value(&readings, DATA_ERRORS), Some(9.0));
        assert_eq!(value(&readings, RECOVERIES), Some(4.0));
        assert_eq!(
            value(&readings, known_name(WellKnown::PacketsReceived)),
            Some(14.0)
        );
        assert_eq!(value(&readings, known_name(WellKnown::PacketsLost)), None);
    }
}
