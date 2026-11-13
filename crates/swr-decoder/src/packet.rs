// SPDX-License-Identifier: GPL-3.0-or-later

//! Packet reconstruction (task 082): source packets (CCSDS space packets) rebuilt from the
//! multiplexing protocol data units (`M_PDU`) of each virtual channel, with resynchronization on the
//! first-header pointer, header validation, idle packets, sequence checks per packet stream and an
//! optional CRC-16 integrity check carried in the last two octets of each packet.
//!
//! Layouts are the structures' (`M_PDU` header: 5 spare bits and an 11-bit first-header pointer;
//! packet primary header: version 3 bits, type 1, secondary header flag 1, APID 11, sequence flags
//! 2, sequence count 14, data length 16 = octets after the header minus 1); every value a protocol
//! chooses is a parameter ([`ExtractorConfig`]). Memory is bounded: one reassembly buffer per
//! channel at the maximum packet size, a fixed number of channels and of tracked streams; every
//! length from the air is checked before use; a packet is never forwarded unless it is complete and
//! passed the integrity check.

use crate::DecoderError;

/// Octets of the packet primary header.
pub const PACKET_HEADER_OCTETS: usize = 6;
/// Octets of the `M_PDU` header.
pub const MPDU_HEADER_OCTETS: usize = 2;
/// Number of values of the packet sequence count (14 bits).
pub const SEQUENCE_CYCLE: u32 = 1 << 14;
/// Number of channel identifiers accepted (6-bit virtual channel identifiers).
pub const MAX_CHANNELS: usize = 64;
/// Largest packet the extractor can be configured for: header plus 65 536 octets.
pub const MAX_PACKET_OCTETS: usize = PACKET_HEADER_OCTETS + 65_536;
/// Most streams tracked at once.
pub const MAX_STREAMS: usize = 4096;

/// The fields of a packet primary header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacketHeader {
    /// Packet version number (3 bits).
    pub version: u8,
    /// Packet type (1 bit).
    pub packet_type: u8,
    /// Secondary header flag.
    pub secondary_header: bool,
    /// Application process identifier (11 bits).
    pub apid: u16,
    /// Sequence (grouping) flags (2 bits).
    pub sequence_flags: u8,
    /// Sequence count (14 bits).
    pub sequence_count: u16,
    /// Data length field: octets after the header minus 1.
    pub data_length: u16,
}

impl PacketHeader {
    /// The header at the start of `bytes`; `None` when shorter than the header.
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Option<Self> {
        let h: &[u8; PACKET_HEADER_OCTETS] = bytes.get(..PACKET_HEADER_OCTETS)?.try_into().ok()?;
        Some(Self {
            version: h[0] >> 5,
            packet_type: (h[0] >> 4) & 1,
            secondary_header: h[0] & 0x08 != 0,
            apid: u16::from_be_bytes([h[0] & 0x07, h[1]]),
            sequence_flags: h[2] >> 6,
            sequence_count: u16::from_be_bytes([h[2] & 0x3F, h[3]]),
            data_length: u16::from_be_bytes([h[4], h[5]]),
        })
    }

    /// The header as transmitted (test serializers and fuzzing).
    #[must_use]
    pub fn to_bytes(&self) -> [u8; PACKET_HEADER_OCTETS] {
        let apid = (self.apid & 0x07FF).to_be_bytes();
        let count = (self.sequence_count & 0x3FFF).to_be_bytes();
        let length = self.data_length.to_be_bytes();
        [
            ((self.version & 7) << 5)
                | ((self.packet_type & 1) << 4)
                | (u8::from(self.secondary_header) << 3)
                | apid[0],
            apid[1],
            ((self.sequence_flags & 3) << 6) | count[0],
            count[1],
            length[0],
            length[1],
        ]
    }

    /// Octets of the whole packet (header included).
    #[must_use]
    pub fn total_octets(&self) -> usize {
        PACKET_HEADER_OCTETS + usize::from(self.data_length) + 1
    }
}

/// A CRC-16, most significant bit first, no reflection, no final XOR.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Crc16 {
    initial: u16,
    table: [u16; 256],
}

