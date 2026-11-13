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

/// [HRIT-FEC-07] `differential_coding`: the Viterbi output is NRZ-M decoded (the marker and the
/// data were NRZ-M encoded before the convolutional encoder). Implementation only (S4); its
/// position after Viterbi is confirmed end to end by the Reed-Solomon check of task 080 (O2).
pub const DIFFERENTIAL: bool = true;

/// [HRIT-FRAME-02] `cvcdu_length`: 1020 octets after the marker (6 + 886 + 128). Confirmed (S1
/// Figure 8-4; S2).
pub const CVCDU_OCTETS: usize = 1020;

/// [HRIT-VCDU-07] `vcdu_length`: 892 octets after Reed-Solomon decoding, the output unit of error
/// correction. Confirmed (S1; S4).
pub const VCDU_OCTETS: usize = 892;

/// [HRIT-VCDU-01] `vcdu_version`: 1, the CCSDS version-2 (AOS) structure. Confirmed (S1 §8.3.1).
pub const VCDU_VERSION: u8 = 1;

/// [HRIT-VCDU-03] `virtual_channel_id` of fill VCDUs: 63, discarded. Confirmed (S1 §8.3.1; S2).
pub const FILL_VIRTUAL_CHANNEL: u8 = 63;

/// [HRIT-VCDU-06] `signalling_spare`: documented as spare, but the frames of the recordings carry
/// non-zero values (D7), so it is not a validity check. Observed by task 081.
pub const VCDU_SPARE_MUST_BE_ZERO: bool = false;

/// [HRIT-MPDU-01] `mpdu_length`: 886 octets, the VCDU data zone (2-octet header and 884-octet
/// packet zone). Confirmed (S1 §8.2.1; S2).
pub const MPDU_OCTETS: usize = 886;

/// [HRIT-MPDU-03] `first_header_pointer` value when no packet header starts in the zone: 2047.
/// Confirmed (S1 §8.2.1; S2).
pub const NO_HEADER_POINTER: u16 = 2047;

/// [HRIT-PKT-02] `packet_version`: 0. Confirmed (S1 §7.1).
pub const PACKET_VERSION: u8 = 0;

/// [HRIT-PKT-03] `packet_type`: 0. Confirmed (S1 §7.1).
pub const PACKET_TYPE: u8 = 0;

/// [HRIT-PKT-05] `apid` of fill (idle) packets: 2047, discarded. Confirmed (S1 §7.2.2, §8.2.3.2).
pub const IDLE_APID: u16 = 2047;

/// [HRIT-PKT-08] largest packet: 6-octet header ([HRIT-PKT-01]) plus 8192 octets of user data.
/// Confirmed (S1 §7.1; S2).
pub const MAX_PACKET_OCTETS: usize = 6 + 8192;

/// [HRIT-XPORT-01] `segment_crc` polynomial x¹⁶ + x¹² + x⁵ + 1, over the user data without its
/// last 2 octets, which carry it. Confirmed (S1 §6.2.2; S2).
pub const CRC_POLYNOMIAL: u16 = 0x1021;

/// [HRIT-XPORT-01] `segment_crc` initial value. Confirmed (S1 §6.2.2; S2).
pub const CRC_INITIAL: u16 = 0xFFFF;

/// [HRIT-XPORT-01] `segment_crc` octets at the end of each packet's user data: 2. Confirmed (S1
/// §6.2.2; S2).
pub const CRC_OCTETS: usize = 2;

/// [HRIT-PKT-01] `packet_header_length`: 6 octets. Confirmed (S1 §7.1).
pub const PACKET_HEADER_OCTETS: usize = 6;

/// [HRIT-XPORT-03] `transport_header`: 10 octets at the start of the first segment of a file (file
/// counter, 16 bits; file length in bits, 64 bits). Confirmed (S1 §6.2.2; S2).
pub const TRANSPORT_HEADER_OCTETS: usize = 10;

/// [HRIT-RAND-01] `pn_polynomial`: h(x) = x⁸ + x⁷ + x⁵ + x³ + 1, bit `e` the coefficient of `x^e`.
/// Confirmed (S1 §8.3.2.2; S2).
pub const PN_POLYNOMIAL: u64 = 0x1A9;

