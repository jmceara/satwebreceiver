// SPDX-License-Identifier: GPL-3.0-or-later

//! MPEG-2 transport stream to UDP datagrams (task 370): packets of 188 octets, the sections of one
//! packet identifier, and the datagrams that multiprotocol encapsulation puts in them
//! (ISO/IEC 13818-1 clause 2.4; ETSI EN 301 192 V1.7.1 clause 7).
//!
//! A section is delivered only when its CRC-32 matches, so a lost or damaged packet costs the
//! datagrams it touches and no other. Memory is one section buffer of 4 096 octets, allocated at
//! construction. Everything discarded has a counter ([`MpeCounters`]).

#[cfg(feature = "test-support")]
pub mod testing;

use std::net::Ipv4Addr;

/// Octets of a transport stream packet.
pub const TS_PACKET_OCTETS: usize = 188;
/// First octet of every packet.
pub const TS_SYNC: u8 = 0x47;
/// Packet identifier of the packets that only fill the stream.
pub const NULL_PID: u16 = 0x1FFF;
/// Largest section: 3 octets and a 12-bit length whose largest value is 4 093.
pub const MAX_SECTION_OCTETS: usize = 4096;
/// Table identifier of a datagram section (EN 301 192 table 3).
pub const DATAGRAM_TABLE_ID: u8 = 0x3E;

/// Octets of a datagram section before the datagram.
const SECTION_HEADER_OCTETS: usize = 12;
const CRC_OCTETS: usize = 4;
/// Value of the octets after the last section of a packet.
const STUFFING: u8 = 0xFF;

/// The CRC-32 of MPEG-2: polynomial `0x04C11DB7`, initial value all ones, no reflection and no
/// final inversion. Over a section and its own CRC it is zero.
#[must_use]
pub fn crc32_mpeg2(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, &octet| {
        (crc << 8) ^ CRC_TABLE[usize::from(crc.to_be_bytes()[0] ^ octet)]
    })
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0_u32; 256];
    let mut i = 0_u32;
    while i < 256 {
        let mut value = i << 24;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 0x8000_0000 == 0 {
                value << 1
            } else {
                (value << 1) ^ 0x04C1_1DB7
            };
            bit += 1;
        }
        table[i as usize] = value;
        i += 1;
    }
    table
};

/// One transport stream packet, borrowed from its octets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TsPacket<'a> {
    /// Packet identifier.
    pub pid: u16,
    /// A section (or another unit) starts in this packet.
    pub unit_start: bool,
    /// The payload is scrambled.
    pub scrambled: bool,
    /// The adaptation field announces that the continuity counter jumps here.
    pub discontinuity: bool,
    /// Continuity counter, 0…15; it advances only on packets with payload.
    pub continuity: u8,
    /// Payload; empty when the packet has none.
    pub payload: &'a [u8],
}

/// Why a packet is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TsPacketError {
    /// Not 188 octets, or it does not start with the sync octet.
    Sync,
    /// The demodulator marked it as damaged.
    Damaged,
    /// Its adaptation field does not fit, or its control value is reserved.
    AdaptationField,
}

impl<'a> TsPacket<'a> {
    /// Reads one packet.
    ///
    /// # Errors
    ///
    /// [`TsPacketError`] when the packet cannot be used.
    pub fn parse(data: &'a [u8]) -> Result<Self, TsPacketError> {
        if data.len() != TS_PACKET_OCTETS || data[0] != TS_SYNC {
            return Err(TsPacketError::Sync);
        }
        if data[1] & 0x80 != 0 {
            return Err(TsPacketError::Damaged);
        }
        let mut body = &data[4..];
        let mut discontinuity = false;
        let control = data[3] >> 4 & 0b11;
        if control & 0b10 != 0 {
            let length = usize::from(body[0]);
            // A packet with payload keeps at least one octet for it.
            let most = if control == 0b10 { 183 } else { 182 };
            if length > most {
                return Err(TsPacketError::AdaptationField);
            }
            discontinuity = length > 0 && body[1] & 0x80 != 0;
            body = &body[1 + length..];
        }
        let payload = match control {
            0b00 => return Err(TsPacketError::AdaptationField),
            0b10 => &[],
            _ => body,
        };
        Ok(Self {
            pid: u16::from_be_bytes([data[1] & 0x1F, data[2]]),
            unit_start: data[1] & 0x40 != 0,
            scrambled: data[3] & 0xC0 != 0,
            discontinuity,
            continuity: data[3] & 0x0F,
            payload,
        })
    }
}

