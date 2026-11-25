// SPDX-License-Identifier: GPL-3.0-or-later

//! Transfer frames to source packets (task 290): the corrected frames of the link decoder through
//! the demultiplexer and the packet extractor of `swr-decoder`, configured with the LRPT rows
//! (LRPT-VCDU-01 to LRPT-VCDU-03, LRPT-PKT-02, LRPT-PKT-03). The only LRPT-specific steps are the
//! 2-octet insert zone before the `M_PDU` and the sequence counter, which one counter shared by
//! every APID: packet losses are counted on it, not per stream.

use swr_decoder::frame::{Demultiplexer, DemuxConfig, FrameEvent, data_zone};
use swr_decoder::packet::{ExtractorConfig, PacketEvent, PacketExtractor, ZoneGap};

use crate::link::LinkError;
use crate::protocol::{
    FRAME_VERSION, IDLE_APID, INSERT_ZONE_OCTETS, MAX_FRAME_RATE, MAX_PACKET_OCTETS, MPDU_OCTETS,
    NO_HEADER_POINTER, PACKET_TYPE, PACKET_VERSION, SEQUENCE_CYCLE, TRANSFER_FRAME_OCTETS,
};

/// Packets one `M_PDU` can start at most (a 7-octet packet per 882-octet zone, rounded up): with
/// a run of lost frames this large, the shared counter may have wrapped.
const MAX_PACKETS_PER_ZONE: u64 = 127;

/// Parameters of the packet decoder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PacketConfig {
    /// Virtual channels followed at once (1…64).
    pub max_channels: usize,
    /// Packet streams (channel, APID) followed at once (1…4 096).
    pub max_streams: usize,
}

impl Default for PacketConfig {
    fn default() -> Self {
        Self {
            max_channels: 8,
            max_streams: 32,
        }
    }
}

/// A source packet of the downlink.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LrptPacket<'a> {
    /// Virtual channel it came from.
    pub virtual_channel: u8,
    /// Its APID.
    pub apid: u16,
    /// Its sequence count (the counter shared by every APID).
    pub sequence_count: u16,
    /// Its user data (after the 6-octet primary header).
    pub data: &'a [u8],
    /// The whole packet as transmitted: primary header and user data.
    pub bytes: &'a [u8],
    /// Packets missing on the shared counter just before it (`None`: none, or the first packet).
    pub missing_before: Option<u64>,
}

/// Counters of the packet decoder (measured; `packets_lost` may be an estimate, see
/// `lost_estimate`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PacketMetrics {
    /// Frames presented (valid and invalid).
    pub frames: u64,
    /// Frames the link decoder could not correct (their content is not used).
    pub frames_uncorrectable: u64,
    /// Frames rejected by the demultiplexer (length, version, reserved field).
    pub frames_rejected: u64,
    /// Frames missing from the frame counters.
    pub frames_lost: u64,
    /// Packets delivered.
    pub packets: u64,
    /// Packets missing on the shared sequence counter (includes the partial packets dropped at a
    /// frame gap).
    pub packets_lost: u64,
    /// `packets_lost` may be off by whole cycles of the counter (frames lost in a number that can
    /// carry 16 384 packets).
    pub lost_estimate: bool,
    /// Idle packets (discarded).
    pub idle: u64,
    /// Headers refused (version, type, length).
    pub invalid_headers: u64,
    /// First-header pointers that disagreed with the packet in progress.
    pub boundary_errors: u64,
}

/// Corrected frames to source packets.
pub struct PacketDecoder {
    demux: Demultiplexer,
    extractor: PacketExtractor,
    frames: u64,
    /// Last sequence count seen and the frames lost since.
    last: Option<u16>,
    frames_lost_since: u64,
    packets_lost: u64,
    lost_estimate: bool,
}