impl Crc16 {
    /// The CRC of `polynomial` (`x¹⁶` implied) from register `initial`.
    #[must_use]
    pub fn new(polynomial: u16, initial: u16) -> Self {
        let mut table = [0u16; 256];
        for (i, entry) in table.iter_mut().enumerate() {
            #[allow(clippy::cast_possible_truncation)]
            let mut r = (i as u16) << 8;
            for _ in 0..8 {
                r = if r & 0x8000 != 0 {
                    (r << 1) ^ polynomial
                } else {
                    r << 1
                };
            }
            *entry = r;
        }
        Self { initial, table }
    }

    /// The CRC of `data`.
    #[must_use]
    pub fn compute(&self, data: &[u8]) -> u16 {
        data.iter().fold(self.initial, |r, &b| {
            (r << 8) ^ self.table[usize::from((r >> 8) as u8 ^ b)]
        })
    }
}

/// Parameters of the extractor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtractorConfig {
    /// Octets of the `M_PDU` (its 2-octet header and the packet zone), 3…65 536.
    pub mpdu_octets: usize,
    /// First-header pointer value meaning "no packet header starts in this zone".
    pub no_header_pointer: u16,
    /// The only packet version accepted.
    pub packet_version: u8,
    /// The only packet type accepted.
    pub packet_type: u8,
    /// APID of idle packets, discarded and counted; `None` when the link has none.
    pub idle_apid: Option<u16>,
    /// Largest packet, header included (7…[`MAX_PACKET_OCTETS`]); a header declaring more is
    /// invalid.
    pub max_packet_octets: usize,
    /// Integrity check: a CRC over the user data but its last two octets, which carry it (most
    /// significant octet first); `None` for none.
    pub crc: Option<Crc16>,
    /// Channels reassembled at once (1…64); further channels are counted and dropped.
    pub max_channels: usize,
    /// Packet streams (channel, APID) tracked at once (1…[`MAX_STREAMS`]); packets of further
    /// streams are forwarded without sequence check and counted.
    pub max_streams: usize,
}

/// A gap in a packet stream before the packet (or marker) it is reported with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SequenceGap {
    /// Estimated number of missing packets.
    pub missing: u64,
    /// The number may be off by whole cycles of the sequence count (frames were lost on the
    /// channel in a number that can hold a full cycle of packets, or in an unknown number).
    pub estimate: bool,
}

/// A complete, valid packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Packet<'a> {
    /// Channel it came from.
    pub channel: u8,
    /// Its header.
    pub header: PacketHeader,
    /// The whole packet as transmitted (header, user data, CRC octets).
    pub bytes: &'a [u8],
    /// First packet of its stream since the extractor started or was reset.
    pub first: bool,
    /// Packets of its stream missing just before it.
    pub gap: Option<SequenceGap>,
    /// Whether its stream is tracked (false when the stream table was full).
    pub tracked: bool,
}

/// What the extractor delivers, in stream order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PacketEvent<'a> {
    /// A packet.
    Packet(Packet<'a>),
    /// A packet of a known stream failed its integrity check and was dropped: its stream lost one
    /// packet here (the sequence count advanced, so the next packet shows no gap for it).
    Lost {
        /// Channel.
        channel: u8,
        /// APID of the stream.
        apid: u16,
        /// The lost packets.
        gap: SequenceGap,
    },
}

/// Counters of one packet stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamCounters {
    /// Channel.
    pub channel: u8,
    /// APID.
    pub apid: u16,
    /// Valid packets forwarded.
    pub packets: u64,
    /// Packets lost (sequence gaps and integrity failures of a known stream).
    pub packets_lost: u64,
    /// `packets_lost` is an estimate.
    pub lost_estimate: bool,
    /// Gaps.
    pub gaps: u64,
    /// Packets failing the integrity check.
    pub crc_failed: u64,
    /// Duplicates discarded.
    pub duplicates: u64,
}

