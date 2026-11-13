// SPDX-License-Identifier: GPL-3.0-or-later

//! Transfer frames and virtual channels (task 081): parsing of the transfer-frame primary header
//! of the CCSDS AOS (version-2) structure, fill frames, demultiplexing by virtual channel with a
//! fixed maximum of channels, and lost-frame detection per channel from the frame counter.
//!
//! The layout of the primary header is the structure's (field widths below); every value a
//! protocol chooses — frame length, version number, fill channel, maximum channels, link frame
//! rate — is a parameter ([`DemuxConfig`]) passed by the plugin with its source row. Frames are
//! read in place (no copy); data from the air is untrusted: every length and identifier is
//! range-checked, nothing panics, and the channel table never grows past its maximum.

use std::time::Duration;

use crate::DecoderError;

/// Octets of the primary header: version 2 bits, spacecraft identifier 8, virtual channel
/// identifier 6, frame counter 24, replay flag 1, signalling spare 7.
pub const PRIMARY_HEADER_OCTETS: usize = 6;
/// Width of the frame counter, bits.
pub const COUNTER_BITS: u32 = 24;
/// Number of values of the frame counter.
pub const COUNTER_CYCLE: u64 = 1 << COUNTER_BITS;
/// Number of virtual channel identifiers (6 bits).
pub const CHANNEL_IDS: usize = 64;
/// Largest frame accepted by the demultiplexer, octets.
pub const MAX_FRAME_OCTETS: usize = 65_536;
/// Margin of the reset rule: the counter may advance by at most elapsed × rate × (1 + margin) +
/// slack frames before the jump is classified as a counter reset.
const RATE_MARGIN: f64 = 0.01;
const RATE_SLACK: f64 = 2.0;

/// The fields of a transfer-frame primary header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameHeader {
    /// Transfer frame version number (2 bits).
    pub version: u8,
    /// Spacecraft identifier (8 bits): reported as data, never used to branch.
    pub spacecraft_id: u8,
    /// Virtual channel identifier (6 bits).
    pub virtual_channel: u8,
    /// Frame counter of the virtual channel (24 bits).
    pub counter: u32,
    /// Replay flag.
    pub replay: bool,
    /// Signalling spare (7 bits).
    pub spare: u8,
}

impl FrameHeader {
    /// The header of `frame`; `None` when it is shorter than the primary header.
    #[must_use]
    pub fn parse(frame: &[u8]) -> Option<Self> {
        let h: &[u8; PRIMARY_HEADER_OCTETS] =
            frame.get(..PRIMARY_HEADER_OCTETS)?.try_into().ok()?;
        Some(Self {
            version: h[0] >> 6,
            spacecraft_id: (h[0] << 2) | (h[1] >> 6),
            virtual_channel: h[1] & 0x3F,
            counter: u32::from_be_bytes([0, h[2], h[3], h[4]]),
            replay: h[5] & 0x80 != 0,
            spare: h[5] & 0x7F,
        })
    }

    /// The header as transmitted (test serializers and fuzzing).
    #[must_use]
    pub fn to_bytes(&self) -> [u8; PRIMARY_HEADER_OCTETS] {
        let c = self.counter.to_be_bytes();
        [
            (self.version << 6) | (self.spacecraft_id >> 2),
            (self.spacecraft_id << 6) | (self.virtual_channel & 0x3F),
            c[1],
            c[2],
            c[3],
            (u8::from(self.replay) << 7) | (self.spare & 0x7F),
        ]
    }
}

/// The data zone of a frame (after the primary header).
#[must_use]
pub fn data_zone(frame: &[u8]) -> &[u8] {
    frame.get(PRIMARY_HEADER_OCTETS..).unwrap_or(&[])
}

/// Parameters of the demultiplexer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DemuxConfig {
    /// Length of every frame, octets (primary header included), 7…[`MAX_FRAME_OCTETS`].
    pub frame_octets: usize,
    /// The only version number accepted (0…3).
    pub version: u8,
    /// Virtual channel of fill frames, discarded and counted; `None` when the link has none.
    pub fill_channel: Option<u8>,
    /// Largest number of virtual channels tracked at once, 1…64; frames of further channels are
    /// counted and dropped.
    pub max_channels: usize,
    /// Upper bound of the frames per second the link carries (all channels), used by the reset
    /// rule when frames carry a time; 0 disables the time rule.
    pub max_frame_rate: f64,
    /// A forward jump of the counter of at least this many frames is classified as a counter
    /// reset when no time is available (1…2²⁴).
    pub reset_threshold: u32,
    /// Accept frames whose signalling spare is not zero (it is reserved).
    pub accept_nonzero_spare: bool,
}

