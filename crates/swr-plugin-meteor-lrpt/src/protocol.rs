// SPDX-License-Identifier: GPL-3.0-or-later

//! The typed protocol parameter set of the Meteor-M LRPT link: the only place where a protocol
//! value of the demodulator and the link decoder is written. Each constant cites its row of
//! `docs/protocols/meteor-lrpt.md` (row id in brackets) and the status that row gives it;
//! `tests/protocol_rows.rs` checks that every cited row exists in the document.

use swr_decoder::code::ConvolutionalCode;
use swr_decoder::correction::CorrectionConfig;
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{InterleavedRs, ReedSolomon, RsParameters};
use swr_decoder::sync::SyncPattern;

use crate::link::LinkError;

/// [LRPT-MOD-02] `symbol_rate` of the 72k modes: 72 000 symbols per second. Implementation only,
/// consistent with every source; 71 999 Hz on the reference recording (task 288).
pub const SYMBOL_RATE: f64 = 72_000.0;

/// [LRPT-MOD-03] `rrc_rolloff`: 0.5, the matched filter's default. Implementation only.
pub const ROLL_OFF: f64 = 0.5;

/// [LRPT-FEC-01] `conv_code`: rate 1/2, channel symbols per coded bit.
pub const SYMBOLS_PER_BIT: usize = 2;

/// [LRPT-FEC-01] `conv_code`: constraint length 7.
pub const CONSTRAINT_LENGTH: u32 = 7;

/// [LRPT-FEC-01] `conv_code` first polynomial, 79 (0x4F) in the source's bit order (oldest bit
/// most significant); here with the newest bit most significant, the convention of
/// `swr_decoder::code`: `1111001`.
pub const POLYNOMIAL_G1: u32 = 0b111_1001;

/// [LRPT-FEC-01] `conv_code` second polynomial, 109 (0x6D) in the source's order: `1011011`.
pub const POLYNOMIAL_G2: u32 = 0b101_1011;

/// [LRPT-FEC-03] The second coded output is inverted: on the reference recording the marker is
/// found only so (task 289). Measured.
pub const INVERT_G2: bool = true;

/// [LRPT-SYNC-01] `sync_marker`: `0x1ACFFC1D`, 32 bits before the convolutional code.
pub const SYNC_MARKER: u32 = 0x1ACF_FC1D;

/// [LRPT-SYNC-02] Symbols at the start of a frame that depend on the previous frame (the encoder
/// memory, 6 bits × 2 symbols): the coded marker is matched from this offset. Derived from
/// LRPT-FEC-01.
pub const CODED_SYNC_SKIP: usize = 12;

/// [LRPT-FRM-01] `cadu_octets`: 1024, the marker (4) and the coded block (1020).
pub const CADU_OCTETS: usize = 1024;

/// [LRPT-FRM-01] Octets of the coded block after the marker.
pub const BLOCK_OCTETS: usize = 1020;

/// [LRPT-RAND-01] `pn_polynomial`: h(x) = x⁸ + x⁷ + x⁵ + x³ + 1 (bit `e` the coefficient of
/// `x^e`), the CCSDS sequence. Measured (open item O2 closed).
pub const PN_POLYNOMIAL: u64 = 0x1A9;

/// [LRPT-RAND-01] `pn_initial_state`: all ones, restarted on every frame over the 1020 octets.
pub const PN_INITIAL_STATE: u32 = 0xFF;

/// [LRPT-RS-01] `rs_code`: RS(255,223), `n`.
pub const RS_N: usize = 255;

/// [LRPT-RS-01] `rs_code`: RS(255,223), `k`.
pub const RS_K: usize = 223;

/// [LRPT-RS-01] Interleaving depth: 4.
pub const RS_INTERLEAVE_DEPTH: usize = 4;

/// [LRPT-RS-03] Field polynomial x⁸ + x⁷ + x² + x + 1, the CCSDS one. Measured.
pub const RS_FIELD_POLYNOMIAL: u32 = 0x187;

/// [LRPT-RS-03] First consecutive root: 112.
pub const RS_FIRST_ROOT: u32 = 112;

/// [LRPT-RS-03] Root spacing: 11.
pub const RS_ROOT_SPACING: u32 = 11;

/// [LRPT-MOD-01] `modulation` of a mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modulation {
    /// Plain QPSK: both components change together (Meteor-M N2).
    Qpsk,
    /// Offset QPSK: the quadrature component lags by half a symbol (Meteor-M N2-x).
    Oqpsk,
}