/// Counters of the extractor.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacketCounters {
    /// Zones presented.
    pub zones: u64,
    /// Zones of the wrong length, discarded.
    pub zones_rejected: u64,
    /// Valid packets forwarded.
    pub packets: u64,
    /// Packets lost (sequence gaps plus integrity failures of known streams).
    pub packets_lost: u64,
    /// `packets_lost` is an estimate.
    pub lost_estimate: bool,
    /// Gaps.
    pub gaps: u64,
    /// Partial packets discarded at a channel discontinuity or an inconsistent boundary.
    pub partial_discarded: u64,
    /// Packets failing the integrity check (lost when their stream is known, otherwise only
    /// counted here).
    pub crc_failed: u64,
    /// Idle packets discarded.
    pub idle: u64,
    /// Packet headers refused (version, type, length); the rest of their zone is skipped.
    pub invalid_headers: u64,
    /// First-header pointers that disagree with the packet in progress or point outside the zone.
    pub boundary_errors: u64,
    /// Duplicates discarded.
    pub duplicates: u64,
    /// Zones of channels beyond the maximum, discarded.
    pub channel_overflow: u64,
    /// Packets of streams beyond the maximum, forwarded without sequence check.
    pub stream_overflow: u64,
}

#[derive(Debug)]
struct ChannelState {
    channel: u8,
    buffer: Vec<u8>,
    /// Total octets of the packet in progress once its header is complete.
    needed: Option<usize>,
    /// Frames lost on this channel so far, and gaps of unknown size.
    frames_lost: u64,
    unknown_gaps: u64,
}

#[derive(Clone, Copy, Debug)]
struct Stream {
    last_count: u16,
    frames_lost_at: u64,
    unknown_gaps_at: u64,
    counters: StreamCounters,
}

const NO_SLOT: u8 = u8::MAX;

/// The extractor of every channel of a link.
#[derive(Debug)]
pub struct PacketExtractor {
    config: ExtractorConfig,
    packets_per_zone: u64,
    slot_of: [u8; MAX_CHANNELS],
    channels: Vec<ChannelState>,
    streams: Vec<Stream>,
    counters: PacketCounters,
}

/// The loss a channel reports before a zone (from the frame layer's marker).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ZoneGap {
    /// Frames missing, when known; `None` for a start or a counter reset.
    pub missing: Option<u64>,
}

impl PacketExtractor {
    /// An extractor; the channel and stream tables are reserved here at their maximum, each
    /// channel's reassembly buffer when the channel is first seen.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` (block `packet_extractor`) for a value outside its range.
    pub fn new(config: &ExtractorConfig) -> Result<Self, DecoderError> {
        let invalid = |p| DecoderError::invalid("packet_extractor", p);
        if config.mpdu_octets <= MPDU_HEADER_OCTETS || config.mpdu_octets > 65_536 {
            return Err(invalid("mpdu_octets"));
        }
        if config.no_header_pointer > 0x07FF {
            return Err(invalid("no_header_pointer"));
        }
        if config.packet_version > 7 || config.packet_type > 1 {
            return Err(invalid("packet_version"));
        }
        if config.idle_apid.is_some_and(|a| a > 0x07FF) {
            return Err(invalid("idle_apid"));
        }
        if config.max_packet_octets <= PACKET_HEADER_OCTETS
            || config.max_packet_octets > MAX_PACKET_OCTETS
        {
            return Err(invalid("max_packet_octets"));
        }
        if config.max_channels == 0 || config.max_channels > MAX_CHANNELS {
            return Err(invalid("max_channels"));
        }
        if config.max_streams == 0 || config.max_streams > MAX_STREAMS {
            return Err(invalid("max_streams"));
        }
        let zone_octets = config.mpdu_octets - MPDU_HEADER_OCTETS;
        Ok(Self {
            config: config.clone(),
            packets_per_zone: (zone_octets / (PACKET_HEADER_OCTETS + 1) + 1) as u64,
            slot_of: [NO_SLOT; MAX_CHANNELS],
            channels: Vec::with_capacity(config.max_channels),
            streams: Vec::with_capacity(config.max_streams),
            counters: PacketCounters::default(),
        })
    }

    /// The configuration.
    #[must_use]
    pub fn config(&self) -> &ExtractorConfig {
        &self.config
    }

