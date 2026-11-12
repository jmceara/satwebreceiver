// SPDX-License-Identifier: GPL-3.0-or-later

//! Stream reader of the simulated driver and the state it shares with the device.
//!
//! The device publishes the settings that may change while streaming through atomics; the reader
//! reads them once per block. Nothing is buffered: in real-time pacing the samples a late reader
//! did not take are counted as lost once they exceed a fixed window, so memory never grows.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::SampleFormat;

use crate::contract::{ReadInfo, SampleBuffer, StreamError, StreamReader};

use super::Pacing;
use super::faults::FaultState;
use super::generator::{Generator, SignalConfig, Tuning};

/// Longest sleep of a waiting read, so that a stop or a disconnection is seen quickly.
const WAIT_SLICE: Duration = Duration::from_millis(5);
/// Smallest real-time window, in samples.
const MIN_WINDOW: u64 = 65_536;

/// Settings the device changes while the reader runs, and the stop flag.
#[derive(Debug)]
pub(crate) struct StreamControl {
    stop: AtomicBool,
    center_hz: AtomicU64,
    gain_db: AtomicU32,
    noise: AtomicBool,
}

impl StreamControl {
    pub(crate) fn new(tuning: Tuning) -> Self {
        Self {
            stop: AtomicBool::new(false),
            center_hz: AtomicU64::new(tuning.center_hz.to_bits()),
            gain_db: AtomicU32::new(tuning.gain_db.to_bits()),
            noise: AtomicBool::new(tuning.noise),
        }
    }

    pub(crate) fn publish(&self, tuning: Tuning) {
        self.center_hz
            .store(tuning.center_hz.to_bits(), Ordering::Release);
        self.gain_db
            .store(tuning.gain_db.to_bits(), Ordering::Release);
        self.noise.store(tuning.noise, Ordering::Release);
    }

    fn tuning(&self) -> Tuning {
        Tuning {
            center_hz: f64::from_bits(self.center_hz.load(Ordering::Acquire)),
            gain_db: f32::from_bits(self.gain_db.load(Ordering::Acquire)),
            noise: self.noise.load(Ordering::Acquire),
        }
    }

    pub(crate) fn stop(&self) {
        self.stop.store(true, Ordering::Release);
    }

    pub(crate) fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }
}

/// Sample loss counters of a device, since it was opened.
#[derive(Debug, Default)]
pub(crate) struct LossCounters {
    pub(crate) events: AtomicU64,
    pub(crate) samples: AtomicU64,
}

/// The reader of a simulated stream.
pub(crate) struct SimulatedReader {
    control: Arc<StreamControl>,
    faults: Arc<FaultState>,
    counters: Arc<LossCounters>,
    generator: Generator,
    format: SampleFormat,
    pacing: Pacing,
    rate: u64,
    start: Instant,
    /// Samples of the real-time timeline delivered or lost.
    produced: u64,
    /// Real-time window: samples not taken beyond it are lost.
    window: u64,
    sequence: u64,
}

impl SimulatedReader {
    #[allow(clippy::too_many_arguments)] // plain wiring of the stream state
    pub(crate) fn new(
        signal: &SignalConfig,
        rate: u64,
        format: SampleFormat,
        pacing: Pacing,
        control: Arc<StreamControl>,
        faults: Arc<FaultState>,
        counters: Arc<LossCounters>,
    ) -> Self {
        Self {
            control,
            faults,
            counters,
            generator: Generator::new(signal, rate),
            format,
            pacing,
            rate: rate.max(1),
            start: Instant::now(),
            produced: 0,
            window: (rate / 2).max(MIN_WINDOW),
            sequence: 0,
        }
    }

    fn ended(&self) -> Result<(), StreamError> {
        if self.control.is_stopped() {
            Err(StreamError::Stopped)
        } else if self.faults.is_lost() {
            Err(StreamError::Disconnected)
        } else {
            Ok(())
        }
    }

