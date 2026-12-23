// SPDX-License-Identifier: GPL-3.0-or-later

//! Base-band frames (EN 302 307-1 clauses 5.1.4 to 5.1.6): the header and the packets of a
//! transport stream, which run on from frame to frame.

use super::FRAME_OCTETS;
use crate::mpegts::{TS_PACKET_OCTETS, TS_SYNC};

/// Octets of the header.
pub(super) const HEADER_OCTETS: usize = 10;
/// `SYNCD` of a frame in which no packet starts.
const NO_PACKET_STARTS: u16 = 0xFFFF;

/// The CRC-8 of the header and of the packets: `x^8 + x^7 + x^6 + x^4 + x^2 + 1`, initial value 0.
#[must_use]
pub fn crc8(data: &[u8]) -> u8 {
    data.iter()
        .fold(0, |crc, &octet| CRC8_TABLE[usize::from(crc ^ octet)])
}

const CRC8_TABLE: [u8; 256] = {
    let mut table = [0; 256];
    let mut i = 0_u32;
    while i < 256 {
        // The register is the upper octet.
        let mut value = i << 8;
        let mut bit = 0;
        while bit < 8 {
            value <<= 1;
            if value & 0x1_0000 != 0 {
                value ^= 0xD500;
            }
            bit += 1;
        }
        table[i as usize] = value.to_le_bytes()[1];
        i += 1;
    }
    table
};

/// The header of a base-band frame that carries one transport stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BasebandHeader {
    /// Roll-off code: 0 is 0.35, 1 is 0.25, 2 is 0.20.
    pub roll_off: u8,
    /// The modulation and code are the same in every frame.
    pub constant_coding: bool,
    /// Octets of packet data in the frame.
    pub data_octets: usize,
    /// Octets before the first packet that starts in the frame; `None` when none does.
    pub first_packet: Option<usize>,
}

/// Why a header cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderError {
    /// Its CRC-8 does not match, or the frame is too short.
    Damaged,
    /// A form that is not implemented: generic or several streams, null packets removed, stream
    /// synchronizer active, packets other than 188 octets.
    Unsupported,
    /// Lengths that are impossible.
    Malformed,
}

impl BasebandHeader {
    /// Reads the header at the start of a frame.
    ///
    /// # Errors
    ///
    /// [`HeaderError`] when the frame cannot be used.
    pub fn parse(frame: &[u8]) -> Result<Self, HeaderError> {
        let header = frame.get(..HEADER_OCTETS).ok_or(HeaderError::Damaged)?;
        // The CRC of data followed by its own CRC is zero.
        if crc8(header) != 0 {
            return Err(HeaderError::Damaged);
        }
        let field = |at: usize| u16::from_be_bytes([header[at], header[at + 1]]);
        let (format, packet_bits, data_bits) = (header[0], field(2), field(4));
        // Bits 7-6 transport stream, 5 single, 4 constant, 3 ISSYI, 2 null packets, 1-0 roll-off.
        if format & 0b1110_1100 != 0b1110_0000
            || usize::from(packet_bits) != TS_PACKET_OCTETS * 8
            || header[6] != TS_SYNC
        {
            return Err(HeaderError::Unsupported);
        }
        let first = field(7);
        let data_octets = usize::from(data_bits / 8);
        let first_packet = (first != NO_PACKET_STARTS).then(|| usize::from(first / 8));
        if data_bits % 8 != 0
            || data_octets > FRAME_OCTETS - HEADER_OCTETS
            || first_packet
                .is_some_and(|f| first % 8 != 0 || f >= data_octets.min(TS_PACKET_OCTETS))
        {
            return Err(HeaderError::Malformed);
        }
        Ok(Self {
            roll_off: format & 0b11,
            constant_coding: format & 0b1_0000 != 0,
            data_octets,
            first_packet,
        })
    }
}