    /// Takes the `M_PDU` of one frame of `channel`; `gap` is the frame layer's marker before it.
    /// Events go to `out` in stream order: at most `max_events()` per call. Never allocates once
    /// the channel has been seen.
    pub fn push(
        &mut self,
        channel: u8,
        mpdu: &[u8],
        gap: Option<ZoneGap>,
        out: &mut dyn FnMut(PacketEvent<'_>),
    ) {
        self.counters.zones += 1;
        if mpdu.len() != self.config.mpdu_octets || usize::from(channel) >= MAX_CHANNELS {
            self.counters.zones_rejected += 1;
            return;
        }
        let Some(slot) = self.slot(channel) else {
            self.counters.channel_overflow += 1;
            return;
        };
        let Self {
            config,
            channels,
            streams,
            counters,
            packets_per_zone,
            ..
        } = self;
        let state = &mut channels[slot];
        let mut sink = Sink {
            config,
            streams,
            counters,
            packets_per_zone: *packets_per_zone,
            out,
        };
        if let Some(g) = gap {
            match g.missing {
                Some(n) => state.frames_lost += n,
                None => state.unknown_gaps += 1,
            }
            sink.discard(state);
        }
        let pointer = u16::from_be_bytes([mpdu[0], mpdu[1]]) & 0x07FF;
        let zone = &mpdu[MPDU_HEADER_OCTETS..];
        let pointer = if pointer == sink.config.no_header_pointer {
            None
        } else if usize::from(pointer) >= zone.len() {
            sink.counters.boundary_errors += 1;
            sink.discard(state);
            return;
        } else {
            Some(usize::from(pointer))
        };
        let start = if state.buffer.is_empty() {
            pointer
        } else {
            sink.continue_packet(state, zone, pointer)
        };
        let Some(pos) = start else {
            return;
        };
        sink.extract(state, zone, pos);
    }

    fn slot(&mut self, channel: u8) -> Option<usize> {
        let id = usize::from(channel);
        if self.slot_of[id] != NO_SLOT {
            return Some(usize::from(self.slot_of[id]));
        }
        if self.channels.len() == self.config.max_channels {
            return None;
        }
        let slot = self.channels.len();
        #[allow(clippy::cast_possible_truncation)]
        {
            self.slot_of[id] = slot as u8;
        }
        self.channels.push(ChannelState {
            channel,
            buffer: Vec::with_capacity(self.config.max_packet_octets),
            needed: None,
            frames_lost: 0,
            unknown_gaps: 0,
        });
        Some(slot)
    }

    /// Most events one zone can produce: every packet of the smallest size, plus the one
    /// completed from the previous zone.
    #[must_use]
    pub fn max_events(&self) -> usize {
        usize::try_from(self.packets_per_zone).unwrap_or(usize::MAX) + 1
    }

    /// The counters.
    #[must_use]
    pub fn counters(&self) -> PacketCounters {
        self.counters
    }

    /// The streams seen, in order of first sight.
    pub fn streams(&self) -> impl ExactSizeIterator<Item = &StreamCounters> + '_ {
        self.streams.iter().map(|s| &s.counters)
    }

    /// Back to a new extractor; keeps the buffers already reserved.
    pub fn reset(&mut self) {
        self.slot_of = [NO_SLOT; MAX_CHANNELS];
        self.channels.clear();
        self.streams.clear();
        self.counters = PacketCounters::default();
    }
}

struct Sink<'s, 'o> {
    config: &'s ExtractorConfig,
    streams: &'s mut Vec<Stream>,
    counters: &'s mut PacketCounters,
    packets_per_zone: u64,
    out: &'o mut dyn FnMut(PacketEvent<'_>),
}

impl Sink<'_, '_> {
    /// Drops the packet in progress of `state` (counted as partial, or as idle when its header
    /// says so).
    fn discard(&mut self, state: &mut ChannelState) {
        if state.buffer.is_empty() {
            return;
        }
        let idle = PacketHeader::parse(&state.buffer)
            .is_some_and(|h| Some(h.apid) == self.config.idle_apid);
        if idle {
            self.counters.idle += 1;
        } else {
            self.counters.partial_discarded += 1;
        }
        state.buffer.clear();
        state.needed = None;
    }