/// Why a frame was rejected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejection {
    /// Its length is not the configured one.
    Length,
    /// Its version number is not the configured one.
    Version,
    /// Its reserved signalling spare is not zero.
    Reserved,
}

/// What a gap in a channel's counter means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapKind {
    /// Frames are missing: `missing` holds their estimated number.
    Lost,
    /// The counter jumped further than the link could carry since the channel's previous frame
    /// (or, without time, by at least the reset threshold): the transmitter restarted the
    /// counter; the number of missing frames is unknown.
    Reset,
}

/// A discontinuity of a virtual channel before the frame it is reported with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameGap {
    /// Lost frames or counter reset.
    pub kind: GapKind,
    /// Estimated number of missing frames; `None` for a reset.
    pub missing: Option<u64>,
    /// The number may be off by whole counter cycles (the time since the previous frame allows
    /// a full cycle).
    pub estimate: bool,
}

/// A frame of a data channel, delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChannelFrame {
    /// Its header.
    pub header: FrameHeader,
    /// Index of the channel in [`Demultiplexer::channels`].
    pub slot: usize,
    /// First frame of this channel since the demultiplexer started or was reset.
    pub first: bool,
    /// Discontinuity of the channel before this frame.
    pub gap: Option<FrameGap>,
}

/// The result of one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameEvent {
    /// A data frame, in order on its channel.
    Frame(ChannelFrame),
    /// A fill frame, discarded.
    Fill(FrameHeader),
    /// The same counter as the channel's previous frame: discarded.
    Duplicate(FrameHeader),
    /// A channel beyond the maximum: discarded.
    Overflow(FrameHeader),
    /// A malformed frame, discarded.
    Rejected(Rejection),
}

/// Counters of one virtual channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChannelCounters {
    /// Virtual channel identifier.
    pub virtual_channel: u8,
    /// Spacecraft identifier of its last frame.
    pub spacecraft_id: u8,
    /// Frames delivered.
    pub frames: u64,
    /// Frames lost (sum of the gaps; resets excluded).
    pub frames_lost: u64,
    /// Gaps detected (resets excluded).
    pub gaps: u64,
    /// Counter resets.
    pub resets: u64,
    /// Duplicated frames discarded.
    pub duplicates: u64,
    /// `frames_lost` is an estimate: at least one gap may have exceeded a counter cycle.
    pub lost_estimate: bool,
    /// Time of the last frame delivered, when frames carry one.
    pub last_time: Option<Duration>,
}

/// Counters of the whole link.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DemuxCounters {
    /// Frames presented.
    pub frames: u64,
    /// Data frames delivered.
    pub data_frames: u64,
    /// Fill frames discarded.
    pub fill_frames: u64,
    /// Frames rejected (sum of the three reasons).
    pub rejected: u64,
    /// Rejected for their length.
    pub rejected_length: u64,
    /// Rejected for their version.
    pub rejected_version: u64,
    /// Rejected for a reserved field.
    pub rejected_reserved: u64,
    /// Frames lost on every channel (sum of the channel counters).
    pub frames_lost: u64,
    /// `frames_lost` is an estimate.
    pub lost_estimate: bool,
    /// Gaps on every channel.
    pub gaps: u64,
    /// Counter resets on every channel.
    pub resets: u64,
    /// Duplicates discarded.
    pub duplicates: u64,
    /// Frames of channels beyond the maximum, discarded.
    pub overflow: u64,
    /// Frames the upstream decoder could not correct (reported, not parsed).
    pub uncorrectable: u64,
    /// Discontinuities of the link reported by the upstream stages.
    pub link_discontinuities: u64,
    /// Spacecraft identifier of the last valid frame.
    pub spacecraft_id: Option<u8>,
    /// Time of the last valid frame.
    pub last_time: Option<Duration>,
}

#[derive(Clone, Copy, Debug)]
struct Channel {
    last_counter: u32,
    last_time: Option<Duration>,
    counters: ChannelCounters,
}

const NO_SLOT: u8 = u8::MAX;

