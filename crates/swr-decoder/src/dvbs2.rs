// SPDX-License-Identifier: GPL-3.0-or-later

//! The channel layers of DVB-S2 above the physical layer (task 371): soft bits of a frame to
//! transport stream packets, after ETSI EN 302 307-1 V1.4.1.
//!
//! - [`FecDecoder`]: the LDPC and BCH codes (clause 5.3) and the base-band scrambling (clause
//!   5.2.2), a frame at a time;
//! - [`PacketExtractor`]: the base-band header (clause 5.1.6) and the packets of a transport stream
//!   that run from frame to frame.
//!
//! One code is implemented, rate 3/5 with frames of 64 800 bits, and one input format, a single
//! transport stream; the others are refused by name. A soft bit is an `i8`: a coded 0 is positive.

mod baseband;
mod bch;
mod ldpc;
mod table;
#[cfg(feature = "test-support")]
pub mod testing;

pub use baseband::{
    BasebandHeader, HeaderError, PacketCounters, PacketExtractor, PushOutcome, crc8,
};

use crate::DecoderError;
use bch::Bch;
use ldpc::Ldpc;

/// Bits of a coded frame.
pub const CODED_BITS: usize = 64_800;
/// Bits the LDPC code protects: the BCH codeword.
const LDPC_DATA_BITS: usize = 38_880;
/// Octets of a decoded base-band frame, header and padding included (38 688 bits).
pub const FRAME_OCTETS: usize = 38_688 / 8;
/// MODCOD of the implemented code: QPSK 3/5 (clause 5.5.2.2, table 12).
pub const MODCOD_QPSK_3_5: u8 = 5;
/// Bits the BCH code corrects in a frame.
pub const BCH_CORRECTS: u32 = 12;
/// Iterations used when the caller has no reason for another bound.
pub const DEFAULT_ITERATIONS: u32 = 50;

/// What the decoder did with a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FecOutcome {
    /// The frame is a codeword of the BCH code after correction: its data can be used.
    pub valid: bool,
    /// Iterations of the LDPC decoder.
    pub iterations: u32,
    /// The LDPC decoder ended on a codeword.
    pub converged: bool,
    /// Received bits whose sign differs from the bit decoded by the LDPC code. Only an estimate of
    /// the channel errors when the frame is not valid.
    pub corrected_bits: u32,
    /// Bits corrected by the BCH code; `None` when it could not.
    pub bch_corrected: Option<u32>,
}

/// Decodes the frames of one code. All memory is allocated at construction.
#[derive(Clone, Debug)]
pub struct FecDecoder {
    ldpc: Ldpc,
    bch: Bch,
    /// The base-band scrambling sequence.
    scrambling: Vec<u8>,
    /// The BCH codeword.
    codeword: Vec<u8>,
}

impl FecDecoder {
    /// A decoder for the code a physical layer header names.
    ///
    /// # Errors
    ///
    /// [`DecoderError::InvalidParameter`] for a MODCOD other than [`MODCOD_QPSK_3_5`], short frames
    /// (not implemented), or a number of iterations outside 1…200.
    pub fn new(modcod: u8, short_frames: bool, max_iterations: u32) -> Result<Self, DecoderError> {
        let refuse = |parameter| Err(DecoderError::invalid("dvbs2", parameter));
        if modcod != MODCOD_QPSK_3_5 {
            return refuse("modcod");
        }
        if short_frames {
            return refuse("short_frames");
        }
        if !(1..=200).contains(&max_iterations) {
            return refuse("max_iterations");
        }
        Ok(Self {
            ldpc: Ldpc::new(max_iterations),
            bch: Bch::new(),
            scrambling: scrambling_sequence(FRAME_OCTETS),
            codeword: vec![0; LDPC_DATA_BITS / 8],
        })
    }

    /// Decodes one frame of [`CODED_BITS`] soft bits. The result is in [`frame`](Self::frame).
    ///
    /// # Errors
    ///
    /// [`DecoderError::InvalidParameter`] for another number of soft bits.
    pub fn decode(&mut self, soft: &[i8]) -> Result<FecOutcome, DecoderError> {
        let soft = soft
            .try_into()
            .map_err(|_| DecoderError::invalid("dvbs2", "soft_bits"))?;
        let (iterations, converged) = self.ldpc.decode(soft);
        let corrected_bits = self.ldpc.changed_bits(soft);
        self.ldpc.data(&mut self.codeword);
        let bch_corrected = self.bch.correct(&mut self.codeword);
        for (octet, mask) in self.codeword.iter_mut().zip(&self.scrambling) {
            *octet ^= mask;
        }
        Ok(FecOutcome {
            valid: bch_corrected.is_some(),
            iterations,
            converged,
            corrected_bits,
            bch_corrected,
        })
    }

    /// The base-band frame of the last [`decode`](Self::decode), [`FRAME_OCTETS`] octets with the
    /// scrambling removed. Only a valid frame may be used.
    #[must_use]
    pub fn frame(&self) -> &[u8] {
        &self.codeword[..FRAME_OCTETS]
    }
}

/// The sequence of clause 5.2.2: polynomial `1 + x^14 + x^15`, register `100101010000000` at the
/// start of every frame, most significant bit first.
fn scrambling_sequence(octets: usize) -> Vec<u8> {
    // Bit 14 is the first stage of the register of figure 5.
    let mut register = 0b100_1010_1000_0000_u16;
    (0..octets)
        .map(|_| {
            (0..8).fold(0, |octet, _| {
                let bit = (register ^ register >> 1) & 1;
                register = register >> 1 | bit << 14;
                octet << 1 | u8::from(bit == 1)
            })
        })
        .collect()
}
