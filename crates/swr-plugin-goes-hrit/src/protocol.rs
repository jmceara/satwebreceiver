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
    /// The GOES-R HRIT downlink (every satellite of the series: nothing here differs per satellite).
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

/// [HRIT-SYNC-01] `sync_marker`: `0x1ACFFC1D`, 32 bits, before the convolutional code. Confirmed
/// (S1 §8.3.2.2; S2).
pub const SYNC_MARKER: u32 = 0x1ACF_FC1D;

/// [HRIT-FEC-01] `conv_rate` 1/2: channel symbols per coded bit. Confirmed (S3).
pub const SYMBOLS_PER_BIT: usize = 2;

/// [HRIT-FEC-02] `conv_constraint_length`: 7. Confirmed (S3).
pub const CONSTRAINT_LENGTH: u32 = 7;

/// [HRIT-FEC-03] `conv_polynomial_g1`: `1111001`, the most significant coefficient on the newest
/// bit. Implementation only for HRIT (S2 states it for LRIT); verified by HRIT-SYNC-04.
pub const POLYNOMIAL_G1: u32 = 0b111_1001;

/// [HRIT-FEC-04] `conv_polynomial_g2`: `1011011`, same convention. Implementation only for HRIT;
/// verified by HRIT-SYNC-04.
pub const POLYNOMIAL_G2: u32 = 0b101_1011;

/// [HRIT-FRAME-01] `cadu_length`: 8192 bits from the start of the marker, before coding. Confirmed
/// (S1 §8.3.2.2; S2).
pub const CADU_BITS: usize = 8192;

/// [HRIT-SYNC-03] `phase_ambiguities`: 2 (0° and 180°); a frame found inverted is negated.
/// Implementation only (S4 `packetizer.cc`).
pub const PHASE_AMBIGUITIES: u8 = 2;

/// [HRIT-SYNC-04] `coded_sync_pattern`: the marker as it appears on the channel, symbols 12–63 of
/// the 64 that start a frame (the first 12 depend on the previous frame's last 6 bits): the marker
/// NRZ-M encoded (HRIT-FEC-07) from state 0, then convolutionally encoded with g1 then g2 for each
/// bit and no output inversion; a coded 1 is a negative soft symbol. Implementation only, verified
/// on the reference recordings (task 079).
pub const CODED_SYNC_SKIP: usize = 12;

/// Channel symbols per frame: [`CADU_BITS`] × [`SYMBOLS_PER_BIT`] (HRIT-FRAME-01, HRIT-FEC-01).
#[must_use]
pub fn frame_symbols() -> usize {
    CADU_BITS * SYMBOLS_PER_BIT
}

/// The coded sync pattern (HRIT-SYNC-04) as hard decisions (1 = negative soft symbol) and its
/// offset from the frame start, computed from the marker and the code.
#[must_use]
pub fn coded_sync_pattern() -> (Vec<u8>, usize) {
    let bits: Vec<u8> = (0..32)
        .map(|i| u8::from((SYNC_MARKER >> (31 - i)) & 1 == 1))
        .collect();
    let differential = swr_decoder::code::nrzm_encode(&bits, 0);
    let coded = swr_decoder::code::ConvolutionalCode::new(
        CONSTRAINT_LENGTH,
        &[POLYNOMIAL_G1, POLYNOMIAL_G2],
        &[false, false],
    )
    .map(|code| code.encode(&differential, 0))
    .unwrap_or_default();
    let pattern = coded.get(CODED_SYNC_SKIP..).unwrap_or_default().to_vec();
    (pattern, CODED_SYNC_SKIP)
}
