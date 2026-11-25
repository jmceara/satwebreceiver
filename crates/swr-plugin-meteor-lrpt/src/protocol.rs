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

/// [LRPT-MODE-01] Name of a transmission mode, the value a satellite profile gives in its
/// transmission's `modeReference` and the value of the `mode` stage parameter.
pub const MODE_QPSK_72K: &str = "qpsk-72k";
/// [LRPT-MODE-01] Name of [`LrptMode::OQPSK_72K`].
pub const MODE_OQPSK_72K: &str = "oqpsk-72k";
/// [LRPT-MODE-01] Every mode name, in the order of the `mode` stage parameter's choices.
pub const MODE_NAMES: [&str; 2] = [MODE_QPSK_72K, MODE_OQPSK_72K];

impl LrptMode {
    /// The mode named `name` ([`MODE_NAMES`]); `None` for any other name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        match name {
            MODE_QPSK_72K => Some(Self::QPSK_72K),
            MODE_OQPSK_72K => Some(Self::OQPSK_72K),
            _ => None,
        }
    }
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

/// [LRPT-VCDU-01] Octets of a transfer frame after Reed-Solomon: 892. Measured.
pub const TRANSFER_FRAME_OCTETS: usize = 892;

/// [LRPT-VCDU-01] Version field of the transfer frames: 1 (the AOS structure). Measured.
pub const FRAME_VERSION: u8 = 1;

/// [LRPT-VCDU-02] Octets of the insert zone after the frame's primary header: 2 (all zero on the
/// reference recording). Measured.
pub const INSERT_ZONE_OCTETS: usize = 2;

/// [LRPT-VCDU-02] Octets of the `M_PDU` (its 2-octet header and the 882-octet packet zone).
/// Measured.
pub const MPDU_OCTETS: usize = 884;

/// [LRPT-VCDU-02] First-header pointer meaning "no packet header starts in this zone": 0x7FF.
/// Implementation only (never seen on the reference recording).
pub const NO_HEADER_POINTER: u16 = 0x7FF;

/// [LRPT-VCDU-03] Frames per second the link carries at most: 72 000 bits/s of data over the
/// 8 192 bits of a frame with its marker ([`CADU_OCTETS`] × 8), 8.79. Computed.
pub const MAX_FRAME_RATE: f64 = SYMBOL_RATE / 8192.0;

/// [LRPT-PKT-03] Packet version and type: 0 and 0 (CCSDS space packets, telemetry). Measured.
pub const PACKET_VERSION: u8 = 0;

/// [LRPT-PKT-03] Packet type: 0. Measured.
pub const PACKET_TYPE: u8 = 0;

/// [LRPT-PKT-03] APID of idle packets: 2047, the CCSDS one. Implementation only (none seen).
pub const IDLE_APID: u16 = 0x7FF;

/// [LRPT-PKT-03] Largest packet accepted, header included: a segment of 14 blocks of 64
/// coefficients, each at most 16 + 11 bits (LRPT-IMG-08), is under 3 040 octets with its headers;
/// 4 096 leaves room for telemetry. Computed.
pub const MAX_PACKET_OCTETS: usize = 4096;

/// [LRPT-PKT-02] Modulus of the sequence counter: 16 384. One counter is shared by every APID
/// (LRPT-PKT-03). Measured.
pub const SEQUENCE_CYCLE: u32 = 16_384;

/// [LRPT-PKT-01] APID of MSU-MR channel 1; channels 1 to 6 are APIDs 64 to 69. Measured for 64,
/// 65 and 68 (channels 1, 2 and 5 on the reference recording).
pub const FIRST_IMAGE_APID: u16 = 64;

/// [LRPT-PKT-01] Number of MSU-MR channels: 6.
pub const IMAGE_CHANNELS: usize = 6;

/// [LRPT-IMG-01] Segments per image line block: 14.
pub const SEGMENTS_PER_LINE: usize = 14;

/// [LRPT-IMG-01] Blocks (MCUs) of 8 × 8 pixels per segment: 14.
pub const BLOCKS_PER_SEGMENT: usize = 14;

/// [LRPT-IMG-01] Pixels of a block side: 8, also the image lines of one line block.
pub const BLOCK_SIDE: usize = 8;

/// [LRPT-IMG-01] Pixels of a segment row: 112.
pub const SEGMENT_WIDTH: usize = BLOCKS_PER_SEGMENT * BLOCK_SIDE;

/// [LRPT-IMG-01] `image_width`: 1568 pixels.
pub const IMAGE_WIDTH: usize = SEGMENTS_PER_LINE * SEGMENT_WIDTH;

/// [LRPT-IMG-02] Octets of the segment header before the compressed data: 14.
pub const SEGMENT_HEADER_OCTETS: usize = 14;

/// [LRPT-IMG-03] `QFM` value of an image segment: 0xFFF0. Measured.
pub const SEGMENT_QFM: u16 = 0xFFF0;

/// [LRPT-IMG-06] Milliseconds in a day, the cycle of the segment time.
pub const DAY_MS: i64 = 86_400_000;

