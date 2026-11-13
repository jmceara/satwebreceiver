// SPDX-License-Identifier: GPL-3.0-or-later

//! The concatenated channel decoder of a synchronized frame (task 080): convolutional (Viterbi)
//! decoding, optional NRZ-M decoding, removal of the attached sync marker, optional
//! de-randomization and optional interleaved Reed-Solomon decoding, in that order. Generic: every
//! code and sequence is a parameter; the plugin chooses them.
//!
//! Input: one frame of soft symbols as delivered by frame synchronization ([`crate::sync`]):
//! aligned on the marker and in the pattern's polarity. The encoder state after the marker is then
//! known (the marker, NRZ-M encoded from state 0 when the link is differential), so the Viterbi
//! decoder starts there; the end of the frame is decoded without knowing the next frame. Output:
//! the data of the corrected block (the Reed-Solomon data symbols, parity removed) and a
//! [`CorrectionResult`]. A block that the outer code cannot correct is reported invalid and its
//! data is left uncorrected; it must never be passed on as valid.

use crate::code::{ConvolutionalCode, nrzm_decode_packed, nrzm_encode};
use crate::error::DecoderError;
use crate::randomizer::PnSequence;
use crate::reed_solomon::InterleavedRs;
use crate::viterbi::{Boundary, ViterbiDecoder};

/// Parameters of the concatenated decoder.
#[derive(Clone, Debug)]
pub struct CorrectionConfig {
    /// Inner convolutional code.
    pub code: ConvolutionalCode,
    /// The attached sync marker, before any encoding, one bit (0 or 1) per element.
    pub marker: Vec<u8>,
    /// NRZ-M decoding of the Viterbi output (the marker and the data were NRZ-M encoded before the
    /// convolutional encoder, from state 0 before the marker).
    pub differential: bool,
    /// Octets of the block after the marker (the coded block, Reed-Solomon parity included).
    pub block_octets: usize,
    /// Pseudo-random sequence applied by XOR to the block (from its first octet), if any.
    pub randomizer: Option<PnSequence>,
    /// Outer interleaved Reed-Solomon code of the block (its length must be `block_octets`), if
    /// any.
    pub reed_solomon: Option<InterleavedRs>,
}

/// Outcome of one frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CorrectionResult {
    /// The block passed the outer code (always true without an outer code).
    pub valid: bool,
    /// Channel symbols of the block that the Viterbi decoder corrected (an estimate of the channel
    /// errors: see [`crate::viterbi::ViterbiResult`]).
    pub viterbi_corrected: u32,
    /// Channel symbols decoded (the block's, the marker's excluded).
    pub channel_symbols: u32,
    /// Symbols the outer code corrected (in the codewords it corrected).
    pub rs_corrected: u32,
    /// Codewords the outer code could not correct.
    pub rs_failed: u32,
}

impl CorrectionResult {
    /// Channel error rate estimate of the frame: corrected symbols per channel symbol.
    #[must_use]
    pub fn error_rate_estimate(&self) -> f64 {
        if self.channel_symbols == 0 {
            return 0.0;
        }
        f64::from(self.viterbi_corrected) / f64::from(self.channel_symbols)
    }
}

/// Totals since the decoder was built or reset (measured counts; the channel error figures are
/// estimates).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CorrectionCounters {
    /// Frames decoded.
    pub frames: u64,
    /// Frames that passed the outer code.
    pub frames_valid: u64,
    /// Valid frames in which the outer code corrected at least one symbol.
    pub frames_corrected: u64,
    /// Frames the outer code could not correct.
    pub frames_uncorrectable: u64,
    /// Channel symbols corrected by the Viterbi decoder.
    pub viterbi_corrected: u64,
    /// Channel symbols decoded.
    pub channel_symbols: u64,
    /// Symbols corrected by the outer code.
    pub rs_corrected: u64,
    /// Frames refused because their length was not the frame length.
    pub frames_refused: u64,
}

/// The concatenated decoder; working memory allocated at construction.
#[derive(Debug)]
pub struct ConcatenatedDecoder {
    viterbi: ViterbiDecoder,
    start: u32,
    nrzm_previous: Option<u8>,
    marker_symbols: usize,
    frame_symbols: usize,
    randomizer: Option<PnSequence>,
    reed_solomon: Option<InterleavedRs>,
    block: Vec<u8>,
    data_octets: usize,
    counters: CorrectionCounters,
}