/// [LRPT-MODE-01] A transmission mode of the link: what differs between satellites (the
/// per-satellite rows of the protocol document). The 80k interleaved mode (LRPT-ILV-01) is not
/// supported: no satellite uses it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LrptMode {
    /// Modulation (LRPT-MOD-01).
    pub modulation: Modulation,
    /// Symbols per second (LRPT-MOD-02).
    pub symbol_rate: f64,
    /// Roll-off of the matched filter (LRPT-MOD-03).
    pub roll_off: f64,
    /// NRZ-M decoding after Viterbi (LRPT-FEC-02).
    pub differential: bool,
}

impl LrptMode {
    /// Meteor-M N2 (retired): QPSK 72k, no NRZ-M. The mode of the reference recording.
    pub const QPSK_72K: Self = Self {
        modulation: Modulation::Qpsk,
        symbol_rate: SYMBOL_RATE,
        roll_off: ROLL_OFF,
        differential: false,
    };

    /// Meteor-M N2-3 and N2-4: OQPSK 72k with NRZ-M.
    pub const OQPSK_72K: Self = Self {
        modulation: Modulation::Oqpsk,
        symbol_rate: SYMBOL_RATE,
        roll_off: ROLL_OFF,
        differential: true,
    };
}

/// Soft symbols per frame: [`CADU_OCTETS`] × 8 × [`SYMBOLS_PER_BIT`].
#[must_use]
pub fn frame_symbols() -> usize {
    CADU_OCTETS * 8 * SYMBOLS_PER_BIT
}

/// The convolutional code (LRPT-FEC-01, LRPT-FEC-03).
///
/// # Errors
///
/// `LinkError` when the decoder refuses the code (never with these constants).
pub fn code() -> Result<ConvolutionalCode, LinkError> {
    Ok(ConvolutionalCode::new(
        CONSTRAINT_LENGTH,
        &[POLYNOMIAL_G1, POLYNOMIAL_G2],
        &[false, INVERT_G2],
    )?)
}

/// The marker before coding, one bit per element.
#[must_use]
pub fn marker_bits() -> Vec<u8> {
    (0..32)
        .map(|i| u8::from((SYNC_MARKER >> (31 - i)) & 1 == 1))
        .collect()
}

/// The coded marker as frame synchronization looks for it (LRPT-SYNC-01, LRPT-SYNC-02): the marker
/// NRZ-M encoded from state 0 when the mode is differential, convolutionally encoded from state 0,
/// from symbol [`CODED_SYNC_SKIP`]; a coded 1 is a negative soft symbol.
///
/// # Errors
///
/// `LinkError` when the pattern cannot be built (never with these constants).
pub fn sync_pattern(mode: &LrptMode) -> Result<SyncPattern, LinkError> {
    let bits = marker_bits();
    let bits = if mode.differential {
        swr_decoder::code::nrzm_encode(&bits, 0)
    } else {
        bits
    };
    let coded = code()?.encode(&bits, 0);
    let pattern = coded.get(CODED_SYNC_SKIP..).unwrap_or_default();
    Ok(SyncPattern::new(pattern, CODED_SYNC_SKIP)?)
}

/// The concatenated decoder's configuration of `mode` (LRPT-FEC-01/02/03, LRPT-RAND-01,
/// LRPT-RS-01/02/03).
///
/// # Errors
///
/// `LinkError` when a decoder component refuses a value (never with these constants).
pub fn correction_config(mode: &LrptMode) -> Result<CorrectionConfig, LinkError> {
    let rs = ReedSolomon::new(&RsParameters {
        field_polynomial: RS_FIELD_POLYNOMIAL,
        n: RS_N,
        k: RS_K,
        first_root: RS_FIRST_ROOT,
        root_spacing: RS_ROOT_SPACING,
        // [LRPT-RS-02] Conventional basis: no dual-basis conversion.
        dual_basis: None,
    })?;
    Ok(CorrectionConfig {
        code: code()?,
        marker: marker_bits(),
        differential: mode.differential,
        block_octets: BLOCK_OCTETS,
        randomizer: Some(PnSequence::new(
            PN_POLYNOMIAL,
            PN_INITIAL_STATE,
            BLOCK_OCTETS,
        )?),
        reed_solomon: Some(InterleavedRs::new(rs, RS_INTERLEAVE_DEPTH)?),
    })
}