    fn valid(&self, h: &PacketHeader) -> bool {
        h.version == self.config.packet_version
            && h.packet_type == self.config.packet_type
            && h.total_octets() <= self.config.max_packet_octets
    }

    /// Continues the packet in progress with the start of `zone`. Returns where extraction goes
    /// on, or `None` when the rest of the zone is skipped.
    fn continue_packet(
        &mut self,
        state: &mut ChannelState,
        zone: &[u8],
        pointer: Option<usize>,
    ) -> Option<usize> {
        let mut pos = 0;
        if state.buffer.len() < PACKET_HEADER_OCTETS {
            let n = (PACKET_HEADER_OCTETS - state.buffer.len()).min(zone.len());
            if pointer.is_some_and(|p| p < n) {
                return self.inconsistent(state, pointer);
            }
            state.buffer.extend_from_slice(&zone[..n]);
            pos = n;
            if state.buffer.len() < PACKET_HEADER_OCTETS {
                return None;
            }
            let header = PacketHeader::parse(&state.buffer)?;
            if !self.valid(&header) {
                self.counters.invalid_headers += 1;
                state.buffer.clear();
                return pointer;
            }
            state.needed = Some(header.total_octets());
        }
        let needed = state.needed.unwrap_or(PACKET_HEADER_OCTETS);
        let take = needed
            .saturating_sub(state.buffer.len())
            .min(zone.len() - pos);
        if pointer.is_some_and(|p| p < pos + take) {
            return self.inconsistent(state, pointer);
        }
        state.buffer.extend_from_slice(&zone[pos..pos + take]);
        pos += take;
        if state.buffer.len() < needed {
            // The packet goes on in the next zone; the pointer must say no header starts here.
            return if pointer.is_some() {
                self.inconsistent(state, pointer)
            } else {
                None
            };
        }
        let buffer = std::mem::take(&mut state.buffer);
        self.deliver(state.channel, &buffer, state);
        state.buffer = buffer;
        state.buffer.clear();
        state.needed = None;
        match pointer {
            Some(p) if p == pos => Some(pos),
            Some(p) => {
                self.counters.boundary_errors += 1;
                Some(p)
            }
            None if pos == zone.len() => None,
            None => {
                // A header should start right after the packet, but the pointer says none does.
                self.counters.boundary_errors += 1;
                None
            }
        }
    }

    fn inconsistent(&mut self, state: &mut ChannelState, pointer: Option<usize>) -> Option<usize> {
        self.counters.boundary_errors += 1;
        self.discard(state);
        pointer
    }

    /// Extracts the packets of `zone` from `pos`, where a header starts.
    fn extract(&mut self, state: &mut ChannelState, zone: &[u8], mut pos: usize) {
        while pos < zone.len() {
            let rest = &zone[pos..];
            if rest.len() < PACKET_HEADER_OCTETS {
                state.buffer.extend_from_slice(rest);
                return;
            }
            let Some(header) = PacketHeader::parse(rest) else {
                return;
            };
            if !self.valid(&header) {
                self.counters.invalid_headers += 1;
                return;
            }
            let total = header.total_octets();
            if total > rest.len() {
                state.buffer.extend_from_slice(rest);
                state.needed = Some(total);
                return;
            }
            self.deliver(state.channel, &rest[..total], state);
            pos += total;
        }
    }

    /// A packet failing the integrity check: dropped; when its stream is known and its count is
    /// the next one, the stream lost exactly it.
    fn integrity_failure(
        &mut self,
        channel: u8,
        header: &PacketHeader,
        index: Option<usize>,
        state: &ChannelState,
    ) {
        self.counters.crc_failed += 1;
        if let Some(i) = index {
            let s = &mut self.streams[i];
            s.counters.crc_failed += 1;
            // A dropped packet whose count is the next one: its stream lost exactly it.
            if header.sequence_count == next_count(s.last_count) {
                s.last_count = header.sequence_count;
                s.frames_lost_at = state.frames_lost;
                s.unknown_gaps_at = state.unknown_gaps;
                s.counters.packets_lost += 1;
                self.counters.packets_lost += 1;
                let gap = SequenceGap {
                    missing: 1,
                    estimate: false,
                };
                (self.out)(PacketEvent::Lost {
                    channel,
                    apid: header.apid,
                    gap,
                });
            }
        }
    }