impl ConcatenatedDecoder {
    /// A decoder for `config`.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` for an empty marker or one longer than 64 bits, a block of 0 octets or
    /// above 2¹⁷, a Reed-Solomon block length different from `block_octets`, or a code the
    /// Viterbi decoder refuses.
    pub fn new(config: &CorrectionConfig) -> Result<Self, DecoderError> {
        if config.marker.is_empty() || config.marker.len() > 64 {
            return Err(DecoderError::invalid("correction", "marker"));
        }
        if config.block_octets == 0 || config.block_octets > 1 << 17 {
            return Err(DecoderError::invalid("correction", "block_octets"));
        }
        if let Some(rs) = &config.reed_solomon
            && rs.block_len() != config.block_octets
        {
            return Err(DecoderError::invalid("correction", "reed_solomon"));
        }
        let n = config.code.rate_inverse();
        let viterbi = ViterbiDecoder::new(&config.code, config.block_octets * 8)?;
        let encoded = if config.differential {
            nrzm_encode(&config.marker, 0)
        } else {
            config.marker.iter().map(|b| b & 1).collect()
        };
        let start = config.code.state_after(&encoded, 0);
        let nrzm_previous = config
            .differential
            .then(|| encoded.last().copied().unwrap_or(0));
        let marker_symbols = config.marker.len() * n;
        let data_octets = config
            .reed_solomon
            .as_ref()
            .map_or(config.block_octets, InterleavedRs::data_len);
        Ok(Self {
            viterbi,
            start,
            nrzm_previous,
            marker_symbols,
            frame_symbols: marker_symbols + config.block_octets * 8 * n,
            randomizer: config.randomizer.clone(),
            reed_solomon: config.reed_solomon.clone(),
            block: vec![0; config.block_octets],
            data_octets,
            counters: CorrectionCounters::default(),
        })
    }

    /// Soft symbols per frame (marker included).
    #[must_use]
    pub fn frame_symbols(&self) -> usize {
        self.frame_symbols
    }

    /// Octets of the output: the data of the block (parity removed).
    #[must_use]
    pub fn data_octets(&self) -> usize {
        self.data_octets
    }

    /// Decodes one frame; the block's data is then [`Self::data`].
    ///
    /// # Errors
    ///
    /// `InvalidParameter` when `frame` is not [`Self::frame_symbols`] long (counted as refused).
    pub fn decode(&mut self, frame: &[i8]) -> Result<CorrectionResult, DecoderError> {
        if frame.len() != self.frame_symbols {
            self.counters.frames_refused += 1;
            return Err(DecoderError::invalid("correction", "frame"));
        }
        let symbols = &frame[self.marker_symbols..];
        let viterbi = self.viterbi.decode(
            symbols,
            Boundary::Known(self.start),
            Boundary::Unknown,
            &mut self.block,
        )?;
        if let Some(previous) = self.nrzm_previous {
            nrzm_decode_packed(&mut self.block, previous);
        }
        if let Some(pn) = &self.randomizer {
            pn.apply(&mut self.block);
        }
        let mut result = CorrectionResult {
            valid: true,
            viterbi_corrected: viterbi.corrected_symbols,
            channel_symbols: u32::try_from(symbols.len()).unwrap_or(u32::MAX),
            rs_corrected: 0,
            rs_failed: 0,
        };
        if let Some(rs) = &mut self.reed_solomon {
            let block = rs.decode(&mut self.block)?;
            result.valid = block.valid();
            result.rs_corrected = block.corrected;
            result.rs_failed = block.failed;
        }
        let c = &mut self.counters;
        c.frames += 1;
        c.viterbi_corrected += u64::from(result.viterbi_corrected);
        c.channel_symbols += u64::from(result.channel_symbols);
        if result.valid {
            c.frames_valid += 1;
            c.rs_corrected += u64::from(result.rs_corrected);
            if result.rs_corrected > 0 {
                c.frames_corrected += 1;
            }
        } else {
            c.frames_uncorrectable += 1;
        }
        Ok(result)
    }

    /// The data of the last block decoded (its first [`Self::data_octets`] octets).
    #[must_use]
    pub fn data(&self) -> &[u8] {
        &self.block[..self.data_octets]
    }

    /// The whole last block (parity included), after correction.
    #[must_use]
    pub fn block(&self) -> &[u8] {
        &self.block
    }

    /// Totals.
    #[must_use]
    pub fn counters(&self) -> CorrectionCounters {
        self.counters
    }

    /// Clears the totals.
    pub fn reset(&mut self) {
        self.counters = CorrectionCounters::default();
    }
}
