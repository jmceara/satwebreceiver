// SPDX-License-Identifier: GPL-3.0-or-later

//! The link quality summary of a Meteor LRPT pass (task 310): the stages publish estimates and
//! counters into report cells (task 291) that nothing stored; this tracker reads them while a
//! reception runs and keeps what the owner needs afterwards to judge the pass: how long the
//! carrier and the symbol timing were locked, the carrier offset range, the frame, packet and
//! image counts, and the error-rate estimate. The reception history writes its JSON with the
//! statistics of the reception (`receptions.link_summary`, migration 19).
//!
//! **Honesty.** A figure the stages do not publish is `null`, never zero. Counts are measured;
//! the Viterbi error rate is an **estimate**, and the packet loss may be off by whole cycles of
//! its counter (`packets.lostIsEstimate`). No signal-to-noise ratio is given: the stages do not
//! measure one. The cells are shared by every Meteor instance, so one pass at a time is
//! followed.

use std::time::Duration;

use serde_json::{Value, json};
use swr_plugin_meteor_lrpt::Reports;
use swr_plugin_meteor_lrpt::demod::DemodEstimates;
use swr_plugin_meteor_lrpt::link::LinkMetrics;
use swr_plugin_meteor_lrpt::packets::PacketMetrics;
use swr_plugin_meteor_lrpt::stages::ImageProgress;

/// The version of the summary's shape.
pub const SUMMARY_VERSION: u32 = 1;

/// A publication older than this many intervals of its cell is not a reading of the pass now.
const FRESH_INTERVALS: u32 = 5;

#[derive(Clone, Copy, Debug, Default)]
struct Range {
    count: u64,
    min: f64,
    max: f64,
    sum: f64,
}

impl Range {
    fn add(&mut self, value: f64) {
        if !value.is_finite() {
            return;
        }
        if self.count == 0 {
            self.min = value;
            self.max = value;
        } else {
            self.min = self.min.min(value);
            self.max = self.max.max(value);
        }
        self.count += 1;
        self.sum += value;
    }

    #[allow(clippy::cast_precision_loss)] // observation counts are far below 2^52
    fn json(&self) -> Value {
        if self.count == 0 {
            return Value::Null;
        }
        json!({ "min": self.min, "mean": self.sum / self.count as f64, "max": self.max })
    }
}

/// What the stages published last, whichever stage did.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    /// Demodulator estimates.
    pub demod: Option<DemodEstimates>,
    /// Link decoder metrics.
    pub link: Option<LinkMetrics>,
    /// Packet counters.
    pub packets: Option<PacketMetrics>,
    /// Channel image progress.
    pub images: Option<ImageProgress>,
}

impl Reading {
    /// The fresh values of `reports`: a cell whose last publication is older than a few
    /// intervals (a pass that ended, a stage that stopped) reads as nothing.
    #[must_use]
    pub fn of(reports: &Reports) -> Self {
        fn fresh<T: Clone>(cell: &swr_plugin_meteor_lrpt::report::Report<T>) -> Option<T> {
            let age = cell.age()?;
            (age <= cell.interval() * FRESH_INTERVALS)
                .then(|| cell.snapshot())
                .flatten()
        }
        Self {
            demod: fresh(&reports.demod),
            link: fresh(&reports.link),
            packets: fresh(&reports.packets),
            images: fresh(&reports.images),
        }
    }
}

/// The accumulation of one pass.
#[derive(Debug, Default)]
pub struct LinkTracker {
    observations: u64,
    demod_observations: u64,
    carrier_locked: u64,
    timing_locked: u64,
    first_carrier_lock: Option<Duration>,
    first_frame: Option<Duration>,
    elapsed: Duration,
    offset_hz: Range,
    carrier_metric: Range,
    timing_metric: Range,
    rate_deviation: Range,
    latest: Reading,
}