/// A UDP datagram, borrowed from the section that carried it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UdpDatagram<'a> {
    /// Address it was sent to.
    pub destination: Ipv4Addr,
    /// Port it was sent to.
    pub port: u16,
    /// Its data.
    pub payload: &'a [u8],
}

/// Why a section with a valid CRC gives no datagram.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DatagramRejection {
    /// Another table.
    OtherTable,
    /// A form that is not implemented: scrambled, LLC/SNAP, a datagram over several sections,
    /// not IPv4, an IP fragment, not UDP.
    Unsupported,
    /// Lengths or the header checksum do not agree.
    Malformed,
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?]))
}

/// The UDP datagram of a whole section (its CRC-32 is not verified here).
///
/// The UDP checksum is not verified: the CRC-32 of the section already covers the datagram.
///
/// # Errors
///
/// [`DatagramRejection`] when the section carries none that is supported.
pub fn udp_of_section(section: &[u8]) -> Result<UdpDatagram<'_>, DatagramRejection> {
    use DatagramRejection::{Malformed, OtherTable, Unsupported};
    if section.first() != Some(&DATAGRAM_TABLE_ID) {
        return Err(OtherTable);
    }
    if section.len() < SECTION_HEADER_OCTETS + CRC_OCTETS {
        return Err(Malformed);
    }
    // Scrambling of the payload (bits 5-4) and of the address (3-2), and the LLC/SNAP flag (1).
    if section[5] & 0b0011_1110 != 0 || section[6] != 0 || section[7] != 0 {
        return Err(Unsupported);
    }
    let ip = &section[SECTION_HEADER_OCTETS..section.len() - CRC_OCTETS];
    let first = *ip.first().ok_or(Malformed)?;
    if first >> 4 != 4 {
        return Err(Unsupported);
    }
    let header_octets = usize::from(first & 0x0F) * 4;
    let header = ip
        .get(..header_octets)
        .filter(|h| h.len() >= 20)
        .ok_or(Malformed)?;
    let sum: u32 = header
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&w| u32::from(u16::from_be_bytes(w)))
        .sum();
    // At most 30 words: two folds are enough.
    let sum = (sum & 0xFFFF) + (sum >> 16);
    if (sum & 0xFFFF) + (sum >> 16) != 0xFFFF {
        return Err(Malformed);
    }
    let total = usize::from(u16_at(header, 2).ok_or(Malformed)?);
    // Octets beyond the datagram are stuffing of the section.
    let udp = ip.get(header_octets..total).ok_or(Malformed)?;
    // More fragments, or an offset: a part of a datagram.
    if u16_at(header, 6).ok_or(Malformed)? & 0x3FFF != 0 || header[9] != 17 {
        return Err(Unsupported);
    }
    let length = usize::from(u16_at(udp, 4).ok_or(Malformed)?);
    Ok(UdpDatagram {
        destination: Ipv4Addr::new(header[16], header[17], header[18], header[19]),
        port: u16_at(udp, 2).ok_or(Malformed)?,
        payload: udp.get(8..length).ok_or(Malformed)?,
    })
}

/// Counters of an [`MpeExtractor`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MpeCounters {
    /// Packets given.
    pub packets: u64,
    /// Packets refused ([`TsPacketError`]).
    pub invalid_packets: u64,
    /// Packets of other identifiers, the null packets included.
    pub other_packets: u64,
    /// Packets of the stream whose payload is scrambled; not used.
    pub scrambled_packets: u64,
    /// Packets repeated by the sender.
    pub repeated_packets: u64,
    /// Packets missing by the continuity counter. The counter has 16 values, so this is the least
    /// number that explains the gaps.
    pub missing_packets: u64,
    /// Sections whose CRC-32 matched.
    pub sections: u64,
    /// Sections cut by a gap or by a pointer that disagrees with their length.
    pub incomplete_sections: u64,
    /// Sections with an impossible length or a CRC-32 that does not match.
    pub damaged_sections: u64,
    /// Valid sections of another table.
    pub other_sections: u64,
    /// Valid sections in a form that is not implemented.
    pub unsupported_sections: u64,
    /// Valid sections whose datagram is malformed.
    pub malformed_datagrams: u64,
    /// Datagrams delivered.
    pub datagrams: u64,
}

