// SPDX-License-Identifier: GPL-3.0-or-later

//! Status of a device, as reported by `GetDeviceStatus`.

use std::cell::Cell;
use std::time::{Duration, Instant};

use crate::error::SdrHalError;

use super::settings::DeviceSettings;
use super::units::Celsius;

/// Connection state of a device handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    /// Open and usable.
    Connected,
    /// Closed by `Disconnect`; only `Disconnect` and the read-only operations remain valid.
    Closed,
    /// The unit was lost (unplugged, USB error); the handle must be dropped and the device
    /// reopened.
    Lost,
}

/// Stream state of a device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamState {
    /// No stream; `StartStream` is allowed.
    Stopped,
    /// A stream reader is out and samples flow.
    Streaming,
}

/// Where a sample loss counter comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LossOrigin {
    /// The library reports the loss (dropped transfers, overflow flags).
    ReportedByLibrary,
    /// The driver detects the loss itself (full buffer, sequence gap, sample count).
    DetectedByDriver,
    /// The loss cannot be observed with this unit and library; no counter is given.
    NotObservable,
}

/// A sample loss counter since the device was opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LossCounter {
    /// Origin of the counter.
    pub origin: LossOrigin,
    /// Loss events (gaps); `None` when not observable.
    pub events: Option<u64>,
    /// Samples lost; `None` when the count of samples is not known.
    pub samples: Option<u64>,
}

impl LossCounter {
    /// The counter of a unit whose loss cannot be observed.
    pub const NOT_OBSERVABLE: Self = Self {
        origin: LossOrigin::NotObservable,
        events: None,
        samples: None,
    };
}

/// Where a reported Bias-T state comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BiasTeeOrigin {
    /// Read back from the unit.
    ReadBack,
    /// The last state commanded by the driver; the unit cannot report it.
    LastCommanded,
}

/// Bias-T state of a unit that has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BiasTeeState {
    /// Whether the Bias-T is on.
    pub enabled: bool,
    /// Where the state comes from.
    pub origin: BiasTeeOrigin,
}

/// Status of a device.
#[derive(Clone, Debug, PartialEq)]
pub struct DeviceStatus {
    /// Connection state.
    pub connection: ConnectionState,
    /// Stream state.
    pub stream: StreamState,
    /// Settings actually applied; `None` until the first successful `Configure`.
    pub applied: Option<DeviceSettings>,
    /// Revision of the current capabilities.
    pub capabilities_revision: u32,
    /// Sample loss counters, one per origin; a unit whose loss cannot be observed has a single
    /// [`LossCounter::NOT_OBSERVABLE`].
    pub sample_loss: Vec<LossCounter>,
    /// Temperature, when the unit has a sensor and it was read.
    pub temperature: Option<TemperatureReading>,
    /// Bias-T state; `None` when the unit has no Bias-T.
    pub bias_tee: Option<BiasTeeState>,
    /// Last error of a device operation, if any since the device was opened.
    pub last_error: Option<SdrHalError>,
    /// Another client controls the receiver (a `SpyServer` source, ADR-034 decision 5, contract
    /// 1.3): the stream follows that client's settings, `applied` holds the server's values and
    /// every setting command is refused with `sdr.read_only`. `false` for every local unit.
    pub read_only: bool,
}

/// A temperature reading and when it was taken.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TemperatureReading {
    /// Temperature.
    pub value: Celsius,
    /// Monotonic time of the reading.
    pub read_at: Instant,
}

/// Shortest interval between two reads of a temperature sensor: a status read more often returns
/// the last reading, with the time it was taken.
pub const TEMPERATURE_INTERVAL: Duration = Duration::from_secs(2);

/// Rate limit of a temperature sensor, used by a driver in `GetDeviceStatus`. The sensor is read
/// on the control side (never on the acquisition context) at most once per interval; a failed
/// read gives no value, never an estimate.
#[derive(Debug)]
pub struct TemperatureSampler {
    interval: Duration,
    last: Cell<Option<TemperatureReading>>,
}

impl TemperatureSampler {
    /// A sampler reading at most once per `interval`.
    #[must_use]
    pub const fn new(interval: Duration) -> Self {
        Self {
            interval,
            last: Cell::new(None),
        }
    }

    /// The last reading when it is younger than the interval; otherwise a new reading from
    /// `read` (`None` when the sensor gives no value, which also forgets the last reading).
    pub fn reading(
        &self,
        now: Instant,
        read: impl FnOnce() -> Option<Celsius>,
    ) -> Option<TemperatureReading> {
        if let Some(last) = self.last.get()
            && now.saturating_duration_since(last.read_at) < self.interval
        {
            return Some(last);
        }
        let reading = read().map(|value| TemperatureReading {
            value,
            read_at: now,
        });
        self.last.set(reading);
        reading
    }

    /// Forgets the last reading (the next status reads the sensor).
    pub fn reset(&self) {
        self.last.set(None);
    }
}

impl Default for TemperatureSampler {
    fn default() -> Self {
        Self::new(TEMPERATURE_INTERVAL)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sensor_is_read_at_most_once_per_interval() {
        let sampler = TemperatureSampler::new(Duration::from_secs(2));
        let start = Instant::now();
        let mut reads = 0;
        let mut read = |value| {
            reads += 1;
            Some(Celsius(value))
        };
        let first = sampler.reading(start, || read(40.0)).unwrap();
        let again = sampler
            .reading(start + Duration::from_secs(1), || read(50.0))
            .unwrap();
        assert_eq!(first, again);
        let later = sampler
            .reading(start + Duration::from_secs(2), || read(50.0))
            .unwrap();
        assert_eq!(later.value, Celsius(50.0));
        assert_eq!(later.read_at, start + Duration::from_secs(2));
        assert_eq!(reads, 2);
    }

    #[test]
    fn a_failed_read_gives_no_value() {
        let sampler = TemperatureSampler::new(Duration::ZERO);
        let now = Instant::now();
        assert!(sampler.reading(now, || Some(Celsius(30.0))).is_some());
        assert_eq!(sampler.reading(now, || None), None);
        sampler.reset();
        assert_eq!(sampler.reading(now, || None), None);
    }
}