/// The demultiplexer: one ordered stream per virtual channel, gaps detected per channel.
#[derive(Debug)]
pub struct Demultiplexer {
    config: DemuxConfig,
    slot_of: [u8; CHANNEL_IDS],
    channels: Vec<Channel>,
    counters: DemuxCounters,
}

impl Demultiplexer {
    /// A demultiplexer; the channel table is allocated here, at its maximum.
    ///
    /// # Errors
    ///
    /// `InvalidParameter` (block `frame_demux`) for a value outside its range.
    pub fn new(config: &DemuxConfig) -> Result<Self, DecoderError> {
        let invalid = |p| DecoderError::invalid("frame_demux", p);
        if config.frame_octets <= PRIMARY_HEADER_OCTETS || config.frame_octets > MAX_FRAME_OCTETS {
            return Err(invalid("frame_octets"));
        }
        if config.version > 3 {
            return Err(invalid("version"));
        }
        if config
            .fill_channel
            .is_some_and(|c| usize::from(c) >= CHANNEL_IDS)
        {
            return Err(invalid("fill_channel"));
        }
        if config.max_channels == 0 || config.max_channels > CHANNEL_IDS {
            return Err(invalid("max_channels"));
        }
        if !config.max_frame_rate.is_finite() || config.max_frame_rate < 0.0 {
            return Err(invalid("max_frame_rate"));
        }
        if config.reset_threshold == 0 || u64::from(config.reset_threshold) > COUNTER_CYCLE {
            return Err(invalid("reset_threshold"));
        }
        Ok(Self {
            config: *config,
            slot_of: [NO_SLOT; CHANNEL_IDS],
            channels: Vec::with_capacity(config.max_channels),
            counters: DemuxCounters::default(),
        })
    }

    /// The configuration.
    #[must_use]
    pub fn config(&self) -> &DemuxConfig {
        &self.config
    }

    /// Takes one frame (`time`: stream time of the frame, when known). Never allocates.
    pub fn push(&mut self, frame: &[u8], time: Option<Duration>) -> FrameEvent {
        self.counters.frames += 1;
        let header = match self.validate(frame) {
            Ok(h) => h,
            Err(reason) => {
                self.counters.rejected += 1;
                match reason {
                    Rejection::Length => self.counters.rejected_length += 1,
                    Rejection::Version => self.counters.rejected_version += 1,
                    Rejection::Reserved => self.counters.rejected_reserved += 1,
                }
                return FrameEvent::Rejected(reason);
            }
        };
        self.counters.spacecraft_id = Some(header.spacecraft_id);
        if time.is_some() {
            self.counters.last_time = time;
        }
        if self.config.fill_channel == Some(header.virtual_channel) {
            self.counters.fill_frames += 1;
            return FrameEvent::Fill(header);
        }
        let id = usize::from(header.virtual_channel);
        let mut slot = usize::from(self.slot_of[id]);
        let first = self.slot_of[id] == NO_SLOT;
        if first {
            if self.channels.len() == self.config.max_channels {
                self.counters.overflow += 1;
                return FrameEvent::Overflow(header);
            }
            slot = self.channels.len();
            #[allow(clippy::cast_possible_truncation)]
            {
                self.slot_of[id] = slot as u8;
            }
            self.channels.push(Channel {
                last_counter: header.counter,
                last_time: time,
                counters: ChannelCounters {
                    virtual_channel: header.virtual_channel,
                    ..ChannelCounters::default()
                },
            });
        }
        let gap = if first {
            None
        } else {
            let channel = &self.channels[slot];
            if header.counter == channel.last_counter {
                self.channels[slot].counters.duplicates += 1;
                self.counters.duplicates += 1;
                return FrameEvent::Duplicate(header);
            }
            self.gap(channel, header.counter, time)
        };
        let channel = &mut self.channels[slot];
        channel.last_counter = header.counter;
        if time.is_some() {
            channel.last_time = time;
            channel.counters.last_time = time;
        }
        let c = &mut channel.counters;
        c.spacecraft_id = header.spacecraft_id;
        c.frames += 1;
        self.counters.data_frames += 1;
        if let Some(g) = gap {
            match g.kind {
                GapKind::Lost => {
                    let missing = g.missing.unwrap_or(0);
                    c.gaps += 1;
                    c.frames_lost += missing;
                    c.lost_estimate |= g.estimate;
                    self.counters.gaps += 1;
                    self.counters.frames_lost += missing;
                    self.counters.lost_estimate |= g.estimate;
                }
                GapKind::Reset => {
                    c.resets += 1;
                    self.counters.resets += 1;
                }
            }
        }
        FrameEvent::Frame(ChannelFrame {
            header,
            slot,
            first,
            gap,
        })
    }