    fn wait_until(&self, deadline: Instant) -> Result<(), StreamError> {
        loop {
            self.ended()?;
            let now = Instant::now();
            if now >= deadline {
                return Ok(());
            }
            thread::sleep((deadline - now).min(WAIT_SLICE));
        }
    }

    /// Samples of the timeline due after `elapsed`.
    fn due(&self, elapsed: Duration) -> u64 {
        let due = elapsed.as_nanos() * u128::from(self.rate) / 1_000_000_000;
        u64::try_from(due).unwrap_or(u64::MAX)
    }

    /// Time of the sample at `position` of the timeline.
    fn time_of(&self, position: u64) -> Instant {
        let nanos = u128::from(position) * 1_000_000_000 / u128::from(self.rate);
        let nanos = u64::try_from(nanos).unwrap_or(u64::MAX);
        self.start + Duration::from_nanos(nanos)
    }

    /// Real-time pacing: waits until the buffer can be filled or the deadline passes; counts the
    /// samples beyond the window as lost. Returns the count and the time of the first sample.
    fn paced(
        &mut self,
        capacity: usize,
        deadline: Instant,
        lost: &mut u64,
    ) -> Result<(usize, Instant), StreamError> {
        let capacity = u64::try_from(capacity).unwrap_or(u64::MAX);
        let wanted = capacity.min(self.window);
        loop {
            self.ended()?;
            let now = Instant::now();
            let mut available = self.due(now - self.start).saturating_sub(self.produced);
            if available > self.window {
                let dropped = available - self.window;
                self.produced += dropped;
                *lost += dropped;
                available = self.window;
            }
            if available >= wanted || now >= deadline {
                if available == 0 {
                    return Err(StreamError::Timeout);
                }
                let count = available.min(capacity);
                let first = self.time_of(self.produced);
                self.produced += count;
                return Ok((usize::try_from(count).unwrap_or(usize::MAX), first));
            }
            #[allow(clippy::cast_precision_loss)] // sample counts are far below 2^53
            let missing = Duration::from_secs_f64((wanted - available) as f64 / self.rate as f64);
            thread::sleep(missing.min(deadline - now).min(WAIT_SLICE));
        }
    }
}

impl Drop for SimulatedReader {
    fn drop(&mut self) {
        self.control.stop();
    }
}

impl StreamReader for SimulatedReader {
    fn format(&self) -> SampleFormat {
        self.format
    }

    fn read(
        &mut self,
        buffer: SampleBuffer<'_>,
        timeout: Duration,
    ) -> Result<ReadInfo, StreamError> {
        self.ended()?;
        if buffer.format() != self.format {
            return Err(StreamError::FormatMismatch {
                expected: self.format,
                found: buffer.format(),
            });
        }
        if buffer.is_empty() {
            return Err(StreamError::EmptyBuffer);
        }
        let now = Instant::now();
        let deadline = now
            .checked_add(timeout)
            .unwrap_or(now + Duration::from_secs(3_600));
        if self.faults.stall.load(Ordering::Acquire) {
            self.wait_until(deadline)?;
            return Err(StreamError::Timeout);
        }
        let mut lost = self.faults.pending_loss.swap(0, Ordering::AcqRel);
        let (count, first) = match self.pacing {
            Pacing::Unpaced => (buffer.len(), now),
            Pacing::RealTime => self.paced(buffer.len(), deadline, &mut lost)?,
        };
        let tuning = self.control.tuning();
        if lost > 0 {
            self.generator.skip(tuning, lost);
            self.counters.events.fetch_add(1, Ordering::Relaxed);
            self.counters.samples.fetch_add(lost, Ordering::Relaxed);
        }
        self.generator.fill(tuning, buffer, count);
        let info = ReadInfo {
            samples: count,
            sequence: self.sequence,
            discontinuity: lost > 0,
            samples_lost: (lost > 0).then_some(lost),
            received_at: Some(first),
        };
        self.sequence += 1;
        Ok(info)
    }
}
