// SPDX-License-Identifier: GPL-3.0-or-later

//! The processing metrics of the reception path as monitoring measurements (task 066): sample
//! rate, sample loss, buffer overruns and underruns, processing queue occupancy, pool usage, buffer
//! memory and the latency from acquisition to the recorder. Read from the atomic counters of the
//! device manager and the recorder on the monitoring side; the data path only counts.
//! `docs/modules/swr-monitor.md#processing-metrics`.

use swr_core::HistogramSnapshot;
use swr_device::ConnectionManager;
use swr_dsp::recording::Recordings;
use swr_monitor::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Samples per second acquired, every streaming device together.
pub const SAMPLE_RATE: &str = "reception.samples_per_second";
/// Samples lost before any consumer since startup (driver, empty pool, timing).
pub const SAMPLE_LOSS: &str = "reception.sample_loss";
/// Blocks dropped because a buffer was full: pool exhausted, or a processing or recording queue.
pub const BUFFER_OVERRUNS: &str = "reception.buffer_overruns";
/// Reads that found the input empty within the read timeout.
pub const BUFFER_UNDERRUNS: &str = "reception.buffer_underruns";
/// Load of the most loaded processing queue over its window.
pub const QUEUE_PERCENT: &str = "reception.processing_queue_percent";
/// Blocks of the pools in use, percent of their capacity.
pub const POOL_PERCENT: &str = "reception.pool_in_use_percent";
/// Memory of the sample pools.
pub const BUFFER_MEMORY: &str = "reception.buffer_memory";
/// 95th percentile of the latency from acquisition to the write of a recorded block, over the
/// interval.
pub const RECORDING_LATENCY: &str = "reception.recording_latency_ms";
/// Devices streaming.
pub const STREAMING: &str = "reception.devices_streaming";

/// The source.
pub struct ReceptionSource {
    connections: ConnectionManager,
    recordings: Recordings,
    latency: HistogramSnapshot,
}

impl ReceptionSource {
    /// A source over the device manager and the recordings.
    #[must_use]
    pub fn new(connections: ConnectionManager, recordings: Recordings) -> Self {
        Self {
            connections,
            recordings,
            latency: HistogramSnapshot::default(),
        }
    }
}

#[derive(Default)]
struct Totals {
    rate: f64,
    rate_known: bool,
    lost: u64,
    overruns: u64,
    underruns: u64,
    queue: Option<u8>,
    pool_used: usize,
    pool_capacity: usize,
    memory: u64,
    streaming: u64,
}

impl MeasurementSource for ReceptionSource {
    fn id(&self) -> &'static str {
        "reception"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(SAMPLE_RATE, "samples/s", true),
            MeasurementSpec::new(SAMPLE_LOSS, "samples", true).counter(),
            MeasurementSpec::new(BUFFER_OVERRUNS, "blocks", true).counter(),
            MeasurementSpec::new(BUFFER_UNDERRUNS, "reads", true).counter(),
            // The thresholds of the degradation levels `elevated` and `critical` of the
            // smallest profile; the level itself follows the profile's own thresholds.
            MeasurementSpec::new(QUEUE_PERCENT, "percent", true).with_thresholds(60.0, 90.0),
            MeasurementSpec::new(POOL_PERCENT, "percent", true).with_thresholds(75.0, 95.0),
            MeasurementSpec::new(BUFFER_MEMORY, "bytes", false),
            MeasurementSpec::new(RECORDING_LATENCY, "ms", true),
            MeasurementSpec::new(STREAMING, "devices", false),
        ]
    }

    #[allow(clippy::cast_precision_loss)] // counts and rates far below 2^52
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let mut totals = Totals::default();
        for id in self.connections.connected() {
            let Some(status) = self.connections.acquisition(&id) else {
                continue;
            };
            let stream = &status.stream;
            if let Some(rate) = stream.throughput {
                totals.rate += rate;
                totals.rate_known = true;
            }
            totals.lost += stream.total_lost();
            totals.underruns += stream.read_timeouts;
            totals.overruns += stream.exhausted_blocks;
            for subscriber in &status.subscribers {
                if subscriber.class.is_lossless() {
                    totals.overruns += subscriber.queue.lost();
                }
            }
            totals.queue = totals.queue.max(status.processing_load);
            if let (Some(pool), Some(format)) = (status.pool, status.format) {
                totals.streaming += 1;
                totals.pool_used += pool.in_use;
                totals.pool_capacity += pool.capacity;
                let bytes = pool.capacity * pool.block_len * format.bytes_per_sample();
                totals.memory += u64::try_from(bytes).unwrap_or(u64::MAX);
            }
        }
        let latency = self.recordings.latency().snapshot();
        let recent = latency.since(&self.latency);
        self.latency = latency;
        let mut readings = vec![
            if totals.rate_known || totals.streaming == 0 {
                Reading::calculated(SAMPLE_RATE, Value::Number(totals.rate))
            } else {
                // A stream started less than one snapshot ago has no rate yet.
                Reading::unavailable(SAMPLE_RATE)
            },
            Reading::measured(SAMPLE_LOSS, Value::Integer(totals.lost)),
            Reading::measured(BUFFER_OVERRUNS, Value::Integer(totals.overruns)),
            Reading::measured(BUFFER_UNDERRUNS, Value::Integer(totals.underruns)),
            totals.queue.map_or_else(
                || Reading::unavailable(QUEUE_PERCENT),
                |q| Reading::calculated(QUEUE_PERCENT, Value::Number(f64::from(q))),
            ),
            if totals.pool_capacity == 0 {
                Reading::unavailable(POOL_PERCENT)
            } else {
                Reading::calculated(
                    POOL_PERCENT,
                    Value::Number(totals.pool_used as f64 * 100.0 / totals.pool_capacity as f64),
                )
            },
            Reading::calculated(BUFFER_MEMORY, Value::Integer(totals.memory)),
            Reading::measured(STREAMING, Value::Integer(totals.streaming)),
        ];
        readings.push(recent.percentile_us(95).map_or_else(
            || Reading::unavailable(RECORDING_LATENCY),
            |us| Reading::calculated(RECORDING_LATENCY, Value::Number(us as f64 / 1000.0)),
        ));
        Ok(readings)
    }
}