    fn validate(&self, frame: &[u8]) -> Result<FrameHeader, Rejection> {
        if frame.len() != self.config.frame_octets {
            return Err(Rejection::Length);
        }
        let header = FrameHeader::parse(frame).ok_or(Rejection::Length)?;
        if header.version != self.config.version {
            return Err(Rejection::Version);
        }
        if header.spare != 0 && !self.config.accept_nonzero_spare {
            return Err(Rejection::Reserved);
        }
        Ok(header)
    }

    /// The documented rule: `d = (counter − last − 1) mod 2²⁴` frames are missing. When both
    /// frames carry a time and the link rate is known, a `d` larger than the frames the link can
    /// carry in the elapsed time (with a 1 % + 2 frames margin) is a counter reset, and the count
    /// is an estimate when the elapsed time allows a full cycle. Without time, `d` at or above
    /// the reset threshold is a reset.
    fn gap(&self, channel: &Channel, counter: u32, time: Option<Duration>) -> Option<FrameGap> {
        let d = u64::from(counter.wrapping_sub(channel.last_counter).wrapping_sub(1))
            & (COUNTER_CYCLE - 1);
        if d == 0 {
            return None;
        }
        let reset = FrameGap {
            kind: GapKind::Reset,
            missing: None,
            estimate: false,
        };
        if let (Some(now), Some(then)) = (time, channel.last_time)
            && self.config.max_frame_rate > 0.0
        {
            let elapsed = now.saturating_sub(then).as_secs_f64();
            let bound = elapsed * self.config.max_frame_rate * (1.0 + RATE_MARGIN) + RATE_SLACK;
            #[allow(clippy::cast_precision_loss)]
            return if d as f64 > bound {
                Some(reset)
            } else {
                Some(FrameGap {
                    kind: GapKind::Lost,
                    missing: Some(d),
                    estimate: bound >= COUNTER_CYCLE as f64,
                })
            };
        }
        if d >= u64::from(self.config.reset_threshold) {
            Some(reset)
        } else {
            Some(FrameGap {
                kind: GapKind::Lost,
                missing: Some(d),
                estimate: false,
            })
        }
    }

    /// The upstream decoder could not correct a frame: counted, not parsed (its channel is
    /// unknown; the channel's counter reveals the gap on its next frame).
    pub fn uncorrectable(&mut self) {
        self.counters.frames += 1;
        self.counters.uncorrectable += 1;
    }

    /// The upstream stages report missing data on the link: counted. The counters of each
    /// channel decide whether that channel lost frames.
    pub fn link_discontinuity(&mut self) {
        self.counters.link_discontinuities += 1;
    }

    /// The channels seen, in order of first sight.
    pub fn channels(&self) -> impl ExactSizeIterator<Item = &ChannelCounters> + '_ {
        self.channels.iter().map(|c| &c.counters)
    }

    /// The counters of the channel of `virtual_channel`, when seen.
    #[must_use]
    pub fn channel(&self, virtual_channel: u8) -> Option<&ChannelCounters> {
        let slot = *self.slot_of.get(usize::from(virtual_channel))?;
        self.channels.get(usize::from(slot)).map(|c| &c.counters)
    }

    /// The link counters.
    #[must_use]
    pub fn counters(&self) -> DemuxCounters {
        self.counters
    }

    /// Back to a new demultiplexer (no channel known, counters zero); allocates nothing.
    pub fn reset(&mut self) {
        self.slot_of = [NO_SLOT; CHANNEL_IDS];
        self.channels.clear();
        self.counters = DemuxCounters::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn header_round_trip() {
        let h = FrameHeader {
            version: 1,
            spacecraft_id: 0xA5,
            virtual_channel: 42,
            counter: 0x00AB_CDEF,
            replay: true,
            spare: 0x55,
        };
        assert_eq!(FrameHeader::parse(&h.to_bytes()), Some(h));
        assert_eq!(FrameHeader::parse(&[0; 5]), None);
    }
}