impl LinkTracker {
    /// A tracker that has seen nothing.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes one reading, `elapsed` after the start of the reception. A reading with nothing in
    /// it is not an observation.
    pub fn observe(&mut self, elapsed: Duration, reading: &Reading) {
        if reading.demod.is_none()
            && reading.link.is_none()
            && reading.packets.is_none()
            && reading.images.is_none()
        {
            return;
        }
        self.observations += 1;
        self.elapsed = elapsed;
        if let Some(demod) = &reading.demod {
            self.demod_observations += 1;
            if demod.carrier_locked {
                self.carrier_locked += 1;
                self.first_carrier_lock.get_or_insert(elapsed);
            }
            if demod.timing_locked {
                self.timing_locked += 1;
            }
            if let Some(offset) = demod.carrier_offset_hz {
                self.offset_hz.add(offset);
            }
            if let Some(metric) = demod.carrier_metric {
                self.carrier_metric.add(f64::from(metric));
            }
            if let Some(metric) = demod.timing_metric {
                self.timing_metric.add(f64::from(metric));
            }
            self.rate_deviation.add(demod.rate_deviation);
        }
        if let Some(link) = &reading.link
            && link.correction.frames_valid > 0
        {
            self.first_frame.get_or_insert(elapsed);
        }
        let latest = &mut self.latest;
        latest.demod = reading.demod.or(latest.demod);
        latest.link = reading.link.or(latest.link);
        latest.packets = reading.packets.or(latest.packets);
        latest.images = reading.images.or(latest.images);
    }

    /// Whether anything was observed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.observations == 0
    }

    /// The summary as JSON text; `None` while nothing was observed (unavailable).
    #[must_use]
    #[allow(clippy::cast_precision_loss)] // counts are far below 2^52
    pub fn summary(&self) -> Option<String> {
        if self.is_empty() {
            return None;
        }
        let fraction = |locked: u64| -> Value {
            if self.demod_observations == 0 {
                Value::Null
            } else {
                json!(locked as f64 / self.demod_observations as f64)
            }
        };
        let seconds = |d: Option<Duration>| d.map_or(Value::Null, |d| json!(d.as_secs_f64()));
        let link = self.latest.link.as_ref().map_or(Value::Null, |link| {
            let c = &link.correction;
            json!({
                "syncState": format!("{:?}", link.state).to_lowercase(),
                "framesDecoded": c.frames,
                "framesValid": c.frames_valid,
                "framesCorrectedByReedSolomon": c.frames_corrected,
                "framesUncorrectable": c.frames_uncorrectable,
                "framesRefused": c.frames_refused,
                "framesLost": link.frames_lost,
                "handovers": link.handovers,
                "viterbiCorrectedSymbols": c.viterbi_corrected,
                "meanViterbiErrorRate": link.mean_error_rate(),
                "firstValidFrameSeconds": seconds(self.first_frame),
            })
        });
        let packets = self.latest.packets.as_ref().map_or(Value::Null, |p| {
            json!({
                "delivered": p.packets,
                "lost": p.packets_lost,
                "lostIsEstimate": p.lost_estimate,
                "framesRejected": p.frames_rejected,
                "invalidHeaders": p.invalid_headers,
                "boundaryErrors": p.boundary_errors,
            })
        });
        let images = self.latest.images.as_ref().map_or(Value::Null, |i| {
            let channels: Vec<Value> = i
                .channels
                .iter()
                .filter(|c| c.channel != 0)
                .map(|c| {
                    let total = c.segments_received + c.segments_missing;
                    json!({
                        "channel": c.channel,
                        "segmentsReceived": c.segments_received,
                        "segmentsMissing": c.segments_missing,
                        "coverage": (total > 0).then(|| c.segments_received as f64 / total as f64),
                    })
                })
                .collect();
            json!({
                "segmentsPlaced": i.counters.placed,
                "segmentsInvalid": i.counters.invalid,
                "lineBlocks": i.line_blocks,
                "channels": channels,
                "imagesWritten": i.images_written,
                "imagesFailed": i.images_failed,
            })
        });
        let summary = json!({
            "version": SUMMARY_VERSION,
            "protocol": "meteor-lrpt",
            "observations": self.observations,
            "observedSeconds": self.elapsed.as_secs_f64(),
            "carrier": {
                "lockedFraction": fraction(self.carrier_locked),
                "firstLockSeconds": seconds(self.first_carrier_lock),
                "offsetHz": self.offset_hz.json(),
                "lockMetric": self.carrier_metric.json(),
            },
            "timing": {
                "lockedFraction": fraction(self.timing_locked),
                "lockMetric": self.timing_metric.json(),
                "symbolRateDeviation": self.rate_deviation.json(),
            },
            "link": link,
            "packets": packets,
            "images": images,
            "estimates": ["link.meanViterbiErrorRate", "packets.lost"],
        });
        serde_json::to_string(&summary).ok()
    }
}

#[cfg(test)]
#[path = "meteor_link_tests.rs"]
mod tests;
