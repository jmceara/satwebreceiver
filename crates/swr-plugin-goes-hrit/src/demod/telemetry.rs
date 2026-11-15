// SPDX-License-Identifier: GPL-3.0-or-later

//! The estimates the demodulator stages publish once per reporting interval.
//!
//! Each stage counts its input samples and, when an interval's worth has passed (the interval of
//! [`Telemetry::new`] at the stage's input rate), stores its estimates here with relaxed atomic
//! stores: never per block, no lock, no allocation. Readers take a [`DemodulatorEstimates`]
//! snapshot at any time. Every value is an **estimate** computed by a tracking loop or over a
//! window; a value not yet measured is `None`, never 0.
//!
//! The cell also holds the [`SymbolSnapshot`] of the soft-symbol stage's input (task 228): the
//! constellation of the demodulated symbols, copied only on a reader's request
//! (`docs/modules/swr-core.md#symbol-snapshot`).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use swr_core::SymbolSnapshot;

/// Indexes of the published values.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Field {
    SignalLevel,
    Gain,
    CarrierOffset,
    CarrierLockIndicator,
    CarrierLocked,
    SymbolRateOffset,
    TimingLockIndicator,
    TimingLocked,
    SoftLevel,
}

const FIELDS: usize = 9;
/// Bit pattern of an absent value (a quiet NaN that no computation stores).
const ABSENT: u64 = 0x7FF8_DEAD_0000_0001;

/// Shared cell of the estimates of one demodulator (one set of stages).
#[derive(Debug)]
pub struct Telemetry {
    interval: Duration,
    values: [AtomicU64; FIELDS],
    updates: AtomicU64,
    constellation: SymbolSnapshot,
}

/// A snapshot of the estimates. **Every value is an estimate**, labeled so wherever it is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DemodulatorEstimates {
    /// Estimate: input level before gain control, dB relative to full scale (mean magnitude).
    pub signal_level_dbfs: Option<f64>,
    /// Estimate: gain applied by the gain control, dB.
    pub gain_db: Option<f64>,
    /// Estimate: carrier frequency offset tracked by the carrier loop, hertz.
    pub carrier_offset_hz: Option<f64>,
    /// Estimate: carrier lock indicator of the last window, `[−1, 1]`.
    pub carrier_lock_indicator: Option<f64>,
    /// Carrier lock decided from the indicator with hysteresis.
    pub carrier_locked: Option<bool>,
    /// Estimate: deviation of the symbol rate from nominal tracked by the timing loop, ppm.
    pub symbol_rate_offset_ppm: Option<f64>,
    /// Estimate: timing lock indicator of the last window, `(0, 1]`.
    pub timing_lock_indicator: Option<f64>,
    /// Timing lock decided from the indicator with hysteresis.
    pub timing_locked: Option<bool>,
    /// Estimate: mean in-phase magnitude of the symbols before quantization.
    pub soft_symbol_level: Option<f64>,
    /// Publications since the cell was created (each stage counts one per interval).
    pub updates: u64,
}

impl Telemetry {
    /// A cell whose stages publish every `interval` (at least 10 ms).
    #[must_use]
    pub fn new(interval: Duration) -> Self {
        Self {
            interval: interval.max(Duration::from_millis(10)),
            values: std::array::from_fn(|_| AtomicU64::new(ABSENT)),
            updates: AtomicU64::new(0),
            constellation: SymbolSnapshot::new(),
        }
    }

    /// The symbols entering the soft-symbol stage (before quantization), copied at most once per
    /// [`swr_core::SNAPSHOT_MIN_INTERVAL`] and only after [`SymbolSnapshot::request`].
    #[must_use]
    pub fn constellation(&self) -> &SymbolSnapshot {
        &self.constellation
    }

    /// The reporting interval.
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.interval
    }

    /// Input samples per interval at `rate` samples per second (at least 1).
    pub(crate) fn interval_samples(&self, rate: f64) -> u64 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let n = (self.interval.as_secs_f64() * rate).round() as u64;
        n.max(1)
    }

    pub(crate) fn store(&self, field: Field, value: Option<f64>) {
        let bits = value.filter(|v| v.is_finite()).map_or(ABSENT, f64::to_bits);
        self.values[field as usize].store(bits, Ordering::Relaxed);
    }

    pub(crate) fn store_flag(&self, field: Field, value: Option<bool>) {
        self.store(field, value.map(|v| if v { 1.0 } else { 0.0 }));
    }

    pub(crate) fn published(&self) {
        self.updates.fetch_add(1, Ordering::Relaxed);
    }

    fn load(&self, field: Field) -> Option<f64> {
        let bits = self.values[field as usize].load(Ordering::Relaxed);
        (bits != ABSENT).then(|| f64::from_bits(bits))
    }

    /// The latest estimates.
    #[must_use]
    pub fn snapshot(&self) -> DemodulatorEstimates {
        let flag = |f| self.load(f).map(|v| v > 0.5);
        DemodulatorEstimates {
            signal_level_dbfs: self.load(Field::SignalLevel),
            gain_db: self.load(Field::Gain),
            carrier_offset_hz: self.load(Field::CarrierOffset),
            carrier_lock_indicator: self.load(Field::CarrierLockIndicator),
            carrier_locked: flag(Field::CarrierLocked),
            symbol_rate_offset_ppm: self.load(Field::SymbolRateOffset),
            timing_lock_indicator: self.load(Field::TimingLockIndicator),
            timing_locked: flag(Field::TimingLocked),
            soft_symbol_level: self.load(Field::SoftLevel),
            updates: self.updates.load(Ordering::Relaxed),
        }
    }

    /// Forgets every value (a new run).
    pub fn clear(&self) {
        for value in &self.values {
            value.store(ABSENT, Ordering::Relaxed);
        }
        self.constellation.clear();
    }
}

impl Default for Telemetry {
    /// Interval of 1 s.
    fn default() -> Self {
        Self::new(Duration::from_secs(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_until_stored_and_never_zero_by_default() {
        let t = Telemetry::default();
        assert_eq!(t.snapshot(), DemodulatorEstimates::default());
        t.store(Field::CarrierOffset, Some(-1250.5));
        t.store_flag(Field::CarrierLocked, Some(true));
        t.store(Field::Gain, Some(f64::NAN));
        t.published();
        let s = t.snapshot();
        assert_eq!(s.carrier_offset_hz, Some(-1250.5));
        assert_eq!(s.carrier_locked, Some(true));
        assert_eq!(s.gain_db, None, "a non-finite value is absent");
        assert_eq!(s.updates, 1);
        t.clear();
        assert_eq!(t.snapshot().carrier_offset_hz, None);
        assert_eq!(t.interval_samples(2_000_000.0), 2_000_000);
        assert_eq!(
            Telemetry::new(Duration::ZERO).interval(),
            Duration::from_millis(10)
        );
    }
}