    /// A complete packet: idle, integrity, sequence, then out.
    fn deliver(&mut self, channel: u8, bytes: &[u8], state: &ChannelState) {
        let Some(header) = PacketHeader::parse(bytes) else {
            return;
        };
        if Some(header.apid) == self.config.idle_apid {
            self.counters.idle += 1;
            return;
        }
        let intact = self.config.crc.as_ref().is_none_or(|crc| {
            let user = &bytes[PACKET_HEADER_OCTETS..];
            user.len() >= 2 && {
                let (data, check) = user.split_at(user.len() - 2);
                crc.compute(data) == u16::from_be_bytes([check[0], check[1]])
            }
        });
        let index = self
            .streams
            .iter()
            .position(|s| s.counters.channel == channel && s.counters.apid == header.apid);
        if !intact {
            self.integrity_failure(channel, &header, index, state);
            return;
        }
        let (first, gap, tracked) = match index {
            Some(i) => {
                let s = &mut self.streams[i];
                if header.sequence_count == s.last_count {
                    s.counters.duplicates += 1;
                    self.counters.duplicates += 1;
                    return;
                }
                let d = u64::from(
                    header
                        .sequence_count
                        .wrapping_sub(s.last_count)
                        .wrapping_sub(1)
                        & 0x3FFF,
                );
                let gap = (d > 0).then(|| {
                    let frames = state.frames_lost - s.frames_lost_at;
                    let estimate = state.unknown_gaps != s.unknown_gaps_at
                        || frames.saturating_mul(self.packets_per_zone)
                            >= u64::from(SEQUENCE_CYCLE);
                    SequenceGap {
                        missing: d,
                        estimate,
                    }
                });
                s.last_count = header.sequence_count;
                s.frames_lost_at = state.frames_lost;
                s.unknown_gaps_at = state.unknown_gaps;
                s.counters.packets += 1;
                if let Some(g) = gap {
                    s.counters.gaps += 1;
                    s.counters.packets_lost += g.missing;
                    s.counters.lost_estimate |= g.estimate;
                    self.counters.gaps += 1;
                    self.counters.packets_lost += g.missing;
                    self.counters.lost_estimate |= g.estimate;
                }
                (false, gap, true)
            }
            None if self.streams.len() < self.config.max_streams => {
                self.streams.push(Stream {
                    last_count: header.sequence_count,
                    frames_lost_at: state.frames_lost,
                    unknown_gaps_at: state.unknown_gaps,
                    counters: StreamCounters {
                        channel,
                        apid: header.apid,
                        packets: 1,
                        ..StreamCounters::default()
                    },
                });
                (true, None, true)
            }
            None => {
                self.counters.stream_overflow += 1;
                (false, None, false)
            }
        };
        self.counters.packets += 1;
        (self.out)(PacketEvent::Packet(Packet {
            channel,
            header,
            bytes,
            first,
            gap,
            tracked,
        }));
    }
}

fn next_count(count: u16) -> u16 {
    count.wrapping_add(1) & 0x3FFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_of_the_ccitt_check_string() {
        // CRC-16/CCITT-FALSE (0x1021, initial 0xFFFF) of "123456789" is 0x29B1.
        assert_eq!(Crc16::new(0x1021, 0xFFFF).compute(b"123456789"), 0x29B1);
    }

    #[test]
    fn header_round_trip() {
        let h = PacketHeader {
            version: 0,
            packet_type: 0,
            secondary_header: true,
            apid: 0x5A5,
            sequence_flags: 2,
            sequence_count: 0x2ABC,
            data_length: 1234,
        };
        assert_eq!(PacketHeader::parse(&h.to_bytes()), Some(h));
        assert_eq!(h.total_octets(), 1241);
    }
}