/// [LRPT-IMG-06] Nominal time between two line blocks: 1 231 ms (steps of 1 232 and 1 228 ms
/// measured on the reference recording, mean 1 231.1 ms). Measured on Meteor-M N2 only.
pub const LINE_BLOCK_PERIOD_MS: i64 = 1231;

/// [LRPT-IMG-08] ITU-T T.81 Annex K table K.1 (luminance quantization), zig-zag order.
pub const BASE_QUANTIZATION: [u16; 64] = [
    16, 11, 12, 14, 12, 10, 16, 14, 13, 14, 18, 17, 16, 19, 24, 40, 26, 24, 22, 22, 24, 49, 35, 37,
    29, 40, 58, 51, 61, 60, 57, 51, 56, 55, 64, 72, 92, 78, 64, 68, 87, 69, 55, 56, 80, 109, 81,
    87, 95, 98, 103, 104, 103, 62, 77, 113, 121, 112, 100, 120, 92, 101, 103, 99,
];

/// [LRPT-IMG-08] Table K.3 (luminance DC differences): codes per length 1 to 16.
pub const DC_CODE_COUNTS: [u8; 16] = [0, 1, 5, 1, 1, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0];

/// [LRPT-IMG-08] Table K.3: the symbols (sizes 0 to 11) in code order.
pub const DC_SYMBOLS: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];

/// [LRPT-IMG-08] Table K.5 (luminance AC coefficients): codes per length 1 to 16.
pub const AC_CODE_COUNTS: [u8; 16] = [0, 2, 1, 3, 3, 2, 4, 3, 5, 5, 4, 4, 0, 0, 1, 125];

/// [LRPT-IMG-08] Table K.5: the 162 (run, size) symbols in code order.
pub const AC_SYMBOLS: [u8; 162] = [
    0x01, 0x02, 0x03, 0x00, 0x04, 0x11, 0x05, 0x12, 0x21, 0x31, 0x41, 0x06, 0x13, 0x51, 0x61, 0x07,
    0x22, 0x71, 0x14, 0x32, 0x81, 0x91, 0xa1, 0x08, 0x23, 0x42, 0xb1, 0xc1, 0x15, 0x52, 0xd1, 0xf0,
    0x24, 0x33, 0x62, 0x72, 0x82, 0x09, 0x0a, 0x16, 0x17, 0x18, 0x19, 0x1a, 0x25, 0x26, 0x27, 0x28,
    0x29, 0x2a, 0x34, 0x35, 0x36, 0x37, 0x38, 0x39, 0x3a, 0x43, 0x44, 0x45, 0x46, 0x47, 0x48, 0x49,
    0x4a, 0x53, 0x54, 0x55, 0x56, 0x57, 0x58, 0x59, 0x5a, 0x63, 0x64, 0x65, 0x66, 0x67, 0x68, 0x69,
    0x6a, 0x73, 0x74, 0x75, 0x76, 0x77, 0x78, 0x79, 0x7a, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89,
    0x8a, 0x92, 0x93, 0x94, 0x95, 0x96, 0x97, 0x98, 0x99, 0x9a, 0xa2, 0xa3, 0xa4, 0xa5, 0xa6, 0xa7,
    0xa8, 0xa9, 0xaa, 0xb2, 0xb3, 0xb4, 0xb5, 0xb6, 0xb7, 0xb8, 0xb9, 0xba, 0xc2, 0xc3, 0xc4, 0xc5,
    0xc6, 0xc7, 0xc8, 0xc9, 0xca, 0xd2, 0xd3, 0xd4, 0xd5, 0xd6, 0xd7, 0xd8, 0xd9, 0xda, 0xe1, 0xe2,
    0xe3, 0xe4, 0xe5, 0xe6, 0xe7, 0xe8, 0xe9, 0xea, 0xf1, 0xf2, 0xf3, 0xf4, 0xf5, 0xf6, 0xf7, 0xf8,
    0xf9, 0xfa,
];

/// [LRPT-IMG-04] Zig-zag order: the raster index (row × 8 + column) of each coefficient in
/// transmission order (ITU-T T.81 figure A.6).
pub const ZIGZAG: [u8; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// [LRPT-IMG-07] The quantization table of a segment, zig-zag order: table K.1 scaled by the
/// quality factor `q` as libjpeg does (`5000 / q` below 50, `200 − 2q` from 50; each entry
/// `(entry × scale + 50) / 100` within 1…255). `None` for `q` outside 1…100.
#[must_use]
pub fn quantization_table(quality: u8) -> Option<[u16; 64]> {
    if !(1..=100).contains(&quality) {
        return None;
    }
    let q = u32::from(quality);
    let scale = if q < 50 { 5000 / q } else { 200 - 2 * q };
    let mut table = [0u16; 64];
    for (out, &base) in table.iter_mut().zip(BASE_QUANTIZATION.iter()) {
        let value = (u32::from(base) * scale + 50) / 100;
        *out = u16::try_from(value.clamp(1, 255)).unwrap_or(255);
    }
    Some(table)
}
