// SPDX-License-Identifier: GPL-3.0-or-later

//! The typed protocol parameter set of the GOES-R HRIT physical layer: the only place where a
//! protocol value of the demodulator is written. Each constant cites its row of
//! `docs/protocols/goes-hrit.md` (row id in brackets) and the status that row gives it; the
//! stages are configured only from a [`HritSignal`] and the loop configuration
//! ([`crate::demod`]), which holds no protocol value. `tests/protocol_rows.rs` checks that every
//! constant cites a row that exists in the document.

/// [HRIT-MOD-02] `symbol_rate`: 927 000 symbols per second. Confirmed (S3; S4 `goesrecv` uses the
/// same constant).
pub const SYMBOL_RATE: f64 = 927_000.0;

/// [HRIT-MOD-05] `rolloff_alpha` of the official transmit filter: 0.3. Divergent (D1): the
/// implementations S4 and S5 use [`ROLL_OFF_IMPLEMENTATIONS`] in their matched filter. The
/// designed default of the matched filter, configurable.
pub const ROLL_OFF: f64 = 0.3;

/// [HRIT-MOD-05] `rolloff_alpha` used by the matched filter of Goestools (S4 `rrc.cc`) and
/// `SatDump` (S5 `GOES.json`): 0.5. Divergent (D1); kept for the comparison of the two values.
pub const ROLL_OFF_IMPLEMENTATIONS: f64 = 0.5;

/// [HRIT-MOD-07] `min_sample_rate`: 2 samples per symbol, the least the matched filter and the
/// timing loop work with. Derived from HRIT-MOD-02 and HRIT-MOD-05.
pub const MIN_SAMPLES_PER_SYMBOL: f64 = 2.0;

/// [O1] `symbol_rate_tolerance`: not stated by the official text; Goestools (S4) limits the symbol
/// period to ±0.2 % of nominal. Open item: the default bound of the timing loop until measured
/// on recordings.
pub const SYMBOL_RATE_TOLERANCE: f64 = 0.002;

/// [HRIT-MOD-01] `modulation`. Confirmed (S3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modulation {
    /// Binary phase-shift keying: two constellation points on one axis.
    Bpsk,
}

/// [HRIT-MOD-04] `pulse_shaping`. Confirmed (S3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PulseShape {
    /// Square-root raised cosine; the receiver's matched filter has the same shape.
    RootRaisedCosine,
}

/// [HRIT-MOD-08] `soft_bit_source`: which component of the recovered symbol carries the soft
/// decision. Implementation only (S4 `quantize.cc`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SoftSource {
    /// The real (in-phase) part after carrier and timing recovery.
    InPhase,
}

/// The physical-layer parameters the demodulator is built from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HritSignal {
    /// Modulation (HRIT-MOD-01).
    pub modulation: Modulation,
    /// Symbols per second (HRIT-MOD-02).
    pub symbol_rate: f64,
    /// Pulse shape (HRIT-MOD-04).
    pub pulse: PulseShape,
    /// Roll-off of the pulse, the matched filter's default (HRIT-MOD-05).
    pub roll_off: f64,
    /// Least samples per symbol at the working rate (HRIT-MOD-07).
    pub min_samples_per_symbol: f64,
    /// Largest relative deviation of the symbol rate the timing loop follows by default (O1).
    pub symbol_rate_tolerance: f64,
    /// Component carrying the soft decision (HRIT-MOD-08).
    pub soft_source: SoftSource,
}

impl HritSignal {
    /// The GOES-R HRIT downlink (GOES-16, GOES-18, GOES-19: nothing here differs per satellite).
    pub const GOES_R: Self = Self {
        modulation: Modulation::Bpsk,
        symbol_rate: SYMBOL_RATE,
        pulse: PulseShape::RootRaisedCosine,
        roll_off: ROLL_OFF,
        min_samples_per_symbol: MIN_SAMPLES_PER_SYMBOL,
        symbol_rate_tolerance: SYMBOL_RATE_TOLERANCE,
        soft_source: SoftSource::InPhase,
    };

    /// Least input sample rate (HRIT-MOD-07): `min_samples_per_symbol × symbol_rate`.
    #[must_use]
    pub fn min_sample_rate(&self) -> f64 {
        self.min_samples_per_symbol * self.symbol_rate
    }
}

impl Default for HritSignal {
    fn default() -> Self {
        Self::GOES_R
    }
}