impl PacketDecoder {
    /// A packet decoder; its tables are reserved here.
    ///
    /// # Errors
    ///
    /// [`LinkError`] when a limit of `config` is out of range.
    pub fn new(config: &PacketConfig) -> Result<Self, LinkError> {
        if !(1..=64).contains(&config.max_channels) {
            return Err(LinkError::Configuration("max_channels"));
        }
        let demux = Demultiplexer::new(&DemuxConfig {
            frame_octets: TRANSFER_FRAME_OCTETS,
            version: FRAME_VERSION,
            fill_channel: None,
            max_channels: config.max_channels,
            max_frame_rate: MAX_FRAME_RATE,
            reset_threshold: 1 << 20,
            accept_nonzero_spare: true,
        })?;
        let extractor = PacketExtractor::new(&ExtractorConfig {
            mpdu_octets: MPDU_OCTETS,
            no_header_pointer: NO_HEADER_POINTER,
            packet_version: PACKET_VERSION,
            packet_type: PACKET_TYPE,
            idle_apid: Some(IDLE_APID),
            max_packet_octets: MAX_PACKET_OCTETS,
            crc: None,
            max_channels: config.max_channels,
            max_streams: config.max_streams,
        })?;
        Ok(Self {
            demux,
            extractor,
            frames: 0,
            last: None,
            frames_lost_since: 0,
            packets_lost: 0,
            lost_estimate: false,
        })
    }

    /// One frame of the link decoder: its 892 octets and whether it passed the error correction.
    /// An invalid frame is counted and its content ignored. The packets it completes go to `out`
    /// in order.
    pub fn push_frame(&mut self, frame: &[u8], valid: bool, out: &mut dyn FnMut(LrptPacket<'_>)) {
        self.frames += 1;
        if !valid {
            self.demux.uncorrectable();
            return;
        }
        let FrameEvent::Frame(channel_frame) = self.demux.push(frame, None) else {
            return;
        };
        let gap = channel_frame.gap.map(|g| {
            // A counter reset hides how many frames went by: as many as a full cycle may have.
            self.frames_lost_since = self.frames_lost_since.saturating_add(
                g.missing
                    .unwrap_or(u64::from(SEQUENCE_CYCLE) / MAX_PACKETS_PER_ZONE + 1),
            );
            ZoneGap { missing: g.missing }
        });
        let Some(mpdu) = data_zone(frame).get(INSERT_ZONE_OCTETS..) else {
            return;
        };
        let Self {
            extractor,
            last,
            frames_lost_since,
            packets_lost,
            lost_estimate,
            ..
        } = self;
        let virtual_channel = channel_frame.header.virtual_channel;
        extractor.push(virtual_channel, mpdu, gap, &mut |event| {
            let PacketEvent::Packet(packet) = event else {
                return;
            };
            let count = packet.header.sequence_count;
            let missing_before = last.and_then(|previous| {
                let step =
                    (u32::from(count) + SEQUENCE_CYCLE - u32::from(previous) - 1) % SEQUENCE_CYCLE;
                (step > 0).then_some(u64::from(step))
            });
            if let Some(missing) = missing_before {
                *packets_lost += missing;
                if frames_lost_since.saturating_mul(MAX_PACKETS_PER_ZONE)
                    >= u64::from(SEQUENCE_CYCLE)
                {
                    *lost_estimate = true;
                }
            }
            *last = Some(count);
            *frames_lost_since = 0;
            out(LrptPacket {
                virtual_channel,
                apid: packet.header.apid,
                sequence_count: count,
                data: packet.bytes.get(6..).unwrap_or_default(),
                bytes: packet.bytes,
                missing_before,
            });
        });
    }

    /// The counters.
    #[must_use]
    pub fn metrics(&self) -> PacketMetrics {
        let frames = self.demux.counters();
        let packets = self.extractor.counters();
        PacketMetrics {
            frames: self.frames,
            frames_uncorrectable: frames.uncorrectable,
            frames_rejected: frames.rejected,
            frames_lost: frames.frames_lost,
            packets: packets.packets,
            packets_lost: self.packets_lost,
            lost_estimate: self.lost_estimate,
            idle: packets.idle,
            invalid_headers: packets.invalid_headers,
            boundary_errors: packets.boundary_errors,
        }
    }

    /// Back to a new decoder (a new pass).
    pub fn reset(&mut self) {
        self.demux.reset();
        self.extractor.reset();
        self.frames = 0;
        self.last = None;
        self.frames_lost_since = 0;
        self.packets_lost = 0;
        self.lost_estimate = false;
    }
}