/// Turns the packets of one identifier into the UDP datagrams they carry.
#[derive(Clone, Debug)]
pub struct MpeExtractor {
    pid: u16,
    /// Octets of the open section; empty when none is open.
    section: Vec<u8>,
    continuity: Option<u8>,
    counters: MpeCounters,
}

impl MpeExtractor {
    /// An extractor for the packets with this identifier (13 bits).
    #[must_use]
    pub fn new(pid: u16) -> Self {
        Self {
            pid,
            section: Vec::with_capacity(MAX_SECTION_OCTETS),
            continuity: None,
            counters: MpeCounters::default(),
        }
    }

    /// What happened so far.
    #[must_use]
    pub fn counters(&self) -> MpeCounters {
        self.counters
    }

    /// The stream stops here: an open section is lost and the continuity starts again.
    pub fn discontinuity(&mut self) {
        self.abandon();
        self.continuity = None;
    }

    /// Takes one packet of 188 octets and gives `sink` every datagram it completes.
    pub fn push(&mut self, packet: &[u8], mut sink: impl FnMut(UdpDatagram<'_>)) {
        self.counters.packets += 1;
        let Ok(packet) = TsPacket::parse(packet) else {
            self.counters.invalid_packets += 1;
            return;
        };
        if packet.pid != self.pid {
            self.counters.other_packets += 1;
            return;
        }
        if packet.discontinuity {
            self.discontinuity();
        }
        if packet.payload.is_empty() {
            return;
        }
        if let Some(last) = self.continuity {
            match packet.continuity.wrapping_sub(last) & 0x0F {
                0 => {
                    self.counters.repeated_packets += 1;
                    return;
                }
                1 => {}
                step => {
                    self.counters.missing_packets += u64::from(step - 1);
                    self.abandon();
                }
            }
        }
        self.continuity = Some(packet.continuity);
        if packet.scrambled {
            self.counters.scrambled_packets += 1;
            self.abandon();
            return;
        }
        if !packet.unit_start {
            // Only the continuation of an open section; what follows its end is stuffing, because
            // a section cannot start in a packet without a pointer.
            if !self.section.is_empty() {
                self.extend(packet.payload, &mut sink);
            }
            return;
        }
        let pointer = usize::from(packet.payload[0]);
        let Some((tail, mut rest)) = packet.payload[1..].split_at_checked(pointer) else {
            self.counters.damaged_sections += 1;
            self.abandon();
            return;
        };
        if !self.section.is_empty() {
            self.extend(tail, &mut sink);
            self.abandon();
        }
        while rest.first().is_some_and(|&table| table != STUFFING) {
            let used = self.extend(rest, &mut sink);
            rest = &rest[used..];
        }
    }

    /// Drops an open section.
    fn abandon(&mut self) {
        if !self.section.is_empty() {
            self.counters.incomplete_sections += 1;
            self.section.clear();
        }
    }

    /// Adds octets to the open section up to its end; returns how many were used.
    fn extend(&mut self, data: &[u8], sink: &mut impl FnMut(UdpDatagram<'_>)) -> usize {
        // The first three octets hold the length; they may be split between packets.
        let mut used = data.len().min(3_usize.saturating_sub(self.section.len()));
        self.section.extend_from_slice(&data[..used]);
        if self.section.len() < 3 {
            return used;
        }
        let announced = usize::from(self.section[1] & 0x0F) << 8 | usize::from(self.section[2]);
        let size = announced + 3;
        if size > MAX_SECTION_OCTETS || announced < CRC_OCTETS {
            // Where the next section starts is not known: skip to the next pointer.
            self.counters.damaged_sections += 1;
            self.section.clear();
            return data.len();
        }
        let take = (size - self.section.len()).min(data.len() - used);
        self.section.extend_from_slice(&data[used..used + take]);
        used += take;
        if self.section.len() == size {
            self.finish_section(sink);
        }
        used
    }

    fn finish_section(&mut self, sink: &mut impl FnMut(UdpDatagram<'_>)) {
        if crc32_mpeg2(&self.section) == 0 {
            self.counters.sections += 1;
            match udp_of_section(&self.section) {
                Ok(datagram) => {
                    self.counters.datagrams += 1;
                    sink(datagram);
                }
                Err(DatagramRejection::OtherTable) => self.counters.other_sections += 1,
                Err(DatagramRejection::Unsupported) => self.counters.unsupported_sections += 1,
                Err(DatagramRejection::Malformed) => self.counters.malformed_datagrams += 1,
            }
        } else {
            self.counters.damaged_sections += 1;
        }
        self.section.clear();
    }
}