/// Counters of a [`PacketExtractor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacketCounters {
    /// Frames given.
    pub frames: u64,
    /// Frames refused for their header ([`HeaderError`]).
    pub refused_frames: u64,
    /// Packets delivered.
    pub packets: u64,
    /// Packets not delivered because their CRC-8 did not match.
    pub damaged_packets: u64,
    /// Packets cut by a gap between frames or by a header that disagrees with the packets.
    pub incomplete_packets: u64,
}

/// What a frame gave.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// Its header was accepted.
    Accepted(BasebandHeader),
    /// It was refused.
    Refused(HeaderError),
}

/// Takes the packets out of successive base-band frames.
///
/// The first octet of a packet carries the CRC-8 of the **previous** one, so each packet is
/// delivered when the next begins; the last before a gap is delivered without that check, which
/// the BCH code of its frames has already made.
#[derive(Clone, Debug)]
pub struct PacketExtractor {
    /// The open packet, its first octet as received; `filled` octets are valid.
    open: [u8; TS_PACKET_OCTETS],
    filled: usize,
    counters: PacketCounters,
}

impl Default for PacketExtractor {
    fn default() -> Self {
        Self::new()
    }
}

impl PacketExtractor {
    /// An extractor with no packet open.
    #[must_use]
    pub fn new() -> Self {
        Self {
            open: [0; TS_PACKET_OCTETS],
            filled: 0,
            counters: PacketCounters::default(),
        }
    }

    /// What happened so far.
    #[must_use]
    pub fn counters(&self) -> PacketCounters {
        self.counters
    }

    /// Frames are missing here (or the reception ends): a whole packet is delivered, a cut one is
    /// dropped.
    pub fn gap(&mut self, mut sink: impl FnMut(&[u8; TS_PACKET_OCTETS])) {
        if self.filled == TS_PACKET_OCTETS {
            self.deliver(&mut sink);
        } else if self.filled > 0 {
            self.counters.incomplete_packets += 1;
        }
        self.filled = 0;
    }

    /// Takes a valid base-band frame and gives `sink` the packets it completes, the sync octet
    /// restored. A refused frame is a gap.
    pub fn push(
        &mut self,
        frame: &[u8],
        mut sink: impl FnMut(&[u8; TS_PACKET_OCTETS]),
    ) -> PushOutcome {
        self.counters.frames += 1;
        let header = match BasebandHeader::parse(frame) {
            Ok(header) if frame.len() >= HEADER_OCTETS + header.data_octets => header,
            other => {
                self.counters.refused_frames += 1;
                self.gap(sink);
                return PushOutcome::Refused(other.err().unwrap_or(HeaderError::Damaged));
            }
        };
        let mut data = &frame[HEADER_OCTETS..HEADER_OCTETS + header.data_octets];
        // Octets the open packet still needs; none are when it is whole or there is none.
        let missing = (TS_PACKET_OCTETS - self.filled) % TS_PACKET_OCTETS;
        let agrees = match header.first_packet {
            Some(first) => missing == first,
            None => missing >= data.len(),
        };
        if !agrees || self.filled == 0 {
            self.gap(&mut sink);
            let Some(first) = header.first_packet else {
                return PushOutcome::Accepted(header);
            };
            data = &data[first..];
        }
        while !data.is_empty() {
            if self.filled == TS_PACKET_OCTETS {
                if crc8(&self.open[1..]) == data[0] {
                    self.deliver(&mut sink);
                } else {
                    self.counters.damaged_packets += 1;
                }
                self.filled = 0;
            }
            let take = data.len().min(TS_PACKET_OCTETS - self.filled);
            self.open[self.filled..self.filled + take].copy_from_slice(&data[..take]);
            self.filled += take;
            data = &data[take..];
        }
        PushOutcome::Accepted(header)
    }

    fn deliver(&mut self, sink: &mut impl FnMut(&[u8; TS_PACKET_OCTETS])) {
        self.counters.packets += 1;
        self.open[0] = TS_SYNC;
        sink(&self.open);
    }
}