/// [HRIT-RAND-02] `pn_initial_state`: all ones (the sequence begins `FF 48 0E C0 9A`); restarted
/// on every frame over the whole CVCDU ([HRIT-RAND-03]). Confirmed (S1 §8.3.2.2; S2).
pub const PN_INITIAL_STATE: u32 = 0xFF;

/// [HRIT-RS-01] `rs_n`: 255 symbols. Confirmed (S1 §8.3.1; S3).
pub const RS_N: usize = 255;

/// [HRIT-RS-01] `rs_k`: 223 symbols (32 parity, [HRIT-RS-02]; 16 correctable, [HRIT-RS-04]).
/// Confirmed (S1 §8.3.1; S3).
pub const RS_K: usize = 223;

/// [HRIT-RS-03] `rs_interleave_depth`: 4; octet `j` of the CVCDU belongs to codeword `j mod 4`
/// ([HRIT-RS-10], the convention of `swr_decoder::reed_solomon::InterleavedRs`). Confirmed (S3;
/// S2); order implementation only, verified on the recordings by task 080.
pub const RS_INTERLEAVE_DEPTH: usize = 4;

/// [HRIT-RS-05] `rs_first_consecutive_root`: 112. Confirmed (S2).
pub const RS_FIRST_ROOT: u32 = 112;

/// [HRIT-RS-06] `rs_root_spacing`: 11. Confirmed (S2).
pub const RS_ROOT_SPACING: u32 = 11;

/// [HRIT-RS-09] `rs_field_polynomial`: x⁸ + x⁷ + x² + x + 1 (8-bit symbols, [HRIT-RS-07]).
/// Implementation only (S4, the CCSDS polynomial of libcorrect); verified on the recordings by
/// task 080.
pub const RS_FIELD_POLYNOMIAL: u32 = 0x187;

/// [HRIT-RS-09] `rs_symbol_basis`: the symbols are coordinates in the dual basis of
/// `{1, γ, γ², …, γ⁷}`, `γ = α^117` (`α` a root of [`RS_FIELD_POLYNOMIAL`]): this exponent.
/// Derived by task 080 from the definition of a dual basis and the received frames (the only step
/// for which codewords of the recordings have zero syndromes; any scale of the basis gives the same
/// decoding); implementation only (O3).
pub const RS_DUAL_BASIS_EXPONENT: i64 = 117;

/// The channel coding of the frames, built from the rows above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HritCoding {
    /// Sync marker (HRIT-SYNC-01).
    pub marker: u32,
    /// Constraint length (HRIT-FEC-02).
    pub constraint_length: u32,
    /// Polynomials (HRIT-FEC-03, HRIT-FEC-04).
    pub polynomials: [u32; 2],
    /// NRZ-M after Viterbi (HRIT-FEC-07).
    pub differential: bool,
    /// Octets after the marker (HRIT-FRAME-02).
    pub cvcdu_octets: usize,
    /// Randomizer polynomial and initial state (HRIT-RAND-01, HRIT-RAND-02).
    pub pn: (u64, u32),
    /// Reed-Solomon `n`, `k` (HRIT-RS-01).
    pub rs_n_k: (usize, usize),
    /// Interleave depth (HRIT-RS-03).
    pub rs_depth: usize,
    /// First root and spacing (HRIT-RS-05, HRIT-RS-06).
    pub rs_roots: (u32, u32),
    /// Field polynomial and dual-basis exponent (HRIT-RS-09).
    pub rs_field: (u32, i64),
}

impl HritCoding {
    /// The GOES-R HRIT channel coding (the same on every satellite of the series).
    pub const GOES_R: Self = Self {
        marker: SYNC_MARKER,
        constraint_length: CONSTRAINT_LENGTH,
        polynomials: [POLYNOMIAL_G1, POLYNOMIAL_G2],
        differential: DIFFERENTIAL,
        cvcdu_octets: CVCDU_OCTETS,
        pn: (PN_POLYNOMIAL, PN_INITIAL_STATE),
        rs_n_k: (RS_N, RS_K),
        rs_depth: RS_INTERLEAVE_DEPTH,
        rs_roots: (RS_FIRST_ROOT, RS_ROOT_SPACING),
        rs_field: (RS_FIELD_POLYNOMIAL, RS_DUAL_BASIS_EXPONENT),
    };
}

impl Default for HritCoding {
    fn default() -> Self {
        Self::GOES_R
    }
}
